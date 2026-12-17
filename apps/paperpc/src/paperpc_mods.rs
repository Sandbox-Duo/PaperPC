//! Sistema próprio de mods declarativos do PaperPC e importação/classificação
//! honesta de temas e mods Windhawk.
//!
//! - Mods PaperPC (`kind = "paperpc-mod"`) são JSON declarativos com uma
//!   allow-list de capacidades (tema, ajuste de imagem e opções de wallpaper);
//!   nunca executam código, hooks, DLLs ou injeção.
//! - Temas/configurações YAML/JSON/TXT (ex.: LayerMicaUI para o
//!   `windows-11-taskbar-styler`) são importados apenas como DADOS: a PaperPC
//!   guarda, pré-visualiza e copia; aplicá-los exige o Windhawk e o mod
//!   correspondente.
//! - Mods C++ do Windhawk (`.wh.cpp` com `==WindhawkMod==`) são incompatíveis:
//!   exigem o compilador e o motor de injeção/hooking do Windhawk.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use paperpc_config::store::ConfigStore;
use paperpc_config::{
    validate_config, Config, ImageFit, ThemeMode, WallpaperDecode, WallpaperGpu,
    WallpaperPlacement, WallpaperQuality, WALLPAPER_EFFECTS,
};
use serde::{Deserialize, Serialize};

pub const MODS_SCHEMA: u32 = 1;
pub const MAX_MOD_FILE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompatibilityClass {
    Executable,
    DataOnly,
    Incompatible,
}

impl CompatibilityClass {
    pub fn label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::Executable, false) => "executável",
            (Self::Executable, true) => "executable",
            (Self::DataOnly, false) => "dados (não executável)",
            (Self::DataOnly, true) => "data (not executable)",
            (Self::Incompatible, false) => "incompatível",
            (Self::Incompatible, true) => "incompatible",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModFileKind {
    PaperpcNative,
    WindhawkThemeData,
    WindhawkCppMod,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModClassification {
    pub class: CompatibilityClass,
    pub kind: ModFileKind,
    pub reason: String,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaperpcModEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// `"paperpc_mod"` ou `"windhawk_theme"`.
    pub kind: String,
    pub class: CompatibilityClass,
    pub file_name: String,
    pub stored_path: PathBuf,
    pub imported_at: u64,
    #[serde(default)]
    pub capabilities: Option<ModCapabilities>,
    #[serde(default)]
    pub summary: String,
    /// Para temas/configurações importados como dados: ID do mod Windhawk
    /// curado ao qual o ficheiro se destina (ex.: `windows-11-taskbar-styler`).
    /// A PaperPC nunca aplica o ficheiro; apenas o associa e permite copiar.
    #[serde(default)]
    pub associated_mod_id: Option<String>,
}

fn default_schema() -> u32 {
    MODS_SCHEMA
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModsState {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub entries: Vec<PaperpcModEntry>,
    #[serde(default)]
    pub active_mod: Option<String>,
    #[serde(default)]
    pub rollback_config: Option<Config>,
}

impl Default for ModsState {
    fn default() -> Self {
        Self {
            schema: MODS_SCHEMA,
            entries: Vec::new(),
            active_mod: None,
            rollback_config: None,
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
    if manifest.schema_version != MODS_SCHEMA {
        return Err(format!(
            "schema_version inválido: {} (suportado: {MODS_SCHEMA})",
            manifest.schema_version
        ));
    }
    validate_id(&manifest.id)?;
    if manifest.name.trim().is_empty() {
        return Err("name não pode estar vazio".to_owned());
    }
    if manifest.name != manifest.name.trim() {
        return Err("name não pode ter espaços no início ou no fim".to_owned());
    }
    if manifest.name.chars().count() > 80 {
        return Err("name excede 80 caracteres".to_owned());
    }
    if manifest.name.chars().any(char::is_control) {
        return Err("name contém caracteres de controlo".to_owned());
    }
    if manifest.version.trim().is_empty() {
        return Err("version não pode estar vazia".to_owned());
    }
    if manifest.version.chars().count() > 32 {
        return Err("version excede 32 caracteres".to_owned());
    }
    if manifest.version.chars().any(char::is_control) {
        return Err("version contém caracteres de controlo".to_owned());
    }
    if manifest.description.chars().count() > 400 {
        return Err("description excede 400 caracteres".to_owned());
    }
    if manifest.description.chars().any(char::is_control) {
        return Err("description contém caracteres de controlo".to_owned());
    }
    validate_capabilities(&manifest.capabilities)?;
    Ok(())
}

/// Resumo legível das capacidades declaradas por um mod PaperPC.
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
        if let Some(prescale) = wallpaper.prescale {
            parts.push(format!("prescale={prescale}"));
        }
        if let Some(sound) = &wallpaper.sound {
            parts.push(format!("sound={sound}"));
        }
        if let Some(volume) = wallpaper.volume {
            parts.push(format!("volume={volume}"));
        }
    }
    parts.join(" · ")
}

/// Aplica apenas as capacidades permitidas a uma cópia da configuração.
///
/// Nunca altera `wallpaper.path`, `wallpaper.display`, `widgets`, `plugins`
/// nem `widget_options`. No fim valida a configuração resultante.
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
        if let Some(prescale) = wallpaper.prescale {
            config.wallpaper.prescale = prescale;
        }
        if let Some(sound) = wallpaper.sound {
            config.wallpaper.sound = sound;
        }
        if let Some(volume) = wallpaper.volume {
            config.wallpaper.volume = volume;
        }
    }
    validate_config(config).map_err(|error| format!("configuração resultante inválida: {error}"))
}

