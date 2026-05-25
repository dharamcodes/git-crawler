use anyhow::{anyhow, Context, Result};
use reqwest::blocking::Client;
use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tracing::{info, warn};

use crate::config::AppConfig;
use crate::common::{get_seed_repos, RepoInfo, SharedState, UserInfo};
use super::scraper::GithubScraper;
use super::cloner::{clone_repository, extract_repo_files, get_dir_size, is_language_active};
use super::csv::CsvManager;
use super::progress::ProgressReporter;
use super::monitor::SystemMonitor;
use super::server::MetricsServer;

// ─────────────────────────────────────────────────────────────
// GitHubCrawler
// ─────────────────────────────────────────────────────────────

/// High-level orchestrator for the GitHub social-graph crawler.
///
/// Spawns `num_threads` worker pairs (one crawl thread + one clone thread each),
/// coordinates them through a shared lock-free-ish queue, and writes progress
/// to CSVs via a `CsvManager`.
pub struct GitHubCrawler {
    config: AppConfig,
}

impl GitHubCrawler {
    /// Create a crawler from a fully-populated `AppConfig`.
    pub fn new(config: AppConfig) -> Self {
        Self { config }
    }

    /// Create a crawler by loading (or generating) `app.config.toml` at `path`.
    #[allow(dead_code)]
    pub fn new_from_config_file<P: AsRef<std::path::Path>>(path: P) -> Result<Self> {
        let config = AppConfig::load_or_create(path)?;
        Ok(Self { config })
    }

    /// Reference to the underlying config (for CLI overrides after construction).
    #[allow(dead_code)]
    pub fn config_mut(&mut self) -> &mut AppConfig {
        &mut self.config
    }

    // ── Public operations ─────────────────────────────────────

    /// Search GitHub for repositories matching `query` (REST search API).
    pub fn fetch_repos(&self, query: &str, limit: usize) -> Result<Vec<RepoInfo>> {
        info!("Searching GitHub: '{}' (limit {})", query, limit);
        let cfg = &self.config.crawler;
        let client = Client::new();
        let url = format!("{}/search/repositories", cfg.github_api_base_url);
        let mut req = client
            .get(&url)
            .query(&[
                ("q", query),
                ("sort", "stars"),
                ("order", "desc"),
                ("per_page", &limit.min(100).to_string()),
            ])
            .header("User-Agent", "git-crawler/0.1.0")
            .header("Accept", "application/vnd.github.v3+json");

        if let Some(token) = self.config.crawler.token_opt() {
            req = req.header("Authorization", format!("token {}", token));
        }

        let resp = req.send().context("Failed to query GitHub search API")?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().unwrap_or_default();
            return Err(anyhow!("GitHub search API error ({}): {}", status, body));
        }

