//! Catálogo de mods do Windhawk (API pública) usado pela pesquisa de mods.
//!
//! Todos os URLs do repositório ficam centralizados aqui; a UI nunca monta
//! URLs manualmente. O catálogo é apenas uma fonte de pesquisa/instalação:
//! fica em cache local e pode falhar sem impedir o uso dos mods já importados.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use paperpc_config::store::ConfigStore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::paperpc_mods;

/// Raiz oficial do repositório de mods do Windhawk.
pub const WINDHAWK_ROOT: &str = "https://mods.windhawk.net/";

/// Categorias derivadas da descrição e dos processos incluídos.
pub const CATEGORIES: [&str; 16] = [
    "Janelas e multitarefa",
    "Explorador de arquivos",
    "Sistema e utilitários gerais",
    "Menu Iniciar",
    "Barra de tarefas",
    "Centro de notificações",
    "Aparência e temas",
    "Entrada, teclado e rato",
    "Áudio e mídia",
    "Navegadores",
    "Microsoft Office",
    "Adobe e aplicativos multimídia",
    "Aplicativos de desenvolvimento",
    "Jogos",
    "Configurações e contexto",
    "Outros aplicativos",
];

// ---------------------------------------------------------------------------
// URLs centralizados
// ---------------------------------------------------------------------------

/// Código de idioma usado nos catálogos localizados.
fn catalog_language(language: &str) -> &'static str {
    match language {
        "pt" => "pt-PT",
        _ => "en-US",
    }
}

/// URL do catálogo regular (`catalogs/<idioma>.json`).
pub fn localized_catalog_url(language: &str) -> String {
    format!(
        "{WINDHAWK_ROOT}catalogs/{}.json",
        catalog_language(language)
    )
}

/// URL do catálogo regular por omissão (`catalog.json`).
pub fn default_catalog_url() -> String {
    format!("{WINDHAWK_ROOT}catalog.json")
}

/// URL do catálogo externo localizado (`catalog_external/<idioma>.json`).
pub fn localized_external_catalog_url(language: &str) -> String {
    format!(
        "{WINDHAWK_ROOT}catalog_external/{}.json",
        catalog_language(language)
    )
}

/// URL do catálogo externo por omissão (`catalog_external.json`).
pub fn default_external_catalog_url() -> String {
    format!("{WINDHAWK_ROOT}catalog_external.json")
}

/// URL do código-fonte `.wh.cpp` de um mod do catálogo oficial.
pub fn mod_source_url(id: &str, version: Option<&str>) -> String {
    match version {
        Some(version) => format!("{WINDHAWK_ROOT}mods/{id}/{version}.wh.cpp"),
        None => format!("{WINDHAWK_ROOT}mods/{id}.wh.cpp"),
    }
}

/// URL da lista de versões de um mod (`mods/<id>/versions.json`).
pub fn mod_versions_url(id: &str) -> String {
    format!("{WINDHAWK_ROOT}mods/{id}/versions.json")
}

// ---------------------------------------------------------------------------
// Modelo
// ---------------------------------------------------------------------------

/// Um mod normalizado a partir do catálogo do Windhawk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogMod {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    /// Data de publicação (milissegundos desde a época).
    pub published: u64,
    /// Data de atualização (milissegundos desde a época).
    pub updated: u64,
    pub users: u64,
    /// Avaliação de 0 a 10.
    pub rating: u32,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub architecture: Vec<String>,
    pub github: String,
    pub homepage: String,
    pub license: String,
    /// Entrada vinda do catálogo externo (submissões).
    pub external: bool,
    /// Submissão externa (tem `pullRequest` ou versão marcada como submetida).
    pub submitted: bool,
    pub pull_request: Option<String>,
    pub source_url: Option<String>,
    pub source_sha256: Option<String>,
    /// Motivo de remoção/segurança (`details.nuked`), vazio se não estiver marcado.
    pub nuked: String,
    pub featured: bool,
    pub category: String,
    /// Tema nativo da barra de tarefas do PaperPC (não vem da API Windhawk).
    #[serde(default)]
    pub native_theme: bool,
}

impl CatalogMod {
    /// Processos afetados; vazio no catálogo significa todos (`*`).
    pub fn processes(&self) -> Vec<String> {
        if self.include.is_empty() {
            vec!["*".to_owned()]
        } else {
            self.include.clone()
        }
    }

    /// Arquiteturas suportadas; no Windhawk a omissão significa x86 e x86-64.
    pub fn architectures(&self) -> Vec<String> {
        if self.architecture.is_empty() {
            vec!["x86".to_owned(), "x86-64".to_owned()]
        } else {
            self.architecture.clone()
        }
    }

    pub fn is_pre_release(&self) -> bool {
        is_pre_release(&self.version)
    }

    /// Estado de atualização face à versão instalada (se existir).
    pub fn update_info(&self, installed_version: Option<&str>) -> Option<String> {
        let installed = installed_version?;
        if installed == self.version {
            None
        } else {
            Some(format!("{installed} -> {}", self.version))
        }
    }
}

/// Cache local do catálogo.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CatalogCache {
    #[serde(default)]
    pub fetched_at: u64,
    #[serde(default)]
    pub mods: Vec<CatalogMod>,
}

/// Resultado de um carregamento do catálogo.
pub struct CatalogLoad {
    pub mods: Vec<CatalogMod>,
    pub fetched_at: u64,
    pub external_loaded: bool,
    pub external_error: Option<String>,
}

pub fn cache_path(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("mod-catalog-cache.json")
}

pub fn load_cache(settings_path: &Path) -> Option<CatalogCache> {
    let text = fs::read_to_string(cache_path(settings_path)).ok()?;
    serde_json::from_str::<CatalogCache>(&text).ok()
}

pub fn save_cache(settings_path: &Path, cache: &CatalogCache) -> Result<(), String> {
    let path = cache_path(settings_path);
    let text = serde_json::to_string_pretty(cache)
        .map_err(|error| format!("não foi possível serializar o catálogo: {error}"))?;
    fs::write(&path, text.as_bytes())
        .map_err(|error| format!("não foi possível guardar '{}': {error}", path.display()))
}

fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Rede
// ---------------------------------------------------------------------------

const CATALOG_TIMEOUT_MS: i32 = 30_000;