fn extension_of(file_name: &str) -> String {
    Path::new(file_name)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default()
}

fn looks_like_paperpc_manifest(file_name: &str, text: &str) -> bool {
    let lower_name = file_name.to_ascii_lowercase();
    if lower_name.contains(".ppcmod") || text.contains("\"paperpc-mod\"") {
        return true;
    }
    if extension_of(file_name) == "json" {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(text)
        {
            return map.contains_key("kind")
                || map.contains_key("schema_version")
                || map.contains_key("capabilities");
        }
    }
    false
}

/// Classifica um ficheiro candidato a mod/tema sem o executar nem instalar.
pub fn classify_file_bytes(file_name: &str, bytes: &[u8]) -> ModClassification {
    let incompatible = |kind: ModFileKind, reason: String| ModClassification {
        class: CompatibilityClass::Incompatible,
        kind,
        reason,
    };
    if bytes.len() > MAX_MOD_FILE_BYTES {
        return incompatible(
            ModFileKind::Unknown,
            format!(
                "ficheiro demasiado grande ({} bytes; máximo {MAX_MOD_FILE_BYTES} bytes)",
                bytes.len()
            ),
        );
    }
    if bytes.contains(&0) {
        return incompatible(
            ModFileKind::Unknown,
            "conteúdo binário (contém bytes NUL); apenas texto UTF-8 é suportado".to_owned(),
        );
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.strip_prefix('\u{feff}').unwrap_or(text),
        Err(_) => {
            return incompatible(
                ModFileKind::Unknown,
                "conteúdo não é texto UTF-8 válido (ficheiro binário)".to_owned(),
            )
        }
    };
    if text.contains("==WindhawkMod==") {
        return incompatible(
            ModFileKind::WindhawkCppMod,
            "mod C++ do Windhawk (`==WindhawkMod==`): a execução exige o compilador e o motor de injeção/hooking do Windhawk, que a PaperPC não implementa; usa o Windhawk para o instalar e gerir".to_owned(),
        );
    }
    let extension = extension_of(file_name);
    if looks_like_paperpc_manifest(file_name, text) {
        return match serde_json::from_str::<PaperpcModManifest>(text) {
            Ok(manifest) => match validate_manifest(&manifest) {
                Ok(()) => ModClassification {
                    class: CompatibilityClass::Executable,
                    kind: ModFileKind::PaperpcNative,
                    reason: "mod declarativo PaperPC válido".to_owned(),
                },
                Err(error) => incompatible(
                    ModFileKind::PaperpcNative,
                    format!("manifesto PaperPC inválido: {error}"),
                ),
            },
            Err(error) => incompatible(
                ModFileKind::PaperpcNative,
                format!("manifesto PaperPC inválido: JSON inválido ou campos inválidos: {error}"),
            ),
        };
    }
    if matches!(extension.as_str(), "yaml" | "yml" | "json" | "txt") {
        return ModClassification {
            class: CompatibilityClass::DataOnly,
            kind: ModFileKind::WindhawkThemeData,
            reason: "tema/configuração importável apenas como dados (não executável); a PaperPC pode guardar, pré-visualizar e copiar, mas aplicá-lo exige o Windhawk e o mod correspondente (ex.: Windows 11 Taskbar Styler para temas YAML como LayerMicaUI)".to_owned(),
        };
    }
    incompatible(
        ModFileKind::Unknown,
        format!(
            "formato desconhecido '{}': apenas manifestos PaperPC (.json) ou temas/configurações de texto (.yaml, .yml, .json, .txt) são suportados",
            if extension.is_empty() {
                "(sem extensão)"
            } else {
                extension.as_str()
            }
        ),
    )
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

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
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

fn copy_into_store(
    settings_path: &Path,
    id: &str,
    file_name: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let directory = mods_root(settings_path).join(id);
    fs::create_dir_all(&directory).map_err(|error| {
        format!(
            "não foi possível criar a pasta de mods '{}': {error}",
            directory.display()
        )
    })?;
    let destination = directory.join(file_name);
    fs::write(&destination, bytes).map_err(|error| {
        format!(
            "não foi possível guardar '{}': {error}",
            destination.display()
        )
    })?;
    Ok(destination)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("não foi possível criar '{}': {error}", parent.display()))?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, bytes).map_err(|error| {
        format!(
            "não foi possível escrever '{}': {error}",
            temporary.display()
        )
    })?;
    fs::rename(&temporary, path)
        .map_err(|error| format!("não foi possível substituir '{}': {error}", path.display()))
}

