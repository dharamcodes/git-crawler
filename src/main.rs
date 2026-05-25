//! `git-crawler` — Modular, highly configurable GitHub social-graph crawler.
//!
//! # Usage
//! ```text
//! git-crawler [OPTIONS] <COMMAND>
//!
//! Commands:
//!   crawl         Start the social-graph crawl and (optionally) clone repos
//!   fetch-repos   Search GitHub for repositories matching a query
//!   init-config   Write a default app.config.toml to the given path
//!
//! Options:
//!   --config <PATH>       Path to app.config.toml [default: app.config.toml]
//!   --log-level <LEVEL>   trace|debug|info|warn|error [default: info]
//!   --log-format <FMT>    pretty|json [default: pretty]
//! ```

mod config;
mod common;
mod core;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use config::AppConfig;
use core::GitHubCrawler;

// ─────────────────────────────────────────────────────────────
// CLI definition
// ─────────────────────────────────────────────────────────────

/// git-crawler — parallel GitHub social-graph crawler & code extractor.
#[derive(Parser, Debug)]
#[command(
    name        = "git-crawler",
    version     = env!("CARGO_PKG_VERSION"),
    author      = "git-crawler contributors",
    about       = "Parallel GitHub social-graph crawler that discovers users, \
                   clones their repos, and extracts source files language-wise.",
    long_about  = None,
)]
struct Cli {
    /// Path to the TOML configuration file.
    #[arg(
        short = 'c',
        long  = "config",
        default_value = "app.config.toml",
        env   = "GIT_CRAWLER_CONFIG",
    )]
    config: PathBuf,

    /// Override log level (trace|debug|info|warn|error).
    #[arg(
        long  = "log-level",
        default_value = "info",
        env   = "GIT_CRAWLER_LOG_LEVEL",
    )]
    log_level: String,

    /// Override log format (pretty|json).
    #[arg(
        long  = "log-format",
        default_value = "pretty",
        env   = "GIT_CRAWLER_LOG_FORMAT",
    )]
    log_format: String,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Start the parallel social-graph crawl.
    Crawl {
        /// Additional seed repository in `owner/repo` format.
        #[arg(long, default_value = "")]
        seed: String,

        /// Skip git cloning; only collect user/repo metadata.
        #[arg(long, default_value_t = false)]
        no_clone: bool,

        /// Override GitHub token (overrides config file value).
        #[arg(long, env = "GITHUB_TOKEN", default_value = "")]
        token: String,

        /// Override output directory.
        #[arg(long)]
        output_dir: Option<PathBuf>,

        /// Override active languages (comma-separated, e.g. `java,rust`).
        #[arg(long, value_delimiter = ',')]
        languages: Option<Vec<String>>,

        /// Override number of worker threads.
        #[arg(long)]
        threads: Option<usize>,
    },

    /// Search GitHub repositories and print matching results.
    FetchRepos {
        /// GitHub search query (e.g. `"language:rust stars:>500"`).
        #[arg(long)]
        query: String,

        /// Maximum results to return (1–100).
        #[arg(long, default_value_t = 10)]
        limit: usize,

        /// Override GitHub token.
        #[arg(long, env = "GITHUB_TOKEN", default_value = "")]
        token: String,
    },

    /// Write a default app.config.toml to the specified path.
    InitConfig {
        /// Destination path for the generated config file.
        #[arg(long, default_value = "app.config.toml")]
        path: PathBuf,

        /// Overwrite if the file already exists.
        #[arg(long, default_value_t = false)]
        force: bool,
    },

    /// Run a real-time terminal dashboard monitoring a running crawler.
    Monitor {
        /// URL of the crawler's stats endpoint.
        #[arg(long)]
        url: Option<String>,
        
        /// Config file to read monitor port/host from if URL is not provided.
        #[arg(long, default_value = "app.config.toml")]
        config: PathBuf,
    },
}

// ─────────────────────────────────────────────────────────────
// Entry point
// ─────────────────────────────────────────────────────────────