fn fetch_catalog_document(localized_url: &str, default_url: &str) -> Result<String, String> {
    let (status, body) = paperpc_platform_windows::net::https_request_with_status(
        "GET",
        localized_url,
        None,
        None,
        CATALOG_TIMEOUT_MS,
    )?;
    if status == 404 {
        let (status, body) = paperpc_platform_windows::net::https_request_with_status(
            "GET",
            default_url,
            None,
            None,
            CATALOG_TIMEOUT_MS,
        )?;
        if !(200..300).contains(&status) {
            return Err(format!("catálogo do Windhawk indisponível (HTTP {status})"));
        }
        return Ok(body);
    }
    if !(200..300).contains(&status) {
        return Err(format!(
            "catálogo do Windhawk indisponível (HTTP {status}): {}",
            body.chars().take(160).collect::<String>()
        ));
    }
    Ok(body)
}

/// Obtém o catálogo regular no idioma pedido, com fallback para `catalog.json`.
pub fn fetch_catalog(language: &str) -> Result<CatalogLoad, String> {
    let regular = fetch_catalog_document(&localized_catalog_url(language), &default_catalog_url())?;
    let mut external_error = None;
    let external = match fetch_catalog_document(
        &localized_external_catalog_url(language),
        &default_external_catalog_url(),
    ) {
        Ok(text) => Some(text),
        Err(error) => {
            external_error = Some(error);
            None
        }
    };
    let mods = parse_catalog(&regular, external.as_deref())?;
    Ok(CatalogLoad {
        mods,
        fetched_at: unix_now_ms(),
        external_loaded: external.is_some(),
        external_error,
    })
}

/// Obtém a lista de versões de um mod (`versions.json`).
pub fn fetch_mod_versions(id: &str) -> Result<Vec<ModVersion>, String> {
    let text = paperpc_platform_windows::net::https_request(
        "GET",
        &mod_versions_url(id),
        None,
        None,
        CATALOG_TIMEOUT_MS,
    )?;
    parse_versions(&text)
}

/// Versão listada em `versions.json` (timestamp em segundos).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModVersion {
    pub version: String,
    #[serde(default)]
    pub timestamp: u64,
}

pub fn parse_versions(text: &str) -> Result<Vec<ModVersion>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("versions.json inválido: {error}"))?;
    let array = value
        .as_array()
        .ok_or_else(|| "versions.json não é uma lista".to_owned())?;
    let mut versions = Vec::new();
    for item in array {
        let Some(version) = item.get("version").and_then(|value| value.as_str()) else {
            continue;
        };
        let timestamp = item
            .get("timestamp")
            .and_then(|value| value.as_u64())
            .unwrap_or(0);
        versions.push(ModVersion {
            version: version.to_owned(),
            timestamp,
        });
    }
    Ok(versions)
}

/// Obtém o código-fonte `.wh.cpp` de uma entrada do catálogo.
pub fn fetch_mod_source(item: &CatalogMod) -> Result<String, String> {
    let text = if item.external {
        let url = item
            .source_url
            .as_deref()
            .ok_or_else(|| format!("mod externo '{}' sem URL de origem", item.id))?;
        let text = paperpc_platform_windows::net::https_request(
            "GET",
            url,
            None,
            None,
            CATALOG_TIMEOUT_MS,
        )?;
        let normalized = normalize_crlf(&text);
        if let Some(expected) = item.source_sha256.as_deref() {
            let actual = sha256_hex(normalized.as_bytes());
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(format!(
                    "hash do código-fonte de '{}' não corresponde (esperado {expected}, obtido {actual})",
                    item.id
                ));
            }
        }
        normalized
    } else {
        paperpc_platform_windows::net::https_request(
            "GET",
            &mod_source_url(&item.id, None),
            None,
            None,
            CATALOG_TIMEOUT_MS,
        )?
    };
    Ok(text)
}

fn normalize_crlf(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push_str("\r\n");
        } else if ch == '\n' {
            out.push_str("\r\n");
        } else {
            out.push(ch);
        }
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

// ---------------------------------------------------------------------------
// Parsing / categorias
// ---------------------------------------------------------------------------

fn string_field(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_owned()
}

fn string_list(value: &serde_json::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn nuked_reason(details: &serde_json::Value) -> String {
    match details.get("nuked") {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Object(map)) => map
            .values()
            .filter_map(|value| value.as_str())
            .collect::<Vec<_>>()
            .join("; "),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|value| value.as_str())
            .collect::<Vec<_>>()
            .join("; "),
        _ => String::new(),
    }
}

fn parse_entry(id: &str, entry: &serde_json::Value, external: bool) -> Option<CatalogMod> {
    let metadata = entry.get("metadata")?;
    let details = entry
        .get("details")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let name = string_field(metadata, "name");
    if name.trim().is_empty() {
        return None;
    }
    let description = string_field(metadata, "description");
    let include = string_list(metadata, "include");
    let exclude = string_list(metadata, "exclude");
    let architecture = string_list(metadata, "architecture");
    let version = string_field(metadata, "version");
    let pull_request = if external {
        entry
            .get("pullRequest")
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    } else {
        None
    };
    let source = entry.get("source");
    let source_url = source
        .and_then(|source| source.get("url"))
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let source_sha256 = source
        .and_then(|source| source.get("sha256"))
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let submitted = pull_request.is_some() || version.to_ascii_lowercase().contains("(submitted");
    let category = classify_category(&name, &description, &include);
    Some(CatalogMod {
        id: id.to_owned(),
        name,
        description,
        author: string_field(metadata, "author"),
        version,
        published: details
            .get("published")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        updated: details.get("updated").and_then(|v| v.as_u64()).unwrap_or(0),
        users: details.get("users").and_then(|v| v.as_u64()).unwrap_or(0),
        rating: details.get("rating").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        include,
        exclude,
        architecture,
        github: string_field(metadata, "github"),
        homepage: string_field(metadata, "homepage"),
        license: string_field(metadata, "license"),
        external,
        submitted,
        pull_request,
        source_url,
        source_sha256,
        nuked: nuked_reason(&details),
        featured: entry
            .get("featured")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        category,
        native_theme: false,
    })
}