/// Carrega o estado de mods de forma tolerante.
///
/// Descarta entradas cujo `stored_path` já não existe; se o mod ativo for
/// inválido limpa `active_mod`/`rollback_config`; valida o snapshot de
/// rollback com `validate_config`.
pub fn load(settings_path: &Path) -> ModsState {
    let path = mods_state_path(settings_path);
    let mut state = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<ModsState>(&text).ok())
        .unwrap_or_default();
    state.schema = MODS_SCHEMA;
    state.entries.retain(|entry| entry.stored_path.is_file());
    let active_valid = state.active_mod.as_deref().is_some_and(|id| {
        state.entries.iter().any(|entry| {
            entry.id == id
                && entry.class == CompatibilityClass::Executable
                && entry.capabilities.is_some()
        })
    });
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
    state
}

pub fn save(settings_path: &Path, state: &ModsState) -> Result<(), String> {
    let path = mods_state_path(settings_path);
    let text = serde_json::to_string_pretty(state)
        .map_err(|error| format!("não foi possível serializar o estado de mods: {error}"))?;
    atomic_write(&path, text.as_bytes())
}

/// Importa um ficheiro candidato a mod/tema, classificando-o primeiro.
///
/// Nunca ativa o mod importado. Mods incompatíveis (ex.: Windhawk C++) são
/// rejeitados com a razão concreta.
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
    let source_name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file.txt".to_owned());
    let classification = classify_file_bytes(&source_name, &bytes);
    match classification.class {
        CompatibilityClass::Incompatible => {
            return Err(format!(
                "'{source_name}' não pode ser importado: {}",
                classification.reason
            ));
        }
        CompatibilityClass::Executable => {
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| "conteúdo não é texto UTF-8 válido".to_owned())?;
            let text = text.strip_prefix('\u{feff}').unwrap_or(text);
            let manifest: PaperpcModManifest = serde_json::from_str(text)
                .map_err(|error| format!("manifesto PaperPC inválido: {error}"))?;
            validate_manifest(&manifest)
                .map_err(|error| format!("manifesto PaperPC inválido: {error}"))?;
            let mut state = load(settings_path);
            if state.entries.iter().any(|entry| entry.id == manifest.id) {
                return Err(format!(
                    "já existe um mod/tema importado com o id '{}'",
                    manifest.id
                ));
            }
            let file_name = sanitize_file_name(&source_name, "mod.json");
            let stored_path = copy_into_store(settings_path, &manifest.id, &file_name, &bytes)?;
            let entry = PaperpcModEntry {
                id: manifest.id.clone(),
                name: manifest.name,
                version: manifest.version,
                description: manifest.description,
                kind: "paperpc_mod".to_owned(),
                class: CompatibilityClass::Executable,
                file_name,
                stored_path,
                imported_at: unix_now(),
                summary: capabilities_summary(&manifest.capabilities),
                capabilities: Some(manifest.capabilities),
                associated_mod_id: None,
            };
            state.entries.push(entry.clone());
            if let Err(error) = save(settings_path, &state) {
                let _ = fs::remove_dir_all(mods_root(settings_path).join(&entry.id));
                return Err(error);
            }
            Ok(entry)
        }
        CompatibilityClass::DataOnly => {
            let id = format!("theme-{:016x}", fnv1a(&bytes));
            let mut state = load(settings_path);
            if let Some(existing) = state.entries.iter().find(|entry| entry.id == id) {
                return Ok(existing.clone());
            }
            let file_name = sanitize_file_name(
                &source_name,
                if extension_of(&source_name) == "json" {
                    "mod.json"
                } else {
                    "file.txt"
                },
            );
            let stored_path = copy_into_store(settings_path, &id, &file_name, &bytes)?;
            let stem = source
                .file_stem()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| file_name.clone());
            let entry = PaperpcModEntry {
                id: id.clone(),
                name: stem,
                version: "—".to_owned(),
                description: String::new(),
                kind: "windhawk_theme".to_owned(),
                class: CompatibilityClass::DataOnly,
                file_name,
                stored_path,
                imported_at: unix_now(),
                capabilities: None,
                summary: classification.reason,
                associated_mod_id: None,
            };
            state.entries.push(entry.clone());
            if let Err(error) = save(settings_path, &state) {
                let _ = fs::remove_dir_all(mods_root(settings_path).join(&id));
                return Err(error);
            }
            Ok(entry)
        }
    }
}

