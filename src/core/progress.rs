use std::thread;
use std::time::Duration;
use tracing::info;

use crate::common::SharedState;

// ─────────────────────────────────────────────────────────────
// ProgressReporter
// ─────────────────────────────────────────────────────────────

/// Spawns a background thread that periodically prints a progress summary.
pub struct ProgressReporter {
    handle: Option<thread::JoinHandle<()>>,
}

impl ProgressReporter {
    /// Start the reporter. It wakes every `interval_secs` seconds and logs
    /// current crawler metrics until `should_stop` is set on `shared_state`.
    pub fn start(shared_state: SharedState, interval_secs: u64, target_users: usize) -> Self {
        let handle = thread::spawn(move || {
            loop {
                thread::sleep(Duration::from_secs(interval_secs));

                let state = shared_state.lock();

                if state.should_stop
                    && state.user_queue.is_empty()
                    && state.repo_queue.is_empty()
                    && state.threads_running == 0
                {
                    break;
                }

                let discovered  = state.discovered_users.len();
                let user_q      = state.user_queue.len();
                let repo_q      = state.repo_queue.len();
                let cloned      = state.total_repos_cloned;
                let extracted   = state.total_files_extracted;
                let workers     = state.threads_running;
                let pct = if target_users > 0 {
                    (discovered as f64 / target_users as f64) * 100.0
                } else {
                    0.0
                };

                drop(state); // release lock before logging

                info!(
                    "━━━ Progress ━━━ \
                     Users: {}/{} ({:.2}%) │ \
                     Queue: {} users / {} repos │ \
                     Cloned: {} │ Files: {} │ \
                     Active threads: {}",
                    discovered, target_users, pct,
                    user_q, repo_q,
                    cloned, extracted,
                    workers,
                );

                if shared_state.lock().should_stop {
                    break;
                }
            }
        });

        Self { handle: Some(handle) }
    }

    /// Wait for the reporter thread to finish (called during shutdown).
    pub fn join(&mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
