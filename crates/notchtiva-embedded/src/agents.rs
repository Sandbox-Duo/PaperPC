use crate::types::AgentStatus;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use sysinfo::System;

const KNOWN_AGENTS: &[(&str, &str, &str)] = &[
    ("claude", "Claude Code", "claude"),
    ("codex", "Codex CLI", "codex"),
    ("opencode", "OpenCode", "opencode"),
    ("gemini", "Gemini CLI", "gemini"),
    ("aider", "Aider", "aider"),
    ("hermes", "Hermes Agent", "hermes"),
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

        for &(needle, label, icon_key) in KNOWN_AGENTS {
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
                    icon_key: Some(icon_key.to_owned()),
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

#[cfg(test)]
mod tests {
    use super::KNOWN_AGENTS;
    use crate::types::AgentStatus;

    #[test]
    fn hook_agent_records_without_icon_keys_remain_compatible() {
        let agent: AgentStatus = serde_json::from_str(
            r#"{"id":"hook-1","name":"Local agent","status":"idle","detail":"ready","pid":null,"updatedAtMs":1}"#,
        )
        .expect("legacy hook records should remain valid");
        assert!(agent.icon_key.is_none());
    }

    #[test]
    fn known_agents_have_unique_image_keys() {
        let icon_keys = KNOWN_AGENTS
            .iter()
            .map(|(_, _, icon_key)| *icon_key)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(icon_keys.len(), KNOWN_AGENTS.len());
        for icon_key in icon_keys {
            let icon_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("frontend/src/assets/agents")
                .join(format!("{icon_key}.svg"));
            let icon = std::fs::read_to_string(icon_path)
                .expect("each known agent should have a local image");
            assert!(icon.contains("width=\"32\" height=\"32\" viewBox=\"0 0 32 32\""));
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
