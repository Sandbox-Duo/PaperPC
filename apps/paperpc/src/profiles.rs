//! Perfis de personalização e exportação/importação `.ppc`.
//!
//! Um **perfil** guarda "tudo o que está em uso": a configuração ativa
//! (`Config`), as definições globais (`AppSettings`) e, se existir, a
//! biblioteca de wallpapers (`WallpaperLibrary`). Cada perfil é uma pasta em
//! `%APPDATA%\PaperPC\profiles\<nome>\` com um `profile.json`; o ficheiro
//! `profiles/index.json` regista qual é o perfil ativo (no máximo um).
//!
//! A **exportação `.ppc`** gera um ZIP com um `manifest.json` e os dados
//! escolhidos (config/widgets/widget_options/plugins/wallpapers/definições).
//! A **importação** lê e valida o manifesto antes de aplicar; a configuração
//! importada é validada por `paperpc_config::validate_config` (as mesmas
//! regras de `ConfigStore::apply`).
//!
//! Nota sobre a proteção por password: fica para uma fase seguinte. A crate
//! `zip` está ligada apenas com a feature `deflate` (sem `aes-crypto`), pelo
//! que o `.ppc` é exportado **sem** encriptação. Não bloqueia a entrega.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Seek, Write};

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use paperpc_config::Config;
use serde::{Deserialize, Serialize};

use crate::app_settings::AppSettings;
use crate::customizations::{self, CustomizationSnapshot};
use crate::paperpc_mods;
use crate::wallpaper_library::WallpaperLibrary;

pub const PROFILE_SCHEMA: u32 = 1;
pub const EXPORT_FORMAT: &str = "paperpc-export";
pub const EXPORT_VERSION: u32 = 1;

const MAX_PROFILE_NAME: usize = 64;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_CONFIG_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SETTINGS_BYTES: u64 = 16 * 1024 * 1024;
const MAX_WALLPAPERS_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 256;

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn default_schema() -> u32 {
    PROFILE_SCHEMA
}

/// Saneia um nome de perfil: remove espaços exteriores e rejeita nomes vazios,
/// `.`/`..`, separadores de caminho, caracteres inválidos do Windows, controlos
/// e nomes reservados. Devolve o nome pronto a usar como pasta.
pub fn sanitize_profile_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("o nome do perfil não pode estar vazio".to_owned());
    }
    if name.len() > MAX_PROFILE_NAME {
        return Err(format!(
            "o nome do perfil excede {MAX_PROFILE_NAME} caracteres"
        ));
    }
    if name == "." || name == ".." {
        return Err("nome de perfil inválido".to_owned());
    }
    if name.contains(['/', '\\']) {
        return Err("o nome do perfil não pode conter separadores".to_owned());
    }
    if name
        .chars()
        .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return Err("o nome do perfil contém caracteres inválidos".to_owned());
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Err("o nome do perfil é reservado pelo sistema".to_owned());
    }
    Ok(name.to_owned())
}

pub fn profiles_root(settings_path: &Path) -> PathBuf {
    settings_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("profiles")
}

pub fn index_path(settings_path: &Path) -> PathBuf {
    profiles_root(settings_path).join("index.json")
}

pub fn profile_dir(settings_path: &Path, name: &str) -> Result<PathBuf, String> {
    sanitize_profile_name(name)?;
    Ok(profiles_root(settings_path).join(name))
}

fn profile_file(settings_path: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(profile_dir(settings_path, name)?.join("profile.json"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProfileIndex {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default)]
    active: Option<String>,
}

impl Default for ProfileIndex {
    fn default() -> Self {
        Self {
            schema: PROFILE_SCHEMA,
            active: None,
        }
    }
}

/// Alterações Lua guardadas num perfil: personalizações de plugins/widgets
/// (`customizations/`) e scripts/config.lua dos mods (`mods/`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileLua {
    #[serde(default)]
    pub customizations: Option<CustomizationSnapshot>,
    #[serde(default)]
    pub mod_scripts: BTreeMap<String, BTreeMap<String, String>>,
}

