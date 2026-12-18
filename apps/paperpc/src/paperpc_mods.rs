//! Sistema nativo de mods do PaperPC.
//!
//! - Mods declarativos (`kind = "paperpc-mod"`, JSON com allow-list de
//!   capacidades: tema, `image.fit` e opções de wallpaper) aplicados ao
//!   `ConfigStore` com snapshot/rollback.
//! - Mods Lua/YAML executados pelo motor nativo da PaperPC (o mesmo formato
//!   produzido pelo tradutor de `.wh.cpp` do Windhawk): `mod.yaml` + `mod.lua`
//!   guardados em `%APPDATA%\PaperPC\mods\<id>\`.
//!
//! Importar nunca ativa nada; ativar um mod com hooks exige
//! `modifications_enabled` e injeta o motor apenas nos processos alvo em
//! execução.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use paperpc_config::store::ConfigStore;
use paperpc_config::{
    validate_config, Config, ImageFit, ThemeMode, WallpaperDecode, WallpaperGpu,
    WallpaperPlacement, WallpaperQuality, WALLPAPER_EFFECTS,
};
use paperpc_mod_engine::{
    find_taskbar_theme, launch_hook_mod, launch_hook_mod_skip, launch_taskbar_theme, stop_hook_mod,
    stop_taskbar_theme, translate_windhawk_source,
};
use serde::{Deserialize, Serialize};

static HOOK_WATCHER: std::sync::Mutex<Option<Arc<AtomicBool>>> = std::sync::Mutex::new(None);

fn stop_hook_watcher() {
    if let Ok(mut guard) = HOOK_WATCHER.lock() {
        if let Some(stop) = guard.take() {
            stop.store(true, Ordering::Release);
        }
    }
}

fn start_hook_watcher(settings_path: PathBuf, initially_launched: Vec<u32>) {
    stop_hook_watcher();
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = HOOK_WATCHER.lock() {
        *guard = Some(Arc::clone(&stop));
    }
    let _ = thread::Builder::new()
        .name("paperpc-hook-watcher".to_owned())
        .spawn(move || {
            let mut already: HashSet<u32> = initially_launched.into_iter().collect();
            loop {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(Duration::from_secs(2));
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let state = load(&settings_path);
                let Some(active_id) = state.active_mod.clone() else {
                    break;
                };
                let Some(entry) = state.entries.iter().find(|entry| entry.id == active_id) else {
                    break;
                };
                if entry.kind != ModKind::Hook {
                    break;
                }
                let Some(lua_path) = entry.lua_path.clone() else {
                    break;
                };
                let mod_dir = lua_path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| mods_root(&settings_path).join(&entry.id));
                if let Ok(report) = launch_hook_mod_skip(
                    &mod_dir,
                    &lua_path,
                    &entry.settings,
                    &entry.targets,
                    &entry.excluded,
                    &already,
                ) {
                    for pid in report.pids {
                        already.insert(pid);
                    }
                }
            }
        });
}

pub const MODS_SCHEMA: u32 = 2;
pub const MANIFEST_SCHEMA: u32 = 1;

/// Termina todos os mods ativos (tema nativo da taskbar e mods importados com
/// hooks) e restaura a configuração anterior quando o mod ativo é declarativo.
pub fn stop_all(store: &ConfigStore, settings_path: &Path) -> Result<String, String> {
    stop_hook_watcher();
    let mut state = load(settings_path);
    let mut lines = Vec::new();

    if state.active_builtin_theme.take().is_some() {
        let report = stop_taskbar_theme();
        lines.push(format!("taskbar tema: {}", report.summary()));
    }

    if let Some(active_id) = state.active_mod.take() {
        if let Some(entry) = state.entries.iter().find(|entry| entry.id == active_id) {
            if entry.kind == ModKind::Hook {
                let report = stop_hook_mod(&entry.targets, &entry.excluded);
                lines.push(format!("{active_id}: {}", report.summary()));
            } else if let Some(rollback) = state.rollback_config.clone() {
                store.apply(&rollback).map_err(|error| {
                    format!("não foi possível restaurar a configuração anterior: {error}")
                })?;
                lines.push(format!("{active_id}: configuração anterior restaurada"));
            }
        }
    }
    state.rollback_config = None;
    save(settings_path, &state)?;
    if lines.is_empty() {
        lines.push("nenhum mod ativo".to_owned());
    }
    Ok(lines.join("\n"))
}
pub const MAX_MOD_FILE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModKind {
    Config,
    Hook,
}

