use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use anyhow::{Context, Result};

use crate::common::CrawlerError;

// ─────────────────────────────────────────────────────────────
// Top-level config (mirrors app.config.toml sections)
// ─────────────────────────────────────────────────────────────

/// Root configuration struct — mirrors every section of `app.config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub crawler: CrawlerConfig,
    #[serde(default)]
    pub logging: LoggingConfig,
    #[serde(default)]
    pub output: OutputConfig,
    #[serde(default)]
    pub monitor: MonitorConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            crawler: CrawlerConfig::default(),
            logging: LoggingConfig::default(),
            output: OutputConfig::default(),
            monitor: MonitorConfig::default(),
        }
    }
}

impl AppConfig {
    /// Load config from a TOML file. If the file does not exist, writes the
    /// default config to that path and returns the defaults.
    pub fn load_or_create<P: AsRef<std::path::Path>>(path: P) -> Result<Self> {
        let p = path.as_ref();
        if p.exists() {
            let raw = std::fs::read_to_string(p)
                .with_context(|| format!("Cannot read config file: {}", p.display()))?;
            let cfg: AppConfig = toml::from_str(&raw)
                .with_context(|| format!("Invalid TOML in config file: {}", p.display()))?;
            Ok(cfg)
        } else {
            let defaults = AppConfig::default();
            defaults.save(p)?;
            Ok(defaults)
        }
    }

    /// Serialize the config back to TOML and write it to `path`.
    pub fn save<P: AsRef<std::path::Path>>(&self, path: P) -> Result<()> {
        let p = path.as_ref();
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let toml_str = toml::to_string_pretty(self)
            .context("Failed to serialize AppConfig to TOML")?;
        std::fs::write(p, toml_str)
            .with_context(|| format!("Cannot write config to: {}", p.display()))?;
        Ok(())
    }

    /// Validate all fields and return a typed error on failure.
    pub fn validate(&self) -> std::result::Result<(), CrawlerError> {
        self.crawler.validate()
    }
}

// ─────────────────────────────────────────────────────────────
// [crawler] section
// ─────────────────────────────────────────────────────────────

/// All settings inside the `[crawler]` TOML table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrawlerConfig {
    /// GitHub Personal Access Token. Leave empty for anonymous (60 req/hr).
    #[serde(default)]
    pub token: String,

    /// Root directory where extracted source files will be stored.
    #[serde(default = "default_output_dir")]
    pub output_dir: PathBuf,

    /// Scratch directory used for shallow git clones (auto-deleted after extraction).
    #[serde(default = "default_temp_dir")]
    pub temp_dir: PathBuf,

    /// Programming languages to crawl (e.g. `["java", "rust", "python"]`).
    #[serde(default = "default_languages")]
    pub active_languages: Vec<String>,

    /// Stop crawling after discovering this many unique GitHub users.
    #[serde(default = "default_target_users")]
    pub target_users_count: usize,

    /// Skip repos whose GitHub-reported size exceeds this (KB).
    #[serde(default = "default_max_repo_kb")]
    pub max_repo_size_kb: u64,

    /// Skip a cloned repo whose on-disk size exceeds this (bytes).
    #[serde(default = "default_max_physical_bytes")]
    pub max_physical_repo_size_bytes: u64,

    /// Skip individual source files larger than this (bytes).
    #[serde(default = "default_max_file_bytes")]
    pub max_file_size_bytes: u64,

    /// Maximum source files to extract from a single repository.
    #[serde(default = "default_max_files_per_repo")]
    pub max_files_per_repo: usize,

    /// Stop extracting if output dir exceeds this size in GB.
    #[serde(default = "default_max_total_data_size_gb")]
    pub max_total_data_size_gb: u64,

    /// GitHub API Base URL.
    #[serde(default = "default_github_api_base_url")]
    pub github_api_base_url: String,

    /// GitHub HTML Base URL (for clones and web scraping fallback).
    #[serde(default = "default_github_html_base_url")]
    pub github_html_base_url: String,

    /// Items per page for user lists (stargazers, followers).
    #[serde(default = "default_api_per_page_users")]
    pub api_per_page_users: usize,

    /// Items per page for repositories.
    #[serde(default = "default_api_per_page_repos")]
    pub api_per_page_repos: usize,

    /// Users to bootstrap the crawl if seed repos yield no results.
    #[serde(default = "default_bootstrap_users")]
    pub bootstrap_users: Vec<String>,

    /// Number of concurrent worker thread pairs (crawl + clone per pair).
    #[serde(default = "default_num_threads")]
    pub num_threads: usize,

    /// Optional extra seed repo to prime the social-graph walk (`"owner/repo"`).
    #[serde(default)]
    pub seed_repo: String,

    /// Whether to clone repos in real-time while crawling.
    #[serde(default = "default_clone_repos")]
    pub clone_repos: bool,
}