impl ProfileLua {
    /// Recolhe o estado Lua atual da aplicação.
    pub fn capture(settings_path: &Path) -> Self {
        let snapshot = customizations::snapshot(settings_path);
        let mod_scripts = paperpc_mods::snapshot_lua_scripts(settings_path);
        Self {
            customizations: (!snapshot.is_empty()).then_some(snapshot),
            mod_scripts,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.customizations
            .as_ref()
            .is_none_or(CustomizationSnapshot::is_empty)
            && self.mod_scripts.is_empty()
    }

    /// Restaura os ficheiros Lua e as escolhas equipadas.
    pub fn restore(&self, settings_path: &Path) -> Result<(), String> {
        if let Some(snapshot) = &self.customizations {
            customizations::restore_snapshot(settings_path, snapshot)?;
        }
        paperpc_mods::restore_lua_scripts(settings_path, &self.mod_scripts)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileMods {
    #[serde(default)]
    pub active_builtin_theme: Option<String>,
    #[serde(default)]
    pub active_mod: Option<String>,
    #[serde(default)]
    pub lua: Option<ProfileLua>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProfileFile {
    #[serde(default = "default_schema")]
    schema: u32,
    name: String,
    #[serde(default)]
    created_at: u64,
    #[serde(default)]
    config: Option<Config>,
    settings: AppSettings,
    #[serde(default)]
    wallpaper_library: Option<WallpaperLibrary>,
    #[serde(default)]
    mods: Option<ProfileMods>,
}

fn load_index(settings_path: &Path) -> ProfileIndex {
    let mut index: ProfileIndex = fs::read_to_string(index_path(settings_path))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    index.schema = PROFILE_SCHEMA;
    index.active = index
        .active
        .and_then(|name| sanitize_profile_name(&name).ok());
    index
}

fn save_index(settings_path: &Path, index: &ProfileIndex) -> Result<(), String> {
    let path = index_path(settings_path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("não foi possível criar '{}': {error}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(index)
        .map_err(|error| format!("não foi possível serializar o índice de perfis: {error}"))?;
    atomic_write(&path, text.as_bytes())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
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

/// Os dados que um perfil guarda, tal como são recolhidos da aplicação.
#[derive(Debug, Clone)]
pub struct ProfileData {
    pub config: Option<Config>,
    pub settings: AppSettings,
    pub wallpaper_library: Option<WallpaperLibrary>,
    pub mods: Option<ProfileMods>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSummary {
    pub name: String,
    pub active: bool,
}

/// Nome do perfil ativo, se existir.
pub fn active_name(settings_path: &Path) -> Option<String> {
    load_index(settings_path).active
}

/// Remove o perfil ativo (desativa o perfil sem apagar ficheiros nem config).
pub fn clear_active(settings_path: &Path) -> Result<(), String> {
    let mut index = load_index(settings_path);
    index.active = None;
    save_index(settings_path, &index)
}

/// True se o perfil tem mods/tema nativo para aplicar (exige elevação).
pub fn uses_mods(data: &ProfileData) -> bool {
    data.mods
        .as_ref()
        .is_some_and(|mods| mods.active_builtin_theme.is_some() || mods.active_mod.is_some())
}

/// Lista os perfis existentes (por nome, ordenados), marcando o ativo.
pub fn list(settings_path: &Path) -> Vec<ProfileSummary> {
    let root = profiles_root(settings_path);
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let active = load_index(settings_path).active;
    let mut profiles: Vec<ProfileSummary> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_owned();
            if sanitize_profile_name(&name).is_err() {
                return None;
            }
            if !entry.path().join("profile.json").is_file() {
                return None;
            }
            Some(ProfileSummary {
                name: name.clone(),
                active: active.as_deref() == Some(name.as_str()),
            })
        })
        .collect();
    profiles.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    profiles
}

/// Cria (ou substitui) um perfil a partir do estado atual.
pub fn create(settings_path: &Path, name: &str, data: &ProfileData) -> Result<(), String> {
    let name = sanitize_profile_name(name)?;
    if let Some(config) = &data.config {
        paperpc_config::validate_config(config)
            .map_err(|error| format!("configuração inválida para o perfil: {error}"))?;
    }
    let file = ProfileFile {
        schema: PROFILE_SCHEMA,
        name: name.clone(),
        created_at: now_unix(),
        config: data.config.clone(),
        settings: data.settings.clone(),
        wallpaper_library: data.wallpaper_library.clone(),
        mods: data.mods.clone(),
    };
    let path = profile_file(settings_path, &name)?;
    let text = serde_json::to_string_pretty(&file)
        .map_err(|error| format!("não foi possível serializar o perfil: {error}"))?;
    atomic_write(&path, text.as_bytes())
}

/// Carrega os dados de um perfil existente.
pub fn load(settings_path: &Path, name: &str) -> Result<ProfileData, String> {
    let name = sanitize_profile_name(name)?;
    let path = profile_file(settings_path, &name)?;
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
    let file: ProfileFile = serde_json::from_str(&text)
        .map_err(|error| format!("perfil inválido '{}': {error}", path.display()))?;
    if let Some(config) = &file.config {
        paperpc_config::validate_config(config)
            .map_err(|error| format!("configuração inválida no perfil '{name}': {error}"))?;
    }
    Ok(ProfileData {
        config: file.config,
        settings: file.settings.sanitized(),
        wallpaper_library: file.wallpaper_library,
        mods: file.mods,
    })
}

/// Marca um perfil como ativo. Não aplica nada; a UI aplica depois.
pub fn set_active(settings_path: &Path, name: &str) -> Result<(), String> {
    let name = sanitize_profile_name(name)?;
    if !profile_file(settings_path, &name)?.is_file() {
        return Err(format!("perfil inexistente: '{name}'"));
    }
    let mut index = load_index(settings_path);
    index.active = Some(name);
    save_index(settings_path, &index)
}

/// Apaga um perfil (pasta inteira). Devolve `true` se era o perfil ativo.
pub fn remove(settings_path: &Path, name: &str) -> Result<bool, String> {
    let name = sanitize_profile_name(name)?;
    let dir = profile_dir(settings_path, &name)?;
    let was_active = load_index(settings_path).active.as_deref() == Some(name.as_str());
    if dir.is_dir() {
        fs::remove_dir_all(&dir)
            .map_err(|error| format!("não foi possível remover '{}': {error}", dir.display()))?;
    }
    if was_active {
        let mut index = load_index(settings_path);
        index.active = None;
        save_index(settings_path, &index)?;
    }
    Ok(was_active)
}

// ---------------------------------------------------------------------------
// Exportação / importação `.ppc`
// ---------------------------------------------------------------------------

/// O que incluir numa exportação `.ppc`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportSelection {
    pub widgets: bool,
    pub widget_options: bool,
    pub plugins: bool,
    pub wallpapers: bool,
    pub settings: bool,
}

impl ExportSelection {
    pub fn includes_config(&self) -> bool {
        self.widgets || self.widget_options || self.plugins
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    includes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Os dados lidos e validados de um ficheiro `.ppc`.
#[derive(Debug, Clone)]
pub struct PpcArchive {
    pub includes: Vec<String>,
    pub config: Option<Config>,
    pub settings: Option<AppSettings>,
    pub wallpaper_library: Option<WallpaperLibrary>,
    pub mods: Option<ProfileMods>,
    pub embedded_files: Vec<EmbeddedFile>,
}

impl PpcArchive {
    pub fn summary(&self) -> String {
        if self.includes.is_empty() {
            return "(vazio)".to_owned();
        }
        let mut text = self.includes.join(", ");
        if !self.embedded_files.is_empty() {
            text.push_str(&format!(" + {} ficheiro(s)", self.embedded_files.len()));
        }
        text
    }
}

fn empty_config(config: Config, selection: &ExportSelection) -> Config {
    let mut config = config;
    if !selection.widgets {
        config.widgets.enabled.clear();
    }
    if !selection.plugins {
        config.plugins.enabled.clear();
    }
    if !selection.widget_options {
        config.widget_options.clear();
    }
    config
}

/// Limite acima do qual a UI pergunta se deve enviar o `.ppc` para o Gofile.
pub const GOFILE_HEAVY_THRESHOLD_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportProtection {
    None,
    Obfuscate,
    Encrypt,
}

impl ExportProtection {
    pub fn label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::None, false) => "Sem proteção",
            (Self::None, true) => "No protection",
            (Self::Obfuscate, false) => "Ofuscação (XOR)",
            (Self::Obfuscate, true) => "Obfuscation (XOR)",
            (Self::Encrypt, false) => "Criptografia (ChaCha20 + password)",
            (Self::Encrypt, true) => "Encryption (ChaCha20 + password)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub protection: ExportProtection,
    pub password: String,
    pub include_all_files: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            protection: ExportProtection::None,
            password: String::new(),
            include_all_files: false,
        }
    }
}

fn archive_options() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default()
}

fn add_zip_file(
    zip: &mut zip::ZipWriter<&mut Cursor<Vec<u8>>>,
    name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    zip.start_file(name, archive_options())
        .map_err(|error| format!("não foi possível adicionar '{name}': {error}"))?;
    zip.write_all(bytes)
        .map_err(|error| format!("não foi possível escrever '{name}': {error}"))
}

fn add_directory_embedded(
    zip: &mut zip::ZipWriter<&mut Cursor<Vec<u8>>>,
    dir: &Path,
    prefix: &str,
    count: &mut usize,
) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|error| format!("não foi possível ler '{}': {error}", dir.display()))?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if *count >= 5000 {
            return Err("demasiados ficheiros para incluir no .ppc (máximo 5000)".to_owned());
        }
        let relative = path
            .strip_prefix(dir)
            .map_err(|error| format!("caminho inválido: {error}"))?;
        let relative_text = relative.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            add_directory_embedded(zip, &path, &format!("{prefix}/{relative_text}"), count)?;
        } else if path.is_file() {
            let name = format!("{prefix}/{relative_text}");
            let bytes = fs::read(&path)
                .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
            add_zip_file(zip, &name, &bytes)?;
            *count += 1;
        }
    }
    Ok(())
}