impl ModKind {
    pub fn label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::Config, false) => "configuração",
            (Self::Config, true) => "configuration",
            (Self::Hook, false) => "Lua/YAML (motor nativo)",
            (Self::Hook, true) => "Lua/YAML (native engine)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaperpcModManifest {
    pub kind: String,
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub capabilities: ModCapabilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModCapabilities {
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub image: Option<ImageCapability>,
    #[serde(default)]
    pub wallpaper: Option<WallpaperCapability>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageCapability {
    pub fit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallpaperCapability {
    #[serde(default)]
    pub effect: Option<String>,
    #[serde(default)]
    pub placement: Option<String>,
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub gpu: Option<String>,
    #[serde(default)]
    pub decode: Option<String>,
    #[serde(default)]
    pub prescale: Option<bool>,
    #[serde(default)]
    pub sound: Option<bool>,
    #[serde(default)]
    pub volume: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperpcModEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_kind")]
    pub kind: ModKind,
    pub file_name: String,
    pub stored_path: PathBuf,
    pub imported_at: u64,
    #[serde(default)]
    pub capabilities: Option<ModCapabilities>,
    #[serde(default)]
    pub lua_path: Option<PathBuf>,
    #[serde(default)]
    pub manifest_path: Option<PathBuf>,
    #[serde(default)]
    pub config_lua_path: Option<PathBuf>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub excluded: Vec<String>,
    #[serde(default)]
    pub settings: serde_json::Value,
    /// Esquema original das definições Windhawk/PaperPC (`$name`, `$options`, ...).
    #[serde(default)]
    pub settings_schema: Option<serde_json::Value>,
    #[serde(default)]
    pub translation: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub summary: String,
}

fn default_kind() -> ModKind {
    ModKind::Config
}

fn default_schema() -> u32 {
    MODS_SCHEMA
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModsState {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub entries: Vec<PaperpcModEntry>,
    #[serde(default)]
    pub active_mod: Option<String>,
    #[serde(default)]
    pub rollback_config: Option<Config>,
    /// Tema nativo da barra de tarefas ativo (ID do catálogo Windows 11 Taskbar Styler).
    #[serde(default)]
    pub active_builtin_theme: Option<String>,
}

impl Default for ModsState {
    fn default() -> Self {
        Self {
            schema: MODS_SCHEMA,
            entries: Vec::new(),
            active_mod: None,
            rollback_config: None,
            active_builtin_theme: None,
        }
    }
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("id não pode estar vazio".to_owned());
    }
    if id.len() > 64 {
        return Err("id excede 64 caracteres".to_owned());
    }
    if id.contains("..") {
        return Err(format!("id inválido: '{id}' (não pode conter '..')"));
    }
    if !id.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
    }) {
        return Err(format!("id inválido: '{id}' (apenas a-z, 0-9, '-' e '_')"));
    }
    Ok(())
}

fn validate_capabilities(capabilities: &ModCapabilities) -> Result<(), String> {
    if capabilities.theme.is_none()
        && capabilities.image.is_none()
        && capabilities.wallpaper.is_none()
    {
        return Err(
            "capabilities inválido: está vazio (declara pelo menos theme, image ou wallpaper)"
                .to_owned(),
        );
    }
    if let Some(theme) = &capabilities.theme {
        if ThemeMode::parse(theme).is_none() {
            return Err(format!(
                "capabilities.theme inválido: '{theme}' (permitidos: system, light, dark)"
            ));
        }
    }
    if let Some(image) = &capabilities.image {
        if ImageFit::parse(&image.fit).is_none() {
            return Err(format!(
                "capabilities.image.fit inválido: '{}' (permitidos: cover, contain)",
                image.fit
            ));
        }
    }
    if let Some(wallpaper) = &capabilities.wallpaper {
        let empty = wallpaper.effect.is_none()
            && wallpaper.placement.is_none()
            && wallpaper.fps.is_none()
            && wallpaper.quality.is_none()
            && wallpaper.gpu.is_none()
            && wallpaper.decode.is_none()
            && wallpaper.prescale.is_none()
            && wallpaper.sound.is_none()
            && wallpaper.volume.is_none();
        if empty {
            return Err(
                "capabilities.wallpaper inválido: está vazio (define pelo menos um campo permitido)"
                    .to_owned(),
            );
        }
        if let Some(effect) = &wallpaper.effect {
            if !WALLPAPER_EFFECTS.contains(&effect.as_str()) {
                return Err(format!(
                    "capabilities.wallpaper.effect inválido: '{effect}' (permitidos: {})",
                    WALLPAPER_EFFECTS.join(", ")
                ));
            }
        }
        if let Some(placement) = &wallpaper.placement {
            if WallpaperPlacement::parse(placement).is_none() {
                return Err(format!(
                    "capabilities.wallpaper.placement inválido: '{placement}' (permitidos: fill, fit, stretch, center, span)"
                ));
            }
        }
        if let Some(fps) = wallpaper.fps {
            if fps > 240 {
                return Err(format!(
                    "capabilities.wallpaper.fps inválido: {fps} (0..=240)"
                ));
            }
        }
        if let Some(quality) = &wallpaper.quality {
            if WallpaperQuality::parse(quality).is_none() {
                return Err(format!(
                    "capabilities.wallpaper.quality inválido: '{quality}' (permitidos: optimized, high, low)"
                ));
            }
        }
        if let Some(gpu) = &wallpaper.gpu {
            if WallpaperGpu::parse(gpu).is_none() {
                return Err(format!(
                    "capabilities.wallpaper.gpu inválido: '{gpu}' (permitidos: auto, integrated, dedicated)"
                ));
            }
        }
        if let Some(decode) = &wallpaper.decode {
            if WallpaperDecode::parse(decode).is_none() {
                return Err(format!(
                    "capabilities.wallpaper.decode inválido: '{decode}' (permitidos: auto, sync, sync_zero)"
                ));
            }
        }
        if let Some(volume) = wallpaper.volume {
            if volume > 100 {
                return Err(format!(
                    "capabilities.wallpaper.volume inválido: {volume} (0..=100)"
                ));
            }
        }
    }
    Ok(())
}