impl Default for CrawlerConfig {
    fn default() -> Self {
        Self {
            token: String::new(),
            output_dir: default_output_dir(),
            temp_dir: default_temp_dir(),
            active_languages: default_languages(),
            target_users_count: default_target_users(),
            max_repo_size_kb: default_max_repo_kb(),
            max_physical_repo_size_bytes: default_max_physical_bytes(),
            max_file_size_bytes: default_max_file_bytes(),
            max_files_per_repo: default_max_files_per_repo(),
            max_total_data_size_gb: default_max_total_data_size_gb(),
            github_api_base_url: default_github_api_base_url(),
            github_html_base_url: default_github_html_base_url(),
            api_per_page_users: default_api_per_page_users(),
            api_per_page_repos: default_api_per_page_repos(),
            bootstrap_users: default_bootstrap_users(),
            num_threads: default_num_threads(),
            seed_repo: String::new(),
            clone_repos: default_clone_repos(),
        }
    }
}

#[allow(dead_code)]
impl CrawlerConfig {
    /// Validate field values, returning a typed `CrawlerError` on failure.
    pub fn validate(&self) -> std::result::Result<(), CrawlerError> {
        if self.num_threads == 0 {
            return Err(CrawlerError::Config("num_threads must be >= 1".into()));
        }
        if self.active_languages.is_empty() {
            return Err(CrawlerError::Config(
                "active_languages must contain at least one language".into(),
            ));
        }
        if self.max_files_per_repo == 0 {
            return Err(CrawlerError::Config("max_files_per_repo must be >= 1".into()));
        }
        Ok(())
    }

    // ── Builder helpers ────────────────────────────────────────

    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = token.into();
        self
    }

    pub fn with_output_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.output_dir = dir.into();
        self
    }

    pub fn with_temp_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.temp_dir = dir.into();
        self
    }

    pub fn with_languages(mut self, langs: Vec<String>) -> Self {
        self.active_languages = langs;
        self
    }

    pub fn with_num_threads(mut self, n: usize) -> Self {
        self.num_threads = n;
        self
    }

    pub fn with_target_users(mut self, count: usize) -> Self {
        self.target_users_count = count;
        self
    }

    pub fn with_max_file_size(mut self, bytes: u64) -> Self {
        self.max_file_size_bytes = bytes;
        self
    }

    pub fn with_max_files_per_repo(mut self, n: usize) -> Self {
        self.max_files_per_repo = n;
        self
    }

    pub fn with_max_repo_size_kb(mut self, kb: u64) -> Self {
        self.max_repo_size_kb = kb;
        self
    }

    pub fn with_seed_repo(mut self, repo: impl Into<String>) -> Self {
        self.seed_repo = repo.into();
        self
    }

    pub fn with_clone_repos(mut self, clone: bool) -> Self {
        self.clone_repos = clone;
        self
    }

    /// Returns `Some(&str)` token if non-empty.
    pub fn token_opt(&self) -> Option<&str> {
        if self.token.is_empty() { None } else { Some(&self.token) }
    }
}

// ─────────────────────────────────────────────────────────────
// [logging] section
// ─────────────────────────────────────────────────────────────

