//! Deteção, leitura e gestão básica de uma instalação Windhawk.
//!
//! Adapted from Windhawk (https://github.com/ramensoftware/windhawk), GPL-3.0;
//! see NOTICE.
//!
//! Este módulo lê ficheiros (`windhawk.ini` e `<appData>\Engine\Mods`) e
//! chaves de registo em leitura; `set_mod_enabled` altera apenas a chave
//! `Disabled` do mod indicado (INI portátil ou valor `REG_DWORD` no registo).
//! Não executa processos, não descarrega mods e não eleva privilégios.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use paperpc_platform_windows::system::{
    hklm_enum_subkeys, hklm_read_values, hklm_set_dword, RegistryValue,
};

/// Secção de um documento INI com as entradas pela ordem do ficheiro.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IniSection {
    pub name: String,
    pub entries: Vec<(String, String)>,
}

impl IniSection {
    /// Devolve o valor da primeira entrada com o nome dado (sem distinguir
    /// maiúsculas/minúsculas).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value.as_str())
    }
}

/// Documento INI genérico: secções e entradas com nomes case-insensitive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IniDocument {
    sections: Vec<IniSection>,
}

impl IniDocument {
    /// Interpreta texto INI.
    ///
    /// Ignora linhas vazias e comentários iniciados por `;` ou `#`, aceita
    /// nomes de secção/chave sem distinguir maiúsculas/minúsculas, remove aspas
    /// envolventes dos valores e junta secções repetidas.
    pub fn parse(text: &str) -> Self {
        let mut document = Self::default();
        let mut current: Option<usize> = None;

        for raw_line in text.lines() {
            let line = raw_line.trim().trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }

            if line.starts_with('[') && line.ends_with(']') {
                let name = line[1..line.len() - 1].trim().to_owned();
                current = Some(
                    match document
                        .sections
                        .iter()
                        .position(|section| section.name.eq_ignore_ascii_case(&name))
                    {
                        Some(index) => index,
                        None => {
                            document.sections.push(IniSection {
                                name,
                                entries: Vec::new(),
                            });
                            document.sections.len() - 1
                        }
                    },
                );
                continue;
            }

            let Some(index) = current else {
                continue;
            };
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }
            let value = unquote(value.trim()).to_owned();
            document.sections[index]
                .entries
                .push((key.to_owned(), value));
        }

        document
    }

    /// Devolve a secção com o nome dado (sem distinguir maiúsculas/minúsculas).
    pub fn section(&self, name: &str) -> Option<&IniSection> {
        self.sections
            .iter()
            .find(|section| section.name.eq_ignore_ascii_case(name))
    }
}

/// Valores relevantes da secção `[Storage]` de `windhawk.ini`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindhawkIni {
    pub portable: bool,
    pub app_data_path: Option<String>,
    pub engine_path: Option<String>,
    pub registry_key: Option<String>,
    pub compiler_path: Option<String>,
    pub ui_path: Option<String>,
}

/// Interpreta o texto de `windhawk.ini`.
///
/// Usa o parser INI genérico e só considera a secção `[Storage]`.
pub fn parse_windhawk_ini(text: &str) -> WindhawkIni {
    let document = IniDocument::parse(text);
    let mut ini = WindhawkIni::default();
    let Some(storage) = document.section("Storage") else {
        return ini;
    };

    for (key, value) in &storage.entries {
        let value = value.as_str();
        match key.to_ascii_lowercase().as_str() {
            "portable" => {
                ini.portable = match value.to_ascii_lowercase().as_str() {
                    "1" | "true" => true,
                    "0" | "false" | "" => false,
                    _ => ini.portable,
                };
            }
            "appdatapath" => ini.app_data_path = non_empty(value),
            "enginepath" => ini.engine_path = non_empty(value),
            "registrykey" => ini.registry_key = non_empty(value),
            "compilerpath" => ini.compiler_path = non_empty(value),
            "uipath" => ini.ui_path = non_empty(value),
            _ => {}
        }
    }

    ini
}

fn unquote(value: &str) -> &str {
    for quote in ['"', '\''] {
        if value.len() >= 2 && value.starts_with(quote) && value.ends_with(quote) {
            return &value[1..value.len() - 1];
        }
    }
    value
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

/// Descodifica os bytes de `windhawk.ini`, detectando BOM UTF-16LE e UTF-8.
///
/// Sem BOM tenta UTF-8 estrito e, em caso de falha, usa Windows-1252 como
/// fallback. Devolve erro legível para UTF-16 inválido ou UTF-8 com BOM inválido.
pub fn decode_ini_bytes(bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let payload = &bytes[2..];
        if payload.len() % 2 != 0 {
            return Err("windhawk.ini UTF-16LE com comprimento ímpar".to_owned());
        }
        let units: Vec<u16> = payload
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16(&units)
            .map_err(|_| "windhawk.ini UTF-16LE com sequência inválida".to_owned());
    }

    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(bytes[3..].to_vec())
            .map_err(|_| "windhawk.ini UTF-8 com BOM inválido".to_owned());
    }

    match String::from_utf8(bytes.to_vec()) {
        Ok(text) => Ok(text),
        Err(_) => Ok(decode_windows_1252(bytes)),
    }
}