fn validate_manifest(manifest: &PaperpcModManifest) -> Result<(), String> {
    if manifest.kind != "paperpc-mod" {
        return Err(format!(
            "kind inválido: '{}' (esperado \"paperpc-mod\")",
            manifest.kind
        ));
    }
    if manifest.schema_version != MANIFEST_SCHEMA {
        return Err(format!(
            "schema_version inválido: {} (suportado: {MANIFEST_SCHEMA})",
            manifest.schema_version
        ));
    }
    validate_id(&manifest.id)?;
    if manifest.name.trim().is_empty() || manifest.name != manifest.name.trim() {
        return Err("name inválido (vazio ou com espaços nas pontas)".to_owned());
    }
    if manifest.name.chars().count() > 80 || manifest.name.chars().any(char::is_control) {
        return Err("name inválido (máximo 80 caracteres, sem controlos)".to_owned());
    }
    if manifest.version.trim().is_empty() || manifest.version.chars().count() > 32 {
        return Err("version inválida (1..32 caracteres)".to_owned());
    }
    if manifest.version.chars().any(char::is_control)
        || manifest.description.chars().count() > 400
        || manifest.description.chars().any(char::is_control)
    {
        return Err(
            "version/description contêm caracteres inválidos ou demasiado longos".to_owned(),
        );
    }
    validate_capabilities(&manifest.capabilities)
}

pub fn capabilities_summary(capabilities: &ModCapabilities) -> String {
    let mut parts = Vec::new();
    if let Some(theme) = &capabilities.theme {
        parts.push(format!("tema={theme}"));
    }
    if let Some(image) = &capabilities.image {
        parts.push(format!("imagem={}", image.fit));
    }
    if let Some(wallpaper) = &capabilities.wallpaper {
        if let Some(effect) = &wallpaper.effect {
            parts.push(format!("wallpaper.effect={effect}"));
        }
        if let Some(placement) = &wallpaper.placement {
            parts.push(format!("placement={placement}"));
        }
        if let Some(fps) = wallpaper.fps {
            parts.push(format!("fps={fps}"));
        }
        if let Some(quality) = &wallpaper.quality {
            parts.push(format!("quality={quality}"));
        }
        if let Some(gpu) = &wallpaper.gpu {
            parts.push(format!("gpu={gpu}"));
        }
        if let Some(decode) = &wallpaper.decode {
            parts.push(format!("decode={decode}"));
        }
        if let Some(prescale) = &wallpaper.prescale {
            parts.push(format!("prescale={prescale}"));
        }
        if let Some(sound) = &wallpaper.sound {
            parts.push(format!("sound={sound}"));
        }
        if let Some(volume) = &wallpaper.volume {
            parts.push(format!("volume={volume}"));
        }
    }
    parts.join(" · ")
}

pub fn apply_capabilities(
    config: &mut Config,
    capabilities: &ModCapabilities,
) -> Result<(), String> {
    validate_capabilities(capabilities)?;
    if let Some(theme) = &capabilities.theme {
        config.theme.mode = ThemeMode::parse(theme)
            .ok_or_else(|| format!("capabilities.theme inválido: '{theme}'"))?;
    }
    if let Some(image) = &capabilities.image {
        config.image.fit = ImageFit::parse(&image.fit)
            .ok_or_else(|| format!("capabilities.image.fit inválido: '{}'", image.fit))?;
    }
    if let Some(wallpaper) = &capabilities.wallpaper {
        if let Some(effect) = &wallpaper.effect {
            config.wallpaper.effect = effect.clone();
        }
        if let Some(placement) = &wallpaper.placement {
            config.wallpaper.placement = WallpaperPlacement::parse(placement).ok_or_else(|| {
                format!("capabilities.wallpaper.placement inválido: '{placement}'")
            })?;
        }
        if let Some(fps) = wallpaper.fps {
            config.wallpaper.fps = fps;
        }
        if let Some(quality) = &wallpaper.quality {
            config.wallpaper.quality = WallpaperQuality::parse(quality)
                .ok_or_else(|| format!("capabilities.wallpaper.quality inválido: '{quality}'"))?;
        }
        if let Some(gpu) = &wallpaper.gpu {
            config.wallpaper.gpu = WallpaperGpu::parse(gpu)
                .ok_or_else(|| format!("capabilities.wallpaper.gpu inválido: '{gpu}'"))?;
        }
        if let Some(decode) = &wallpaper.decode {
            config.wallpaper.decode = WallpaperDecode::parse(decode)
                .ok_or_else(|| format!("capabilities.wallpaper.decode inválido: '{decode}'"))?;
        }
        if let Some(prescale) = &wallpaper.prescale {
            config.wallpaper.prescale = *prescale;
        }
        if let Some(sound) = &wallpaper.sound {
            config.wallpaper.sound = *sound;
        }
        if let Some(volume) = &wallpaper.volume {
            config.wallpaper.volume = *volume;
        }
    }
    validate_config(config).map_err(|error| format!("configuração resultante inválida: {error}"))
}

fn mods_state_path(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("mods.json")
}

fn mods_root(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("mods")
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn sanitize_file_name(source_name: &str, fallback: &str) -> String {
    let base = source_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect::<String>();
    let trimmed = base.trim().trim_end_matches(['.', ' ']).to_owned();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        fallback.to_owned()
    } else {
        trimmed
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("não foi possível criar '{}': {error}", parent.display()))?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes).map_err(|error| {
        format!(
            "não foi possível escrever '{}': {error}",
            temporary.display()
        )
    })?;
    fs::rename(&temporary, path)
        .map_err(|error| format!("não foi possível substituir '{}': {error}", path.display()))
}

