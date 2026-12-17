//! Pedidos de controlo entre instâncias da PaperPC.
//!
//! Quando uma segunda instância não consegue abrir a interface egui (já existe
//! uma em segundo plano), escreve um pedido em `%APPDATA%\PaperPC\control-requests`.
//! A instância que detém a UI consome os pedidos no seu loop e responde.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlRequest {
    pub id: u64,
    pub action: String,
    /// widgets, plugins, wallpaper, mods
    pub selection: [bool; 4],
}

fn directory(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("control-requests")
}

fn next_id() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or_else(|_| std::process::id() as u64)
}

/// Escreve um pedido de forma atómica (json tmp + rename).
pub fn write(
    settings_path: &Path,
    action: &str,
    selection: [bool; 4],
) -> Result<ControlRequest, String> {
    let dir = directory(settings_path);
    fs::create_dir_all(&dir)
        .map_err(|error| format!("não foi possível criar '{}': {error}", dir.display()))?;
    let request = ControlRequest {
        id: next_id(),
        action: action.to_owned(),
        selection,
    };
    let temporary = dir.join(format!("{}-{}.tmp", request.id, std::process::id()));
    let final_path = dir.join(format!("{}-{}.json", request.id, std::process::id()));
    let text = serde_json::to_string(&request)
        .map_err(|error| format!("não foi possível serializar o pedido: {error}"))?;
    fs::write(&temporary, text)
        .map_err(|error| format!("não foi possível escrever o pedido: {error}"))?;
    fs::rename(&temporary, &final_path)
        .map_err(|error| format!("não foi possível publicar o pedido: {error}"))?;
    Ok(request)
}

pub fn write_show(settings_path: &Path) -> Result<ControlRequest, String> {
    write(settings_path, "show", [true; 4])
}

pub fn write_quit(settings_path: &Path, selection: [bool; 4]) -> Result<ControlRequest, String> {
    write(settings_path, "quit", selection)
}

/// Consome todos os pedidos pendentes, pela ordem em que foram escritos.
pub fn take_all(settings_path: &Path) -> Vec<ControlRequest> {
    let dir = directory(settings_path);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut requests = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(request) = serde_json::from_str::<ControlRequest>(&text) {
                requests.push(request);
            }
        }
        let _ = fs::remove_file(&path);
    }
    requests.sort_by_key(|request| request.id);
    requests
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_consumes_and_clears_requests() {
        let dir = std::env::temp_dir().join(format!(
            "paperpc-control-requests-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let settings = dir.join("settings.json");
        fs::create_dir_all(&dir).unwrap();

        write_show(&settings).unwrap();
        write_quit(&settings, [true, false, true, false]).unwrap();
        let requests = take_all(&settings);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].action, "show");
        assert_eq!(requests[1].selection, [true, false, true, false]);
        assert!(take_all(&settings).is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }
}