fn decode_windows_1252(bytes: &[u8]) -> String {
    const EXTRA: [char; 32] = [
        '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}',
        '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    ];
    bytes
        .iter()
        .map(|&byte| {
            if (0x80..=0x9F).contains(&byte) {
                EXTRA[(byte - 0x80) as usize]
            } else {
                char::from(byte)
            }
        })
        .collect()
}

/// Lê `<root>\windhawk.ini` e devolve os valores da secção `[Storage]`.
///
/// As variáveis de ambiente `%VAR%` nos campos de caminho são expandidas.
pub fn read_windhawk_ini(root: &Path) -> Result<WindhawkIni, String> {
    let path = root.join("windhawk.ini");
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
    let text = decode_ini_bytes(&bytes)?;
    let mut ini = parse_windhawk_ini(&text);
    ini.app_data_path = ini.app_data_path.as_deref().map(expand_env_vars);
    ini.engine_path = ini.engine_path.as_deref().map(expand_env_vars);
    ini.registry_key = ini.registry_key.as_deref().map(expand_env_vars);
    ini.compiler_path = ini.compiler_path.as_deref().map(expand_env_vars);
    ini.ui_path = ini.ui_path.as_deref().map(expand_env_vars);
    Ok(ini)
}

/// Expande referências `%VAR%` usando o ambiente do processo.
///
/// Se a variável não existir, a referência é mantida tal como está.
pub fn expand_env_vars(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(expanded) => result.push_str(&expanded),
                    Err(_) => {
                        result.push('%');
                        result.push_str(name);
                        result.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                result.push('%');
                rest = after;
            }
        }
    }
    result.push_str(rest);
    result
}

/// Um diretório é uma raiz Windhawk válida se contiver `windhawk.ini`.
pub fn is_windhawk_root(root: &Path) -> bool {
    root.join("windhawk.ini").is_file()
}

/// Estado da deteção de uma instalação Windhawk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindhawkStatus {
    NotInstalled,
    Installed {
        root: PathBuf,
        portable: bool,
        app_data_path: Option<PathBuf>,
        registry_key: Option<String>,
        ini: WindhawkIni,
    },
}

/// Tenta os candidatos pela ordem dada e devolve o primeiro root válido.
pub fn detect_installation_in(candidates: &[PathBuf]) -> WindhawkStatus {
    for root in candidates {
        if !is_windhawk_root(root) {
            continue;
        }
        let Ok(ini) = read_windhawk_ini(root) else {
            continue;
        };
        return WindhawkStatus::Installed {
            root: root.clone(),
            portable: ini.portable,
            app_data_path: ini.app_data_path.as_ref().map(PathBuf::from),
            registry_key: ini.registry_key.clone(),
            ini,
        };
    }
    WindhawkStatus::NotInstalled
}

/// Deteta uma instalação Windhawk sem registo do Windows nem processos.
///
/// Ordem: `WINDHAWK_APP_ROOT`, `%ProgramFiles%\Windhawk`,
/// `%ProgramFiles(x86)%\Windhawk`.
pub fn detect_installation() -> WindhawkStatus {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(root) = std::env::var("WINDHAWK_APP_ROOT") {
        if !root.trim().is_empty() {
            candidates.push(PathBuf::from(root));
        }
    }
    for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(base) = std::env::var(variable) {
            if !base.trim().is_empty() {
                candidates.push(PathBuf::from(base).join("Windhawk"));
            }
        }
    }
    detect_installation_in(&candidates)
}

/// Mod Windhawk lido read-only do armazenamento (INI portátil ou registo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindhawkMod {
    pub id: String,
    pub disabled: bool,
    pub version: Option<String>,
    pub library_file: Option<String>,
}

/// Valor de uma definição de mod Windhawk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindhawkSettingValue {
    Text(String),
    Integer(i64),
}

fn parse_ini_bool(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true")
}

fn mod_from_document(id: &str, document: &IniDocument) -> WindhawkMod {
    let section = document.section("Mod");
    let disabled = section
        .and_then(|section| section.get("Disabled"))
        .map(parse_ini_bool)
        .unwrap_or(false);
    let version = section
        .and_then(|section| section.get("Version"))
        .and_then(non_empty);
    let library_file = section
        .and_then(|section| section.get("LibraryFileName"))
        .and_then(non_empty);
    WindhawkMod {
        id: id.to_owned(),
        disabled,
        version,
        library_file,
    }
}

fn registry_base(registry_key: Option<&str>) -> String {
    registry_key
        .map(|key| key.trim().trim_matches('\\'))
        .filter(|key| !key.is_empty())
        .unwrap_or("SOFTWARE\\Windhawk")
        .to_owned()
}

fn registry_text_value(value: &RegistryValue) -> Option<String> {
    match value {
        RegistryValue::Text(text) => non_empty(text),
        RegistryValue::Dword(number) => Some(number.to_string()),
    }
}

