use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use crate::common::RepoInfo;

// ─────────────────────────────────────────────────────────────
// Inner state (protected by Mutex)
// ─────────────────────────────────────────────────────────────

/// Mutable inner fields shared between all crawler and cloner threads.
pub struct SharedStateInner {
    /// Users yet to have their social graph expanded.
    pub user_queue: VecDeque<String>,

    /// Users whose graph has been (or is being) expanded — prevents re-queuing.
    pub visited_users: HashSet<String>,

    /// Every user we have ever seen, including those still in the queue.
    pub discovered_users: HashSet<String>,

    /// Repositories awaiting shallow cloning and extraction.
    pub repo_queue: VecDeque<RepoInfo>,

    /// Repositories that have been queued or processed — prevents duplicates.
    pub visited_repos: HashSet<String>,

    /// Running total of source files successfully extracted to disk.
    pub total_files_extracted: usize,

    /// Running total of repositories that have been cloned (attempted).
    pub total_repos_cloned: usize,

    /// Number of threads currently actively doing work.
    pub threads_running: usize,

    /// Number of threads paused (e.g., due to rate limits or full data).
    pub threads_paused: usize,

    /// Number of threads that have fully terminated.
    pub threads_terminated: usize,

    /// Total size of the extracted output data (in bytes).
    pub total_data_output_bytes: u64,

    /// When `true`, all worker threads should exit their loops cleanly.
    pub should_stop: bool,
}

impl SharedStateInner {
    pub fn new() -> Self {
        Self {
            user_queue: VecDeque::new(),
            visited_users: HashSet::new(),
            discovered_users: HashSet::new(),
            repo_queue: VecDeque::new(),
            visited_repos: HashSet::new(),
            total_files_extracted: 0,
            total_repos_cloned: 0,
            threads_running: 0,
            threads_paused: 0,
            threads_terminated: 0,
            total_data_output_bytes: 0,
            should_stop: false,
        }
    }
}

// ─────────────────────────────────────────────────────────────
// Thread-safe wrapper
// ─────────────────────────────────────────────────────────────

/// Thread-safe handle to the crawler's shared mutable state.
///
/// Internally an `Arc<(Mutex<SharedStateInner>, Condvar)>` so multiple
/// clones share the same underlying data and condition variable.
#[derive(Clone)]
pub struct SharedState(pub Arc<(Mutex<SharedStateInner>, Condvar)>);

impl SharedState {
    /// Create a new, empty shared state.
    pub fn new() -> Self {
        Self(Arc::new((Mutex::new(SharedStateInner::new()), Condvar::new())))
    }

    /// Acquire the inner mutex lock — panics only on mutex poisoning (thread panic).
    pub fn lock(&self) -> std::sync::MutexGuard<'_, SharedStateInner> {
        self.0.0.lock().expect("SharedState mutex poisoned")
    }

    /// Notify all threads waiting on the condition variable.
    pub fn notify_all(&self) {
        self.0.1.notify_all();
    }

    /// Set the `should_stop` flag and wake all waiting threads.
    /// Call this from the Ctrl+C handler or when the target count is reached.
    #[allow(dead_code)]
    pub fn request_stop(&self) {
        let mut state = self.lock();
        state.should_stop = true;
        self.notify_all();
    }

    /// Wait on the condvar, releasing the lock until notified.
    /// Returns the re-acquired guard.
    pub fn wait<'a>(
        &self,
        guard: std::sync::MutexGuard<'a, SharedStateInner>,
    ) -> std::sync::MutexGuard<'a, SharedStateInner> {
        self.0.1.wait(guard).expect("SharedState condvar wait failed")
    }
}