/// Converte os temas nativos da barra de tarefas (Windows 11 Taskbar Styler)
/// em entradas do catálogo, para serem pesquisados/filtrados em conjunto com
/// os mods do Windhawk.
pub fn native_theme_entries() -> Vec<CatalogMod> {
    paperpc_mod_engine::TASKBAR_THEMES
        .iter()
        .map(|theme| CatalogMod {
            id: theme.id.to_owned(),
            name: theme.name.to_owned(),
            description: "Tema nativo da barra de tarefas (Windows 11 Taskbar Styler). Native taskbar theme applied by PaperPC's engine to explorer.exe (x64) with UAC.".to_owned(),
            author: "Windows 11 Taskbar Styling guide".to_owned(),
            version: "nativo".to_owned(),
            published: 0,
            updated: 0,
            users: 0,
            rating: 0,
            include: vec!["explorer.exe".to_owned()],
            exclude: Vec::new(),
            architecture: vec!["x86-64".to_owned()],
            github: "https://github.com/ramensoftware/windows-11-taskbar-styling-guide".to_owned(),
            homepage: String::new(),
            license: "GPL-3.0".to_owned(),
            external: false,
            submitted: false,
            pull_request: None,
            source_url: None,
            source_sha256: None,
            nuked: String::new(),
            featured: false,
            category: "Barra de tarefas".to_owned(),
            native_theme: true,
        })
        .collect()
}

/// Junta os temas nativos ao catálogo do Windhawk, sem duplicar.
pub fn with_native_themes(mut mods: Vec<CatalogMod>) -> Vec<CatalogMod> {
    mods.retain(|item| !item.native_theme);
    let native = native_theme_entries();
    let mut combined = Vec::with_capacity(mods.len() + native.len());
    combined.extend(native);
    combined.extend(mods);
    combined
}

/// Normaliza o JSON regular e o externo (opcional) num catálogo combinado.
pub fn parse_catalog(regular: &str, external: Option<&str>) -> Result<Vec<CatalogMod>, String> {
    let regular_value: serde_json::Value =
        serde_json::from_str(regular).map_err(|error| format!("catalog.json inválido: {error}"))?;
    let regular_mods = regular_value
        .get("mods")
        .and_then(|value| value.as_object())
        .ok_or_else(|| "catalog.json sem objeto 'mods'".to_owned())?;
    let mut mods = Vec::with_capacity(regular_mods.len() + 128);
    for (id, entry) in regular_mods {
        if let Some(parsed) = parse_entry(id, entry, false) {
            mods.push(parsed);
        }
    }
    if let Some(external_text) = external {
        if let Ok(external_value) = serde_json::from_str::<serde_json::Value>(external_text) {
            if let Some(external_mods) = external_value
                .get("mods")
                .and_then(|value| value.as_object())
            {
                for (id, entry) in external_mods {
                    if regular_mods.contains_key(id) {
                        continue;
                    }
                    if let Some(parsed) = parse_entry(id, entry, true) {
                        mods.push(parsed);
                    }
                }
            }
        }
    }
    mods.sort_by(|a, b| {
        b.users
            .cmp(&a.users)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(mods)
}

/// Versão pré-lançamento (alpha/beta/rc/dev ou sufixo após `-`).
pub fn is_pre_release(version: &str) -> bool {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("alpha")
        || lower.contains("beta")
        || lower.contains("pre")
        || lower.contains("nightly")
    {
        return true;
    }
    // `1.2.0-rc.1`, `2.0-3`: sufixo depois de já ter um dígito.
    if let Some((base, _suffix)) = lower.split_once('-') {
        if base.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
            return true;
        }
    }
    false
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

/// Categoria derivada principalmente da descrição e dos processos incluídos.
pub fn classify_category(name: &str, description: &str, include: &[String]) -> String {
    let text = format!("{} {}", name, description).to_lowercase();
    let includes = include.join(" ").to_lowercase();
    let both = format!("{text} {includes}");

    // Aplicações específicas primeiro para não serem capturadas por temas/janelas.
    if contains_any(
        &both,
        &[
            "photoshop",
            "illustrator",
            "indesign",
            "afterfx",
            "after effects",
            "premiere",
            "adobe",
            "acrobat",
            "lightroom",
            "audition",
            "dreamweaver",
            "media encoder",
            "blender",
            "davinci",
            "resolve.exe",
            "vegas",
            "krita",
            "gimp",
        ],
    ) {
        return "Adobe e aplicativos multimídia".to_owned();
    }
    if contains_any(
        &both,
        &[
            "winword",
            "excel.exe",
            "powerpnt",
            "outlook.exe",
            "onenote",
            "ms-teams",
            "microsoft office",
            "office",
            "word ",
            "excel ",
            "powerpoint",
            "outlook ",
        ],
    ) {
        return "Microsoft Office".to_owned();
    }
    if contains_any(
        &both,
        &[
            "chrome",
            "msedge",
            "edge.exe",
            "firefox",
            "browser",
            "vivaldi",
            "brave",
            "opera.exe",
            "chromium",
            "librewolf",
            "waterfox",
        ],
    ) {
        return "Navegadores".to_owned();
    }
    if contains_any(
        &both,
        &[
            "visual studio",
            "vs code",
            "vscode",
            "code.exe",
            "terminal",
            "powershell",
            "cmd.exe",
            "notepad",
            "developer",
            "debugger",
            "devtools",
            "github desktop",
            "sublime",
            "jetbrains",
            "intellij",
            "android studio",
            "git ",
        ],
    ) {
        return "Aplicativos de desenvolvimento".to_owned();
    }
    if contains_any(
        &both,
        &[
            "game",
            "roblox",
            "minecraft",
            "steam",
            "epic games",
            "valorant",
            "gog",
            "battle.net",
            "fivem",
            "gta",
            "league of legends",
            "riot",
            "emulator",
            "fps",
        ],
    ) {
        return "Jogos".to_owned();
    }
    if contains_any(
        &text,
        &[
            "start menu",
            "start button",
            "start screen",
            "menu iniciar",
            "start menu's",
            "startmenu",
            "windows start",
        ],
    ) {
        return "Menu Iniciar".to_owned();
    }
    if contains_any(
        &both,
        &[
            "notification",
            "action center",
            "calendar",
            "quick settings",
            "notificações",
            "widget",
            "clock flyout",
            "system tray clock",
        ],
    ) && !contains_any(&text, &["taskbar clock", "taskbar button"])
    {
        return "Centro de notificações".to_owned();
    }
    if contains_any(
        &both,
        &[
            "taskbar",
            "system tray",
            "tray icon",
            "tray overflow",
            "tray",
            "explorer.exe tray",
            "systray",
            "task band",
            "taskband",
            "show desktop",
            "task view",
            "task switcher",
            "taskbar clock",
        ],
    ) {
        return "Barra de tarefas".to_owned();
    }
    if contains_any(
        &text,
        &[
            "file explorer",
            "explorer",
            "folder",
            "navigation pane",
            "copy ui",
            "details pane",
            "address bar",
            "file manager",
            "recycle bin",
            "lixeira",
        ],
    ) || include
        .iter()
        .any(|proc| proc.eq_ignore_ascii_case("explorer.exe"))
        && contains_any(
            &text,
            &[
                "folder",
                "file",
                "navigation",
                "explorer",
                "details pane",
                "copy",
                "ribbon",
                "command bar",
                "address",
                "tab",
                "preview pane",
                "context menu",
            ],
        )
    {
        return "Explorador de arquivos".to_owned();
    }
    if contains_any(
        &text,
        &[
            "theme",
            "dark mode",
            "dark ",
            "light mode",
            "color",
            "colour",
            "transparency",
            "transparent",
            "acrylic",
            "mica",
            "glass",
            "blur",
            "accent",
            "appearance",
            "visual style",
            "wallpaper",
            "font",
            "round corner",
            "rounded",
            "backdrop",
            "shadow",
            "opacity",
        ],
    ) {
        return "Aparência e temas".to_owned();
    }
    if contains_any(
        &text,
        &[
            "settings",
            "control panel",
            "registry",
            "context menu",
            "right-click",
            "right click",
            "task manager",
            "run dialog",
            "property sheet",
            "properties",
            "configuration",
            "configurações",
            "system properties",
        ],
    ) {
        return "Configurações e contexto".to_owned();
    }
    if contains_any(
        &text,
        &[
            "title bar",
            "titlebar",
            "window border",
            "window frame",
            "dwm",
            "window",
            "alt-tab",
            "alt+tab",
            "alt drag",
            "alttab",
            "snap",
            "multitask",
            "minimize",
            "maximize",
            "restore",
            "move or resize",
            "flip 3d",
            "virtual desktop",
            "workspace",
            "caption button",
        ],
    ) {
        return "Janelas e multitarefa".to_owned();
    }
    if contains_any(
        &both,
        &[
            "keyboard",
            "mouse",
            "hotkey",
            "shortcut",
            "scroll",
            "cursor",
            "caps lock",
            "num lock",
            "touchpad",
            "drag",
            "input",
            "key ",
            "teclado",
            "rato",
        ],
    ) {
        return "Entrada, teclado e rato".to_owned();
    }
    if contains_any(
        &both,
        &[
            "audio",
            "volume",
            "microphone",
            "media",
            "music",
            "spotify",
            "video",
            "sound",
            "equalizer",
            "visualizer",
            "song",
            "player",
            "headphone",
            "mixer",
        ],
    ) {
        return "Áudio e mídia".to_owned();
    }
    if contains_any(
        &text,
        &[
            "settings",
            "control panel",
            "registry",
            "context menu",
            "right-click",
            "right click",
            "task manager",
            "run dialog",
            "property sheet",
            "properties",
            "configuration",
            "configurações",
            "system properties",
        ],
    ) {
        return "Configurações e contexto".to_owned();
    }
    if contains_any(&includes, &["windhawk.exe"])
        || include.iter().any(|proc| proc == "*")
        || include.is_empty()
    {
        return "Sistema e utilitários gerais".to_owned();
    }
    "Outros aplicativos".to_owned()
}

// ---------------------------------------------------------------------------
// Filtros combináveis
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CatalogStatus {
    #[default]
    All,
    Installed,
    NotInstalled,
    UpdatesAvailable,
    External,
    Official,
    PreRelease,
    Active,
    Disabled,
}

impl CatalogStatus {
    pub const ALL: [Self; 9] = [
        Self::All,
        Self::Installed,
        Self::NotInstalled,
        Self::UpdatesAvailable,
        Self::External,
        Self::Official,
        Self::PreRelease,
        Self::Active,
        Self::Disabled,
    ];

    pub fn label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::All, false) => "Todos os mods",
            (Self::All, true) => "All mods",
            (Self::Installed, false) => "Instalados",
            (Self::Installed, true) => "Installed",
            (Self::NotInstalled, false) => "Não instalados",
            (Self::NotInstalled, true) => "Not installed",
            (Self::UpdatesAvailable, false) => "Com atualizações",
            (Self::UpdatesAvailable, true) => "Updates available",
            (Self::External, false) => "Externos / submetidos",
            (Self::External, true) => "External / submitted",
            (Self::Official, false) => "Oficiais",
            (Self::Official, true) => "Official",
            (Self::PreRelease, false) => "Pré-lançamento",
            (Self::PreRelease, true) => "Pre-release",
            (Self::Active, false) => "Ativos",
            (Self::Active, true) => "Active",
            (Self::Disabled, false) => "Desativados",
            (Self::Disabled, true) => "Disabled",
        }
    }
}

