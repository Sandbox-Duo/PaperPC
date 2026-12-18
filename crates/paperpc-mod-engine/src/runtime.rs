//! Orquestracao de execucao de mods nativos no processo PaperPC.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::inject::{find_processes, inject_host_elevated, shutdown_host, shutdown_host_elevated};
use crate::windhawk::TranslatedMod;

#[derive(Debug, Clone, Default)]
pub struct LaunchReport {
    pub lines: Vec<String>,
    pub launched: usize,
    pub failed: usize,
    #[doc(hidden)]
    pub pids: Vec<u32>,
}

impl LaunchReport {
    pub fn summary(&self) -> String {
        self.lines.join("\n")
    }
}

/// Procura a DLL do motor (`paperpc_hook_host.dll`) junto ao executavel, nas
/// pastas de build Cargo ou na variavel de ambiente `PAPERPC_HOOK_HOST_DLL`.
pub fn find_host_dll() -> Option<PathBuf> {
    let file_name = "paperpc_hook_host.dll";
    if let Ok(explicit) = std::env::var("PAPERPC_HOOK_HOST_DLL") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(directory) = exe.parent() {
            candidates.push(directory.join(file_name));
            // target/debug/paperpc.exe ou target/release/paperpc.exe
            if let Some(parent) = directory.parent() {
                candidates.push(parent.join("debug").join(file_name));
                candidates.push(parent.join("release").join(file_name));
            }
        }
    }
    if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        let workspace = PathBuf::from(manifest_dir)
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        if let Some(workspace) = workspace {
            candidates.push(workspace.join("target").join("debug").join(file_name));
            candidates.push(workspace.join("target").join("release").join(file_name));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn write_engine_config(
    mod_dir: &Path,
    script: &Path,
    settings: &serde_json::Value,
) -> Result<PathBuf, String> {
    fs::create_dir_all(mod_dir)
        .map_err(|error| format!("nao foi possivel criar '{}': {error}", mod_dir.display()))?;
    let config_path = mod_dir.join("engine-config.json");
    let log_path = mod_dir.join("engine.log");
    let config_lua = mod_dir.join("config.lua");
    let config = json!({
        "script": script.to_string_lossy(),
        "config_script": config_lua.to_string_lossy(),
        "settings": settings,
        "log_file": log_path.to_string_lossy(),
    });
    fs::write(
        &config_path,
        serde_json::to_vec_pretty(&config).unwrap_or_default(),
    )
    .map_err(|error| {
        format!(
            "nao foi possivel escrever '{}': {error}",
            config_path.display()
        )
    })?;
    Ok(config_path)
}

fn matches_any(process_name: &str, patterns: &[String]) -> bool {
    let name = process_name.to_ascii_lowercase();
    patterns.iter().any(|pattern| {
        let pattern = pattern.to_ascii_lowercase();
        if pattern.contains('*') {
            let parts: Vec<&str> = pattern.split('*').collect();
            parts
                .iter()
                .all(|part| part.is_empty() || name.contains(part))
        } else {
            name == pattern
        }
    })
}

/// Inicia (injeta) o mod Lua/YAML nos processos alvo atualmente em execucao.
pub fn launch_hook_mod(
    mod_dir: &Path,
    script: &Path,
    settings: &serde_json::Value,
    targets: &[String],
    excluded: &[String],
) -> Result<LaunchReport, String> {
    launch_hook_mod_skip(
        mod_dir,
        script,
        settings,
        targets,
        excluded,
        &std::collections::HashSet::new(),
    )
}

/// Como [`launch_hook_mod`], mas ignora PIDs já injetados anteriormente
/// (usado pelo watcher para injetar em processos alvo que arranquem depois).
pub fn launch_hook_mod_skip(
    mod_dir: &Path,
    script: &Path,
    settings: &serde_json::Value,
    targets: &[String],
    excluded: &[String],
    already: &std::collections::HashSet<u32>,
) -> Result<LaunchReport, String> {
    if targets.is_empty() {
        return Err("mod sem processos alvo (targets/include vazio)".to_owned());
    }
    let host_dll = find_host_dll().ok_or_else(|| {
        "DLL do motor (paperpc_hook_host.dll) nao encontrada; compila o workspace (cargo build -p paperpc-hook-host)"
            .to_owned()
    })?;
    let config_path = write_engine_config(mod_dir, script, settings)?;
    let mut report = LaunchReport::default();
    let current_pid = crate::inject::current_process_id();

    for target in targets {
        let processes = find_processes(target);
        let mut matched = 0usize;
        for process in processes {
            if process.pid == current_pid || already.contains(&process.pid) {
                continue;
            }
            if matches_any(&process.name, excluded) {
                report.lines.push(format!(
                    "{} (pid {}): ignorado (exclude)",
                    process.name, process.pid
                ));
                continue;
            }
            matched += 1;
            match inject_host_elevated(process.pid, &host_dll, &config_path, 10_000) {
                Ok(()) => {
                    report.launched += 1;
                    report.pids.push(process.pid);
                    report.lines.push(format!(
                        "{} (pid {}): mod carregado",
                        process.name, process.pid
                    ));
                }
                Err(error) => {
                    report.failed += 1;
                    report.lines.push(format!(
                        "{} (pid {}): falhou - {error}",
                        process.name, process.pid
                    ));
                }
            }
        }
        if matched == 0 {
            report.lines.push(format!(
                "{target}: nenhum processo em execucao correspondente"
            ));
        }
    }
    Ok(report)
}

/// Desativa os hooks do motor nos processos alvo onde a DLL do motor esteja
/// carregada (a DLL permanece carregada ate o processo terminar).
pub fn stop_hook_mod(targets: &[String], excluded: &[String]) -> LaunchReport {
    let mut report = LaunchReport::default();
    let Some(host_dll) = find_host_dll() else {
        report
            .lines
            .push("DLL do motor nao encontrada; nada para terminar".to_owned());
        return report;
    };
    let current_pid = crate::inject::current_process_id();
    for target in targets {
        for process in find_processes(target) {
            if process.pid == current_pid || matches_any(&process.name, excluded) {
                continue;
            }
            let outcome = shutdown_host(process.pid, &host_dll, 5_000)
                .or_else(|_| shutdown_host_elevated(process.pid, &host_dll, 10_000));
            match outcome {
                Ok(()) => report.lines.push(format!(
                    "{} (pid {}): hooks desativados",
                    process.name, process.pid
                )),
                Err(error) => {
                    report.failed += 1;
                    report.lines.push(format!(
                        "{} (pid {}): falhou - {error}",
                        process.name, process.pid
                    ));
                }
            }
        }
    }
    report
}

/// Diretório de estado do tema nativo da barra de tarefas.
fn taskbar_data_dir(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("mods").join("builtin-taskbar")
}

/// Ativa um tema nativo da barra de tarefas (Windows 11 Taskbar Styler)
/// injetando o motor em `explorer.exe` com o ID do tema escolhido.
pub fn launch_taskbar_theme(settings_path: &Path, theme_id: &str) -> Result<LaunchReport, String> {
    if crate::taskbar_themes::find_theme(theme_id).is_none() {
        return Err(format!(
            "tema de barra de tarefas desconhecido: '{theme_id}'"
        ));
    }
    let host_dll = find_host_dll().ok_or_else(|| {
        "DLL do motor (paperpc_hook_host.dll) nao encontrada; compila o workspace (cargo build -p paperpc-hook-host)"
            .to_owned()
    })?;
    let data_dir = taskbar_data_dir(settings_path);
    fs::create_dir_all(&data_dir)
        .map_err(|error| format!("nao foi possivel criar '{}': {error}", data_dir.display()))?;
    let config_path = data_dir.join("taskbar-theme.json");
    let log_path = data_dir.join("taskbar-theme.log");
    let config = json!({
        "taskbar_theme": theme_id,
        "log_file": log_path.to_string_lossy(),
    });
    fs::write(
        &config_path,
        serde_json::to_vec_pretty(&config).unwrap_or_default(),
    )
    .map_err(|error| {
        format!(
            "nao foi possivel escrever '{}': {error}",
            config_path.display()
        )
    })?;

    let mut report = LaunchReport::default();
    let current_pid = crate::inject::current_process_id();
    for process in find_processes("explorer.exe") {
        if process.pid == current_pid {
            continue;
        }
        match inject_host_elevated(process.pid, &host_dll, &config_path, 15_000) {
            Ok(()) => {
                report.launched += 1;
                report.lines.push(format!(
                    "explorer.exe (pid {}): tema '{}' carregado",
                    process.pid, theme_id
                ));
            }
            Err(error) => {
                report.failed += 1;
                report.lines.push(format!(
                    "explorer.exe (pid {}): falhou - {error}",
                    process.pid
                ));
            }
        }
    }
    if report.launched == 0 && report.failed == 0 {
        report
            .lines
            .push("explorer.exe: nenhum processo em execucao encontrado".to_owned());
    }
    Ok(report)
}

/// Desativa o tema nativo da barra de tarefas nos processos Explorer.
pub fn stop_taskbar_theme() -> LaunchReport {
    stop_hook_mod(&["explorer.exe".to_owned()], &[])
}

pub fn builtin_taskbar_data_dir(settings_path: &Path) -> PathBuf {
    taskbar_data_dir(settings_path)
}

/// Converte as definições (YAML) de um mod traduzido para JSON para o runtime.
pub fn settings_to_json(settings: &crate::yaml::Yaml) -> serde_json::Value {
    use crate::yaml::Yaml;
    match settings {
        Yaml::Null => serde_json::Value::Null,
        Yaml::Bool(value) => serde_json::Value::Bool(*value),
        Yaml::Int(value) => serde_json::Value::from(*value),
        Yaml::Float(value) => serde_json::Number::from_f64(*value)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Yaml::Str(text) => serde_json::Value::String(text.clone()),
        Yaml::Seq(items) => serde_json::Value::Array(items.iter().map(settings_to_json).collect()),
        Yaml::Map(entries) => {
            let mut map = serde_json::Map::new();
            for (key, value) in entries {
                map.insert(key.clone(), settings_to_json(value));
            }
            serde_json::Value::Object(map)
        }
    }
}

pub fn translated_settings_json(translated: &TranslatedMod) -> serde_json::Value {
    settings_to_json(&translated.settings)
}