fn mod_from_registry_values(id: &str, values: &[(String, RegistryValue)]) -> WindhawkMod {
    let find = |name: &str| {
        values
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    };
    let disabled = match find("Disabled") {
        Some(RegistryValue::Dword(value)) => *value != 0,
        Some(RegistryValue::Text(text)) => parse_ini_bool(text),
        None => false,
    };
    let version = find("Version").and_then(registry_text_value);
    let library_file = find("LibraryFileName").and_then(registry_text_value);
    WindhawkMod {
        id: id.to_owned(),
        disabled,
        version,
        library_file,
    }
}

/// Lista os mods instalados no Windhawk, sem escrever nem elevar.
///
/// - `NotInstalled` -> vazio;
/// - portátil -> `<app_data>\Engine\Mods\*.ini`;
/// - registo -> subchaves de `HKLM\<registry_key ou SOFTWARE\Windhawk>\Engine\Mods`.
///
/// O resultado é ordenado por `id`.
pub fn list_mods(status: &WindhawkStatus) -> Vec<WindhawkMod> {
    match status {
        WindhawkStatus::NotInstalled => Vec::new(),
        WindhawkStatus::Installed {
            portable: true,
            app_data_path: Some(app_data),
            ..
        } => {
            let mods_dir = app_data.join("Engine").join("Mods");
            let Ok(entries) = std::fs::read_dir(&mods_dir) else {
                return Vec::new();
            };
            let mut mods = Vec::new();
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let is_ini = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"));
                if !is_ini {
                    continue;
                }
                let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                let Ok(text) = decode_ini_bytes(&bytes) else {
                    continue;
                };
                let document = IniDocument::parse(&text);
                mods.push(mod_from_document(id, &document));
            }
            mods.sort_by(|left, right| left.id.cmp(&right.id));
            mods
        }
        WindhawkStatus::Installed {
            portable: true,
            app_data_path: None,
            ..
        } => Vec::new(),
        WindhawkStatus::Installed {
            portable: false,
            registry_key,
            ..
        } => {
            let root = format!("{}\\Engine\\Mods", registry_base(registry_key.as_deref()));
            let Ok(ids) = hklm_enum_subkeys(&root) else {
                return Vec::new();
            };
            let mut mods = Vec::new();
            for id in ids {
                let Ok(values) = hklm_read_values(&format!("{root}\\{id}")) else {
                    continue;
                };
                mods.push(mod_from_registry_values(&id, &values));
            }
            mods.sort_by(|left, right| left.id.cmp(&right.id));
            mods
        }
    }
}

/// Valida um identificador de mod (não vazio, sem `.`/`..`, separadores de
/// caminho, `:` ou caracteres de controlo).
pub fn is_valid_mod_id(mod_id: &str) -> bool {
    if mod_id.is_empty() || mod_id == "." || mod_id.contains("..") {
        return false;
    }
    !mod_id
        .chars()
        .any(|character| matches!(character, '/' | '\\' | ':' | '\0') || character.is_control())
}

/// Lê as definições de um mod Windhawk, sem escrever nem elevar.
///
/// Um `mod_id` inválido (vazio, com separadores de caminho ou `..`) devolve um
/// mapa vazio.
pub fn read_mod_settings(
    status: &WindhawkStatus,
    mod_id: &str,
) -> BTreeMap<String, WindhawkSettingValue> {
    let mut settings = BTreeMap::new();
    if !is_valid_mod_id(mod_id) {
        return settings;
    }

    match status {
        WindhawkStatus::NotInstalled => settings,
        WindhawkStatus::Installed {
            portable: true,
            app_data_path: Some(app_data),
            ..
        } => {
            let path = app_data
                .join("Engine")
                .join("Mods")
                .join(format!("{mod_id}.ini"));
            let Ok(bytes) = std::fs::read(&path) else {
                return settings;
            };
            let Ok(text) = decode_ini_bytes(&bytes) else {
                return settings;
            };
            let document = IniDocument::parse(&text);
            if let Some(section) = document.section("Settings") {
                for (key, value) in &section.entries {
                    settings
                        .entry(key.clone())
                        .or_insert_with(|| WindhawkSettingValue::Text(value.clone()));
                }
            }
            settings
        }
        WindhawkStatus::Installed {
            portable: true,
            app_data_path: None,
            ..
        } => settings,
        WindhawkStatus::Installed {
            portable: false,
            registry_key,
            ..
        } => {
            let subkey = format!(
                "{}\\Engine\\Mods\\{mod_id}\\Settings",
                registry_base(registry_key.as_deref())
            );
            let Ok(values) = hklm_read_values(&subkey) else {
                return settings;
            };
            for (name, value) in values {
                let converted = match value {
                    RegistryValue::Text(text) => WindhawkSettingValue::Text(text),
                    RegistryValue::Dword(number) => {
                        WindhawkSettingValue::Integer(i64::from(number))
                    }
                };
                settings.entry(name).or_insert(converted);
            }
            settings
        }
    }
}

/// Limite de tamanho para um ficheiro de tema/configuração YAML.
pub const MAX_THEME_FILE_BYTES: usize = 256 * 1024;

