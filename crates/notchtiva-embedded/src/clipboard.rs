use crate::types::ClipboardEntry;
use arboard::Clipboard;
use base64::Engine;
use image::{ImageBuffer, Rgba};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_ENTRIES: usize = 60;

#[derive(Clone)]
pub struct ClipboardStore {
    entries: Arc<Mutex<Vec<ClipboardEntry>>>,
    storage_path: PathBuf,
    last_hash: Arc<Mutex<String>>,
}

impl ClipboardStore {
    pub fn new(app_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&app_dir);
        let storage_path = app_dir.join("clipboard_history.json");
        let initial = fs::read_to_string(&storage_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<ClipboardEntry>>(&raw).ok())
            .unwrap_or_default();
        Self {
            entries: Arc::new(Mutex::new(initial)),
            storage_path,
            last_hash: Arc::new(Mutex::new(String::new())),
        }
    }

    pub fn list(&self) -> Vec<ClipboardEntry> {
        self.entries.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn toggle_pin(&self, id: &str) -> Vec<ClipboardEntry> {
        if let Ok(mut guard) = self.entries.lock() {
            if let Some(item) = guard.iter_mut().find(|e| e.id == id) {
                item.pinned = !item.pinned;
            }
            guard.sort_by(|a, b| {
                b.pinned
                    .cmp(&a.pinned)
                    .then(b.created_at_ms.cmp(&a.created_at_ms))
            });
            self.persist_locked(&guard);
            return guard.clone();
        }
        vec![]
    }

    pub fn remove(&self, id: &str) -> Vec<ClipboardEntry> {
        if let Ok(mut guard) = self.entries.lock() {
            guard.retain(|e| e.id != id);
            self.persist_locked(&guard);
            return guard.clone();
        }
        vec![]
    }

    pub fn clear_unpinned(&self) -> Vec<ClipboardEntry> {
        if let Ok(mut guard) = self.entries.lock() {
            guard.retain(|e| e.pinned);
            self.persist_locked(&guard);
            return guard.clone();
        }
        vec![]
    }

    pub fn copy_back(&self, id: &str) -> Result<(), String> {
        let target = {
            let guard = self.entries.lock().map_err(|e| e.to_string())?;
            guard.iter().find(|e| e.id == id).cloned()
        }
        .ok_or_else(|| "Clipboard entry not found".to_string())?;

        let mut cb = Clipboard::new().map_err(|e| e.to_string())?;
        if target.kind == "image" {
            if let Some(data_url) = target.image_data_url {
                if let Some(b64) = data_url.strip_prefix("data:image/png;base64,") {
                    let png_bytes = base64::engine::general_purpose::STANDARD
                        .decode(b64)
                        .map_err(|e| e.to_string())?;
                    let dyn_img = image::load_from_memory(&png_bytes).map_err(|e| e.to_string())?;
                    let rgba = dyn_img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    cb.set_image(arboard::ImageData {
                        width: w as usize,
                        height: h as usize,
                        bytes: std::borrow::Cow::Owned(rgba.into_raw()),
                    })
                    .map_err(|e| e.to_string())?;
                    return Ok(());
                }
            }
        }
        cb.set_text(target.content).map_err(|e| e.to_string())
    }

    pub fn poll_once(&self) -> bool {
        let Ok(mut cb) = Clipboard::new() else {
            return false;
        };

        if let Ok(text) = cb.get_text() {
            let trimmed = text.trim();
            if !trimmed.is_empty() && trimmed.len() <= 200_000 {
                let hash = hash_bytes(trimmed.as_bytes());
                let mut last = self.last_hash.lock().unwrap();
                if *last != hash {
                    *last = hash.clone();
                    drop(last);
                    let kind = if trimmed.starts_with("http://") || trimmed.starts_with("https://")
                    {
                        "link"
                    } else if trimmed
                        .lines()
                        .all(|l| PathBuf::from(l.trim().trim_matches('"')).exists())
                        && trimmed.lines().count() <= 10
                    {
                        "file"
                    } else {
                        "text"
                    };
                    let preview: String = trimmed.chars().take(160).collect();
                    let entry = ClipboardEntry {
                        id: format!("cb_{}", &hash[..12]),
                        kind: kind.to_string(),
                        preview,
                        content: text,
                        image_data_url: None,
                        created_at_ms: now_ms(),
                        pinned: false,
                    };
                    self.insert_entry(entry);
                    return true;
                }
                return false;
            }
        }

        if let Ok(img) = cb.get_image() {
            if !img.bytes.is_empty() && img.width > 0 && img.height > 0 {
                let hash = hash_bytes(&img.bytes);
                let mut last = self.last_hash.lock().unwrap();
                if *last != hash {
                    *last = hash.clone();
                    drop(last);
                    if let Some(buf) = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(
                        img.width as u32,
                        img.height as u32,
                        img.bytes.into_owned(),
                    ) {
                        // Scale large clipboard screenshots down for responsive history preview storage.
                        let preview_img = if buf.width() > 640 {
                            image::imageops::resize(
                                &buf,
                                640,
                                (buf.height() * 640 / buf.width()).max(1),
                                image::imageops::FilterType::Triangle,
                            )
                        } else {
                            buf
                        };
                        let mut out = Cursor::new(Vec::new());
                        if preview_img
                            .write_to(&mut out, image::ImageFormat::Png)
                            .is_ok()
                        {
                            let b64 =
                                base64::engine::general_purpose::STANDARD.encode(out.into_inner());
                            let entry = ClipboardEntry {
                                id: format!("cb_{}", &hash[..12]),
                                kind: "image".to_string(),
                                preview: format!("Image {}x{}", img.width, img.height),
                                content: String::new(),
                                image_data_url: Some(format!("data:image/png;base64,{b64}")),
                                created_at_ms: now_ms(),
                                pinned: false,
                            };
                            self.insert_entry(entry);
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    fn insert_entry(&self, entry: ClipboardEntry) {
        if let Ok(mut guard) = self.entries.lock() {
            if let Some(existing) = guard.iter_mut().find(|e| e.id == entry.id) {
                existing.created_at_ms = entry.created_at_ms;
            } else {
                guard.insert(0, entry);
            }
            guard.sort_by(|a, b| {
                b.pinned
                    .cmp(&a.pinned)
                    .then(b.created_at_ms.cmp(&a.created_at_ms))
            });
            if guard.len() > MAX_ENTRIES {
                let mut keep = Vec::with_capacity(MAX_ENTRIES);
                for item in guard.iter() {
                    if item.pinned || keep.len() < MAX_ENTRIES {
                        keep.push(item.clone());
                    }
                }
                *guard = keep;
            }
            self.persist_locked(&guard);
        }
    }

    fn persist_locked(&self, entries: &[ClipboardEntry]) {
        if let Ok(json) = serde_json::to_string(entries) {
            let _ = fs::write(&self.storage_path, json);
        }
    }
}

fn hash_bytes(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