/// Consulta combinável da pesquisa de mods.
#[derive(Debug, Clone, Default)]
pub struct CatalogQuery {
    pub search: String,
    pub category: Option<String>,
    pub process: Option<String>,
    pub architecture: Option<String>,
    /// `Some("")` filtra mods sem licença indicada.
    pub license: Option<String>,
    pub status: CatalogStatus,
}

impl CatalogQuery {
    pub fn matches(
        &self,
        item: &CatalogMod,
        installed_version: Option<&str>,
        active: bool,
    ) -> bool {
        let search = self.search.trim().to_lowercase();
        if !search.is_empty() {
            let matches_text = item.name.to_lowercase().contains(&search)
                || item.id.to_lowercase().contains(&search)
                || item.description.to_lowercase().contains(&search)
                || item.author.to_lowercase().contains(&search);
            if !matches_text {
                return false;
            }
        }
        if let Some(category) = &self.category {
            if !category.is_empty() && item.category != *category {
                return false;
            }
        }
        if let Some(process) = &self.process {
            if !process.is_empty() {
                let processes = item.processes();
                let matched = if process == "*" {
                    processes.iter().any(|value| value == "*")
                } else {
                    processes
                        .iter()
                        .any(|value| value.eq_ignore_ascii_case(process))
                };
                if !matched {
                    return false;
                }
            }
        }
        if let Some(architecture) = &self.architecture {
            if !architecture.is_empty()
                && !item
                    .architectures()
                    .iter()
                    .any(|value| value.eq_ignore_ascii_case(architecture))
            {
                return false;
            }
        }
        if let Some(license) = &self.license {
            if license.is_empty() {
                if !item.license.is_empty() {
                    return false;
                }
            } else if !item.license.eq_ignore_ascii_case(license) {
                return false;
            }
        }
        let installed = installed_version.is_some();
        match self.status {
            CatalogStatus::All => true,
            CatalogStatus::Installed => installed,
            CatalogStatus::NotInstalled => !installed,
            CatalogStatus::UpdatesAvailable => item.update_info(installed_version).is_some(),
            CatalogStatus::External => item.external || item.submitted,
            CatalogStatus::Official => !item.external && !item.submitted,
            CatalogStatus::PreRelease => item.is_pre_release(),
            CatalogStatus::Active => active,
            CatalogStatus::Disabled => installed && !active,
        }
    }
}