/// Lê um ficheiro de tema/configuração (YAML/texto) com limite de 256 KiB.
///
/// Remove um BOM UTF-8 no início (`\u{feff}`) e rejeita bytes NUL ou UTF-8
/// inválido com erro legível. Não escreve nada.
pub fn load_theme_file(path: &Path) -> Result<String, String> {
    use std::io::Read;

    let display = path.display();
    let file = std::fs::File::open(path)
        .map_err(|error| format!("não foi possível abrir '{display}': {error}"))?;
    let mut bytes = Vec::new();
    let mut limited = file.take((MAX_THEME_FILE_BYTES + 1) as u64);
    limited
        .read_to_end(&mut bytes)
        .map_err(|error| format!("não foi possível ler '{display}': {error}"))?;
    if bytes.len() > MAX_THEME_FILE_BYTES {
        return Err(format!(
            "'{display}' excede o limite de {} KiB para ficheiros de tema",
            MAX_THEME_FILE_BYTES / 1024
        ));
    }
    if bytes.contains(&0) {
        return Err(format!(
            "'{display}' contém bytes NUL; escolhe um ficheiro de texto YAML"
        ));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("'{display}' não é UTF-8 válido"))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

/// Devolve a chave de definição `theme` (case-insensitive), se existir.
pub fn theme_setting_key(settings: &BTreeMap<String, WindhawkSettingValue>) -> Option<String> {
    settings
        .keys()
        .find(|key| key.eq_ignore_ascii_case("theme"))
        .cloned()
}

/// Pré-visualização de uma definição para a UI: inteiros como número; texto
/// colapsado numa linha e truncado com `…` se exceder `max_chars`.
pub fn setting_value_preview(value: &WindhawkSettingValue, max_chars: usize) -> String {
    let raw = match value {
        WindhawkSettingValue::Integer(number) => number.to_string(),
        WindhawkSettingValue::Text(text) => text
            .chars()
            .map(|character| {
                if character == '\n' || character == '\r' {
                    ' '
                } else {
                    character
                }
            })
            .collect(),
    };
    if max_chars == 0 {
        return String::new();
    }
    if raw.chars().count() <= max_chars {
        raw
    } else {
        let mut preview: String = raw.chars().take(max_chars - 1).collect();
        preview.push('…');
        preview
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IniEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
}

fn ini_encoding(bytes: &[u8]) -> IniEncoding {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        IniEncoding::Utf16Le
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        IniEncoding::Utf8Bom
    } else {
        IniEncoding::Utf8
    }
}

fn encode_ini_text(text: &str, encoding: IniEncoding) -> Vec<u8> {
    match encoding {
        IniEncoding::Utf8 => text.as_bytes().to_vec(),
        IniEncoding::Utf8Bom => {
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(text.as_bytes());
            bytes
        }
        IniEncoding::Utf16Le => {
            let mut bytes = vec![0xFF, 0xFE];
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes
        }
    }
}

/// Actualiza (ou cria) `Disabled` na secção `[Mod]` preservando o resto do
/// texto, incluindo comentários, outras secções e o estilo de fim de linha.
fn update_ini_disabled(text: &str, disabled: bool) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let value = if disabled { "1" } else { "0" };
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();

    let mut in_mod = false;
    let mut has_mod = false;
    let mut mod_insert_at: Option<usize> = None;
    let mut disabled_index: Option<usize> = None;

    for (index, raw) in lines.iter().enumerate() {
        let content = raw.trim_end_matches(['\r', '\n']);
        let line = content.trim_start_matches('\u{feff}').trim();
        if line.starts_with('[') && line.ends_with(']') {
            let name = line[1..line.len() - 1].trim();
            in_mod = name.eq_ignore_ascii_case("Mod");
            if in_mod && !has_mod {
                has_mod = true;
                mod_insert_at = Some(index + 1);
            }
            continue;
        }
        if !in_mod || line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        mod_insert_at = Some(index + 1);
        if let Some((key, _)) = line.split_once('=') {
            if key.trim().eq_ignore_ascii_case("Disabled") && disabled_index.is_none() {
                disabled_index = Some(index);
            }
        }
    }

    if let Some(index) = disabled_index {
        let raw = &lines[index];
        let ending = if raw.ends_with("\r\n") {
            "\r\n"
        } else if raw.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let content = raw.trim_end_matches(['\r', '\n']);
        let indent_len = content.len() - content.trim_start().len();
        let indent = &content[..indent_len];
        lines[index] = format!("{indent}Disabled={value}{ending}");
    } else if has_mod {
        let mut insert_at = mod_insert_at.unwrap_or(0);
        let new_line = format!("Disabled={value}{newline}");
        if insert_at > 0 && !lines[insert_at - 1].ends_with('\n') {
            lines[insert_at - 1].push_str(newline);
        }
        if insert_at > lines.len() {
            insert_at = lines.len();
        }
        lines.insert(insert_at, new_line);
    } else {
        let mut result = text.to_owned();
        if !result.is_empty() && !result.ends_with('\n') {
            result.push_str(newline);
        }
        result.push_str(&format!("[Mod]{newline}Disabled={value}{newline}"));
        return result;
    }

    lines.concat()
}