pub fn load(settings_path: &Path) -> ModsState {
    let path = mods_state_path(settings_path);
    let mut state = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<ModsState>(&text).ok())
        .unwrap_or_default();
    state.schema = MODS_SCHEMA;
    state.entries.retain(|entry| {
        entry.stored_path.is_file()
            && (entry.kind != ModKind::Hook
                || entry.lua_path.as_ref().is_some_and(|path| path.is_file()))
    });
    let active_valid = state
        .active_mod
        .as_deref()
        .is_some_and(|id| state.entries.iter().any(|entry| entry.id == id));
    if !active_valid {
        state.active_mod = None;
        state.rollback_config = None;
    }
    if state
        .rollback_config
        .as_ref()
        .is_some_and(|config| validate_config(config).is_err())
    {
        state.rollback_config = None;
    }
    if state
        .active_builtin_theme
        .as_deref()
        .is_some_and(|id| find_taskbar_theme(id).is_none())
    {
        state.active_builtin_theme = None;
    }
    state
}

pub fn save(settings_path: &Path, state: &ModsState) -> Result<(), String> {
    let path = mods_state_path(settings_path);
    let text = serde_json::to_string_pretty(state)
        .map_err(|error| format!("não foi possível serializar o estado de mods: {error}"))?;
    atomic_write(&path, text.as_bytes())
}

fn looks_like_paperpc_manifest(text: &str) -> bool {
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(text) {
        map.contains_key("kind")
            || map.contains_key("schema_version")
            || map.contains_key("capabilities")
    } else {
        false
    }
}

/// Importa um manifesto declarativo PaperPC (`.json`) ou traduz um mod
/// Windhawk (`.wh.cpp`) para o pacote nativo `mod.yaml` + `mod.lua`.
/// Nunca ativa o mod importado.
pub fn import_file(settings_path: &Path, source: &Path) -> Result<PaperpcModEntry, String> {
    let metadata = fs::metadata(source)
        .map_err(|error| format!("não foi possível abrir '{}': {error}", source.display()))?;
    if metadata.len() > MAX_MOD_FILE_BYTES as u64 {
        return Err(format!(
            "'{}' é demasiado grande ({} bytes; máximo {MAX_MOD_FILE_BYTES} bytes)",
            source.display(),
            metadata.len()
        ));
    }
    let bytes = fs::read(source)
        .map_err(|error| format!("não foi possível ler '{}': {error}", source.display()))?;
    if bytes.contains(&0) {
        return Err(
            "conteúdo binário (contém bytes NUL); apenas texto UTF-8 é suportado".to_owned(),
        );
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| "conteúdo não é texto UTF-8 válido (ficheiro binário)".to_owned())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let source_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("mod");
    let file_name = sanitize_file_name(source_name, "mod.txt");
    let mut state = load(settings_path);

    if text.contains("==WindhawkMod==") {
        let translated = translate_windhawk_source(text)?;
        validate_id(&translated.package_id)?;
        if state
            .entries
            .iter()
            .any(|entry| entry.id == translated.package_id)
        {
            return Err(format!(
                "já existe um mod importado com o id '{}'; remove-o primeiro",
                translated.package_id
            ));
        }
        let directory = mods_root(settings_path).join(&translated.package_id);
        fs::create_dir_all(&directory).map_err(|error| {
            format!(
                "não foi possível criar a pasta de mods '{}': {error}",
                directory.display()
            )
        })?;
        let stored_path = directory.join(&file_name);
        let manifest_path = directory.join("mod.yaml");
        let lua_path = directory.join("mod.lua");
        fs::write(&stored_path, bytes).map_err(|error| {
            format!(
                "não foi possível guardar '{}': {error}",
                stored_path.display()
            )
        })?;
        fs::write(&manifest_path, translated.yaml_manifest.as_bytes()).map_err(|error| {
            format!(
                "não foi possível escrever '{}': {error}",
                manifest_path.display()
            )
        })?;
        fs::write(&lua_path, translated.lua_script.as_bytes()).map_err(|error| {
            format!(
                "não foi possível escrever '{}': {error}",
                lua_path.display()
            )
        })?;
        let summary = format!(
            "Windhawk '{}' -> {} hook(s); tradução {}",
            translated.source_id,
            translated.hooks.len(),
            if translated.complete {
                "completa"
            } else {
                "parcial"
            }
        );
        let entry = PaperpcModEntry {
            id: translated.package_id.clone(),
            name: translated.name.clone(),
            version: translated.version.clone(),
            description: translated.description.clone(),
            kind: ModKind::Hook,
            file_name,
            stored_path,
            imported_at: unix_now(),
            capabilities: None,
            lua_path: Some(lua_path),
            manifest_path: Some(manifest_path),
            config_lua_path: None,
            targets: translated.targets.clone(),
            excluded: translated.excluded.clone(),
            settings: paperpc_mod_engine::translated_settings_json(&translated),
            settings_schema: Some(paperpc_mod_engine::settings_to_json(
                &translated.settings_schema,
            )),
            translation: Some(if translated.complete {
                "complete".to_owned()
            } else {
                "partial".to_owned()
            }),
            warnings: translated.warnings.clone(),
            summary,
        };
        state.entries.push(entry.clone());
        save(settings_path, &state)?;
        return Ok(entry);
    }

    if !looks_like_paperpc_manifest(text) {
        return Err("formato não suportado: importa um manifesto PaperPC (.json) ou um mod Windhawk (.wh.cpp) para traduzir para Lua/YAML".to_owned());
    }
    let manifest: PaperpcModManifest = serde_json::from_str(text)
        .map_err(|error| format!("manifesto PaperPC inválido: {error}"))?;
    validate_manifest(&manifest)?;
    if state.entries.iter().any(|entry| entry.id == manifest.id) {
        return Err(format!(
            "já existe um mod importado com o id '{}'; remove-o primeiro",
            manifest.id
        ));
    }
    let directory = mods_root(settings_path).join(&manifest.id);
    fs::create_dir_all(&directory).map_err(|error| {
        format!(
            "não foi possível criar a pasta de mods '{}': {error}",
            directory.display()
        )
    })?;
    let stored_path = directory.join(&file_name);
    fs::write(&stored_path, &bytes).map_err(|error| {
        format!(
            "não foi possível guardar '{}': {error}",
            stored_path.display()
        )
    })?;
    let entry = PaperpcModEntry {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        description: manifest.description.clone(),
        kind: ModKind::Config,
        file_name,
        stored_path,
        imported_at: unix_now(),
        summary: capabilities_summary(&manifest.capabilities),
        capabilities: Some(manifest.capabilities),
        lua_path: None,
        manifest_path: None,
        config_lua_path: None,
        targets: Vec::new(),
        excluded: Vec::new(),
        settings: serde_json::Value::Null,
        settings_schema: None,
        translation: None,
        warnings: Vec::new(),
    };
    state.entries.push(entry.clone());
    save(settings_path, &state)?;
    Ok(entry)
}