fn add_wallpaper_files(
    zip: &mut zip::ZipWriter<&mut Cursor<Vec<u8>>>,
    library: &WallpaperLibrary,
    count: &mut usize,
) -> Result<(), String> {
    for entry in &library.entries {
        let id = sanitize_profile_name(&entry.id).unwrap_or_else(|_| "wallpaper".to_owned());
        if entry.render_path.is_file() {
            let file_name = entry
                .render_path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("media.bin");
            let bytes = fs::read(&entry.render_path).map_err(|error| {
                format!(
                    "não foi possível ler wallpaper '{}': {error}",
                    entry.render_path.display()
                )
            })?;
            add_zip_file(
                zip,
                &format!("files/wallpapers/{id}/render/{file_name}"),
                &bytes,
            )?;
            *count += 1;
        }
        if let Some(preview) = &entry.preview_path {
            if preview.is_file() {
                let file_name = preview
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("preview.bin");
                let bytes = fs::read(preview).map_err(|error| {
                    format!(
                        "não foi possível ler preview '{}': {error}",
                        preview.display()
                    )
                })?;
                add_zip_file(
                    zip,
                    &format!("files/wallpapers/{id}/preview/{file_name}"),
                    &bytes,
                )?;
                *count += 1;
            }
        }
    }
    Ok(())
}

/// Gera um `.ppc` com as secções escolhidas (compatibilidade com a API antiga).
pub fn export_ppc(
    path: &Path,
    selection: &ExportSelection,
    config: Option<&Config>,
    settings: &AppSettings,
    library: Option<&WallpaperLibrary>,
) -> Result<Vec<String>, String> {
    export_ppc_with_options(
        path,
        selection,
        config,
        settings,
        library,
        None,
        None,
        &ExportOptions::default(),
    )
}

/// Gera um `.ppc` com seleção, ficheiros embutidos e proteção (ofuscação ou
/// criptografia opcional com password).
pub fn export_ppc_with_options(
    path: &Path,
    selection: &ExportSelection,
    config: Option<&Config>,
    settings: &AppSettings,
    library: Option<&WallpaperLibrary>,
    mods: Option<&ProfileMods>,
    settings_path: Option<&Path>,
    options: &ExportOptions,
) -> Result<Vec<String>, String> {
    if options.protection == ExportProtection::Encrypt && options.password.is_empty() {
        return Err(
            "a criptografia exige uma password; escolhe 'Sem proteção' ou define uma password"
                .to_owned(),
        );
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("não foi possível criar '{}': {error}", parent.display()))?;
    }
    let mut includes = Vec::new();
    let prepared_config = if selection.includes_config() {
        let config =
            config.ok_or_else(|| "não existe configuração ativa para exportar".to_owned())?;
        paperpc_config::validate_config(config)
            .map_err(|error| format!("configuração inválida para exportar: {error}"))?;
        includes.push("config".to_owned());
        Some(empty_config(config.clone(), selection))
    } else {
        None
    };
    if selection.settings {
        includes.push("settings".to_owned());
    }
    if selection.wallpapers && library.is_some() {
        includes.push("wallpapers".to_owned());
    }
    if mods.is_some() {
        includes.push("mods".to_owned());
    }

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut cursor);
        let manifest = Manifest {
            format: EXPORT_FORMAT.to_owned(),
            version: EXPORT_VERSION,
            includes: includes.clone(),
        };
        let manifest_text = serde_json::to_vec_pretty(&manifest)
            .map_err(|error| format!("não foi possível serializar o manifesto: {error}"))?;
        add_zip_file(&mut zip, "manifest.json", &manifest_text)?;

        if let Some(config) = &prepared_config {
            let text = serde_json::to_vec_pretty(config)
                .map_err(|error| format!("não foi possível serializar a configuração: {error}"))?;
            add_zip_file(&mut zip, "config.json", &text)?;
        }
        if selection.settings {
            let text = serde_json::to_vec_pretty(settings)
                .map_err(|error| format!("não foi possível serializar as definições: {error}"))?;
            add_zip_file(&mut zip, "settings.json", &text)?;
        }
        if selection.wallpapers {
            if let Some(library) = library {
                let text = serde_json::to_vec_pretty(library).map_err(|error| {
                    format!("não foi possível serializar a biblioteca: {error}")
                })?;
                add_zip_file(&mut zip, "wallpapers.json", &text)?;
            }
        }
        if let Some(mods) = mods {
            let text = serde_json::to_vec_pretty(mods)
                .map_err(|error| format!("não foi possível serializar os mods: {error}"))?;
            add_zip_file(&mut zip, "mods.json", &text)?;
        }

        let mut embedded_count = 0usize;
        if options.include_all_files {
            if let Some(settings_path) = settings_path {
                let root = settings_path.parent().unwrap_or_else(|| Path::new("."));
                for sub in ["customizations", "mods"] {
                    add_directory_embedded(
                        &mut zip,
                        &root.join(sub),
                        &format!("files/appdata/{sub}"),
                        &mut embedded_count,
                    )?;
                }
            }
            if selection.wallpapers {
                if let Some(library) = library {
                    add_wallpaper_files(&mut zip, library, &mut embedded_count)?;
                }
            }
        }
        zip.finish()
            .map_err(|error| format!("não foi possível finalizar o ZIP: {error}"))?;
    }
    let zip_bytes = cursor.into_inner();
    let output = protect_archive(&zip_bytes, options)?;
    fs::write(path, output)
        .map_err(|error| format!("não foi possível escrever '{}': {error}", path.display()))?;
    Ok(includes)
}

