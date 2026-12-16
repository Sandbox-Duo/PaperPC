use crate::types::AgentStatus;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use sysinfo::System;

const KNOWN_AGENTS: &[(&str, &str)] = &[
    ("claude", "Claude Code"),
    ("codex", "Codex CLI"),
    ("opencode", "OpenCode"),
    ("gemini", "Gemini CLI"),
    ("aider", "Aider"),
    ("hermes", "Hermes Agent"),
];

pub fn scan_agents(app_dir: &PathBuf) -> Vec<AgentStatus> {
    let mut out = Vec::new();
    let hook_file = app_dir.join("agents.json");
    if let Ok(raw) = fs::read_to_string(&hook_file) {
        if let Ok(mut hooked) = serde_json::from_str::<Vec<AgentStatus>>(&raw) {
            out.append(&mut hooked);
        }
    }

    let mut sys = System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let now = now_ms();

    for (pid, proc_) in sys.processes() {
        let name = proc_.name().to_string_lossy().to_lowercase();
        let cmd = proc_
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");

        for &(needle, label) in KNOWN_AGENTS {
            if name.contains(needle) || cmd.contains(needle) {
                let id = format!("proc_{needle}_{}", pid.as_u32());
                if out.iter().any(|a| a.id == id || a.name == label) {
                    continue;
                }
                let cpu = proc_.cpu_usage();
                let status = if cpu > 1.5 { "active" } else { "idle" };
                out.push(AgentStatus {
                    id,
                    name: label.to_string(),
                    status: status.to_string(),
                    detail: format!("PID {} · {:.1}% CPU", pid.as_u32(), cpu),
                    pid: Some(pid.as_u32()),
                    updated_at_ms: now,
                });
            }
        }
    }
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