/// Associa (ou desassocia) um tema/configuração importado como dados a um mod
/// Windhawk curado. Nunca aplica o ficheiro nem altera o Windhawk.
pub fn set_associated_mod(
    settings_path: &Path,
    entry_id: &str,
    mod_id: Option<&str>,
) -> Result<(), String> {
    let mut state = load(settings_path);
    let entry = state
        .entries
        .iter_mut()
        .find(|entry| entry.id == entry_id)
        .ok_or_else(|| format!("mod/tema não encontrado: '{entry_id}'"))?;
    if entry.class != CompatibilityClass::DataOnly {
        return Err(
            "apenas temas/configurações importados como dados podem ser associados a um mod Windhawk"
                .to_owned(),
        );
    }
    if let Some(mod_id) = mod_id {
        if !crate::windhawk_catalog::curated_mods()
            .iter()
            .any(|entry| entry.id == mod_id)
        {
            return Err(format!(
                "mod Windhawk desconhecido no catálogo verificado: '{mod_id}'"
            ));
        }
    }
    entry.associated_mod_id = mod_id.map(str::to_owned);
    save(settings_path, &state)
}

/// Ativa um mod PaperPC (no máximo um) guardando o snapshot baseline para rollback.
pub fn activate(store: &ConfigStore, settings_path: &Path, id: &str) -> Result<(), String> {
    let mut state = load(settings_path);
    let entry = state
        .entries
        .iter()
        .find(|entry| entry.id == id)
        .cloned()
        .ok_or_else(|| format!("mod não encontrado: '{id}'"))?;
    if entry.class != CompatibilityClass::Executable {
        return Err(match entry.class {
            CompatibilityClass::DataOnly => format!(
                "'{}' é um tema/configuração importado apenas como dados e não pode ser ativado pela PaperPC; aplicá-lo exige o Windhawk e o mod correspondente",
                entry.file_name
            ),
            _ => format!("'{}' não é executável pela PaperPC", entry.file_name),
        });
    }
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
    store
        .apply(&next)
        .map_err(|error| format!("não foi possível aplicar a configuração do mod: {error}"))?;
    state.active_mod = Some(entry.id.clone());
    state.rollback_config = Some(baseline);
    if let Err(error) = save(settings_path, &state) {
        let _ = store.apply(&current);
        return Err(error);
    }
    Ok(())
}

/// Desativa o mod PaperPC ativo restaurando o snapshot baseline.
pub fn deactivate(store: &ConfigStore, settings_path: &Path) -> Result<(), String> {
    let mut state = load(settings_path);
    if state.active_mod.is_none() {
        return Ok(());
    }
    if let Some(rollback) = state.rollback_config.clone() {
        store.apply(&rollback).map_err(|error| {
            format!("não foi possível restaurar a configuração anterior: {error}")
        })?;
    }
    state.active_mod = None;
    state.rollback_config = None;
    save(settings_path, &state)
}

/// Remove um mod/tema importado. Se for o mod ativo, restaura primeiro o baseline.
pub fn remove(store: &ConfigStore, settings_path: &Path, id: &str) -> Result<(), String> {
    let mut state = load(settings_path);
    let Some(position) = state.entries.iter().position(|entry| entry.id == id) else {
        return Err(format!("mod/tema não encontrado: '{id}'"));
    };
    if state.active_mod.as_deref() == Some(id) {
        if let Some(rollback) = state.rollback_config.clone() {
            store.apply(&rollback).map_err(|error| {
                format!("não foi possível restaurar a configuração anterior: {error}")
            })?;
        }
        state.active_mod = None;
        state.rollback_config = None;
    }
    let entry = state.entries.remove(position);
    let expected_dir = mods_root(settings_path).join(&entry.id);
    if entry.stored_path.starts_with(&expected_dir) {
        if entry.class == CompatibilityClass::Executable && expected_dir.is_dir() {
            let _ = fs::remove_dir_all(&expected_dir);
        } else {
            let _ = fs::remove_file(&entry.stored_path);
            let _ = fs::remove_dir(&expected_dir);
        }
    }
    save(settings_path, &state)
}

