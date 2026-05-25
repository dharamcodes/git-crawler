use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::info;

use crate::common::{RepoInfo, SharedState};

// ─────────────────────────────────────────────────────────────
// CsvManager
// ─────────────────────────────────────────────────────────────

/// Manages buffered writes to `scanned_users.csv` and `scanned_repos.csv`.
///
/// Records are accumulated in memory and flushed to disk in batches
/// (configurable via `flush_threshold`). The `Drop` implementation performs
/// a final flush so no records are lost on program exit.
pub struct CsvManager {
    output_dir: PathBuf,
    flush_threshold: usize,
    user_records: Mutex<Vec<(String, String, bool)>>,          // (date, username, is_graph_created)
    repo_records: Mutex<Vec<(String, String, String, String, bool)>>, // (date, lang, user, repo, explored)
    write_lock: Mutex<()>,                                      // Serialises disk writes
}

impl CsvManager {
    /// Initialise the CSV files (create headers if missing) and return a manager.
    pub fn init<P: AsRef<Path>>(output_dir: P, flush_threshold: usize) -> anyhow::Result<Self> {
        let dir = output_dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)?;

        let users_file = dir.join("scanned_users.csv");
        if !users_file.exists() {
            fs::write(&users_file, "Date,Username,IsGraphCreated\n")?;
        }

        let repos_file = dir.join("scanned_repos.csv");
        if !repos_file.exists() {
            fs::write(&repos_file, "Date,Language,Username,RepoName,Explored\n")?;
        }

        let manager = Self {
            output_dir: dir.clone(),
            flush_threshold,
            user_records: Mutex::new(Vec::new()),
            repo_records: Mutex::new(Vec::new()),
            write_lock: Mutex::new(()),
        };