fn entry_by_id(state: &ModsState, id: &str) -> Result<PaperpcModEntry, String> {
    state
        .entries
        .iter()
        .find(|entry| entry.id == id)
        .cloned()
        .ok_or_else(|| format!("mod não encontrado: '{id}'"))
}

/// Ativa um mod (no máximo um). Mods de configuração guardam rollback do
/// `Config`; mods Lua/YAML exigem `modifications_enabled` e injetam o motor
/// nativo nos processos alvo em execução.
pub fn activate(
    store: &ConfigStore,
    settings_path: &Path,
    id: &str,
    modifications_enabled: bool,
) -> Result<String, String> {
    let mut state = load(settings_path);
    let entry = entry_by_id(&state, id)?;
    if state.active_mod.as_deref() == Some(id) {
        return Ok("mod já está ativo".to_owned());
    }
    match entry.kind {
        ModKind::Hook => {
            if !modifications_enabled {
                return Err(
                    "ativa primeiro Modificações (aviso de risco) na página Configuração para usar mods com hooks/DLL injection"
                        .to_owned(),
                );
            }
            let lua_path = entry
                .lua_path
                .clone()
                .ok_or_else(|| "mod sem script Lua associado".to_owned())?;
            let mod_dir = lua_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| mods_root(settings_path).join(&entry.id));
            if entry.targets.is_empty() {
                return Err("mod sem processos alvo (include vazio)".to_owned());
            }
            let report = launch_hook_mod(
                &mod_dir,
                &lua_path,
                &entry.settings,
                &entry.targets,
                &entry.excluded,
            )?;
            state.active_mod = Some(entry.id.clone());
            state.rollback_config = None;
            save(settings_path, &state)?;
            start_hook_watcher(settings_path.to_path_buf(), report.pids.clone());
            if report.launched == 0 && report.failed == 0 {
                Ok(format!(
                    "mod ativado; nenhum processo alvo em execução ainda (alvos: {}); será injetado quando iniciar",
                    entry.targets.join(", ")
                ))
            } else if report.failed > 0 && report.launched == 0 {
                Err(format!(
                    "mod ativado, mas a injeção falhou em todos os processos alvo: {}",
                    report.summary()
                ))
            } else {
                Ok(report.summary())
            }
        }
        ModKind::Config => {
            let capabilities = entry
                .capabilities
                .as_ref()
                .ok_or_else(|| format!("o mod '{}' não declara capacidades", entry.id))?;
            let current = store
                .current()
                .map_err(|error| format!("não foi possível ler a configuração ativa: {error}"))?
                .ok_or_else(|| {
                    "não existe configuração ativa; aplica primeiro uma configuração".to_owned()
                })?;
            let baseline = state
                .rollback_config
                .clone()
                .unwrap_or_else(|| current.clone());
            let mut next = baseline.clone();
            apply_capabilities(&mut next, capabilities)?;
            store.apply(&next).map_err(|error| {
                format!("não foi possível aplicar a configuração do mod: {error}")
            })?;
            state.active_mod = Some(entry.id.clone());
            state.rollback_config = Some(baseline);
            if let Err(error) = save(settings_path, &state) {
                let _ = store.apply(&current);
                return Err(error);
            }
            Ok("mod de configuração aplicado".to_owned())
        }
    }
}

/// Desativa o mod ativo: hooks são desligados nos processos alvo; mods de
/// configuração restauram o snapshot baseline.
pub fn deactivate(store: &ConfigStore, settings_path: &Path) -> Result<String, String> {
    stop_hook_watcher();
    let mut state = load(settings_path);
    let Some(active_id) = state.active_mod.clone() else {
        return Ok("nenhum mod ativo".to_owned());
    };
    let mut message = "mod desativado".to_owned();
    if let Ok(entry) = entry_by_id(&state, &active_id) {
        if entry.kind == ModKind::Hook {
            let report = stop_hook_mod(&entry.targets, &entry.excluded);
            message = format!("hooks desativados. {}", report.summary());
        } else if let Some(rollback) = state.rollback_config.clone() {
            store.apply(&rollback).map_err(|error| {
                format!("não foi possível restaurar a configuração anterior: {error}")
            })?;
            message = "mod desativado; configuração anterior restaurada".to_owned();
        }
    }
    state.active_mod = None;
    state.rollback_config = None;
    save(settings_path, &state)?;
    Ok(message)
}