fn read_limited(entry: &PaperpcModEntry) -> Result<String, String> {
    let metadata = fs::metadata(&entry.stored_path).map_err(|error| {
        format!(
            "não foi possível abrir '{}': {error}",
            entry.stored_path.display()
        )
    })?;
    if metadata.len() > MAX_MOD_FILE_BYTES as u64 {
        return Err(format!(
            "'{}' excede o limite de {MAX_MOD_FILE_BYTES} bytes",
            entry.stored_path.display()
        ));
    }
    let bytes = fs::read(&entry.stored_path).map_err(|error| {
        format!(
            "não foi possível ler '{}': {error}",
            entry.stored_path.display()
        )
    })?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(text
        .strip_prefix('\u{feff}')
        .map(str::to_owned)
        .unwrap_or(text))
}

/// Lê o texto completo de um tema importado (com o limite de tamanho do módulo).
pub fn read_stored_full(entry: &PaperpcModEntry) -> Result<String, String> {
    read_limited(entry)
}

/// Lê o texto de um tema importado para pré-visualização, truncando com `…`.
pub fn read_stored_text(entry: &PaperpcModEntry, max_chars: usize) -> Result<String, String> {
    let text = read_limited(entry)?;
    if text.chars().count() <= max_chars {
        return Ok(text);
    }
    if max_chars == 0 {
        return Ok(String::new());
    }
    let mut truncated: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    truncated.push('…');
    Ok(truncated)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use paperpc_config::{ActiveList, ImageConfig, Theme, WallpaperConfig, WidgetOptionValue};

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

    const MOD_A: &str = r#"{
        "kind": "paperpc-mod",
        "schema_version": 1,
        "id": "mod-a",
        "name": "Mod A",
        "version": "1.0.0",
        "capabilities": {
            "theme": "dark",
            "image": { "fit": "cover" },
            "wallpaper": { "effect": "neon", "fps": 60, "volume": 40 }
        }
    }"#;

    const MOD_B: &str = r#"{
        "kind": "paperpc-mod",
        "schema_version": 1,
        "id": "mod-b",
        "name": "Mod B",
        "version": "1.0.0",
        "capabilities": {
            "theme": "light",
            "image": { "fit": "contain" },
            "wallpaper": { "effect": "frost" }
        }
    }"#;

    const WH_CPP: &str = "// ==WindhawkMod==\n// @id example\n// @name Example\n// ==/WindhawkMod==\nvoid Wh_ModInit() {}\n";

    #[test]
    fn classifies_valid_paperpc_manifest_as_executable() {
        let result = classify_file_bytes("aurora-soft.ppcmod.json", AURORA.as_bytes());
        assert_eq!(result.class, CompatibilityClass::Executable);
        assert_eq!(result.kind, ModFileKind::PaperpcNative);
    }

    #[test]
    fn rejects_invalid_paperpc_manifests_with_concrete_reason() {
        let cases: Vec<(&str, &str)> = vec![
            (
                "unknown field",
                r#"{"kind":"paperpc-mod","schema_version":1,"id":"a","name":"A","version":"1","capabilities":{"theme":"dark"},"extra":true}"#,
            ),
            (
                "invalid effect",
                r#"{"kind":"paperpc-mod","schema_version":1,"id":"a","name":"A","version":"1","capabilities":{"wallpaper":{"effect":"nope"}}}"#,
            ),
            (
                "empty capabilities",
                r#"{"kind":"paperpc-mod","schema_version":1,"id":"a","name":"A","version":"1","capabilities":{}}"#,
            ),
            (
                "empty wallpaper",
                r#"{"kind":"paperpc-mod","schema_version":1,"id":"a","name":"A","version":"1","capabilities":{"wallpaper":{}}}"#,
            ),
            (
                "invalid id",
                r#"{"kind":"paperpc-mod","schema_version":1,"id":"Bad Id","name":"A","version":"1","capabilities":{"theme":"dark"}}"#,
            ),
            (
                "wrong kind",
                r#"{"kind":"other","schema_version":1,"id":"a","name":"A","version":"1","capabilities":{"theme":"dark"}}"#,
            ),
            (
                "wrong schema",
                r#"{"kind":"paperpc-mod","schema_version":2,"id":"a","name":"A","version":"1","capabilities":{"theme":"dark"}}"#,
            ),
            (
                "forbidden field",
                r#"{"kind":"paperpc-mod","schema_version":1,"id":"a","name":"A","version":"1","capabilities":{"widgets":["x"]}}"#,
            ),
        ];
        for (label, source) in cases {
            let result = classify_file_bytes("test.json", source.as_bytes());
            assert_eq!(
                result.class,
                CompatibilityClass::Incompatible,
                "caso {label}: {result:?}"
            );
            assert_eq!(result.kind, ModFileKind::PaperpcNative, "caso {label}");
            assert!(
                result.reason.contains("inválido") || result.reason.contains("inválida"),
                "caso {label}: razão inesperada '{}'",
                result.reason
            );
        }
    }

    #[test]
    fn classifies_windhawk_cpp_mod_as_incompatible() {
        let result = classify_file_bytes("example.wh.cpp", WH_CPP.as_bytes());
        assert_eq!(result.class, CompatibilityClass::Incompatible);
        assert_eq!(result.kind, ModFileKind::WindhawkCppMod);
        let reason = result.reason.to_lowercase();
        assert!(reason.contains("windhawk"));
        assert!(reason.contains("c++"));
        assert!(
            reason.contains("injeção")
                || reason.contains("injecao")
                || reason.contains("injection")
        );
    }

    #[test]
    fn classifies_yaml_and_text_as_data_only() {
        let yaml = "theme: example\naccent: blue\n";
        let result = classify_file_bytes("tema-exemplo.yaml", yaml.as_bytes());
        assert_eq!(result.class, CompatibilityClass::DataOnly);
        assert_eq!(result.kind, ModFileKind::WindhawkThemeData);
        assert!(result.reason.to_lowercase().contains("windhawk"));
        let txt = classify_file_bytes("notes.txt", b"some settings\n");
        assert_eq!(txt.class, CompatibilityClass::DataOnly);
        let plain_json = classify_file_bytes("theme.json", br#"{"theme":{"accent":"blue"}}"#);
        assert_eq!(plain_json.class, CompatibilityClass::DataOnly);
    }

    #[test]
    fn classifies_binary_unknown_and_oversized_as_incompatible() {
        let binary = classify_file_bytes("mod.yaml", &[0, 1, 2, 3]);
        assert_eq!(binary.class, CompatibilityClass::Incompatible);
        assert_eq!(binary.kind, ModFileKind::Unknown);
        let invalid_utf8 = classify_file_bytes("mod.txt", &[0xff, 0xfe, 0xfd]);
        assert_eq!(invalid_utf8.class, CompatibilityClass::Incompatible);
        let unknown = classify_file_bytes("mod.exe", b"hello");
        assert_eq!(unknown.class, CompatibilityClass::Incompatible);
        assert_eq!(unknown.kind, ModFileKind::Unknown);
        let oversized = vec![b'a'; MAX_MOD_FILE_BYTES + 1];
        let big = classify_file_bytes("big.txt", &oversized);
        assert_eq!(big.class, CompatibilityClass::Incompatible);
        assert!(big.reason.contains("grande"));
    }

    #[test]
    fn imports_native_mod_and_rejects_duplicate_id() {
        let dir = TempDir::new("import-native");
        let settings = dir.settings();
        let source = dir.write("aurora-soft.ppcmod.json", AURORA.as_bytes());
        let entry = import_file(&settings, &source).unwrap();
        assert_eq!(entry.id, "aurora-soft");
        assert_eq!(entry.class, CompatibilityClass::Executable);
        assert_eq!(entry.kind, "paperpc_mod");
        assert!(entry.stored_path.is_file());
        assert!(entry.capabilities.is_some());

        let state = load(&settings);
        assert_eq!(state.entries.len(), 1);
        assert!(state.active_mod.is_none(), "importar não pode ativar");

        let duplicate = import_file(&settings, &source).unwrap_err();
        assert!(duplicate.contains("já existe"), "{duplicate}");
        assert_eq!(load(&settings).entries.len(), 1);
    }

    #[test]
    fn imports_yaml_as_data_only_idempotently_and_removes_it() {
        let dir = TempDir::new("import-theme");
        let settings = dir.settings();
        let source = dir.write("tema-exemplo.yaml", b"theme: example\naccent: blue\n");
        let first = import_file(&settings, &source).unwrap();
        assert_eq!(first.class, CompatibilityClass::DataOnly);
        assert_eq!(first.kind, "windhawk_theme");
        assert!(first.id.starts_with("theme-"));
        assert_eq!(first.id.len(), "theme-".len() + 16);
        assert_eq!(first.name, "tema-exemplo");
        assert_eq!(first.version, "—");
        assert!(first.capabilities.is_none());
        assert!(first.stored_path.is_file());

        let second = import_file(&settings, &source).unwrap();
        assert_eq!(second.id, first.id);
        assert_eq!(load(&settings).entries.len(), 1);

        let text = read_stored_text(&first, 6).unwrap();
        assert!(text.ends_with('…'), "esperava truncagem: {text}");
        let full = read_stored_full(&first).unwrap();
        assert!(full.contains("accent: blue"));

        assert!(activate(
            &ConfigStore::new(dir.path.join("active.conf")),
            &settings,
            &first.id
        )
        .is_err());

        let store = ConfigStore::new(dir.path.join("active.conf"));
        let baseline = baseline_config();
        store.apply(&baseline).unwrap();
        let error = activate(&store, &settings, &first.id).unwrap_err();
        assert!(error.contains("dados"), "{error}");

        remove(&store, &settings, &first.id).unwrap();
        assert!(load(&settings).entries.is_empty());
        assert!(!first.stored_path.exists());
    }

    #[test]
    fn rejects_windhawk_cpp_import_with_reason() {
        let dir = TempDir::new("import-cpp");
        let settings = dir.settings();
        let source = dir.write("example.wh.cpp", WH_CPP.as_bytes());
        let error = import_file(&settings, &source).unwrap_err();
        assert!(error.to_lowercase().contains("windhawk"), "{error}");
        assert!(load(&settings).entries.is_empty());
    }

    #[test]
    fn state_save_and_load_roundtrip_and_prunes_missing_files() {
        let dir = TempDir::new("roundtrip");
        let settings = dir.settings();
        let source = dir.write("aurora-soft.ppcmod.json", AURORA.as_bytes());
        let entry = import_file(&settings, &source).unwrap();
        let mut state = load(&settings);
        assert_eq!(state.schema, MODS_SCHEMA);
        state.active_mod = Some(entry.id.clone());
        state.rollback_config = Some(baseline_config());
        save(&settings, &state).unwrap();
        let loaded = load(&settings);
        assert_eq!(loaded, state);

        fs::remove_file(&entry.stored_path).unwrap();
        let pruned = load(&settings);
        assert!(pruned.entries.is_empty());
        assert!(pruned.active_mod.is_none());
        assert!(pruned.rollback_config.is_none());
    }

    fn baseline_config() -> Config {
        Config {
            schema_version: 1,
            theme: Theme {
                mode: ThemeMode::Light,
            },
            image: ImageConfig {
                fit: ImageFit::Contain,
            },
            wallpaper: WallpaperConfig {
                path: Some("C:\\wallpapers\\meu.mp4".to_owned()),
                display: "2".to_owned(),
                placement: WallpaperPlacement::Fit,
                fps: 30,
                quality: WallpaperQuality::High,
                gpu: WallpaperGpu::Integrated,
                sound: true,
                volume: 25,
                effect: "plasma".to_owned(),
                decode: WallpaperDecode::Sync,
                prescale: true,
            },
            widgets: ActiveList {
                enabled: vec!["windows-no-bar-helper".to_owned()],
            },
            widget_options: [(
                "windows-no-bar-helper".to_owned(),
                [(
                    "side".to_owned(),
                    WidgetOptionValue::Text("left".to_owned()),
                )]
                .into_iter()
                .collect(),
            )]
            .into_iter()
            .collect(),
            plugins: ActiveList {
                enabled: vec!["notchtiva".to_owned()],
            },
        }
    }

    #[test]
    fn activates_switches_and_deactivates_preserving_denied_fields() {
        let dir = TempDir::new("activate");
        let settings = dir.settings();
        let store = ConfigStore::new(dir.path.join("active.conf"));
        let baseline = baseline_config();
        store.apply(&baseline).unwrap();

        let source_a = dir.write("mod-a.json", MOD_A.as_bytes());
        let source_b = dir.write("mod-b.json", MOD_B.as_bytes());
        let entry_a = import_file(&settings, &source_a).unwrap();
        let entry_b = import_file(&settings, &source_b).unwrap();

        activate(&store, &settings, &entry_a.id).unwrap();
        let after_a = store.current().unwrap().unwrap();
        assert_eq!(after_a.theme.mode, ThemeMode::Dark);
        assert_eq!(after_a.image.fit, ImageFit::Cover);
        assert_eq!(after_a.wallpaper.effect, "neon");
        assert_eq!(after_a.wallpaper.fps, 60);
        assert_eq!(after_a.wallpaper.volume, 40);
        // Campos negados por omissão mantêm-se intactos.
        assert_eq!(after_a.wallpaper.path, baseline.wallpaper.path);
        assert_eq!(after_a.wallpaper.display, baseline.wallpaper.display);
        assert_eq!(after_a.widgets, baseline.widgets);
        assert_eq!(after_a.plugins, baseline.plugins);
        assert_eq!(after_a.widget_options, baseline.widget_options);
        // Restantes campos de wallpaper não definidos em A mantêm o baseline.
        assert_eq!(after_a.wallpaper.quality, baseline.wallpaper.quality);
        assert_eq!(after_a.wallpaper.placement, baseline.wallpaper.placement);
        let state_a = load(&settings);
        assert_eq!(state_a.active_mod.as_deref(), Some("mod-a"));
        assert_eq!(state_a.rollback_config.as_ref(), Some(&baseline));

        // Trocar para B parte do baseline (não de A): campos não definidos em B
        // voltam ao baseline e nunca há dois mods ativos.
        activate(&store, &settings, &entry_b.id).unwrap();
        let after_b = store.current().unwrap().unwrap();
        assert_eq!(after_b.theme.mode, ThemeMode::Light);
        assert_eq!(after_b.image.fit, ImageFit::Contain);
        assert_eq!(after_b.wallpaper.effect, "frost");
        assert_eq!(after_b.wallpaper.fps, 30);
        assert_eq!(after_b.wallpaper.volume, 25);
        assert_eq!(after_b.wallpaper.path, baseline.wallpaper.path);
        assert_eq!(after_b.widgets, baseline.widgets);
        let state_b = load(&settings);
        assert_eq!(state_b.active_mod.as_deref(), Some("mod-b"));
        assert_eq!(state_b.rollback_config.as_ref(), Some(&baseline));

        deactivate(&store, &settings).unwrap();
        assert_eq!(store.current().unwrap().unwrap(), baseline);
        let state_off = load(&settings);
        assert!(state_off.active_mod.is_none());
        assert!(state_off.rollback_config.is_none());
        // Desativar sem mod ativo é idempotente.
        deactivate(&store, &settings).unwrap();
    }

    #[test]
    fn removing_active_mod_restores_baseline_and_cleans_storage() {
        let dir = TempDir::new("remove-active");
        let settings = dir.settings();
        let store = ConfigStore::new(dir.path.join("active.conf"));
        let baseline = baseline_config();
        store.apply(&baseline).unwrap();
        let source = dir.write("mod-a.json", MOD_A.as_bytes());
        let entry = import_file(&settings, &source).unwrap();
        let storage_dir = entry.stored_path.parent().unwrap().to_path_buf();
        activate(&store, &settings, &entry.id).unwrap();
        assert_ne!(store.current().unwrap().unwrap(), baseline);

        remove(&store, &settings, &entry.id).unwrap();
        assert_eq!(store.current().unwrap().unwrap(), baseline);
        assert!(!entry.stored_path.exists());
        assert!(!storage_dir.exists());
        let state = load(&settings);
        assert!(state.entries.is_empty());
        assert!(state.active_mod.is_none());
        assert!(state.rollback_config.is_none());
    }

    #[test]
    fn activate_reports_missing_mod_and_missing_active_config() {
        let dir = TempDir::new("activate-errors");
        let settings = dir.settings();
        let store = ConfigStore::new(dir.path.join("active.conf"));
        let error = activate(&store, &settings, "nao-existe").unwrap_err();
        assert!(error.contains("não encontrado"), "{error}");

        let source = dir.write("mod-a.json", MOD_A.as_bytes());
        let entry = import_file(&settings, &source).unwrap();
        let error = activate(&store, &settings, &entry.id).unwrap_err();
        assert!(error.contains("configuração ativa"), "{error}");
    }

    #[test]
    fn associates_data_theme_with_curated_windhawk_mod_without_applying() {
        let dir = TempDir::new("associate");
        let settings = dir.settings();
        let source = dir.write(
            "LayerMicaUI.yaml",
            b"theme: |\n  Mica: true\n  Accent: bluish\n",
        );
        let entry = import_file(&settings, &source).unwrap();
        assert_eq!(entry.class, CompatibilityClass::DataOnly);
        assert_eq!(entry.associated_mod_id, None);

        // A associação só aceita mods reais do catálogo curado.
        assert!(set_associated_mod(&settings, &entry.id, Some("nao-existe")).is_err());
        set_associated_mod(&settings, &entry.id, Some("windows-11-taskbar-styler")).unwrap();
        let loaded = load(&settings);
        let stored = loaded
            .entries
            .iter()
            .find(|candidate| candidate.id == entry.id)
            .unwrap();
        assert_eq!(
            stored.associated_mod_id.as_deref(),
            Some("windows-11-taskbar-styler")
        );
        // Continua a ser apenas dados: não existe mod ativo nem rollback.
        assert!(loaded.active_mod.is_none());
        assert!(loaded.rollback_config.is_none());

        set_associated_mod(&settings, &entry.id, None).unwrap();
        let cleared = load(&settings);
        assert_eq!(cleared.entries[0].associated_mod_id, None);

        // Mods executáveis PaperPC não são associáveis a mods Windhawk.
        let executable = dir.write("mod-a.json", MOD_A.as_bytes());
        let native = import_file(&settings, &executable).unwrap();
        assert!(
            set_associated_mod(&settings, &native.id, Some("windows-11-taskbar-styler")).is_err()
        );
    }

    #[test]
    fn sanitizes_file_names() {
        assert_eq!(
            sanitize_file_name("C:\\tmp\\evil\\..\\mod.json", "mod.json"),
            "mod.json"
        );
        assert_eq!(sanitize_file_name("../../x.yaml", "file.txt"), "x.yaml");
        assert_eq!(sanitize_file_name("..", "mod.json"), "mod.json");
        assert_eq!(sanitize_file_name("a\u{0007}b.txt", "file.txt"), "ab.txt");
    }
}