fn random_bytes(length: usize) -> Vec<u8> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0x1234_5678);
    let mut state = nanos ^ ((std::process::id() as u64) << 32) ^ (&nanos as *const u64 as u64);
    let mut out = Vec::with_capacity(length);
    while out.len() < length {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        out.extend_from_slice(&z.to_le_bytes());
    }
    out.truncate(length);
    out
}

fn derive_key(password: &str, salt: &[u8; 16]) -> [u8; 32] {
    let mut data = Vec::with_capacity(password.len() + salt.len());
    data.extend_from_slice(password.as_bytes());
    data.extend_from_slice(salt);
    let mut hash = Sha256::digest(&data);
    for _ in 0..4095 {
        let mut next = Vec::with_capacity(64 + password.len() + salt.len());
        next.extend_from_slice(&hash);
        next.extend_from_slice(password.as_bytes());
        next.extend_from_slice(salt);
        hash = Sha256::digest(&next);
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&hash);
    key
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        let digest = Sha256::digest(key);
        block[..digest.len()].copy_from_slice(&digest);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    for byte in &block {
        inner.update([byte ^ 0x36]);
    }
    inner.update(data);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    for byte in &block {
        outer.update([byte ^ 0x5c]);
    }
    outer.update(inner_hash);
    let result = outer.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&result);
    out
}

fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut state = [0u32; 16];
    state[0] = 0x6170_7865;
    state[1] = 0x3320_646e;
    state[2] = 0x7962_2d32;
    state[3] = 0x6b20_6574;
    for i in 0..8 {
        state[4 + i] =
            u32::from_le_bytes([key[i * 4], key[i * 4 + 1], key[i * 4 + 2], key[i * 4 + 3]]);
    }
    state[12] = counter;
    for i in 0..3 {
        state[13 + i] = u32::from_le_bytes([
            nonce[i * 4],
            nonce[i * 4 + 1],
            nonce[i * 4 + 2],
            nonce[i * 4 + 3],
        ]);
    }
    let initial = state;
    fn qr(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
        state[a] = state[a].wrapping_add(state[b]);
        state[d] ^= state[a];
        state[d] = state[d].rotate_left(16);
        state[c] = state[c].wrapping_add(state[d]);
        state[b] ^= state[c];
        state[b] = state[b].rotate_left(12);
        state[a] = state[a].wrapping_add(state[b]);
        state[d] ^= state[a];
        state[d] = state[d].rotate_left(8);
        state[c] = state[c].wrapping_add(state[d]);
        state[b] ^= state[c];
        state[b] = state[b].rotate_left(7);
    }
    for _ in 0..10 {
        qr(&mut state, 0, 4, 8, 12);
        qr(&mut state, 1, 5, 9, 13);
        qr(&mut state, 2, 6, 10, 14);
        qr(&mut state, 3, 7, 11, 15);
        qr(&mut state, 0, 5, 10, 15);
        qr(&mut state, 1, 6, 11, 12);
        qr(&mut state, 2, 7, 8, 13);
        qr(&mut state, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        let word = state[i].wrapping_add(initial[i]);
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

fn chacha20_xor(key: &[u8; 32], nonce: &[u8; 12], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (index, chunk) in data.chunks(64).enumerate() {
        let block = chacha20_block(key, (index as u32).wrapping_add(1), nonce);
        for (byte, mask) in chunk.iter().zip(block.iter()) {
            out.push(byte ^ mask);
        }
    }
    out
}

fn xor_repeat(data: &[u8], key: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    data.iter()
        .enumerate()
        .map(|(index, byte)| byte ^ key[index % key.len()])
        .collect()
}

const PPC_PROTECT_MAGIC: &[u8; 4] = b"PPC2";
const PPC_METHOD_OBFUSCATE: u8 = 1;
const PPC_METHOD_ENCRYPT: u8 = 2;
const PPC_HEADER_LEN: usize = 4 + 1 + 16 + 12;

fn protect_archive(zip_bytes: &[u8], options: &ExportOptions) -> Result<Vec<u8>, String> {
    if options.protection == ExportProtection::None {
        return Ok(zip_bytes.to_vec());
    }
    let salt_vec = random_bytes(16);
    let nonce_vec = random_bytes(12);
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&salt_vec);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&nonce_vec);
    let mut out = Vec::with_capacity(PPC_HEADER_LEN + zip_bytes.len() + 32);
    out.extend_from_slice(PPC_PROTECT_MAGIC);
    match options.protection {
        ExportProtection::Obfuscate => {
            out.push(PPC_METHOD_OBFUSCATE);
            out.extend_from_slice(&salt);
            out.extend_from_slice(&nonce);
            let key: &[u8] = if options.password.is_empty() {
                b"PaperPC"
            } else {
                options.password.as_bytes()
            };
            out.extend_from_slice(&xor_repeat(zip_bytes, key));
        }
        ExportProtection::Encrypt => {
            if options.password.is_empty() {
                return Err("password obrigatória para criptografia".to_owned());
            }
            out.push(PPC_METHOD_ENCRYPT);
            out.extend_from_slice(&salt);
            out.extend_from_slice(&nonce);
            let key = derive_key(&options.password, &salt);
            let cipher = chacha20_xor(&key, &nonce, zip_bytes);
            out.extend_from_slice(&cipher);
            let mac_key = Sha256::digest([key.as_slice(), b"mac"].concat());
            let tag = hmac_sha256(&mac_key, &out);
            out.extend_from_slice(&tag);
        }
        ExportProtection::None => unreachable!(),
    }
    Ok(out)
}