/// Remove um mod importado; se estiver ativo, desativa primeiro.
pub fn remove(store: &ConfigStore, settings_path: &Path, id: &str) -> Result<(), String> {
    stop_hook_watcher();
    let mut state = load(settings_path);
    let Some(position) = state.entries.iter().position(|entry| entry.id == id) else {
        return Err(format!("mod não encontrado: '{id}'"));
    };
    if state.active_mod.as_deref() == Some(id) {
        let entry = state.entries[position].clone();
        if entry.kind == ModKind::Hook {
            let _ = stop_hook_mod(&entry.targets, &entry.excluded);
        } else if let Some(rollback) = state.rollback_config.clone() {
            store.apply(&rollback).map_err(|error| {
                format!("não foi possível restaurar a configuração anterior: {error}")
            })?;
        }
        state.active_mod = None;
        state.rollback_config = None;
    }
    let entry = state.entries.remove(position);
    let expected_dir = mods_root(settings_path).join(&entry.id);
    if entry.stored_path.starts_with(&expected_dir) && expected_dir.is_dir() {
        let _ = fs::remove_dir_all(&expected_dir);
    }
    save(settings_path, &state)
}

/// Ativa um tema nativo da barra de tarefas (Windows 11 Taskbar Styler):
/// exige `modifications_enabled` e injeta o motor em `explorer.exe`.
pub fn activate_builtin_theme(
    settings_path: &Path,
    theme_id: &str,
    modifications_enabled: bool,
) -> Result<String, String> {
    if find_taskbar_theme(theme_id).is_none() {
        return Err(format!(
            "tema de barra de tarefas desconhecido: '{theme_id}'"
        ));
    }
    if !modifications_enabled {
        return Err(
            "ativa primeiro Modificações (aviso de risco) na página Configuração para usar temas nativos da barra de tarefas"
                .to_owned(),
        );
    }
    let report = launch_taskbar_theme(settings_path, theme_id)?;
    if report.launched == 0 {
        return Err(format!(
            "não foi possível carregar o tema no explorer.exe. {}",
            report.summary()
        ));
    }
    let mut state = load(settings_path);
    state.active_builtin_theme = Some(theme_id.to_owned());
    save(settings_path, &state)?;
    let name = find_taskbar_theme(theme_id)
        .map(|theme| theme.name)
        .unwrap_or(theme_id);
    Ok(format!("{name}: {}", report.summary()))
}

/// Desativa o tema nativo da barra de tarefas nos processos Explorer.
pub fn deactivate_builtin_theme(settings_path: &Path) -> Result<String, String> {
    let report = stop_taskbar_theme();
    let mut state = load(settings_path);
    state.active_builtin_theme = None;
    save(settings_path, &state)?;
    Ok(format!("tema nativo desativado. {}", report.summary()))
}

/// Guarda as definições JSON de um mod (editor Configurar).
pub fn save_settings(
    settings_path: &Path,
    id: &str,
    settings: serde_json::Value,
) -> Result<(), String> {
    if !settings.is_object() && !settings.is_null() {
        return Err("as definições do mod têm de ser um objeto JSON".to_owned());
    }
    let mut state = load(settings_path);
    let position = state
        .entries
        .iter()
        .position(|entry| entry.id == id)
        .ok_or_else(|| format!("mod não encontrado: '{id}'"))?;
    state.entries[position].settings = settings;
    save(settings_path, &state)
}

/// Guarda o `config.lua` de um mod depois de validar a sintaxe Lua. O script é
/// carregado pelo motor no processo alvo aquando da ativação.
pub fn save_config_lua(settings_path: &Path, id: &str, source: &str) -> Result<PathBuf, String> {
    paperpc_mod_engine::check_lua_syntax(source)?;
    let mut state = load(settings_path);
    let position = state
        .entries
        .iter()
        .position(|entry| entry.id == id)
        .ok_or_else(|| format!("mod não encontrado: '{id}'"))?;
    let directory = state.entries[position]
        .lua_path
        .as_ref()
        .and_then(|path| path.parent())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| mods_root(settings_path).join(id));
    let path = directory.join("config.lua");
    fs::write(&path, source)
        .map_err(|error| format!("não foi possível guardar '{}': {error}", path.display()))?;
    state.entries[position].config_lua_path = Some(path.clone());
    save(settings_path, &state)?;
    Ok(path)
}

/// Lê o `config.lua` de um mod, ou devolve um template para começar a editar.
pub fn read_or_template_config_lua(entry: &PaperpcModEntry) -> String {
    entry
        .config_lua_path
        .as_ref()
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_else(|| paperpc_mod_engine::config_template(&entry.id))
}

/// Lê o script Lua de um mod de hooks (para pré-visualização/inspeção).
pub fn read_script(entry: &PaperpcModEntry) -> Result<String, String> {
    let path = entry
        .lua_path
        .as_ref()
        .ok_or_else(|| "mod sem script Lua".to_owned())?;
    fs::read_to_string(path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))
}

/// Lê o manifesto YAML gerado/associado a um mod de hooks.
#[allow(dead_code)]
pub fn read_manifest(entry: &PaperpcModEntry) -> Result<String, String> {
    let path = entry
        .manifest_path
        .as_ref()
        .ok_or_else(|| "mod sem manifesto YAML".to_owned())?;
    fs::read_to_string(path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))
}

/// Recolhe os ficheiros Lua de cada mod instalado (ex.: `config.lua`).
pub fn snapshot_lua_scripts(settings_path: &Path) -> BTreeMap<String, BTreeMap<String, String>> {
    let root = mods_root(settings_path);
    let mut result: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(&root) else {
        return result;
    };
    for entry in entries.flatten() {
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if validate_id(&id).is_err() || !entry.path().is_dir() {
            continue;
        }
        let mut scripts = BTreeMap::new();
        collect_lua_scripts(&entry.path(), &entry.path(), &mut scripts);
        if !scripts.is_empty() {
            result.insert(id, scripts);
        }
    }
    result
}