fn main() -> Result<()> {
    let cli = Cli::parse();

    // ── Logging setup ─────────────────────────────────────────
    init_logging(&cli.log_level, &cli.log_format);

    info!(
        "git-crawler v{} starting up",
        env!("CARGO_PKG_VERSION")
    );

    // ── Graceful Ctrl+C ───────────────────────────────────────
    let interrupted = Arc::new(AtomicBool::new(false));
    {
        let flag = Arc::clone(&interrupted);
        ctrlc::set_handler(move || {
            if flag.swap(true, Ordering::SeqCst) {
                // Second Ctrl+C → force exit
                eprintln!("\nForce quitting.");
                std::process::exit(1);
            }
            eprintln!("\n[Ctrl+C] Graceful shutdown requested. Finishing current tasks…");
        })
        .context("Failed to install Ctrl+C handler")?;
    }

    // ── Dispatch ─────────────────────────────────────────────
    match cli.command {
        Commands::Crawl {
            seed,
            no_clone,
            token,
            output_dir,
            languages,
            threads,
        } => {
            let mut app_cfg = AppConfig::load_or_create(&cli.config)
                .with_context(|| format!("Failed to load config: {}", cli.config.display()))?;

            app_cfg.validate()?;

            // Apply CLI overrides
            if !token.is_empty() {
                app_cfg.crawler.token = token;
            }
            if let Some(dir) = output_dir {
                app_cfg.crawler.output_dir = dir;
            }
            if let Some(langs) = languages {
                app_cfg.crawler.active_languages = langs;
            }
            if let Some(t) = threads {
                app_cfg.crawler.num_threads = t;
            }
            // Apply log level / format from CLI
            app_cfg.logging.level  = cli.log_level.clone();
            app_cfg.logging.format = cli.log_format.clone();

            // Use config seed_repo as default; CLI --seed overrides it
            let seed_repo = if !seed.is_empty() {
                seed
            } else {
                app_cfg.crawler.seed_repo.clone()
            };
            let clone = !no_clone && app_cfg.crawler.clone_repos;

            info!("Config: {:?}", cli.config);
            info!("Output: {:?}", app_cfg.crawler.output_dir);
            info!("Languages: {:?}", app_cfg.crawler.active_languages);
            info!("Threads: {}", app_cfg.crawler.num_threads);
            info!("Clone repos: {}", clone);

            let crawler = GitHubCrawler::new(app_cfg);
            if let Err(e) = crawler.crawl_graph(&seed_repo, clone) {
                error!("Crawl failed: {:?}", e);
                std::process::exit(1);
            }
        }

        Commands::FetchRepos { query, limit, token } => {
            let mut app_cfg = AppConfig::load_or_create(&cli.config)
                .unwrap_or_default();

            if !token.is_empty() {
                app_cfg.crawler.token = token;
            }

            let crawler = GitHubCrawler::new(app_cfg);
            let repos = crawler
                .fetch_repos(&query, limit)
                .context("fetch-repos failed")?;

            println!("\n{:<60} {:>8}  {:<15}", "Repository", "Stars", "Language");
            println!("{}", "─".repeat(90));
            for r in &repos {
                println!(
                    "{:<60} {:>8}  {:<15}",
                    r.full_name,
                    r.stargazers_count,
                    r.language.as_deref().unwrap_or("—"),
                );
            }
            println!("\n{} repositories found.", repos.len());
        }

        Commands::InitConfig { path, force } => {
            if path.exists() && !force {
                eprintln!(
                    "Config already exists at '{}'. Use --force to overwrite.",
                    path.display()
                );
                std::process::exit(1);
            }
            let cfg = AppConfig::default();
            cfg.save(&path)
                .with_context(|| format!("Failed to write config to: {}", path.display()))?;
            println!("✅ Config written to: {}", path.display());
            println!("   Edit it, then run: git-crawler crawl --config {}", path.display());
        }

        Commands::Monitor { url, config } => {
            let final_url = match url {
                Some(u) => u.clone(),
                None => {
                    if let Ok(cfg) = crate::config::AppConfig::load_or_create(&config) {
                        let mut host = cfg.monitor.host.clone();
                        // If it's binding to 0.0.0.0, we probably want to connect via 127.0.0.1
                        if host == "0.0.0.0" {
                            host = "127.0.0.1".into();
                        }
                        format!("http://{}:{}/stats", host, cfg.monitor.port)
                    } else {
                        "http://127.0.0.1:8080/stats".into()
                    }
                }
            };
            
            println!("Starting real-time monitor connected to: {}", final_url);
            let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(2)).build()?;
            
            loop {
                if interrupted.load(Ordering::SeqCst) { break; }
                
                match client.get(&final_url).send() {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(json) = resp.json::<serde_json::Value>() {
                            // Clear screen with crossterm
                            let mut out = std::io::stdout();
                            let _ = crossterm::execute!(
                                out,
                                crossterm::terminal::Clear(crossterm::terminal::ClearType::All),
                                crossterm::cursor::MoveTo(0, 0)
                            );
                            
                            println!("━━━ Git Crawler Live Dashboard ━━━");
                            println!("Time: {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
                            println!("Connected to: {}\n", final_url);
                            
                            println!("👥 Users");
                            println!("  Discovered : {}", json["discovered_users"].as_u64().unwrap_or(0));
                            println!("  Queued     : {}", json["queued_users"].as_u64().unwrap_or(0));
                            
                            println!("\n📦 Repositories");
                            println!("  Queued     : {}", json["queued_repos"].as_u64().unwrap_or(0));
                            println!("  Cloned     : {}", json["cloned_repos"].as_u64().unwrap_or(0));
                            
                            println!("\n📄 Output");
                            println!("  Files      : {}", json["files_extracted"].as_u64().unwrap_or(0));
                            let bytes = json["total_data_output_bytes"].as_u64().unwrap_or(0);
                            println!("  Data Size  : {:.2} MB", bytes as f64 / 1_048_576.0);
                            
                            println!("\n⚙️  Threads");
                            println!("  Running    : {}", json["threads_running"].as_u64().unwrap_or(0));
                            println!("  Paused     : {}", json["threads_paused"].as_u64().unwrap_or(0));
                            println!("  Terminated : {}", json["threads_terminated"].as_u64().unwrap_or(0));
                            
                            println!("\n🖥️  Resources (Host/Container)");
                            println!("  Memory     : {:.1}%", json["memory_usage_pct"].as_f64().unwrap_or(0.0));
                            println!("  Disk       : {:.1}%", json["disk_usage_pct"].as_f64().unwrap_or(0.0));
                            
                            println!("\nPress Ctrl+C to exit.");
                        }
                    }
                    Ok(resp) => {
                        println!("Failed to get stats: HTTP {}", resp.status());
                    }
                    Err(e) => {
                        println!("Failed to connect to monitor server: {}", e);
                        println!("Retrying in 2 seconds...");
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
    }

    Ok(())
}

// ─────────────────────────────────────────────────────────────
// Logging initialisation
// ─────────────────────────────────────────────────────────────

fn init_logging(level: &str, format: &str) {
    let filter = EnvFilter::try_new(level)
        .unwrap_or_else(|_| EnvFilter::new("info"));

    match format {
        "json" => {
            tracing_subscriber::fmt()
                .json()
                .with_env_filter(filter)
                .with_target(true)
                .init();
        }
        _ => {
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_target(false)
                .with_thread_ids(true)
                .compact()
                .init();
        }
    }
}