fn write_ini_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("caminho inválido '{}'", path.display()))?;
    let temporary = path.with_file_name(format!("{file_name}.tmp"));
    std::fs::write(&temporary, bytes).map_err(|error| {
        format!(
            "não foi possível escrever '{}': {error}",
            temporary.display()
        )
    })?;
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!(
            "não foi possível substituir '{}': {error}",
            path.display()
        ));
    }
    Ok(())
}

fn is_access_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("negado")
        || lower.contains("denied")
        || lower.contains("access")
        || lower.contains("administrador")
}

/// Ativa ou desativa um mod Windhawk já instalado.
///
/// - `enabled = true` escreve `Disabled=0`; `enabled = false` escreve
///   `Disabled=1`.
/// - Portátil: actualiza `<appData>\Engine\Mods\<mod_id>.ini` de forma atómica.
/// - Registo: escreve `Disabled` (`REG_DWORD`) em
///   `HKLM\<registry_key ou SOFTWARE\Windhawk>\Engine\Mods\<mod_id>`.
///
/// Nunca eleva privilégios; erros de acesso explicam que é necessário
/// executar como administrador ou usar a aplicação Windhawk.
pub fn set_mod_enabled(status: &WindhawkStatus, mod_id: &str, enabled: bool) -> Result<(), String> {
    if !is_valid_mod_id(mod_id) {
        return Err(format!("identificador de mod inválido: '{mod_id}'"));
    }

    match status {
        WindhawkStatus::NotInstalled => Err(
            "o Windhawk não está instalado/detetado; não é possível alterar mods".to_owned(),
        ),
        WindhawkStatus::Installed {
            portable: true,
            app_data_path: Some(app_data),
            ..
        } => {
            let path = app_data
                .join("Engine")
                .join("Mods")
                .join(format!("{mod_id}.ini"));
            if !path.is_file() {
                return Err(format!(
                    "o mod '{mod_id}' não existe em '{}'",
                    path.display()
                ));
            }
            let bytes = std::fs::read(&path).map_err(|error| {
                if error.kind() == std::io::ErrorKind::PermissionDenied {
                    format!(
                        "sem permissões para ler '{}'; executa o PaperPC como administrador ou usa a aplicação Windhawk",
                        path.display()
                    )
                } else {
                    format!("não foi possível ler '{}': {error}", path.display())
                }
            })?;
            let encoding = ini_encoding(&bytes);
            let text = decode_ini_bytes(&bytes)?;
            let updated = update_ini_disabled(&text, !enabled);
            let encoded = encode_ini_text(&updated, encoding);
            write_ini_atomic(&path, &encoded).map_err(|error| {
                if is_access_error(&error) {
                    format!(
                        "{error}; executa o PaperPC como administrador ou usa a aplicação Windhawk"
                    )
                } else {
                    error
                }
            })
        }
        WindhawkStatus::Installed {
            portable: true,
            app_data_path: None,
            ..
        } => Err(
            "a instalação portátil do Windhawk não indica AppDataPath; não é possível localizar os mods"
                .to_owned(),
        ),
        WindhawkStatus::Installed {
            portable: false,
            registry_key,
            ..
        } => {
            let subkey = format!(
                "{}\\Engine\\Mods\\{mod_id}",
                registry_base(registry_key.as_deref())
            );
            hklm_set_dword(&subkey, "Disabled", if enabled { 0 } else { 1 }).map_err(|error| {
                if is_access_error(&error) {
                    format!(
                        "não foi possível alterar o mod '{mod_id}' no registo: {error}. Executa o PaperPC como administrador ou usa a aplicação Windhawk."
                    )
                } else {
                    format!("não foi possível alterar o mod '{mod_id}' no registo: {error}")
                }
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "paperpc-windhawk-test-{label}-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_utf8_ini_with_comments_and_case_insensitive_names() {
        let text = concat!(
            "\u{feff}; comentário\r\n",
            "# outro comentário\r\n",
            "[Outra]\r\n",
            "Portable=0\r\n",
            "[storage]\r\n",
            "PORTABLE = 1\r\n",
            "AppDataPath=\"C:\\Users\\teste\\AppData\\Windhawk\"\r\n",
            "enginepath = 'C:\\Teste\\Engine'\r\n",
            "RegistryKey=Software\\Windhawk\r\n",
            "; ignorar\r\n",
            "CompilerPath=\r\n",
        );
        let ini = parse_windhawk_ini(text);
        assert!(ini.portable);
        assert_eq!(
            ini.app_data_path.as_deref(),
            Some("C:\\Users\\teste\\AppData\\Windhawk")
        );
        assert_eq!(ini.engine_path.as_deref(), Some("C:\\Teste\\Engine"));
        assert_eq!(ini.registry_key.as_deref(), Some("Software\\Windhawk"));
        assert_eq!(ini.compiler_path, None);
        assert_eq!(ini.ui_path, None);
    }

    #[test]
    fn portable_accepts_boolean_words() {
        assert!(parse_windhawk_ini("[Storage]\nPortable=true\n").portable);
        assert!(parse_windhawk_ini("[Storage]\nPortable=TRUE\n").portable);
        assert!(!parse_windhawk_ini("[Storage]\nPortable=false\n").portable);
        assert!(!parse_windhawk_ini("[Storage]\nPortable=0\n").portable);
        assert!(!parse_windhawk_ini("[Storage]\nEnginePath=C:\\x\n").portable);
    }

    #[test]
    fn decodes_utf16le_with_bom() {
        let text = "[Storage]\r\nPortable=1\r\nRegistryKey=Software\\Windhawk\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode_ini_bytes(&bytes).unwrap();
        assert_eq!(decoded, text);
        let ini = parse_windhawk_ini(&decoded);
        assert!(ini.portable);
        assert_eq!(ini.registry_key.as_deref(), Some("Software\\Windhawk"));
    }

    #[test]
    fn decodes_utf8_bom_and_plain_bytes() {
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(b"[Storage]\nPortable=0\n");
        assert_eq!(
            decode_ini_bytes(&with_bom).unwrap(),
            "[Storage]\nPortable=0\n"
        );
        assert_eq!(decode_ini_bytes(b"[Storage]\n").unwrap(), "[Storage]\n");
        // Fallback Windows-1252 para bytes não UTF-8.
        assert!(decode_ini_bytes(&[0x41, 0xE9, 0x42])
            .unwrap()
            .contains('\u{00E9}'));
    }

    #[test]
    fn rejects_invalid_utf16le() {
        assert!(decode_ini_bytes(&[0xFF, 0xFE, 0x41]).is_err());
        // Surrogate isolado.
        assert!(decode_ini_bytes(&[0xFF, 0xFE, 0x00, 0xD8]).is_err());
    }

    #[test]
    fn detects_root() {
        let root = temp_root("root");
        assert!(!is_windhawk_root(&root));

        let ini_path = root.join("windhawk.ini");
        std::fs::write(&ini_path, "[Storage]\nPortable=1\n").unwrap();
        assert!(is_windhawk_root(&root));

        let ini = read_windhawk_ini(&root).unwrap();
        assert!(ini.portable);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn expands_env_vars_and_keeps_unknown() {
        std::env::set_var("PAPERPC_WINDHAWK_TEST_VAR", "C:\\Teste");
        assert_eq!(
            expand_env_vars("%PAPERPC_WINDHAWK_TEST_VAR%\\Dados"),
            "C:\\Teste\\Dados"
        );
        assert_eq!(
            expand_env_vars("%PAPERPC_NAO_EXISTE_XYZ%\\x"),
            "%PAPERPC_NAO_EXISTE_XYZ%\\x"
        );
        assert_eq!(expand_env_vars("sem variaveis"), "sem variaveis");
        assert_eq!(expand_env_vars("100%"), "100%");
        #[cfg(windows)]
        assert!(!expand_env_vars("%WINDIR%").contains("%WINDIR%"));
        std::env::remove_var("PAPERPC_WINDHAWK_TEST_VAR");
    }

    #[test]
    fn detection_picks_first_valid_candidate() {
        let base = temp_root("detect");
        let missing = base.join("missing");
        let valid = base.join("valid");
        std::fs::create_dir_all(&valid).unwrap();
        std::fs::write(
            valid.join("windhawk.ini"),
            "[Storage]\nPortable=1\nAppDataPath=%WINDIR%\\Dados\nRegistryKey=Software\\Windhawk\n",
        )
        .unwrap();

        let status = detect_installation_in(&[missing.clone(), valid.clone()]);
        match status {
            WindhawkStatus::Installed {
                root,
                portable,
                app_data_path,
                registry_key,
                ini,
            } => {
                assert_eq!(root, valid);
                assert!(portable);
                assert_eq!(registry_key.as_deref(), Some("Software\\Windhawk"));
                assert_eq!(ini.registry_key.as_deref(), Some("Software\\Windhawk"));
                #[cfg(windows)]
                {
                    let windir = std::env::var("WINDIR").unwrap();
                    assert_eq!(
                        app_data_path,
                        Some(PathBuf::from(format!("{windir}\\Dados")))
                    );
                }
                #[cfg(not(windows))]
                let _ = app_data_path;
            }
            WindhawkStatus::NotInstalled => panic!("esperava instalação válida"),
        }

        assert_eq!(
            detect_installation_in(&[missing.clone()]),
            WindhawkStatus::NotInstalled
        );
        assert_eq!(detect_installation_in(&[]), WindhawkStatus::NotInstalled);

        let _ = std::fs::remove_dir_all(&base);
    }

    fn portable_status(tmp: &Path) -> WindhawkStatus {
        WindhawkStatus::Installed {
            root: tmp.to_path_buf(),
            portable: true,
            app_data_path: Some(tmp.to_path_buf()),
            registry_key: None,
            ini: WindhawkIni::default(),
        }
    }

    #[test]
    fn parses_generic_ini_sections_case_insensitively() {
        let document =
            IniDocument::parse("[Mod]\nDisabled=0\nVersion=1.2\n[Settings]\ntheme=dark\n");
        let section = document.section("mod").unwrap();
        assert_eq!(section.get("disabled"), Some("0"));
        assert_eq!(section.get("VERSION"), Some("1.2"));
        let settings = document.section("SETTINGS").unwrap();
        assert_eq!(settings.get("Theme"), Some("dark"));
        assert!(document.section("missing").is_none());
    }

    #[test]
    fn lists_portable_mods_and_reads_settings() {
        let tmp = temp_root("portable-mods");
        let mods_dir = tmp.join("Engine").join("Mods");
        std::fs::create_dir_all(&mods_dir).unwrap();
        std::fs::write(
            mods_dir.join("alpha.ini"),
            "[Mod]\nDisabled=0\nVersion=1.2\nLibraryFileName=alpha.dll\n[Settings]\ntheme=dark\n",
        )
        .unwrap();
        std::fs::write(mods_dir.join("beta.ini"), "[Mod]\nDisabled=1\n").unwrap();

        let status = portable_status(&tmp);
        let mods = list_mods(&status);
        assert_eq!(
            mods,
            vec![
                WindhawkMod {
                    id: "alpha".to_owned(),
                    disabled: false,
                    version: Some("1.2".to_owned()),
                    library_file: Some("alpha.dll".to_owned()),
                },
                WindhawkMod {
                    id: "beta".to_owned(),
                    disabled: true,
                    version: None,
                    library_file: None,
                },
            ]
        );

        let settings = read_mod_settings(&status, "alpha");
        assert_eq!(settings.len(), 1);
        assert_eq!(
            settings.get("theme"),
            Some(&WindhawkSettingValue::Text("dark".to_owned()))
        );
        assert!(read_mod_settings(&status, "beta").is_empty());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn not_installed_and_invalid_mod_ids_return_empty() {
        assert!(list_mods(&WindhawkStatus::NotInstalled).is_empty());
        assert!(read_mod_settings(&WindhawkStatus::NotInstalled, "alpha").is_empty());

        let tmp = temp_root("invalid-mods");
        let mods_dir = tmp.join("Engine").join("Mods");
        std::fs::create_dir_all(&mods_dir).unwrap();
        std::fs::write(mods_dir.join("alpha.ini"), "[Settings]\ntheme=dark\n").unwrap();
        let status = portable_status(&tmp);
        assert!(read_mod_settings(&status, "..\\x").is_empty());
        assert!(read_mod_settings(&status, "a/b").is_empty());
        assert!(read_mod_settings(&status, "").is_empty());
        assert!(!read_mod_settings(&status, "alpha").is_empty());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(windows)]
    #[test]
    fn missing_registry_paths_return_empty_without_panicking() {
        use paperpc_platform_windows::system::{hklm_enum_subkeys, hklm_read_values};

        let missing = "SOFTWARE\\PaperPC-Teste-Nao-Existe-9f3c\\Engine\\Mods";
        assert!(hklm_enum_subkeys(missing).unwrap().is_empty());
        assert!(hklm_read_values(&format!("{missing}\\alpha\\Settings"))
            .unwrap()
            .is_empty());

        let status = WindhawkStatus::Installed {
            root: PathBuf::from("C:\\Windhawk"),
            portable: false,
            app_data_path: None,
            registry_key: Some("SOFTWARE\\PaperPC-Teste-Nao-Existe-9f3c".to_owned()),
            ini: WindhawkIni::default(),
        };
        assert!(list_mods(&status).is_empty());
        assert!(read_mod_settings(&status, "alpha").is_empty());
    }

    #[test]
    fn toggles_portable_mod_preserving_settings_and_comments() {
        let tmp = temp_root("toggle-portable");
        let mods_dir = tmp.join("Engine").join("Mods");
        std::fs::create_dir_all(&mods_dir).unwrap();
        let ini_path = mods_dir.join("alpha.ini");
        std::fs::write(
            &ini_path,
            "[Mod]\nDisabled=0\nVersion=1.2\n\n[Settings]\ntheme=dark\n",
        )
        .unwrap();

        let status = portable_status(&tmp);
        set_mod_enabled(&status, "alpha", false).unwrap();

        let mods = list_mods(&status);
        let alpha = mods.iter().find(|entry| entry.id == "alpha").unwrap();
        assert!(alpha.disabled);
        assert_eq!(alpha.version.as_deref(), Some("1.2"));
        assert_eq!(
            read_mod_settings(&status, "alpha").get("theme"),
            Some(&WindhawkSettingValue::Text("dark".to_owned()))
        );
        let text = std::fs::read_to_string(&ini_path).unwrap();
        assert!(text.contains("Disabled=1"));
        assert!(text.contains("[Settings]\ntheme=dark"));

        set_mod_enabled(&status, "alpha", true).unwrap();
        let mods = list_mods(&status);
        let alpha = mods.iter().find(|entry| entry.id == "alpha").unwrap();
        assert!(!alpha.disabled);
        let text = std::fs::read_to_string(&ini_path).unwrap();
        assert!(text.contains("Disabled=0"));
        assert!(text.contains("theme=dark"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn toggling_adds_mod_section_when_missing() {
        let tmp = temp_root("toggle-add-mod");
        let mods_dir = tmp.join("Engine").join("Mods");
        std::fs::create_dir_all(&mods_dir).unwrap();
        let ini_path = mods_dir.join("beta.ini");
        std::fs::write(&ini_path, "; comentário\n[Settings]\ntheme=dark\n").unwrap();

        let status = portable_status(&tmp);
        set_mod_enabled(&status, "beta", false).unwrap();
        let mods = list_mods(&status);
        let beta = mods.iter().find(|entry| entry.id == "beta").unwrap();
        assert!(beta.disabled);
        let text = std::fs::read_to_string(&ini_path).unwrap();
        assert!(text.starts_with("; comentário\n[Settings]\ntheme=dark\n"));
        assert!(text.contains("[Mod]\nDisabled=1"));
        assert_eq!(
            read_mod_settings(&status, "beta").get("theme"),
            Some(&WindhawkSettingValue::Text("dark".to_owned()))
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_invalid_missing_and_not_installed_mods() {
        assert!(set_mod_enabled(&WindhawkStatus::NotInstalled, "alpha", true).is_err());

        let tmp = temp_root("toggle-invalid");
        let mods_dir = tmp.join("Engine").join("Mods");
        std::fs::create_dir_all(&mods_dir).unwrap();
        std::fs::write(mods_dir.join("alpha.ini"), "[Mod]\nDisabled=0\n").unwrap();
        let status = portable_status(&tmp);

        for invalid in ["..\\x", "a/b", ""] {
            assert!(set_mod_enabled(&status, invalid, true).is_err());
        }
        assert!(set_mod_enabled(&status, "does-not-exist", true).is_err());
        assert!(mods_dir.join("alpha.ini").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(windows)]
    #[test]
    fn hklm_set_dword_missing_path_returns_error_without_creating_keys() {
        let missing = "SOFTWARE\\PaperPC-Teste-Nao-Existe-9f3c\\Engine\\Mods\\alpha";
        assert!(paperpc_platform_windows::system::hklm_set_dword(missing, "Disabled", 1).is_err());
    }

    #[test]
    fn loads_theme_yaml_with_bom_and_rejects_invalid_files() {
        let tmp = temp_root("theme-load");

        let yaml_path = tmp.join("LayerMicaUI.yaml");
        std::fs::write(&yaml_path, "theme: |\n  Mica: true\n  Accent: bluish\n").unwrap();
        let loaded = load_theme_file(&yaml_path).unwrap();
        assert_eq!(loaded, "theme: |\n  Mica: true\n  Accent: bluish\n");

        let bom_path = tmp.join("bom.yaml");
        let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
        bom_bytes.extend_from_slice(b"theme: dark\n");
        std::fs::write(&bom_path, &bom_bytes).unwrap();
        assert_eq!(load_theme_file(&bom_path).unwrap(), "theme: dark\n");

        assert!(load_theme_file(&tmp.join("missing.yaml")).is_err());

        let big_path = tmp.join("big.yaml");
        std::fs::write(&big_path, vec![b'a'; MAX_THEME_FILE_BYTES + 1]).unwrap();
        assert!(load_theme_file(&big_path).is_err());

        let exact_path = tmp.join("exact.yaml");
        std::fs::write(&exact_path, vec![b'a'; MAX_THEME_FILE_BYTES]).unwrap();
        assert_eq!(
            load_theme_file(&exact_path).unwrap().len(),
            MAX_THEME_FILE_BYTES
        );

        let nul_path = tmp.join("nul.yaml");
        std::fs::write(&nul_path, b"theme: \0dark\n").unwrap();
        assert!(load_theme_file(&nul_path).is_err());

        let bin_path = tmp.join("bin.yaml");
        std::fs::write(&bin_path, [0xFF, 0xFE, 0x41, 0x42]).unwrap();
        assert!(load_theme_file(&bin_path).is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn finds_theme_setting_key_case_insensitively() {
        let mut settings = BTreeMap::new();
        assert_eq!(theme_setting_key(&settings), None);
        settings.insert(
            "other".to_owned(),
            WindhawkSettingValue::Text("x".to_owned()),
        );
        assert_eq!(theme_setting_key(&settings), None);
        settings.insert(
            "ThEmE".to_owned(),
            WindhawkSettingValue::Text("LayerMicaUI".to_owned()),
        );
        assert_eq!(theme_setting_key(&settings).as_deref(), Some("ThEmE"));
    }

    #[test]
    fn previews_setting_values_single_line_truncated() {
        assert_eq!(
            setting_value_preview(&WindhawkSettingValue::Integer(42), 10),
            "42"
        );
        assert_eq!(
            setting_value_preview(&WindhawkSettingValue::Text("a\nb\r\nc".to_owned()), 100),
            "a b  c"
        );
        assert_eq!(
            setting_value_preview(&WindhawkSettingValue::Text("abcdefghij".to_owned()), 5),
            "abcd…"
        );
        assert_eq!(
            setting_value_preview(&WindhawkSettingValue::Text("abcde".to_owned()), 5),
            "abcde"
        );
        assert_eq!(
            setting_value_preview(&WindhawkSettingValue::Text("abc".to_owned()), 0),
            ""
        );
    }
}