        #[derive(serde::Deserialize)]
        struct SearchResponse { items: Vec<RepoInfo> }
        let sr: SearchResponse = resp.json().context("Failed to parse search response")?;
        Ok(sr.items)
    }

    /// Start the full graph crawl.
    ///
    /// - `extra_seed`: additional `"owner/repo"` to prime the graph (empty = none).
    /// - `clone_repos`: when `false`, only graph metadata is collected (no git clones).
    pub fn crawl_graph(&self, extra_seed: &str, clone_repos: bool) -> Result<()> {
        let cfg = &self.config.crawler;

        // ── 1. Collect seed repos ─────────────────────────────
        let mut seeds = get_seed_repos(&cfg.active_languages);
        if !extra_seed.is_empty() && !seeds.contains(&extra_seed) {
            seeds.push(extra_seed);
        }
        info!("=== 🌌 Starting crawl from {} seed repo(s) ===", seeds.len());

        // ── 2. Prepare output directories ─────────────────────
        fs::create_dir_all(&cfg.output_dir)?;
        fs::create_dir_all(&cfg.temp_dir)?;

        // ── 3. Initialise CSV manager and shared state ────────
        let csv = Arc::new(CsvManager::init(
            &cfg.output_dir,
            self.config.output.csv_flush_threshold,
        )?);
        let state = SharedState::new();
        csv.load_resume_state(&cfg.output_dir, &state, &cfg.github_html_base_url);

        // ── 4. Seed the user queue ─────────────────────────────
        {
            let scraper = GithubScraper::new(
                Client::new(),
                cfg.token_opt().map(str::to_string),
                cfg.clone(),
            );

            let has_users = !state.lock().user_queue.is_empty();
            if !has_users {
                let mut initial_users: Vec<UserInfo> = Vec::new();
                for seed in &seeds {
                    let mut sg = scraper.fetch_stargazers(seed).unwrap_or_default();
                    let mut sb = scraper.fetch_subscribers(seed).unwrap_or_default();
                    initial_users.append(&mut sg);
                    initial_users.append(&mut sb);
                }
                if initial_users.is_empty() {
                    warn!("Seed repo yielded no users. Bootstrapping with fallback list...");
                    for login in &cfg.bootstrap_users {
                        initial_users.push(UserInfo { login: login.clone(), id: 0 });
                    }
                }
                info!("Seeded with {} initial users", initial_users.len());

                let mut st = state.lock();
                for user in initial_users {
                    if st.discovered_users.insert(user.login.clone()) {
                        csv.log_discovered_user(&user.login);
                    }
                    if st.visited_users.insert(user.login.clone()) {
                        st.user_queue.push_back(user.login);
                    }
                }
            }

            // Optionally seed the clone queue with the seed repos themselves
            if clone_repos {
                let mut st = state.lock();
                for seed in &seeds {
                    if st.visited_repos.insert(seed.to_string()) {
                        let name = seed.split('/').last().unwrap_or("").to_string();
                        st.repo_queue.push_back(RepoInfo {
                            name,
                            full_name: seed.to_string(),
                            html_url: format!("{}/{}", cfg.github_html_base_url, seed),
                            clone_url: format!("{}/{}.git", cfg.github_html_base_url, seed),
                            language: Some(cfg.active_languages.first().cloned().unwrap_or_default()),
                            stargazers_count: 0,
                            size: None,
                        });
                    }
                }
            }
        }

        // ── 5. Start progress reporter, disk monitor, and metrics server ──
        let mut reporter = ProgressReporter::start(
            state.clone(),
            self.config.output.progress_interval_secs,
            cfg.target_users_count,
        );

        let mut sys_monitor = SystemMonitor::start(&cfg.output_dir);
        
        let metrics_server = match MetricsServer::start(&self.config.monitor.host, self.config.monitor.port, state.clone()) {
            Ok(server) => Some(server),
            Err(e) => {
                warn!("Metrics server failed to start: {}", e);
                None
            }
        };

        // ── 6. Spawn worker thread pairs ──────────────────────
        let num_threads = cfg.num_threads;
        let mut handles = Vec::with_capacity(num_threads);

        for thread_id in 0..num_threads {
            let output_dir   = cfg.output_dir.clone();
            let temp_dir     = cfg.temp_dir.clone();
            let max_file     = cfg.max_file_size_bytes;
            let max_files    = cfg.max_files_per_repo;
            let target       = cfg.target_users_count;
            let max_repo_kb  = cfg.max_repo_size_kb;
            let max_phys     = cfg.max_physical_repo_size_bytes;
            let languages    = cfg.active_languages.clone();
            let state_w      = state.clone();
            let csv_w        = Arc::clone(&csv);
            let token        = cfg.token_opt().map(str::to_string);
            let max_data_gb  = cfg.max_total_data_size_gb;
            let cfg_scraper  = cfg.clone();

            let handle = thread::spawn(move || {
                let scraper = GithubScraper::new(Client::new(), token, cfg_scraper);

                // ─ Crawl sub-thread ─────────────────────────
                let state_crawl = state_w.clone();
                let csv_crawl   = Arc::clone(&csv_w);
                let langs_crawl = languages.clone();
                let prefix_crawl = format!("[T{}-crawl]", thread_id);

                let crawl = thread::spawn(move || {
                    loop {
                        let mut username = String::new();
                        {
                            let mut st = state_crawl.lock();
                            loop {
                                if st.should_stop { break; }
                                if st.discovered_users.len() >= target
                                    && st.user_queue.is_empty()
                                {
                                    st.should_stop = true;
                                    state_crawl.notify_all();
                                    break;
                                }
                                if let Some(u) = st.user_queue.pop_front() {
                                    username = u;
                                    break;
                                }
                                let guard = state_crawl.wait(st);
                                st = guard;
                            }
                            st.threads_running += 1;
                        }

                        if username.is_empty() { break; } // exited inner loop due to stop flag

                        info!("{} Expanding: {}", prefix_crawl, username);
                        let mut rate_reset: Option<Instant> = None;

                        // A. Followers
                        let followers = match scraper.fetch_user_followers(&username) {
                            Ok((list, reset)) => { rate_reset = reset; list }
                            Err(e) => { warn!("{} followers error: {:?}", prefix_crawl, e); vec![] }
                        };

                        // B. User repos
                        let user_repos = if rate_reset.is_none() {
                            match scraper.fetch_user_repos(&username) {
                                Ok((list, reset)) => { rate_reset = reset; list }
                                Err(e) => { warn!("{} repos error: {:?}", prefix_crawl, e); vec![] }
                            }
                        } else { vec![] };

                        // C. Update shared state
                        {
                            let mut st = state_crawl.lock();
                            st.threads_running -= 1;

                            for f in followers {
                                if st.discovered_users.len() < target {
                                    if st.discovered_users.insert(f.login.clone()) {
                                        csv_crawl.log_discovered_user(&f.login);
                                    }
                                    if st.visited_users.insert(f.login.clone()) {
                                        st.user_queue.push_back(f.login);
                                    }
                                }
                            }

                            for repo in user_repos {
                                if let Some(lang) = &repo.language {
                                    if is_language_active(lang, &langs_crawl) {
                                        if let Some(sz) = repo.size {
                                            if sz > max_repo_kb { continue; }
                                        }
                                        if st.visited_repos.insert(repo.full_name.clone()) {
                                            csv_crawl.log_discovered_repo(
                                                lang, &username, &repo.full_name,
                                            );
                                            st.repo_queue.push_back(repo);
                                        }
                                    }
                                }
                            }

                            if st.discovered_users.len() % 100 == 0 {
                                info!(
                                    "📈 {}/{} users ({:.1}%) | queue: {} users {} repos | {} files",
                                    st.discovered_users.len(), target,
                                    (st.discovered_users.len() as f64 / target as f64) * 100.0,
                                    st.user_queue.len(), st.repo_queue.len(),
                                    st.total_files_extracted,
                                );
                            }
                            state_crawl.notify_all();
                        }

                        csv_crawl.log_user_graph_created(&username);

                        // Rate-limit sleep (this thread only)
                        if let Some(reset) = rate_reset {
                            let now = Instant::now();
                            if now < reset {
                                let wait = reset.duration_since(now);
                                warn!("{} Rate limited — sleeping {} s", prefix_crawl, wait.as_secs());
                                state_crawl.lock().threads_paused += 1;
                                thread::sleep(wait + Duration::from_secs(2));
                                state_crawl.lock().threads_paused -= 1;
                            }
                        }
                    }
                    // Loop exit -> terminated
                    state_crawl.lock().threads_terminated += 1;
                });

                // ─ Clone sub-thread ──────────────────────────
                let state_clone = state_w.clone();
                let csv_clone   = Arc::clone(&csv_w);
                let langs_clone = languages.clone();
                let prefix_clone = format!("[T{}-clone]", thread_id);

                let clone_t = thread::spawn(move || {
                    if !clone_repos { return; }
                    loop {
                        let mut repo = None;
                        {
                            let mut st = state_clone.lock();
                            loop {
                                if st.should_stop { break; }

                                // Check global data limit
                                let current_gb = st.total_data_output_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                                if current_gb >= max_data_gb as f64 {
                                    warn!("{} Total data limit ({:.2} GB) reached. Clone thread pausing.", prefix_clone, current_gb);
                                    st.threads_paused += 1;
                                    let guard = state_clone.wait(st);
                                    st = guard;
                                    st.threads_paused -= 1;
                                    continue;
                                }

                                if let Some(r) = st.repo_queue.pop_front() {
                                    repo = Some(r);
                                    break;
                                }
                                if st.user_queue.is_empty() && st.threads_running == 0 {
                                    st.should_stop = true;
                                    state_clone.notify_all();
                                    break;
                                }
                                let guard = state_clone.wait(st);
                                st = guard;
                            }
                            st.threads_running += 1;
                        }

                        let repo = match repo {
                            Some(r) => r,
                            None => break, // exited due to should_stop
                        };

                        // Size guard (metadata)
                        if let Some(sz) = repo.size {
                            if sz > max_repo_kb {
                                info!("{} Skipping large repo {} ({} KB)", prefix_clone, repo.full_name, sz);
                                let username = repo.full_name.split('/').next().unwrap_or("");
                                let lang = repo.language.as_deref().unwrap_or("unknown");
                                csv_clone.log_repo_explored(lang, username, &repo.full_name, false);
                                let mut st = state_clone.lock();
                                st.threads_running -= 1;
                                state_clone.notify_all();
                                continue;
                            }
                        }

                        // Shallow clone
                        let safe_name = repo.full_name.replace('/', "_");
                        let clone_dir = temp_dir.join(&safe_name);
                        info!("{} Cloning: {}", prefix_clone, repo.clone_url);

                        let mut files_extracted = 0usize;
                        let mut bytes_extracted = 0u64;
                        let mut phys_exceeded   = false;

                        match clone_repository(&repo.clone_url, &clone_dir) {
                            Err(e) => {
                                warn!("{} Clone failed for {}: {:?}", prefix_clone, repo.full_name, e);
                            }
                            Ok(()) => {
                                match get_dir_size(&clone_dir) {
                                    Ok(sz) if sz > max_phys => {
                                        warn!("{} Physical size {} B exceeds limit for {}", prefix_clone, sz, repo.full_name);
                                        phys_exceeded = true;
                                    }
                                    Ok(_) => {
                                        match extract_repo_files(
                                            &clone_dir, &repo, &output_dir,
                                            max_file, max_files, &langs_clone,
                                        ) {
                                            Ok((n, b)) => {
                                                files_extracted = n;
                                                bytes_extracted = b;
                                                info!("{} Extracted {} files from {}", prefix_clone, n, repo.full_name);
                                            }
                                            Err(e) => warn!("{} Extract error: {:?}", prefix_clone, e),
                                        }
                                    }
                                    Err(e) => warn!("{} dir-size error: {:?}", prefix_clone, e),
                                }
                            }
                        }

                        let username = repo.full_name.split('/').next().unwrap_or("");
                        let lang = repo.language.as_deref().unwrap_or("unknown");
                        let explored = files_extracted > 0 && !phys_exceeded;
                        csv_clone.log_repo_explored(lang, username, &repo.full_name, explored);

                        if clone_dir.exists() { let _ = fs::remove_dir_all(&clone_dir); }

                        {
                            let mut st = state_clone.lock();
                            st.threads_running -= 1;
                            st.total_repos_cloned += 1;
                            st.total_files_extracted += files_extracted;
                            st.total_data_output_bytes += bytes_extracted;

                            state_clone.notify_all();
                        }
                    }
                    // Loop exit -> terminated
                    state_clone.lock().threads_terminated += 1;
                });

                let _ = crawl.join();
                let _ = clone_t.join();
            });

            handles.push(handle);
        }

        // ── 7. Wait for all workers ────────────────────────────
        for h in handles { let _ = h.join(); }

        // ── 8. Cleanup ─────────────────────────────────────────
        if cfg.temp_dir.exists() {
            let _ = fs::remove_dir_all(&cfg.temp_dir);
        }
        let _ = csv.flush_to_disk();
        reporter.join();
        sys_monitor.join();
        if let Some(mut server) = metrics_server {
            server.join();
        }

        let st = state.lock();
        info!("=== 🌌 Crawl complete ===");
        info!("  Users discovered : {}", st.discovered_users.len());
        info!("  Repos cloned     : {}", st.total_repos_cloned);
        info!("  Files extracted  : {}", st.total_files_extracted);

        Ok(())
    }
}