fn unprotect_archive(bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    if bytes.starts_with(b"PK") {
        return Ok(bytes.to_vec());
    }
    if bytes.len() < PPC_HEADER_LEN || !bytes.starts_with(PPC_PROTECT_MAGIC) {
        return Err("ficheiro .ppc não reconhecido ou corrompido".to_owned());
    }
    let method = bytes[4];
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&bytes[5..21]);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&bytes[21..33]);
    let payload = &bytes[PPC_HEADER_LEN..];
    match method {
        PPC_METHOD_OBFUSCATE => {
            let key: &[u8] = if password.is_empty() {
                b"PaperPC"
            } else {
                password.as_bytes()
            };
            let decoded = xor_repeat(payload, key);
            if !decoded.starts_with(b"PK") {
                return Err("ofuscação inválida ou password incorreta".to_owned());
            }
            Ok(decoded)
        }
        PPC_METHOD_ENCRYPT => {
            if password.is_empty() {
                return Err("este .ppc está protegido por password".to_owned());
            }
            if payload.len() < 32 {
                return Err("ficheiro .ppc criptografado truncado".to_owned());
            }
            let (cipher, tag) = payload.split_at(payload.len() - 32);
            let key = derive_key(password, &salt);
            let mac_key = Sha256::digest([key.as_slice(), b"mac"].concat());
            let header_and_cipher = &bytes[..bytes.len() - 32];
            let expected = hmac_sha256(&mac_key, header_and_cipher);
            if expected.as_slice() != tag {
                return Err("password incorreta ou ficheiro .ppc corrompido".to_owned());
            }
            let decoded = chacha20_xor(&key, &nonce, cipher);
            if !decoded.starts_with(b"PK") {
                return Err("conteúdo .ppc inválido".to_owned());
            }
            Ok(decoded)
        }
        other => Err(format!("método de proteção desconhecido ({other})")),
    }
}

fn read_entry_limited<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    max_bytes: u64,
) -> Result<Option<Vec<u8>>, String> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(format!("entrada '{name}' inválida: {error}")),
    };
    if entry.size() > max_bytes {
        return Err(format!("entrada '{name}' excede o tamanho máximo"));
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| format!("não foi possível ler '{name}': {error}"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("entrada '{name}' excede o tamanho máximo"));
    }
    Ok(Some(bytes))
}

/// Lê e valida um `.ppc` sem password (sem proteção ou ofuscação sem password).
pub fn read_ppc(path: &Path) -> Result<PpcArchive, String> {
    read_ppc_with_password(path, "")
}

/// Lê e valida um `.ppc`, desprotegendo com a password indicada quando necessário.
pub fn read_ppc_with_password(path: &Path, password: &str) -> Result<PpcArchive, String> {
    let bytes = fs::read(path)
        .map_err(|error| format!("não foi possível abrir '{}': {error}", path.display()))?;
    let zip_bytes = unprotect_archive(&bytes, password)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
    if archive.len() > MAX_ZIP_ENTRIES + 5000 {
        return Err("ZIP com demasiadas entradas".to_owned());
    }

    let manifest_bytes = read_entry_limited(&mut archive, "manifest.json", MAX_MANIFEST_BYTES)?
        .ok_or_else(|| "manifest.json em falta no ficheiro .ppc".to_owned())?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|error| format!("manifesto inválido: {error}"))?;
    if manifest.format != EXPORT_FORMAT {
        return Err(format!(
            "formato '{}' não reconhecido (esperado '{EXPORT_FORMAT}')",
            manifest.format
        ));
    }
    if manifest.version != EXPORT_VERSION {
        return Err(format!(
            "versão {} do formato não suportada (esperado {EXPORT_VERSION})",
            manifest.version
        ));
    }

    let mut config = None;
    let mut settings = None;
    let mut wallpaper_library = None;
    let mut mods = None;

    if let Some(bytes) = read_entry_limited(&mut archive, "config.json", MAX_CONFIG_BYTES)? {
        let parsed: Config = serde_json::from_slice(&bytes)
            .map_err(|error| format!("config.json inválido: {error}"))?;
        paperpc_config::validate_config(&parsed)
            .map_err(|error| format!("config.json inválido: {error}"))?;
        config = Some(parsed);
    }
    if let Some(bytes) = read_entry_limited(&mut archive, "settings.json", MAX_SETTINGS_BYTES)? {
        let parsed: AppSettings = serde_json::from_slice(&bytes)
            .map_err(|error| format!("settings.json inválido: {error}"))?;
        settings = Some(parsed.sanitized());
    }
    if let Some(bytes) = read_entry_limited(&mut archive, "wallpapers.json", MAX_WALLPAPERS_BYTES)?
    {
        let parsed: WallpaperLibrary = serde_json::from_slice(&bytes)
            .map_err(|error| format!("wallpapers.json inválido: {error}"))?;
        wallpaper_library = Some(parsed);
    }
    if let Some(bytes) = read_entry_limited(&mut archive, "mods.json", MAX_SETTINGS_BYTES)? {
        let parsed: ProfileMods = serde_json::from_slice(&bytes)
            .map_err(|error| format!("mods.json inválido: {error}"))?;
        mods = Some(parsed);
    }

    let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    let mut embedded_files = Vec::new();
    let mut total = 0u64;
    for name in names {
        if !name.starts_with("files/") {
            continue;
        }
        if name.contains("..") || name.contains('\\') {
            return Err(format!("caminho embutido inválido: '{name}'"));
        }
        let remaining = MAX_WALLPAPERS_BYTES.saturating_sub(total);
        let Some(bytes) = read_entry_limited(&mut archive, &name, remaining)? else {
            continue;
        };
        total += bytes.len() as u64;
        embedded_files.push(EmbeddedFile { path: name, bytes });
    }

    let mut includes = manifest.includes;
    if !embedded_files.is_empty() && !includes.iter().any(|item| item == "files") {
        includes.push("files".to_owned());
    }
    if mods.is_some() && !includes.iter().any(|item| item == "mods") {
        includes.push("mods".to_owned());
    }

    Ok(PpcArchive {
        includes,
        config,
        settings,
        wallpaper_library,
        mods,
        embedded_files,
    })
}

fn local_imports_root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("PaperPC")
        .join("library")
        .join("imports")
}