/// Aplica a consulta combinada ao catálogo.
pub fn filter_mods<'a>(
    mods: &'a [CatalogMod],
    query: &CatalogQuery,
    installed: &HashMap<String, String>,
    active_id: Option<&str>,
) -> Vec<&'a CatalogMod> {
    mods.iter()
        .filter(|item| {
            let installed_version = installed.get(&item.id).map(String::as_str);
            let active = active_id == Some(item.id.as_str());
            query.matches(item, installed_version, active)
        })
        .collect()
}

pub fn category_options() -> &'static [&'static str] {
    &CATEGORIES
}

/// Processos distintos presentes no catálogo (inclui `*` para todos).
pub fn process_options(mods: &[CatalogMod]) -> Vec<String> {
    let mut set = std::collections::BTreeSet::new();
    for item in mods {
        for process in item.processes() {
            set.insert(process.to_lowercase());
        }
    }
    let mut values: Vec<String> = set.into_iter().collect();
    // `*` primeiro, restantes alfabeticamente.
    values.sort_by(|a, b| {
        let a_all = a == "*";
        let b_all = b == "*";
        b_all.cmp(&a_all).then_with(|| a.cmp(b))
    });
    values
}

/// Arquiteturas distintas presentes no catálogo.
pub fn architecture_options(mods: &[CatalogMod]) -> Vec<String> {
    let mut set = std::collections::BTreeSet::new();
    for item in mods {
        for architecture in item.architectures() {
            set.insert(architecture);
        }
    }
    set.into_iter().collect()
}

/// Licenças distintas presentes no catálogo (ordenadas).
pub fn license_options(mods: &[CatalogMod]) -> Vec<String> {
    let mut set = std::collections::BTreeSet::new();
    for item in mods {
        if !item.license.is_empty() {
            set.insert(item.license.clone());
        }
    }
    set.into_iter().collect()
}

// ---------------------------------------------------------------------------
// Instalação a partir do catálogo
// ---------------------------------------------------------------------------

/// Descarrega o `.wh.cpp` do catálogo e importa-o como pacote nativo.
/// Se já existir uma versão diferente instalada, remove-a primeiro (o que
/// desativa o mod ativo, com o pedido de elevação habitual se aplicável).
/// Importar nunca ativa automaticamente.
pub fn install_from_catalog(
    store: &ConfigStore,
    settings_path: &Path,
    item: &CatalogMod,
) -> Result<String, String> {
    if !item.nuked.is_empty() {
        return Err(format!(
            "o mod '{}' foi removido do catálogo: {}",
            item.name, item.nuked
        ));
    }
    let state = paperpc_mods::load(settings_path);
    if let Some(existing) = state.entries.iter().find(|entry| entry.id == item.id) {
        if existing.version == item.version {
            return Err(format!(
                "'{}' já está instalado na versão {}",
                item.name, item.version
            ));
        }
        paperpc_mods::remove(store, settings_path, &item.id)?;
    }
    let source = fetch_mod_source(item)?;
    let safe_id: String = item
        .id
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .collect();
    if safe_id.is_empty() {
        return Err(format!("id de mod inválido: '{}'", item.id));
    }
    let temporary = std::env::temp_dir().join(format!("paperpc-catalog-{safe_id}.wh.cpp"));
    fs::write(&temporary, source.as_bytes()).map_err(|error| {
        format!(
            "não foi possível escrever '{}': {error}",
            temporary.display()
        )
    })?;
    let result = paperpc_mods::import_file(settings_path, &temporary);
    let _ = fs::remove_file(&temporary);
    let entry = result?;
    Ok(format!(
        "'{}' importado (v{}) a partir do catálogo Windhawk; não foi ativado automaticamente",
        entry.name, entry.version
    ))
}

/// Formata milissegundos desde a época como `AAAA-MM-DD`.
pub fn format_date_ms(ms: u64) -> String {
    if ms == 0 {
        return "-".to_owned();
    }
    let days = (ms / 86_400_000) as i64;
    // Algoritmo civil_from_days (Howard Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Imagem/screenshot extraída do README de um mod.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModImage {
    pub url: String,
    #[serde(default)]
    pub caption: Option<String>,
}

/// Vista completa de detalhes de um mod, com fallback local quando offline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogModDetail {
    pub id: String,
    pub title: String,
    pub version: String,
    pub author: String,
    pub process: String,
    pub architecture: String,
    pub license: String,
    pub summary: String,
    pub readme_markdown: String,
    pub images: Vec<ModImage>,
    pub settings_markdown_or_schema: Option<String>,
    pub source_code: Option<String>,
    pub source_url: Option<String>,
    pub changelog_markdown: Option<String>,
    pub homepage_url: Option<String>,
    pub github_url: Option<String>,
    pub translation_partial: bool,
    pub fetched_from_api: bool,
}

/// Dados locais do catálogo para abrir a vista de detalhes imediatamente.
pub fn fallback_detail(item: &CatalogMod) -> CatalogModDetail {
    CatalogModDetail {
        id: item.id.clone(),
        title: item.name.clone(),
        version: item.version.clone(),
        author: item.author.clone(),
        process: item.processes().join(", "),
        architecture: item.architectures().join(", "),
        license: item.license.clone(),
        summary: item.description.clone(),
        readme_markdown: item.description.clone(),
        images: Vec::new(),
        settings_markdown_or_schema: None,
        source_code: None,
        source_url: if item.native_theme {
            None
        } else if item.external {
            item.source_url
                .clone()
                .or_else(|| Some(mod_source_url(&item.id, None)))
        } else {
            Some(mod_source_url(&item.id, None))
        },
        changelog_markdown: None,
        homepage_url: (!item.homepage.is_empty()).then(|| item.homepage.clone()),
        github_url: (!item.github.is_empty()).then(|| item.github.clone()),
        translation_partial: !item.native_theme,
        fetched_from_api: false,
    }
}