fn collect_lua_scripts(root: &Path, directory: &Path, out: &mut BTreeMap<String, String>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if name.starts_with('.') {
                continue;
            }
            collect_lua_scripts(root, &path, out);
        } else if path.is_file() && name.to_ascii_lowercase().ends_with(".lua") {
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            if relative.contains("..") || relative.starts_with('/') {
                continue;
            }
            if let Ok(text) = fs::read_to_string(&path) {
                if text.len() <= 2 * 1024 * 1024 {
                    out.insert(relative, text);
                }
            }
        }
    }
}

/// Restaura os ficheiros Lua dos mods guardados num perfil.
pub fn restore_lua_scripts(
    settings_path: &Path,
    scripts: &BTreeMap<String, BTreeMap<String, String>>,
) -> Result<usize, String> {
    let root = mods_root(settings_path);
    let mut restored = 0usize;
    let mut state = load(settings_path);
    for (id, files) in scripts {
        validate_id(id)?;
        let directory = root.join(id);
        for (relative, source) in files {
            if relative.contains("..")
                || relative.contains('\\')
                || relative.starts_with('/')
                || !relative.to_ascii_lowercase().ends_with(".lua")
            {
                return Err(format!("script Lua inválido no perfil: '{relative}'"));
            }
            let target = directory.join(relative);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|error| {
                    format!("não foi possível criar '{}': {error}", parent.display())
                })?;
            }
            fs::write(&target, source.as_bytes()).map_err(|error| {
                format!("não foi possível restaurar '{}': {error}", target.display())
            })?;
            if relative == "config.lua" {
                if let Some(entry) = state.entries.iter_mut().find(|entry| entry.id == *id) {
                    entry.config_lua_path = Some(target.clone());
                }
            }
            restored += 1;
        }
    }
    if restored > 0 {
        save(settings_path, &state)?;
    }
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use paperpc_config::{ActiveList, ImageConfig, Theme, WallpaperConfig};

    use super::*;

    static NEXT_DIR: AtomicU32 = AtomicU32::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let index = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "paperpc-mods-{label}-{}-{stamp}-{index}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn settings(&self) -> PathBuf {
            self.path.join("settings.json")
        }

        fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.path.join(name);
            fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    const AURORA: &str = r#"{
        "kind": "paperpc-mod",
        "schema_version": 1,
        "id": "aurora-soft",
        "name": "Aurora Soft",
        "version": "1.0.0",
        "description": "Mod de teste",
        "capabilities": {
            "theme": "dark",
            "image": { "fit": "cover" },
            "wallpaper": { "effect": "aurora", "fps": 60 }
        }
    }"#;

    const WH_CPP: &str = r#"// ==WindhawkMod==
// @id              block-open
// @name            Block Open
// @description     Blocks opening files
// @version         1.0
// @author          Tester
// @include         notepad.exe
// ==/WindhawkMod==

// ==WindhawkModSettings==
/*
- blockOpen: true
  $name: Block opening files
*/
// ==/WindhawkModSettings==