        // Verify write access immediately
        manager.flush_to_disk()?;
        info!("CSV manager initialised at: {}", dir.display());
        Ok(manager)
    }

    // ── Resume support ────────────────────────────────────────

    /// Read existing CSV files and restore `SharedState` so a prior crawl run
    /// can continue from exactly where it left off.
    pub fn load_resume_state<P: AsRef<Path>>(&self, output_dir: P, state: &SharedState, html_base_url: &str) {
        let dir = output_dir.as_ref();
        self.resume_users(dir, state);
        self.resume_repos(dir, state, html_base_url);
    }

    fn resume_users(&self, dir: &Path, state: &SharedState) {
        let file = dir.join("scanned_users.csv");
        let Ok(content) = fs::read_to_string(&file) else { return };

        let mut st = state.lock();
        let mut scanned = std::collections::HashSet::new();
        let mut pending = std::collections::HashSet::new();

        for line in content.lines().skip(1) {
            let cols: Vec<&str> = line.splitn(3, ',').collect();
            if cols.len() < 3 { continue; }
            let username = cols[1].trim().to_string();
            let done = cols[2].trim() == "true";
            if username.is_empty() { continue; }
            if done {
                scanned.insert(username.clone());
                pending.remove(&username);
            } else if !scanned.contains(&username) {
                pending.insert(username);
            }
        }

        let scanned_count = scanned.len();
        for u in scanned {
            st.visited_users.insert(u.clone());
            st.discovered_users.insert(u);
        }

        let mut queued = 0usize;
        for u in pending {
            st.discovered_users.insert(u.clone());
            if queued < 2_000 {
                st.user_queue.push_back(u);
                queued += 1;
            }
        }
        info!("Resumed: {} scanned users, {} queued for crawl", scanned_count, queued);
    }

    fn resume_repos(&self, dir: &Path, state: &SharedState, html_base_url: &str) {
        let file = dir.join("scanned_repos.csv");
        let Ok(content) = fs::read_to_string(&file) else { return };

        let mut st = state.lock();
        let mut explored = std::collections::HashSet::new();
        let mut pending: std::collections::HashMap<String, (String, String)> =
            std::collections::HashMap::new();

        for line in content.lines().skip(1) {
            let cols: Vec<&str> = line.splitn(5, ',').collect();
            if cols.len() < 5 { continue; }
            let lang     = cols[1].trim().to_string();
            let repo     = cols[3].trim().to_string();
            let done     = cols[4].trim() == "true";
            if repo.is_empty() { continue; }
            if done {
                explored.insert(repo.clone());
                pending.remove(&repo);
            } else if !explored.contains(&repo) {
                pending.insert(repo, (cols[2].trim().to_string(), lang));
            }
        }

        let explored_count = explored.len();
        for r in explored { st.visited_repos.insert(r); }

        let mut queued = 0usize;
        for (repo_name, (_username, language)) in pending {
            let name = repo_name.split('/').last().unwrap_or("").to_string();
            let info = RepoInfo {
                name,
                full_name: repo_name.clone(),
                html_url: format!("{}/{}", html_base_url, repo_name),
                clone_url: format!("{}/{}.git", html_base_url, repo_name),
                language: Some(language),
                stargazers_count: 0,
                size: None,
            };
            st.repo_queue.push_back(info);
            st.visited_repos.insert(repo_name);
            queued += 1;
        }
        info!("Resumed: {} explored repos, {} queued for cloning", explored_count, queued);
    }

    // ── Logging ───────────────────────────────────────────────

    pub fn log_discovered_user(&self, username: &str) {
        self.push_user(username, false);
    }

    pub fn log_user_graph_created(&self, username: &str) {
        self.push_user(username, true);
    }

    pub fn log_discovered_repo(&self, language: &str, username: &str, repo: &str) {
        self.push_repo(language, username, repo, false);
    }

    pub fn log_repo_explored(&self, language: &str, username: &str, repo: &str, explored: bool) {
        self.push_repo(language, username, repo, explored);
    }

    // ── Internal push helpers ─────────────────────────────────

    fn push_user(&self, username: &str, done: bool) {
        let now = chrono::Local::now().format("%Y-%m-%d").to_string();
        let should_flush = {
            let mut records = self.user_records.lock().unwrap();
            records.push((now, username.to_string(), done));
            records.len() >= self.flush_threshold
        };
        if should_flush { let _ = self.flush_to_disk(); }
    }

    fn push_repo(&self, language: &str, username: &str, repo: &str, explored: bool) {
        let now = chrono::Local::now().format("%Y-%m-%d").to_string();
        let should_flush = {
            let mut records = self.repo_records.lock().unwrap();
            records.push((now, language.to_string(), username.to_string(), repo.to_string(), explored));
            records.len() >= self.flush_threshold
        };
        if should_flush { let _ = self.flush_to_disk(); }
    }

    // ── Flush ─────────────────────────────────────────────────

    /// Bulk-append all buffered in-memory records to the CSV files on disk.
    pub fn flush_to_disk(&self) -> anyhow::Result<()> {
        let _guard = self.write_lock.lock().unwrap();

        // Users CSV
        let users_path = self.output_dir.join("scanned_users.csv");
        let f = OpenOptions::new().create(true).append(true).open(&users_path)?;
        let mut w = BufWriter::new(f);
        let user_count = {
            let mut records = self.user_records.lock().unwrap();
            let n = records.len();
            for (date, user, done) in records.drain(..) {
                writeln!(w, "{},{},{}", date, user, done)?;
            }
            n
        };
        w.flush()?;

        // Repos CSV
        let repos_path = self.output_dir.join("scanned_repos.csv");
        let f = OpenOptions::new().create(true).append(true).open(&repos_path)?;
        let mut w = BufWriter::new(f);
        let repo_count = {
            let mut records = self.repo_records.lock().unwrap();
            let n = records.len();
            for (date, lang, user, repo, explored) in records.drain(..) {
                writeln!(w, "{},{},{},{},{}", date, lang, user, repo, explored)?;
            }
            n
        };
        w.flush()?;

        if user_count > 0 || repo_count > 0 {
            info!("CSV flush: {} user records, {} repo records written", user_count, repo_count);
        }
        Ok(())
    }
}

impl Drop for CsvManager {
    fn drop(&mut self) {
        if let Err(e) = self.flush_to_disk() {
            eprintln!("WARNING: Failed to flush CSV records on shutdown: {:?}", e);
        }
    }
}