/// Extrai os ficheiros embutidos de um `.ppc` para as pastas da aplicação e
/// atualiza os caminhos da biblioteca de wallpapers se aplicável.
pub fn restore_embedded_files(
    settings_path: &Path,
    files: &[EmbeddedFile],
    library: Option<&mut WallpaperLibrary>,
) -> Result<usize, String> {
    let appdata_root = settings_path.parent().unwrap_or_else(|| Path::new("."));
    let imports_root = local_imports_root();
    let mut restored = 0usize;
    for file in files {
        if file.path.contains("..") || file.path.contains('\\') {
            return Err(format!("caminho embutido inválido: '{}'", file.path));
        }
        let target = if let Some(relative) = file.path.strip_prefix("files/appdata/") {
            appdata_root.join(relative)
        } else if let Some(relative) = file.path.strip_prefix("files/wallpapers/") {
            imports_root.join(relative)
        } else {
            continue;
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                format!("não foi possível criar '{}': {error}", parent.display())
            })?;
        }
        fs::write(&target, &file.bytes).map_err(|error| {
            format!("não foi possível restaurar '{}': {error}", target.display())
        })?;
        restored += 1;
    }
    if let Some(library) = library {
        for entry in &mut library.entries {
            let base = imports_root.join(&entry.id);
            let render_dir = base.join("render");
            if let Ok(entries) = fs::read_dir(&render_dir) {
                if let Some(path) = entries
                    .flatten()
                    .map(|entry| entry.path())
                    .find(|p| p.is_file())
                {
                    entry.render_path = path;
                }
            }
            let preview_dir = base.join("preview");
            if let Ok(entries) = fs::read_dir(&preview_dir) {
                if let Some(path) = entries
                    .flatten()
                    .map(|entry| entry.path())
                    .find(|p| p.is_file())
                {
                    entry.preview_path = Some(path);
                }
            }
        }
    }
    Ok(restored)
}

/// Envia o `.ppc` para a API pública do Gofile (o ficheiro é apagado após 24h)
/// e devolve o link de download.
pub fn upload_to_gofile(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
    if bytes.len() > 512 * 1024 * 1024 {
        return Err("ficheiro demasiado grande para o Gofile (máximo 512 MiB)".to_owned());
    }
    let servers = paperpc_platform_windows::net::https_request(
        "GET",
        "https://api.gofile.io/servers",
        None,
        None,
        30_000,
    )?;
    let parsed: serde_json::Value = serde_json::from_str(&servers)
        .map_err(|error| format!("resposta do Gofile inválida: {error}"))?;
    let server = parsed
        .pointer("/data/servers/0/name")
        .and_then(|value| value.as_str())
        .ok_or_else(|| {
            format!(
                "Gofile não devolveu servidor: {}",
                servers.chars().take(200).collect::<String>()
            )
        })?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("paperpc-profile.ppc");
    // O Gofile exige token (conta convidado gratuita); se não for possível
    // obter, tenta o upload público sem Authorization.
    let token = paperpc_platform_windows::net::https_request(
        "POST",
        "https://api.gofile.io/accounts",
        None,
        None,
        20_000,
    )
    .ok()
    .and_then(|text| {
        serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| {
                value
                    .pointer("/data/token")
                    .and_then(|token| token.as_str())
                    .map(str::to_owned)
            })
    });
    let auth_header = token
        .as_ref()
        .map(|token| format!("Authorization: Bearer {token}\r\n"));
    let url = format!("https://{server}.gofile.io/contents/uploadfile");
    let response = paperpc_platform_windows::net::https_upload_file(
        &url,
        "file",
        file_name,
        &bytes,
        auth_header.as_deref(),
        120_000,
    )?;
    let parsed: serde_json::Value = serde_json::from_str(&response)
        .map_err(|error| format!("resposta do upload Gofile inválida: {error}"))?;
    let link = parsed
        .pointer("/data/downloadPage")
        .and_then(|value| value.as_str())
        .or_else(|| {
            parsed
                .pointer("/data/downloadPageUrl")
                .and_then(|value| value.as_str())
        });
    match link {
        Some(link) => Ok(link.to_owned()),
        None => Err(format!(
            "Gofile não devolveu link: {}",
            response.chars().take(300).collect::<String>()
        )),
    }
}

