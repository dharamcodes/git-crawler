use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use sysinfo::{Disks, System};
use tiny_http::{Response, Server as TinyServer};
use tracing::info;

use crate::common::SharedState;

#[derive(Serialize)]
pub struct StatsPayload {
    pub discovered_users: usize,
    pub queued_users: usize,
    pub queued_repos: usize,
    pub cloned_repos: usize,
    pub files_extracted: usize,
    pub threads_running: usize,
    pub threads_paused: usize,
    pub threads_terminated: usize,
    pub total_data_output_bytes: u64,
    pub memory_usage_pct: f64,
    pub disk_usage_pct: f64,
}

/// Spawns a background HTTP server on the given port to serve real-time stats.
pub struct MetricsServer {
    handle: Option<thread::JoinHandle<()>>,
    stop_flag: Arc<AtomicBool>,
}

impl MetricsServer {
    pub fn start(host: &str, port: u16, state: SharedState) -> anyhow::Result<Self> {
        let server = TinyServer::http(format!("{}:{}", host, port)).map_err(|e| anyhow::anyhow!("Failed to start metrics server: {}", e))?;
        info!("Metrics server listening on {}:{}", host, port);

        let stop_flag = Arc::new(AtomicBool::new(false));
        let flag_clone = Arc::clone(&stop_flag);

        let handle = thread::spawn(move || {
            let mut sys = System::new_all();
            let mut disks = Disks::new_with_refreshed_list();

            loop {
                if flag_clone.load(Ordering::Relaxed) {
                    break;
                }

                // Attempt to receive a request for up to 1 second
                if let Ok(Some(request)) = server.recv_timeout(Duration::from_secs(1)) {
                    if request.url() == "/stats" {
                        sys.refresh_memory();
                        disks.refresh();

                        let mut memory_usage_pct = 0.0;
                        if sys.total_memory() > 0 {
                            memory_usage_pct = (sys.used_memory() as f64 / sys.total_memory() as f64) * 100.0;
                        }

                        let mut disk_usage_pct = 0.0;
                        for disk in disks.list() {
                            let total = disk.total_space();
                            if total > 0 {
                                let used = total.saturating_sub(disk.available_space());
                                let pct = (used as f64 / total as f64) * 100.0;
                                if pct > disk_usage_pct {
                                    disk_usage_pct = pct;
                                }
                            }
                        }

                        let payload = {
                            let st = state.lock();
                            StatsPayload {
                                discovered_users: st.discovered_users.len(),
                                queued_users: st.user_queue.len(),
                                queued_repos: st.repo_queue.len(),
                                cloned_repos: st.total_repos_cloned,
                                files_extracted: st.total_files_extracted,
                                threads_running: st.threads_running,
                                threads_paused: st.threads_paused,
                                threads_terminated: st.threads_terminated,
                                total_data_output_bytes: st.total_data_output_bytes,
                                memory_usage_pct,
                                disk_usage_pct,
                            }
                        };

                        if let Ok(json) = serde_json::to_string(&payload) {
                            let response = Response::from_string(json).with_header(
                                tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap()
                            );
                            let _ = request.respond(response);
                        } else {
                            let _ = request.respond(Response::from_string("Error").with_status_code(500));
                        }
                    } else {
                        let _ = request.respond(Response::from_string("Not Found").with_status_code(404));
                    }
                }
            }
        });

        Ok(Self {
            handle: Some(handle),
            stop_flag,
        })
    }

    pub fn join(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