fn extract_source_section(source: &str, start: &str, end: &str) -> Option<String> {
    let start_index = source.find(start)?;
    let after_start = &source[start_index + start.len()..];
    let end_index = after_start.find(end)?;
    let mut body = after_start[..end_index].trim().to_owned();
    if let Some(rest) = body.strip_prefix("/*") {
        body = rest.trim_start().to_owned();
    }
    if let Some(rest) = body.strip_suffix("*/") {
        body = rest.trim_end().to_owned();
    }
    Some(body.trim().to_owned()).filter(|text| !text.is_empty())
}

/// Extrai imagens Markdown `![caption](https://...)` de um README.
pub fn parse_markdown_images(text: &str) -> Vec<ModImage> {
    let mut images = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("![") {
        let after = &rest[start + 2..];
        let Some(close) = after.find(']') else {
            break;
        };
        let caption = after[..close].trim();
        let after_caption = &after[close + 1..];
        if let Some(link) = after_caption.strip_prefix('(') {
            if let Some(end) = link.find(')') {
                let url = link[..end].trim();
                if url.starts_with("https://") || url.starts_with("http://") {
                    images.push(ModImage {
                        url: url.to_owned(),
                        caption: (!caption.is_empty()).then(|| caption.to_owned()),
                    });
                }
                rest = &link[end + 1..];
                continue;
            }
        }
        rest = &after[close + 1..];
    }
    images
}

fn changelog_from_versions(id: &str) -> Option<String> {
    let versions = fetch_mod_versions(id).ok()?;
    if versions.is_empty() {
        return None;
    }
    let mut out = String::from("## Versões\n\n");
    for version in versions.iter().rev().take(30) {
        let date = if version.timestamp > 0 {
            format_date_ms(version.timestamp.saturating_mul(1000))
        } else {
            "-".to_owned()
        };
        out.push_str(&format!("- **v{}** — {date}\n", version.version));
    }
    Some(out)
}

