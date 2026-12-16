use crate::platform;
use crate::types::SystemStats;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::System;

#[derive(Clone)]
pub struct StatsMonitor {
    sys: Arc<Mutex<System>>,
    gpu_cache: Arc<Mutex<(Instant, Option<f32>, Option<f32>)>>,
    has_nvidia_smi: Arc<AtomicBool>,
    nvidia_checked: Arc<AtomicBool>,
}

impl StatsMonitor {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        Self {
            sys: Arc::new(Mutex::new(sys)),
            gpu_cache: Arc::new(Mutex::new((
                Instant::now() - Duration::from_secs(60),
                None,
                None,
            ))),
            has_nvidia_smi: Arc::new(AtomicBool::new(false)),
            nvidia_checked: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn snapshot(&self) -> SystemStats {
        let (cpu_percent, ram_used_gb, ram_total_gb, ram_percent) = {
            if let Ok(mut sys) = self.sys.lock() {
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                let cpu = sys.global_cpu_usage();
                let used = sys.used_memory() as f32 / 1_073_741_824.0;
                let total = (sys.total_memory() as f32 / 1_073_741_824.0).max(0.1);
                let pct = (used / total) * 100.0;
                (cpu, used, total, pct)
            } else {
                (0.0, 0.0, 0.0, 0.0)
            }
        };

        let (gpu_percent, gpu_temp_c) = self.cached_gpu_stats();
        let (battery_percent, battery_charging) = platform::battery_status();

        SystemStats {
            cpu_percent,
            ram_used_gb,
            ram_total_gb,
            ram_percent,
            cpu_temp_c: None,
            gpu_percent,
            gpu_temp_c,
            battery_percent,
            battery_charging,
            uptime_sec: System::uptime(),
            os_label: platform::os_label(),
            display_server: platform::display_server(),
        }
    }

    fn cached_gpu_stats(&self) -> (Option<f32>, Option<f32>) {
        // Probe nvidia-smi at most once every 12 seconds on the background worker so idle CPU stays near 0%.
        if let Ok(mut cache) = self.gpu_cache.lock() {
            if cache.0.elapsed() < Duration::from_secs(12) {
                return (cache.1, cache.2);
            }
            if !self.nvidia_checked.swap(true, Ordering::Relaxed) {
                if let Some((u, t)) = query_nvidia_smi() {
                    self.has_nvidia_smi.store(true, Ordering::Relaxed);
                    *cache = (Instant::now(), u, t);
                    return (u, t);
                } else {
                    self.has_nvidia_smi.store(false, Ordering::Relaxed);
                    *cache = (Instant::now(), None, None);
                    return (None, None);
                }
            }
            if !self.has_nvidia_smi.load(Ordering::Relaxed) {
                return (None, None);
            }
            let (u, t) = query_nvidia_smi().unwrap_or((None, None));
            *cache = (Instant::now(), u, t);
            return (u, t);
        }
        (None, None)
    }
}

fn query_nvidia_smi() -> Option<(Option<f32>, Option<f32>)> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=utilization.gpu,temperature.gpu",
        "--format=csv,noheader,nounits",
    ]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Prevent console window flashing when polling GPU telemetry on Windows.
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&out.stdout);
    let mut parts = line.trim().split(',');
    let util = parts.next().and_then(|s| s.trim().parse::<f32>().ok());
    let temp = parts.next().and_then(|s| s.trim().parse::<f32>().ok());
    Some((util, temp))
}