/// Settings inside the `[logging]` TOML table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// Minimum log level: `trace | debug | info | warn | error`.
    #[serde(default = "default_log_level")]
    pub level: String,

    /// Output format: `pretty` (human-readable) or `json` (machine-readable).
    #[serde(default = "default_log_format")]
    pub format: String,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
            format: default_log_format(),
        }
    }
}

// ─────────────────────────────────────────────────────────────
// [output] section
// ─────────────────────────────────────────────────────────────

/// Settings inside the `[output]` TOML table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputConfig {
    /// Seconds between progress summary prints.
    #[serde(default = "default_progress_interval")]
    pub progress_interval_secs: u64,

    /// In-memory record count before a CSV flush is triggered.
    #[serde(default = "default_csv_flush_threshold")]
    pub csv_flush_threshold: usize,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            progress_interval_secs: default_progress_interval(),
            csv_flush_threshold: default_csv_flush_threshold(),
        }
    }
}

// ─────────────────────────────────────────────────────────────
// [monitor] section
// ─────────────────────────────────────────────────────────────

/// Settings inside the `[monitor]` TOML table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorConfig {
    /// Host for the HTTP JSON stats server.
    #[serde(default = "default_monitor_host")]
    pub host: String,

    /// Port for the HTTP JSON stats server.
    #[serde(default = "default_monitor_port")]
    pub port: u16,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            host: default_monitor_host(),
            port: default_monitor_port(),
        }
    }
}

// ─────────────────────────────────────────────────────────────
// serde default functions
// ─────────────────────────────────────────────────────────────
fn default_output_dir()          -> PathBuf { PathBuf::from("data") }
fn default_temp_dir()            -> PathBuf { PathBuf::from("data/temp_clones") }
fn default_languages()           -> Vec<String> { vec!["java".into()] }
fn default_target_users()        -> usize   { 20_000_000 }
fn default_max_repo_kb()         -> u64     { 512_000 }
fn default_max_physical_bytes()  -> u64     { 524_288_000 }
fn default_max_file_bytes()      -> u64     { 26_214_400 }
fn default_max_files_per_repo()  -> usize   { 1_000 }
fn default_max_total_data_size_gb()-> u64   { 5 }
fn default_num_threads()         -> usize   { 30 }
fn default_clone_repos()         -> bool    { true }
fn default_log_level()           -> String  { "info".into() }
fn default_log_format()          -> String  { "pretty".into() }
fn default_progress_interval()   -> u64     { 30 }
fn default_csv_flush_threshold() -> usize   { 10 }
fn default_monitor_host()        -> String  { "0.0.0.0".into() }
fn default_monitor_port()        -> u16     { 8080 }

fn default_github_api_base_url() -> String { "https://api.github.com".into() }
fn default_github_html_base_url()-> String { "https://github.com".into() }
fn default_api_per_page_users()  -> usize  { 100 }
fn default_api_per_page_repos()  -> usize  { 30 }
fn default_bootstrap_users()     -> Vec<String> {
    vec![
        "torvalds".into(), "dhh".into(), "wycats".into(), "mislav".into(),
        "sindresorhus".into(), "spf13".into(), "tenderlove".into(), "jashkenas".into(),
        "hadley".into(), "schacon".into(), "antirez".into(), "fabpot".into(),
        "dgl".into(), "bmizerany".into(), "kennethreitz".into(), "jeresig".into(),
        "substack".into(), "mdo".into(), "nzakas".into(), "addyosmani".into()
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_crawler_config_validation() {
        let mut cfg = CrawlerConfig::default();
        assert!(cfg.validate().is_ok());

        cfg.num_threads = 0;
        assert!(cfg.validate().is_err());
        cfg.num_threads = 1;

        cfg.max_files_per_repo = 0;
        assert!(cfg.validate().is_err());
        cfg.max_files_per_repo = 1;

        cfg.active_languages.clear();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn test_app_config_defaults() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.crawler.active_languages.len(), 1);
        assert_eq!(cfg.crawler.active_languages[0], "java");
        assert_eq!(cfg.crawler.max_total_data_size_gb, 5);
        assert_eq!(cfg.monitor.port, 8080);
    }
}
