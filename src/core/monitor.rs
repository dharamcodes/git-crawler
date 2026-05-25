use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use sysinfo::{Disks, System};
use tracing::warn;

/// Starts a background thread that periodically checks memory and disk usage.
///
/// If Memory or Disk usage exceeds 90%, it logs a warning.
pub struct SystemMonitor {
    handle: Option<thread::JoinHandle<()>>,
    stop_flag: Arc<AtomicBool>,
}

impl SystemMonitor {
    pub fn start<P: AsRef<Path>>(_output_dir: P) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let flag_clone = Arc::clone(&stop_flag);

        let handle = thread::spawn(move || {
            let mut sys = System::new_all();
            let mut disks = Disks::new_with_refreshed_list();

            loop {
                if flag_clone.load(Ordering::Relaxed) {
                    break;
                }

                // Refresh system info
                sys.refresh_memory();
                disks.refresh();

                // Memory check
                let total_mem = sys.total_memory();
                let used_mem = sys.used_memory();
                if total_mem > 0 {
                    let mem_pct = (used_mem as f64 / total_mem as f64) * 100.0;
                    if mem_pct > 90.0 {
                        warn!("CRITICAL: Memory usage is at {:.1}% ({} MB / {} MB)", mem_pct, used_mem / 1048576, total_mem / 1048576);
                    }
                }

                // Disk check
                // Find the disk containing the output_dir.
                // sysinfo doesn't easily map paths to disks perfectly in all OSes, 
                // but checking the first disk or all disks is a fallback.
                let mut max_disk_pct = 0.0;
                for disk in disks.list() {
                    let total_space = disk.total_space();
                    let available_space = disk.available_space();
                    if total_space > 0 {
                        let used_space = total_space.saturating_sub(available_space);
                        let disk_pct = (used_space as f64 / total_space as f64) * 100.0;
                        if disk_pct > max_disk_pct {
                            max_disk_pct = disk_pct;
                        }
                    }
                }
                
                if max_disk_pct > 90.0 {
                    warn!("CRITICAL: Disk usage is at {:.1}%!", max_disk_pct);
                }

                // Sleep for a minute before checking again
                for _ in 0..60 {
                    if flag_clone.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_secs(1));
                }
            }
        });

        Self {
            handle: Some(handle),
            stop_flag,
        }
    }

    pub fn join(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