/// Caminho por omissão para exportar um `.ppc` na pasta Transferências.
pub fn default_export_path(name: &str) -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let stem = sanitize_profile_name(name).unwrap_or_else(|_| "paperpc-profile".to_owned());
    base.join("Downloads").join(format!("{stem}.ppc"))
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_settings_path(label: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "paperpc-profiles-{label}-{}-{stamp}",
            std::process::id()
        ))
    }

    fn minimal_config() -> Config {
        paperpc_config::validate_lua(r#"return { schema_version = 1, theme = { mode = "dark" } }"#)
            .expect("configuração mínima válida")
    }

    fn sample_data() -> ProfileData {
        ProfileData {
            config: Some(minimal_config()),
            settings: AppSettings::default(),
            wallpaper_library: Some(WallpaperLibrary::default()),
            mods: Some(ProfileMods {
                active_builtin_theme: Some("FluentGlass".to_owned()),
                active_mod: None,
                lua: None,
            }),
        }
    }

    #[test]
    fn active_profile_can_be_read_cleared_and_reports_mods() {
        let settings = temp_settings_path("active-mods").join("settings.json");
        let data = sample_data();
        assert!(uses_mods(&data));
        create(&settings, "tste", &data).unwrap();
        assert_eq!(active_name(&settings), None);
        set_active(&settings, "tste").unwrap();
        assert_eq!(active_name(&settings).as_deref(), Some("tste"));
        clear_active(&settings).unwrap();
        assert_eq!(active_name(&settings), None);
        let no_mods = ProfileData {
            config: None,
            settings: AppSettings::default(),
            wallpaper_library: None,
            mods: Some(ProfileMods::default()),
        };
        assert!(!uses_mods(&no_mods));
        let _ = fs::remove_dir_all(settings.parent().unwrap());
    }

    #[test]
    fn sanitizes_profile_names() {
        assert_eq!(
            sanitize_profile_name("  Meu Perfil  ").unwrap(),
            "Meu Perfil"
        );
        assert_eq!(sanitize_profile_name("trabalho").unwrap(), "trabalho");
        for bad in [
            "", "..", ".", "a/b", "a\\b", "a:b", "a?b", "a*b", "CON", "lpt1",
        ] {
            assert!(
                sanitize_profile_name(bad).is_err(),
                "'{bad}' devia ser rejeitado"
            );
        }
        let long = "x".repeat(65);
        assert!(sanitize_profile_name(&long).is_err());
    }

    #[test]
    fn creates_lists_activates_and_removes_profiles() {
        let settings = temp_settings_path("crud").join("settings.json");
        create(&settings, "Casa", &sample_data()).unwrap();
        create(&settings, "Trabalho", &sample_data()).unwrap();

        let summaries = list(&settings);
        assert_eq!(summaries.len(), 2);
        assert!(summaries.iter().all(|s| !s.active));

        set_active(&settings, "Casa").unwrap();
        assert!(list(&settings).iter().any(|s| s.name == "Casa" && s.active));

        let loaded = load(&settings, "Casa").unwrap();
        assert_eq!(loaded.config, Some(minimal_config()));
        assert_eq!(loaded.settings, AppSettings::default());
        assert_eq!(
            loaded.mods.and_then(|mods| mods.active_builtin_theme),
            Some("FluentGlass".to_owned())
        );

        assert!(remove(&settings, "Casa").unwrap());
        assert!(list(&settings).iter().all(|s| !s.active));
        assert_eq!(list(&settings).len(), 1);

        let _ = fs::remove_dir_all(settings.parent().unwrap());
    }

    #[test]
    fn rejects_invalid_profile_names_on_create() {
        let settings = temp_settings_path("names").join("settings.json");
        assert!(create(&settings, "../evil", &sample_data()).is_err());
        assert!(create(&settings, "", &sample_data()).is_err());
        let _ = fs::remove_dir_all(settings.parent().unwrap());
    }

    #[test]
    fn encrypted_and_obfuscated_archives_roundtrip_and_reject_bad_password() {
        let settings = temp_settings_path("crypto").join("settings.json");
        let data = sample_data();
        let selection = ExportSelection {
            settings: true,
            ..ExportSelection::default()
        };

        let encrypted = temp_settings_path("crypto-enc").join("out.ppc");
        let options = ExportOptions {
            protection: ExportProtection::Encrypt,
            password: "segredo".to_owned(),
            include_all_files: false,
        };
        export_ppc_with_options(
            &encrypted,
            &selection,
            data.config.as_ref(),
            &data.settings,
            None,
            None,
            None,
            &options,
        )
        .unwrap();
        let raw = fs::read(&encrypted).unwrap();
        assert!(raw.starts_with(b"PPC2"));
        assert!(read_ppc(&encrypted).is_err());
        assert!(read_ppc_with_password(&encrypted, "errada").is_err());
        let parsed = read_ppc_with_password(&encrypted, "segredo").unwrap();
        assert_eq!(parsed.settings, Some(AppSettings::default()));

        let obfuscated = temp_settings_path("crypto-obf").join("out.ppc");
        let options = ExportOptions {
            protection: ExportProtection::Obfuscate,
            password: String::new(),
            include_all_files: false,
        };
        export_ppc_with_options(
            &obfuscated,
            &selection,
            data.config.as_ref(),
            &data.settings,
            None,
            None,
            None,
            &options,
        )
        .unwrap();
        assert!(read_ppc(&obfuscated).is_ok());

        let missing_password = temp_settings_path("crypto-nopass").join("out.ppc");
        let options = ExportOptions {
            protection: ExportProtection::Encrypt,
            password: String::new(),
            include_all_files: false,
        };
        assert!(export_ppc_with_options(
            &missing_password,
            &selection,
            data.config.as_ref(),
            &data.settings,
            None,
            None,
            None,
            &options
        )
        .is_err());

        let _ = fs::remove_dir_all(settings.parent().unwrap());
        let _ = fs::remove_dir_all(encrypted.parent().unwrap());
        let _ = fs::remove_dir_all(obfuscated.parent().unwrap());
        let _ = fs::remove_dir_all(missing_password.parent().unwrap());
    }

    #[test]
    fn embedded_files_are_included_and_restored() {
        let source_root = temp_settings_path("embed-src");
        fs::create_dir_all(source_root.join("mods/demo")).unwrap();
        fs::create_dir_all(source_root.join("customizations/demo")).unwrap();
        fs::write(source_root.join("mods/demo/mod.lua"), b"engine.log('ok')").unwrap();
        fs::write(source_root.join("customizations/demo/c.lua"), b"return {}").unwrap();
        let settings = source_root.join("settings.json");
        let data = sample_data();
        let archive_path = temp_settings_path("embed-out").join("out.ppc");
        let options = ExportOptions {
            protection: ExportProtection::None,
            password: String::new(),
            include_all_files: true,
        };
        export_ppc_with_options(
            &archive_path,
            &ExportSelection {
                settings: true,
                ..ExportSelection::default()
            },
            data.config.as_ref(),
            &data.settings,
            None,
            None,
            Some(&settings),
            &options,
        )
        .unwrap();
        let archive = read_ppc(&archive_path).unwrap();
        assert!(archive
            .embedded_files
            .iter()
            .any(|file| file.path.ends_with("files/appdata/mods/demo/mod.lua")));

        let target_root = temp_settings_path("embed-dst");
        let target_settings = target_root.join("settings.json");
        let restored =
            restore_embedded_files(&target_settings, &archive.embedded_files, None).unwrap();
        assert_eq!(restored, 2);
        assert_eq!(
            fs::read(target_root.join("mods/demo/mod.lua")).unwrap(),
            b"engine.log('ok')"
        );
        assert!(target_root.join("customizations/demo/c.lua").is_file());

        let _ = fs::remove_dir_all(&source_root);
        let _ = fs::remove_dir_all(&target_root);
        let _ = fs::remove_dir_all(archive_path.parent().unwrap());
    }

    #[test]
    fn export_import_roundtrip_without_network() {
        let settings = temp_settings_path("roundtrip").join("settings.json");
        let archive_path = temp_settings_path("roundtrip-archive").join("out.ppc");

        let selection = ExportSelection {
            widgets: true,
            widget_options: true,
            plugins: true,
            wallpapers: true,
            settings: true,
        };
        let mut data = sample_data();
        let mut config = minimal_config();
        config.widgets.enabled.push("clock".to_owned());
        config.plugins.enabled.push("notchtiva".to_owned());
        data.config = Some(config.clone());

        let includes = export_ppc(
            &archive_path,
            &selection,
            data.config.as_ref(),
            &data.settings,
            data.wallpaper_library.as_ref(),
        )
        .unwrap();
        assert!(includes.iter().any(|s| s == "config"));
        assert!(includes.iter().any(|s| s == "settings"));
        assert!(includes.iter().any(|s| s == "wallpapers"));

        let parsed = read_ppc(&archive_path).unwrap();
        assert_eq!(parsed.config, Some(config));
        assert_eq!(parsed.settings, Some(AppSettings::default()));
        assert!(parsed.wallpaper_library.is_some());

        let _ = fs::remove_dir_all(settings.parent().unwrap());
        let _ = fs::remove_file(&archive_path);
    }

    #[test]
    fn export_respects_selection_and_import_reports_includes() {
        let settings = temp_settings_path("selection").join("settings.json");
        let archive_path = temp_settings_path("selection-archive").join("out.ppc");

        // Apenas definições globais: sem config.json nem wallpapers.
        let selection = ExportSelection {
            settings: true,
            ..ExportSelection::default()
        };
        let data = sample_data();
        let includes = export_ppc(
            &archive_path,
            &selection,
            data.config.as_ref(),
            &data.settings,
            data.wallpaper_library.as_ref(),
        )
        .unwrap();
        assert_eq!(includes, vec!["settings".to_owned()]);

        let parsed = read_ppc(&archive_path).unwrap();
        assert_eq!(parsed.includes, vec!["settings".to_owned()]);
        assert!(parsed.config.is_none());
        assert!(parsed.settings.is_some());
        assert!(parsed.wallpaper_library.is_none());

        let _ = fs::remove_dir_all(settings.parent().unwrap());
        let _ = fs::remove_file(&archive_path);
    }

    #[test]
    fn empty_selection_produces_empty_archive() {
        let settings = temp_settings_path("empty").join("settings.json");
        let archive_path = temp_settings_path("empty-archive").join("out.ppc");
        let data = sample_data();
        let includes = export_ppc(
            &archive_path,
            &ExportSelection::default(),
            data.config.as_ref(),
            &data.settings,
            data.wallpaper_library.as_ref(),
        )
        .unwrap();
        assert!(includes.is_empty());
        let parsed = read_ppc(&archive_path).unwrap();
        assert!(parsed.includes.is_empty());
        assert!(parsed.config.is_none());
        let _ = fs::remove_dir_all(settings.parent().unwrap());
        let _ = fs::remove_file(&archive_path);
    }

    #[test]
    fn rejects_invalid_manifest_and_foreign_format() {
        let dir = temp_settings_path("manifest");
        fs::create_dir_all(&dir).unwrap();

        // Manifesto com versão desconhecida.
        let bad_version = dir.join("bad-version.ppc");
        {
            let file = fs::File::create(&bad_version).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(br#"{"format":"paperpc-export","version":99,"includes":[]}"#)
                .unwrap();
            zip.finish().unwrap();
        }
        assert!(read_ppc(&bad_version).is_err());

        // Formato estranho.
        let bad_format = dir.join("bad-format.ppc");
        {
            let file = fs::File::create(&bad_format).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(br#"{"format":"outra-coisa","version":1,"includes":[]}"#)
                .unwrap();
            zip.finish().unwrap();
        }
        assert!(read_ppc(&bad_format).is_err());

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_invalid_imported_config() {
        let dir = temp_settings_path("invalid-config");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.ppc");
        {
            let file = fs::File::create(&path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", options).unwrap();
            zip.write_all(br#"{"format":"paperpc-export","version":1,"includes":["config"]}"#)
                .unwrap();
            zip.start_file("config.json", options).unwrap();
            // widget com id inválido (maiúsculas/espaço).
            zip.write_all(
                br#"{"schema_version":1,"theme":{"mode":"dark"},"image":{"fit":"cover"},"wallpaper":{"path":null,"display":"all","placement":"Fill","fps":30,"quality":"Optimized","gpu":"Auto","sound":false,"volume":70,"effect":"none","decode":"Auto","prescale":false},"widgets":{"enabled":["Bad Id"]},"widget_options":{},"plugins":{"enabled":[]}}"#,
            )
            .unwrap();
            zip.finish().unwrap();
        }
        assert!(read_ppc(&path).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn default_export_path_is_sanitized() {
        assert!(default_export_path("Casa").ends_with("Casa.ppc"));
        assert!(default_export_path("../evil").ends_with("paperpc-profile.ppc"));
    }
    #[test]
    fn profile_roundtrips_lua_customizations_and_mod_scripts() {
        let settings = temp_settings_path("lua-profile").join("settings.json");
        let dir = settings.parent().unwrap();
        fs::create_dir_all(dir.join("customizations/notchtiva")).unwrap();
        fs::write(
            dir.join("customizations/notchtiva/custom-01.lua"),
            "return { widget_options = { notchtiva = { scale_percent = 130 } } }",
        )
        .unwrap();
        fs::write(
            dir.join("customizations.json"),
            r#"{"schema":1,"equipped":{"notchtiva":"custom-01.lua"}}"#,
        )
        .unwrap();
        fs::create_dir_all(dir.join("mods/demo")).unwrap();
        fs::write(dir.join("mods/demo/config.lua"), "settings.demo = true\n").unwrap();

        let lua = ProfileLua::capture(&settings);
        assert!(lua.customizations.is_some());
        assert!(lua.mod_scripts.contains_key("demo"));
        let mut data = sample_data();
        data.mods = Some(ProfileMods {
            active_builtin_theme: None,
            active_mod: None,
            lua: Some(lua),
        });
        create(&settings, "Com Lua", &data).unwrap();
        let loaded = load(&settings, "Com Lua").unwrap();
        let lua = loaded.mods.unwrap().lua.unwrap();
        assert!(lua
            .customizations
            .as_ref()
            .unwrap()
            .equipped
            .get("notchtiva")
            .is_some_and(|file| file == "custom-01.lua"));

        let target = temp_settings_path("lua-profile-target").join("settings.json");
        lua.restore(&target).unwrap();
        let target_dir = target.parent().unwrap();
        assert!(target_dir
            .join("customizations/notchtiva/custom-01.lua")
            .is_file());
        assert!(target_dir.join("mods/demo/config.lua").is_file());
        assert!(fs::read_to_string(target_dir.join("customizations.json"))
            .unwrap()
            .contains("custom-01.lua"));
    }
}