BOOL WINAPI GetOpenFileNameW_Hook(LPOPENFILENAMEW params) {
    if (settings.blockOpen) {
        return FALSE;
    }
    return GetOpenFileNameW_Original(params);
}
BOOL Wh_ModInit() {
    Wh_SetFunctionHook((void*)GetOpenFileNameW, (void*)GetOpenFileNameW_Hook, (void**)&GetOpenFileNameW_Original);
    return TRUE;
}
"#;

    fn base_config() -> Config {
        Config {
            schema_version: 1,
            theme: Theme {
                mode: ThemeMode::System,
            },
            image: ImageConfig::default(),
            widgets: ActiveList::default(),
            plugins: ActiveList::default(),
            widget_options: Default::default(),
            wallpaper: WallpaperConfig::default(),
        }
    }

    #[test]
    fn rejects_invalid_manifests() {
        let temp = TempDir::new("invalid");
        let path = temp.write(
            "bad.json",
            br#"{"kind":"paperpc-mod","schema_version":1,"id":"Bad Id","name":"A","version":"1","capabilities":{"theme":"dark"}}"#,
        );
        assert!(import_file(&temp.settings(), &path).is_err());
        let unknown = temp.write(
            "extra.json",
            br#"{"kind":"paperpc-mod","schema_version":1,"id":"a","name":"A","version":"1","capabilities":{"theme":"dark"},"extra":true}"#,
        );
        assert!(import_file(&temp.settings(), &unknown).is_err());
    }

    #[test]
    fn imports_activates_and_rolls_back_config_mod() {
        let temp = TempDir::new("config");
        let store = ConfigStore::new(temp.path.join("active.lua"));
        let mut initial = base_config();
        initial.theme.mode = ThemeMode::Light;
        store.apply(&initial).unwrap();

        let path = temp.write("aurora.json", AURORA.as_bytes());
        let entry = import_file(&temp.settings(), &path).unwrap();
        assert_eq!(entry.kind, ModKind::Config);
        assert!(load(&temp.settings()).active_mod.is_none());

        activate(&store, &temp.settings(), "aurora-soft", false).unwrap();
        let active = store.current().unwrap().unwrap();
        assert_eq!(active.theme.mode, ThemeMode::Dark);
        assert_eq!(active.wallpaper.effect, "aurora");

        deactivate(&store, &temp.settings()).unwrap();
        let restored = store.current().unwrap().unwrap();
        assert_eq!(restored.theme.mode, ThemeMode::Light);
    }

    #[test]
    fn translates_windhawk_mod_on_import_without_activating() {
        let temp = TempDir::new("translate");
        let path = temp.write("block-open.wh.cpp", WH_CPP.as_bytes());
        let entry = import_file(&temp.settings(), &path).unwrap();
        assert_eq!(entry.kind, ModKind::Hook);
        assert_eq!(entry.id, "wh-block-open");
        assert_eq!(entry.targets, vec!["notepad.exe".to_owned()]);
        assert_eq!(entry.translation.as_deref(), Some("complete"));
        assert!(entry.warnings.is_empty(), "avisos: {:?}", entry.warnings);
        let lua = read_script(&entry).unwrap();
        assert!(lua.contains("engine.hook_function(\"GetOpenFileNameW\""));
        assert!(lua.contains("if settings.blockOpen then return 0 end"));
        let yaml = read_manifest(&entry).unwrap();
        assert!(yaml.contains("schema_version: 2"));
        assert!(yaml.contains("targets:"));
        assert!(yaml.contains("notepad.exe"));
        assert!(load(&temp.settings()).active_mod.is_none());
    }

    #[test]
    fn activating_hook_mod_requires_modifications_enabled() {
        let temp = TempDir::new("gate");
        let store = ConfigStore::new(temp.path.join("active.lua"));
        let path = temp.write("block-open.wh.cpp", WH_CPP.as_bytes());
        import_file(&temp.settings(), &path).unwrap();
        let error = activate(&store, &temp.settings(), "wh-block-open", false).unwrap_err();
        assert!(error.contains("Modificações"));
    }

    #[test]
    fn builtin_themes_require_modifications_and_known_id() {
        let temp = TempDir::new("builtin");
        let error = activate_builtin_theme(&temp.settings(), "FluentGlass", false).unwrap_err();
        assert!(error.contains("Modificações"));
        let error = activate_builtin_theme(&temp.settings(), "nao-existe", true).unwrap_err();
        assert!(error.contains("desconhecido"));
        assert!(paperpc_mod_engine::TASKBAR_THEMES.len() >= 40);
    }

    #[test]
    fn stop_all_clears_active_mod_and_restores_baseline() {
        let temp = TempDir::new("stop-all");
        let store = ConfigStore::new(temp.path.join("active.lua"));
        let mut initial = base_config();
        initial.theme.mode = ThemeMode::Light;
        store.apply(&initial).unwrap();

        let path = temp.write("aurora.json", AURORA.as_bytes());
        import_file(&temp.settings(), &path).unwrap();
        activate(&store, &temp.settings(), "aurora-soft", false).unwrap();
        assert_eq!(
            store.current().unwrap().unwrap().theme.mode,
            ThemeMode::Dark
        );

        stop_all(&store, &temp.settings()).unwrap();
        let state = load(&temp.settings());
        assert_eq!(state.active_mod, None);
        assert_eq!(state.active_builtin_theme, None);
        assert_eq!(state.rollback_config, None);
        assert_eq!(
            store.current().unwrap().unwrap().theme.mode,
            ThemeMode::Light
        );
    }

    #[test]
    fn saves_valid_config_lua_and_rejects_invalid_syntax() {
        let temp = TempDir::new("config-lua");
        let path = temp.write("block-open.wh.cpp", WH_CPP.as_bytes());
        import_file(&temp.settings(), &path).unwrap();
        let saved = save_config_lua(&temp.settings(), "wh-block-open", "settings.x = 42\n")
            .expect("config Lua válido");
        assert_eq!(
            saved.file_name().and_then(|n| n.to_str()),
            Some("config.lua")
        );
        assert!(saved.is_file());
        assert!(save_config_lua(&temp.settings(), "wh-block-open", "if settings.x then").is_err());
        let entry = load(&temp.settings())
            .entries
            .into_iter()
            .find(|entry| entry.id == "wh-block-open")
            .unwrap();
        assert!(read_or_template_config_lua(&entry).contains("settings.x = 42"));
    }

    #[test]
    fn rejects_data_only_and_unknown_files() {
        let temp = TempDir::new("reject");
        let yaml = temp.write("theme.yaml", b"foo: bar\n");
        let error = import_file(&temp.settings(), &yaml).unwrap_err();
        assert!(error.contains("não suportado"));
    }
    #[test]
    fn snapshot_and_restore_mod_lua_scripts() {
        let temp = TempDir::new("mod-lua-snapshot");
        let path = temp.write("block-open.wh.cpp", WH_CPP.as_bytes());
        import_file(&temp.settings(), &path).unwrap();
        save_config_lua(&temp.settings(), "wh-block-open", "settings.x = 7\n").unwrap();
        let snapshot = snapshot_lua_scripts(&temp.settings());
        let scripts = snapshot.get("wh-block-open").expect("scripts do mod");
        assert!(scripts.values().any(|text| text.contains("settings.x = 7")));

        let other = TempDir::new("mod-lua-restore");
        let path = other.write("block-open.wh.cpp", WH_CPP.as_bytes());
        import_file(&other.settings(), &path).unwrap();
        let restored = restore_lua_scripts(&other.settings(), &snapshot).unwrap();
        assert!(restored >= 1);
        let state = load(&other.settings());
        let entry = state
            .entries
            .iter()
            .find(|entry| entry.id == "wh-block-open")
            .unwrap();
        assert!(entry
            .config_lua_path
            .as_ref()
            .is_some_and(|path| path.is_file()));
        assert!(read_or_template_config_lua(entry).contains("settings.x = 7"));
    }
}