/// Obtém o README, definições, código-fonte, imagens e changelog do mod.
pub fn fetch_mod_detail(item: &CatalogMod) -> Result<CatalogModDetail, String> {
    let mut detail = fallback_detail(item);
    if item.native_theme {
        detail.translation_partial = false;
        return Ok(detail);
    }
    let source = fetch_mod_source(item)?;
    let normalized = paperpc_mod_engine::normalize_paperpc_source(&source);
    if let Some(readme) = extract_source_section(
        &source,
        "// ==WindhawkModReadme==",
        "// ==/WindhawkModReadme==",
    ) {
        detail.readme_markdown = readme;
    }
    detail.settings_markdown_or_schema = extract_source_section(
        &normalized,
        "// ==WindhawkModSettings==",
        "// ==/WindhawkModSettings==",
    );
    detail.images = parse_markdown_images(&detail.readme_markdown);
    detail.changelog_markdown = changelog_from_versions(&item.id);
    detail.translation_partial = paperpc_mod_engine::translate_windhawk_source(&source)
        .map(|translated| !translated.complete)
        .unwrap_or(true);
    detail.source_code = Some(source);
    detail.fetched_from_api = true;
    Ok(detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(
        name: &str,
        description: &str,
        author: &str,
        version: &str,
        include: &[&str],
    ) -> serde_json::Value {
        serde_json::json!({
            "details": {
                "users": 120,
                "rating": 9,
                "published": 1_700_000_000_000u64,
                "updated": 1_700_100_000_000u64
            },
            "metadata": {
                "name": name,
                "description": description,
                "author": author,
                "version": version,
                "include": include,
                "architecture": ["x86-64"],
                "license": "MIT",
                "github": "https://github.com/example/repo"
            }
        })
    }

    fn sample_catalog() -> Vec<CatalogMod> {
        let regular = serde_json::json!({
            "mods": {
                "taskbar-fancy": entry(
                    "Taskbar Fancy",
                    "Customizes the taskbar and system tray",
                    "Alice",
                    "1.2.0",
                    &["explorer.exe"]
                ),
                "alt-tab-plus": entry(
                    "Alt+Tab Plus",
                    "Replaces Alt+Tab window switcher",
                    "Bob",
                    "2.0.0-beta.1",
                    &["explorer.exe"]
                ),
                "nuked-mod": {
                    "details": {
                        "users": 5,
                        "rating": 0,
                        "nuked": "incompatible with Windows 11 24H2"
                    },
                    "metadata": {
                        "name": "Nuked Mod",
                        "description": "An old mod",
                        "author": "Carol",
                        "version": "0.1"
                    }
                }
            }
        });
        let external = serde_json::json!({
            "mods": {
                "new-submission": {
                    "details": { "users": 0, "rating": 0 },
                    "metadata": {
                        "name": "New Submission",
                        "description": "Adds dark mode to the Start menu",
                        "author": "Dave",
                        "version": "1.0 (submitted)",
                        "include": ["StartMenuExperienceHost.exe"],
                        "license": "GPL-3.0"
                    },
                    "pullRequest": "https://github.com/ramensoftware/windhawk-mods/pull/1",
                    "source": {
                        "url": "https://example.invalid/new-submission.wh.cpp",
                        "sha256": "abc"
                    }
                },
                "taskbar-fancy": {
                    "details": {},
                    "metadata": { "name": "Should be overridden", "description": "", "author": "", "version": "0" }
                }
            }
        });
        parse_catalog(&regular.to_string(), Some(&external.to_string())).unwrap()
    }

    #[test]
    fn urls_are_centralized_and_localized_with_fallback() {
        assert_eq!(
            localized_catalog_url("pt"),
            "https://mods.windhawk.net/catalogs/pt-PT.json"
        );
        assert_eq!(
            localized_catalog_url("en"),
            "https://mods.windhawk.net/catalogs/en-US.json"
        );
        assert_eq!(
            default_catalog_url(),
            "https://mods.windhawk.net/catalog.json"
        );
        assert_eq!(
            mod_source_url("alt-tab-delayer", None),
            "https://mods.windhawk.net/mods/alt-tab-delayer.wh.cpp"
        );
        assert_eq!(
            mod_source_url("alt-tab-delayer", Some("1.2.0")),
            "https://mods.windhawk.net/mods/alt-tab-delayer/1.2.0.wh.cpp"
        );
        assert_eq!(
            mod_versions_url("alt-tab-delayer"),
            "https://mods.windhawk.net/mods/alt-tab-delayer/versions.json"
        );
        assert_eq!(
            default_external_catalog_url(),
            "https://mods.windhawk.net/catalog_external.json"
        );
    }

    #[test]
    fn parses_regular_and_external_catalog_entries() {
        let mods = sample_catalog();
        assert_eq!(mods.len(), 4);
        let taskbar = mods.iter().find(|item| item.id == "taskbar-fancy").unwrap();
        assert_eq!(taskbar.name, "Taskbar Fancy");
        assert_eq!(taskbar.author, "Alice");
        assert_eq!(taskbar.users, 120);
        assert_eq!(taskbar.rating, 9);
        assert_eq!(taskbar.published, 1_700_000_000_000);
        assert_eq!(taskbar.updated, 1_700_100_000_000);
        assert!(!taskbar.external);
        assert!(!taskbar.submitted);
        assert_eq!(taskbar.category, "Barra de tarefas");
        assert_eq!(taskbar.processes(), vec!["explorer.exe"]);
        assert_eq!(taskbar.architectures(), vec!["x86-64"]);
        assert_eq!(taskbar.github, "https://github.com/example/repo");
        assert_eq!(taskbar.license, "MIT");
        assert!(!taskbar.is_pre_release());

        let submission = mods
            .iter()
            .find(|item| item.id == "new-submission")
            .unwrap();
        assert!(submission.external);
        assert!(submission.submitted);
        assert_eq!(
            submission.pull_request.as_deref(),
            Some("https://github.com/ramensoftware/windhawk-mods/pull/1")
        );
        assert_eq!(submission.source_sha256.as_deref(), Some("abc"));
        assert_eq!(submission.category, "Menu Iniciar");

        // A entrada externa com o mesmo id do catálogo regular é ignorada.
        assert!(!mods
            .iter()
            .any(|item| item.external && item.id == "taskbar-fancy"));

        let nuked = mods.iter().find(|item| item.id == "nuked-mod").unwrap();
        assert_eq!(nuked.nuked, "incompatible with Windows 11 24H2");
        // Sem include/architecture explícitos -> todos e x86 + x86-64.
        assert_eq!(nuked.processes(), vec!["*"]);
        assert_eq!(nuked.architectures(), vec!["x86", "x86-64"]);
    }

    #[test]
    fn every_category_is_reachable_and_derived_from_content() {
        let cases = [
            (
                "Some window",
                "Move or resize any window with Alt and drag",
                &["*"][..],
                "Janelas e multitarefa",
            ),
            (
                "SameFolderOnly",
                "Stop File Explorer from opening duplicate windows",
                &["explorer.exe"][..],
                "Explorador de arquivos",
            ),
            (
                "Zone",
                "Adds a clock widget to the desktop",
                &["windhawk.exe"][..],
                "Centro de notificações",
            ),
            (
                "Start",
                "Opens the Start menu on hover",
                &["StartMenuExperienceHost.exe"][..],
                "Menu Iniciar",
            ),
            (
                "Taskbar",
                "Changes taskbar icons and system tray",
                &["explorer.exe"][..],
                "Barra de tarefas",
            ),
            (
                "Dark",
                "Dark mode theme with acrylic transparency",
                &["*"][..],
                "Aparência e temas",
            ),
            (
                "Keys",
                "Custom keyboard shortcuts and mouse scroll",
                &["*"][..],
                "Entrada, teclado e rato",
            ),
            (
                "Mixer",
                "Audio volume and media player overlay",
                &["*"][..],
                "Áudio e mídia",
            ),
            (
                "Chrome",
                "Adds tabs to the Chrome browser",
                &["chrome.exe"][..],
                "Navegadores",
            ),
            (
                "Word",
                "Fixes dark mode in Microsoft Word and Excel",
                &["winword.exe"][..],
                "Microsoft Office",
            ),
            (
                "Photoshop",
                "Customizes the Adobe Photoshop interface",
                &["Photoshop.exe"][..],
                "Adobe e aplicativos multimídia",
            ),
            (
                "Code",
                "Better terminal experience for Visual Studio Code",
                &["Code.exe"][..],
                "Aplicativos de desenvolvimento",
            ),
            (
                "Steam",
                "Improves the Steam game overlay",
                &["steam.exe"][..],
                "Jogos",
            ),
            (
                "Properties",
                "Restores the classic control panel context menu",
                &["*"][..],
                "Configurações e contexto",
            ),
            (
                "Helper",
                "Adds a small background utility",
                &["windhawk.exe"][..],
                "Sistema e utilitários gerais",
            ),
            (
                "Mystery",
                "Does something undocumented",
                &["unknown.exe"][..],
                "Outros aplicativos",
            ),
        ];
        for (name, description, include, expected) in cases {
            let include: Vec<String> = include.iter().map(|value| (*value).to_owned()).collect();
            assert_eq!(
                classify_category(name, description, &include),
                expected,
                "classificação de '{name}'"
            );
        }
        let mut seen: Vec<&str> = CATEGORIES.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 16);
    }

    #[test]
    fn combined_filters_narrow_results() {
        let mods = sample_catalog();
        let mut installed = HashMap::new();
        installed.insert("taskbar-fancy".to_owned(), "1.0.0".to_owned());
        installed.insert("alt-tab-plus".to_owned(), "2.0.0-beta.1".to_owned());

        let query = CatalogQuery {
            search: "alice".to_owned(),
            ..CatalogQuery::default()
        };
        let result = filter_mods(&mods, &query, &installed, Some("alt-tab-plus"));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "taskbar-fancy");

        let query = CatalogQuery {
            category: Some("Menu Iniciar".to_owned()),
            ..CatalogQuery::default()
        };
        let result = filter_mods(&mods, &query, &installed, None);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "new-submission");

        let query = CatalogQuery {
            status: CatalogStatus::UpdatesAvailable,
            ..CatalogQuery::default()
        };
        let result = filter_mods(&mods, &query, &installed, None);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "taskbar-fancy");

        let query = CatalogQuery {
            status: CatalogStatus::PreRelease,
            ..CatalogQuery::default()
        };
        let result = filter_mods(&mods, &query, &installed, None);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "alt-tab-plus");

        let query = CatalogQuery {
            status: CatalogStatus::Active,
            ..CatalogQuery::default()
        };
        let result = filter_mods(&mods, &query, &installed, Some("alt-tab-plus"));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "alt-tab-plus");

        let query = CatalogQuery {
            status: CatalogStatus::Disabled,
            ..CatalogQuery::default()
        };
        let result = filter_mods(&mods, &query, &installed, Some("alt-tab-plus"));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "taskbar-fancy");

        let query = CatalogQuery {
            status: CatalogStatus::External,
            ..CatalogQuery::default()
        };
        assert_eq!(filter_mods(&mods, &query, &installed, None).len(), 1);

        let query = CatalogQuery {
            status: CatalogStatus::Official,
            ..CatalogQuery::default()
        };
        assert_eq!(filter_mods(&mods, &query, &installed, None).len(), 3);

        let query = CatalogQuery {
            status: CatalogStatus::NotInstalled,
            ..CatalogQuery::default()
        };
        assert_eq!(filter_mods(&mods, &query, &installed, None).len(), 2);

        let query = CatalogQuery {
            process: Some("explorer.exe".to_owned()),
            architecture: Some("x86-64".to_owned()),
            license: Some("MIT".to_owned()),
            ..CatalogQuery::default()
        };
        assert_eq!(filter_mods(&mods, &query, &installed, None).len(), 2);
    }

    #[test]
    fn pre_release_and_dates_are_formatted() {
        assert!(is_pre_release("2.0.0-alpha.1"));
        assert!(is_pre_release("1.2.0-rc.1"));
        assert!(is_pre_release("2.0-beta"));
        assert!(!is_pre_release("1.2.3"));
        assert!(!is_pre_release(""));
        assert_eq!(format_date_ms(0), "-");
        // 2023-11-14T22:13:20Z
        assert_eq!(format_date_ms(1_700_000_000_000), "2023-11-14");
    }

    #[test]
    fn parses_versions_and_hashes() {
        let versions =
            parse_versions(r#"[{"version":"1.0","timestamp":10},{"version":"1.1"}]"#).unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].version, "1.0");
        assert_eq!(versions[0].timestamp, 10);
        assert_eq!(versions[1].timestamp, 0);
        assert!(parse_versions("{}").is_err());
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(normalize_crlf("a\r\nb\rc\nd"), "a\r\nb\r\nc\r\nd");
    }

    #[test]
    #[ignore = "requer acesso à rede (mods.windhawk.net)"]
    fn live_catalog_smoke() {
        let load = fetch_catalog("pt").expect("catálogo oficial");
        assert!(load.mods.len() > 800, "catálogo inesperadamente pequeno");
        assert!(
            load.mods.iter().any(|item| item.external),
            "catálogo externo devia ser combinado"
        );
        for category in CATEGORIES {
            assert!(
                load.mods.iter().any(|item| item.category == category),
                "nenhum mod na categoria '{category}'"
            );
        }
        let versions = fetch_mod_versions("alt-tab-delayer").expect("versions.json");
        assert!(!versions.is_empty());
        let source = fetch_mod_source(
            load.mods
                .iter()
                .find(|item| item.id == "alt-tab-delayer")
                .expect("alt-tab-delayer no catálogo"),
        )
        .expect("código-fonte .wh.cpp");
        assert!(source.contains("==WindhawkMod=="));
        if let Some(external) = load
            .mods
            .iter()
            .find(|item| item.external && item.source_url.is_some() && item.source_sha256.is_some())
        {
            let text = fetch_mod_source(external).expect("fonte externa verificada por sha256");
            assert!(text.contains("==WindhawkMod=="));
        }
        // Idioma sem catálogo localizado (404) deve cair para catalog.json.
        let english = fetch_catalog("en").expect("fallback catalog.json");
        assert!(english.mods.len() > 800);
    }

    #[test]
    fn native_themes_are_merged_into_catalog_without_duplicates() {
        let mods = with_native_themes(sample_catalog());
        assert_eq!(
            mods.len(),
            sample_catalog().len() + paperpc_mod_engine::TASKBAR_THEMES.len()
        );
        let native = mods.iter().find(|item| item.native_theme).unwrap();
        assert_eq!(native.category, "Barra de tarefas");
        assert_eq!(native.processes(), vec!["explorer.exe"]);
        assert_eq!(native.architectures(), vec!["x86-64"]);
        assert_eq!(native.license, "GPL-3.0");
        let merged_again = with_native_themes(mods.clone());
        assert_eq!(merged_again.len(), mods.len());
    }

    #[test]
    fn cache_roundtrip() {
        let dir = std::env::temp_dir().join(format!("paperpc-catalog-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.json");
        let mods = sample_catalog();
        let cache = CatalogCache {
            fetched_at: 42,
            mods: mods.clone(),
        };
        save_cache(&settings, &cache).unwrap();
        let loaded = load_cache(&settings).unwrap();
        assert_eq!(loaded.fetched_at, 42);
        assert_eq!(loaded.mods, mods);
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn parses_mod_readme_images_and_detail_fallback() {
        let item = CatalogMod {
            id: "windows-11-settings-styler".to_owned(),
            name: "Windows 11 Settings Styler".to_owned(),
            description: "Styles the Settings app".to_owned(),
            author: "m417z".to_owned(),
            version: "1.2.1".to_owned(),
            published: 0,
            updated: 0,
            users: 10,
            rating: 9,
            include: vec!["SystemSettings.exe".to_owned()],
            exclude: Vec::new(),
            architecture: vec!["x86-64".to_owned()],
            github: "https://github.com/m417z".to_owned(),
            homepage: String::new(),
            license: "MIT".to_owned(),
            external: false,
            submitted: false,
            pull_request: None,
            source_url: None,
            source_sha256: None,
            nuked: String::new(),
            featured: false,
            category: "Aparência e temas".to_owned(),
            native_theme: false,
        };
        let detail = fallback_detail(&item);
        assert_eq!(detail.title, "Windows 11 Settings Styler");
        assert_eq!(detail.process, "SystemSettings.exe");
        assert!(detail
            .source_url
            .as_deref()
            .unwrap()
            .ends_with("windows-11-settings-styler.wh.cpp"));
        let images = parse_markdown_images(
            "![Dense theme](https://example.com/dense.png) and ![x](relative.png) ![B](http://example.com/b.jpg)",
        );
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].url, "https://example.com/dense.png");
        assert_eq!(images[0].caption.as_deref(), Some("Dense theme"));
        assert_eq!(images[1].url, "http://example.com/b.jpg");
    }
}
