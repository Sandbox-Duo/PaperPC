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

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use paperpc_config::Config;
use serde::{Deserialize, Serialize};

use crate::app_settings::AppSettings;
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileMods {
    #[serde(default)]
    pub active_builtin_theme: Option<String>,
    #[serde(default)]
    pub active_mod: Option<String>,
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

/// Os dados lidos e validados de um ficheiro `.ppc`.
#[derive(Debug, Clone)]
pub struct PpcArchive {
    pub includes: Vec<String>,
    pub config: Option<Config>,
    pub settings: Option<AppSettings>,
    pub wallpaper_library: Option<WallpaperLibrary>,
}

impl PpcArchive {
    pub fn summary(&self) -> String {
        if self.includes.is_empty() {
            return "(vazio)".to_owned();
        }
        self.includes.join(", ")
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

/// Gera um `.ppc` com as secções escolhidas. Devolve a lista das secções
/// realmente escritas (pode ser vazia se nenhuma checkbox estiver marcada).
pub fn export_ppc(
    path: &Path,
    selection: &ExportSelection,
    config: Option<&Config>,
    settings: &AppSettings,
    library: Option<&WallpaperLibrary>,
) -> Result<Vec<String>, String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("não foi possível criar '{}': {error}", parent.display()))?;
    }
    let mut includes = Vec::new();
    let file = fs::File::create(path)
        .map_err(|error| format!("não foi possível criar '{}': {error}", path.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();

    // Determina as secções a incluir (valida a configuração primeiro).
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

    let manifest = Manifest {
        format: EXPORT_FORMAT.to_owned(),
        version: EXPORT_VERSION,
        includes: includes.clone(),
    };
    let manifest_text = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| format!("não foi possível serializar o manifesto: {error}"))?;
    zip.start_file("manifest.json", options)
        .map_err(|error| format!("não foi possível iniciar o manifesto: {error}"))?;
    zip.write_all(&manifest_text)
        .map_err(|error| format!("não foi possível escrever o manifesto: {error}"))?;

    if let Some(config) = &prepared_config {
        let text = serde_json::to_vec_pretty(config)
            .map_err(|error| format!("não foi possível serializar a configuração: {error}"))?;
        zip.start_file("config.json", options)
            .map_err(|error| format!("não foi possível iniciar a configuração: {error}"))?;
        zip.write_all(&text)
            .map_err(|error| format!("não foi possível escrever a configuração: {error}"))?;
    }
    if selection.settings {
        let text = serde_json::to_vec_pretty(settings)
            .map_err(|error| format!("não foi possível serializar as definições: {error}"))?;
        zip.start_file("settings.json", options)
            .map_err(|error| format!("não foi possível iniciar as definições: {error}"))?;
        zip.write_all(&text)
            .map_err(|error| format!("não foi possível escrever as definições: {error}"))?;
    }
    if selection.wallpapers {
        if let Some(library) = library {
            let text = serde_json::to_vec_pretty(library)
                .map_err(|error| format!("não foi possível serializar a biblioteca: {error}"))?;
            zip.start_file("wallpapers.json", options)
                .map_err(|error| format!("não foi possível iniciar a biblioteca: {error}"))?;
            zip.write_all(&text)
                .map_err(|error| format!("não foi possível escrever a biblioteca: {error}"))?;
        }
    }

    zip.finish()
        .map_err(|error| format!("não foi possível finalizar '{}': {error}", path.display()))?;
    Ok(includes)
}

fn read_entry_limited(
    archive: &mut zip::ZipArchive<fs::File>,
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

/// Lê e valida um `.ppc` sem aplicar nada. Devolve os dados prontos a aplicar.
pub fn read_ppc(path: &Path) -> Result<PpcArchive, String> {
    let file = fs::File::open(path)
        .map_err(|error| format!("não foi possível abrir '{}': {error}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
    if archive.len() > MAX_ZIP_ENTRIES {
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

    Ok(PpcArchive {
        includes: manifest.includes,
        config,
        settings,
        wallpaper_library,
    })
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
}
