//! Personalizações Lua por plugin/widget.
//!
//! Cada item do catálogo pode ter vários ficheiros `.lua` em
//! `%APPDATA%\PaperPC\customizations\<id>\`, mas apenas um pode estar equipado
//! de cada vez (`customizations.json`). Equipar valida o ficheiro na VM Lua
//! isolada, aplica apenas `widget_options["<id>"]` ao estado ativo e mantém o
//! item ativo. O resto do ficheiro é ignorado.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use paperpc_config::{Config, WidgetOptionValue};
use serde::{Deserialize, Serialize};

pub const CUSTOMIZATIONS_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CustomizationState {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default)]
    equipped: BTreeMap<String, String>,
}

fn default_schema() -> u32 {
    CUSTOMIZATIONS_SCHEMA
}

impl Default for CustomizationState {
    fn default() -> Self {
        Self {
            schema: CUSTOMIZATIONS_SCHEMA,
            equipped: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomizationEntry {
    pub file_name: String,
    pub name: String,
    pub path: PathBuf,
    pub equipped: bool,
}

fn valid_extension_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '-' | '_'))
}

fn valid_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.is_empty()
        && name.len() <= 160
        && lower.ends_with(".lua")
        && !name.contains(['/', '\\'])
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

fn customizations_root(settings_path: &Path) -> PathBuf {
    settings_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("customizations")
}

fn state_path(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("customizations.json")
}

fn extension_dir(settings_path: &Path, extension_id: &str) -> Result<PathBuf, String> {
    if !valid_extension_id(extension_id) {
        return Err(format!(
            "identificador de extensão inválido para personalizações: '{extension_id}'"
        ));
    }
    Ok(customizations_root(settings_path).join(extension_id))
}

fn load_state(settings_path: &Path) -> CustomizationState {
    let mut state: CustomizationState = fs::read_to_string(state_path(settings_path))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    state.schema = CUSTOMIZATIONS_SCHEMA;
    state
        .equipped
        .retain(|id, file| valid_extension_id(id) && valid_file_name(file));
    state
}

fn save_state(settings_path: &Path, state: &CustomizationState) -> Result<(), String> {
    let path = state_path(settings_path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("não foi possível criar '{}': {error}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(state)
        .map_err(|error| format!("não foi possível serializar personalizações: {error}"))?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text).map_err(|error| {
        format!(
            "não foi possível escrever '{}': {error}",
            temporary.display()
        )
    })?;
    fs::rename(&temporary, &path)
        .map_err(|error| format!("não foi possível substituir '{}': {error}", path.display()))
}

/// Lista as personalizações Lua existentes para uma extensão, marcando no
/// máximo uma como equipada.
pub fn list(settings_path: &Path, extension_id: &str) -> Vec<CustomizationEntry> {
    let Ok(directory) = extension_dir(settings_path, extension_id) else {
        return Vec::new();
    };
    let equipped = load_state(settings_path)
        .equipped
        .get(extension_id)
        .cloned();
    let Ok(read) = fs::read_dir(&directory) else {
        return Vec::new();
    };
    let mut entries: Vec<CustomizationEntry> = read
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("lua"))
        })
        .filter_map(|path| {
            let file_name = path.file_name()?.to_str()?.to_owned();
            let name = path.file_stem()?.to_str()?.to_owned();
            let is_equipped = equipped.as_deref() == Some(file_name.as_str());
            Some(CustomizationEntry {
                file_name,
                name,
                path,
                equipped: is_equipped,
            })
        })
        .collect();
    entries.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    entries
}

/// Caminho de um ficheiro de personalização existente e seguro.
pub fn file_path(
    settings_path: &Path,
    extension_id: &str,
    file_name: &str,
) -> Result<PathBuf, String> {
    if !valid_file_name(file_name) {
        return Err(format!("nome de personalização inválido: '{file_name}'"));
    }
    let directory = extension_dir(settings_path, extension_id)?;
    let path = directory.join(file_name);
    if !path.is_file() {
        return Err(format!("personalização inexistente: '{}'", path.display()));
    }
    Ok(path)
}

fn notchtiva_defaults() -> BTreeMap<String, WidgetOptionValue> {
    [
        ("scale_percent", WidgetOptionValue::Integer(100)),
        (
            "alignment",
            WidgetOptionValue::Text("center".to_owned()),
        ),
        ("offset_x", WidgetOptionValue::Integer(0)),
        ("offset_y", WidgetOptionValue::Integer(0)),
        (
            "tab_order",
            WidgetOptionValue::Text(
                "music,web,notifications,widgets,shelf,clipboard,controls,launcher,calls,agents,transcribe"
                    .to_owned(),
            ),
        ),
        ("bar_style", WidgetOptionValue::Text("wave".to_owned())),
        ("theme", WidgetOptionValue::Text("obsidian".to_owned())),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

fn no_bar_defaults() -> BTreeMap<String, WidgetOptionValue> {
    [
        ("side", WidgetOptionValue::Text("right".to_owned())),
        ("width", WidgetOptionValue::Integer(280)),
        ("height", WidgetOptionValue::Integer(560)),
        (
            "font_family",
            WidgetOptionValue::Text("Segoe UI".to_owned()),
        ),
        ("font_size", WidgetOptionValue::Integer(14)),
        (
            "require_fullscreen",
            WidgetOptionValue::Boolean(false),
        ),
        ("edge_trigger_px", WidgetOptionValue::Integer(24)),
        (
            "apps",
            WidgetOptionValue::Text(
                "trash=Lixeira=builtin:trash|taskmgr=Gestor de Tarefas=taskmgr.exe|spotify=Spotify=spotify.exe|last-screenshot=Última Captura=builtin:last_screenshot"
                    .to_owned(),
            ),
        ),
        (
            "icons",
            WidgetOptionValue::Text(
                "trash=T|taskmgr=G|spotify=S|last-screenshot=C".to_owned(),
            ),
        ),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

fn default_options(extension_id: &str) -> Result<BTreeMap<String, WidgetOptionValue>, String> {
    match extension_id {
        "notchtiva" => Ok(notchtiva_defaults()),
        "windows-no-bar-helper" => Ok(no_bar_defaults()),
        other => Err(format!(
            "a extensão '{other}' não tem personalizações Lua suportadas"
        )),
    }
}

fn merged_options(
    extension_id: &str,
    config: Option<&Config>,
) -> Result<BTreeMap<String, WidgetOptionValue>, String> {
    let mut options = default_options(extension_id)?;
    if let Some(current) = config.and_then(|config| config.widget_options.get(extension_id)) {
        for (key, value) in current {
            options.insert(key.clone(), value.clone());
        }
    }
    Ok(options)
}

fn lua_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if other.is_control() => out.push_str(&format!("\\{:03}", other as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn render_template(
    extension_id: &str,
    theme_mode: &str,
    options: &BTreeMap<String, WidgetOptionValue>,
) -> String {
    let theme_mode = match theme_mode {
        "light" | "dark" => theme_mode,
        _ => "system",
    };
    let kind_label = if extension_id == "notchtiva" {
        "plugin"
    } else {
        "widget"
    };
    let mut source = String::new();
    source.push_str(&format!(
        "-- Personalização Lua do PaperPC para {extension_id} ({kind_label}).\n"
    ));
    source.push_str(
        "-- Edita os valores abaixo e grava. Na UI, em \"Lua\", escolhe \"Equipar\" para validar e aplicar.\n",
    );
    source.push_str(&format!(
        "-- Apenas widget_options[\"{extension_id}\"] deste ficheiro é aplicada; o resto é ignorado.\n"
    ));
    source.push_str("return {\n    schema_version = 1,\n");
    source.push_str(&format!(
        "    theme = {{ mode = {} }},\n",
        lua_string(theme_mode)
    ));
    source.push_str("    widget_options = {\n");
    source.push_str(&format!("        [{}] = {{\n", lua_string(extension_id)));
    for (key, value) in options {
        source.push_str("            ");
        source.push_str(&format!("[{}] = ", lua_string(key)));
        match value {
            WidgetOptionValue::Text(text) => source.push_str(&lua_string(text)),
            WidgetOptionValue::Boolean(boolean) => {
                source.push_str(if *boolean { "true" } else { "false" })
            }
            WidgetOptionValue::Integer(integer) => source.push_str(&integer.to_string()),
        }
        source.push_str(",\n");
    }
    if extension_id == "notchtiva" && !options.contains_key("hidden_tabs") {
        source.push_str(
            "            -- [\"hidden_tabs\"] = \"web,calls\", -- descomenta para esconder separadores\n",
        );
    }
    source.push_str("        },\n    },\n}\n");
    source
}

/// Cria um novo ficheiro `.lua` de template com nome único e devolve o seu
/// caminho. O template é validado antes de ser escrito.
pub fn create_template(
    settings_path: &Path,
    extension_id: &str,
    config: Option<&Config>,
    theme_mode: &str,
) -> Result<PathBuf, String> {
    let directory = extension_dir(settings_path, extension_id)?;
    let options = merged_options(extension_id, config)?;
    let source = render_template(extension_id, theme_mode, &options);
    paperpc_config::validate_lua(&source)
        .map_err(|error| format!("template Lua interno inválido: {error}"))?;
    fs::create_dir_all(&directory)
        .map_err(|error| format!("não foi possível criar '{}': {error}", directory.display()))?;
    for number in 1..=9999u32 {
        let file_name = format!("custom-{number:02}.lua");
        let path = directory.join(&file_name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(source.as_bytes()) {
                    let _ = fs::remove_file(&path);
                    return Err(format!(
                        "não foi possível escrever '{}': {error}",
                        path.display()
                    ));
                }
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "não foi possível criar '{}': {error}",
                    path.display()
                ))
            }
        }
    }
    Err("demasiadas personalizações nesta pasta".to_owned())
}

/// Valida o ficheiro na VM Lua isolada e aplica apenas as opções da extensão
/// indicada ao estado ativo, garantindo que a extensão fica ativa.
pub fn apply_file(
    config: &mut Config,
    extension_id: &str,
    path: &Path,
    is_plugin: bool,
) -> Result<(), String> {
    if !valid_extension_id(extension_id) {
        return Err(format!(
            "identificador de extensão inválido: '{extension_id}'"
        ));
    }
    if !path.is_file() {
        return Err(format!("personalização inexistente: '{}'", path.display()));
    }
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("lua"))
    {
        return Err("a personalização tem de ser um ficheiro .lua".to_owned());
    }
    let customization = paperpc_config::validate_file(path)
        .map_err(|error| format!("personalização Lua inválida: {error}"))?;
    let options = customization
        .widget_options
        .get(extension_id)
        .cloned()
        .ok_or_else(|| {
            format!(
                "a personalização não define widget_options[\"{extension_id}\"] com opções válidas"
            )
        })?;
    config
        .widget_options
        .insert(extension_id.to_owned(), options);
    let active = if is_plugin {
        &mut config.plugins.enabled
    } else {
        &mut config.widgets.enabled
    };
    if !active.iter().any(|item| item == extension_id) {
        active.push(extension_id.to_owned());
    }
    Ok(())
}

pub fn equipped(settings_path: &Path, extension_id: &str) -> Option<String> {
    load_state(settings_path)
        .equipped
        .get(extension_id)
        .cloned()
}

/// Marca uma personalização como equipada (ou remove a marca com `None`).
/// A validação do Lua e a aplicação ao estado ativo são feitas antes.
pub fn set_equipped(
    settings_path: &Path,
    extension_id: &str,
    file_name: Option<&str>,
) -> Result<(), String> {
    let mut state = load_state(settings_path);
    match file_name {
        Some(file_name) => {
            if !valid_file_name(file_name) {
                return Err(format!("nome de personalização inválido: '{file_name}'"));
            }
            let path = extension_dir(settings_path, extension_id)?.join(file_name);
            if !path.is_file() {
                return Err(format!("personalização inexistente: '{}'", path.display()));
            }
            state
                .equipped
                .insert(extension_id.to_owned(), file_name.to_owned());
        }
        None => {
            state.equipped.remove(extension_id);
        }
    }
    save_state(settings_path, &state)
}

/// Apaga um ficheiro de personalização e limpa a marca de equipada se for o
/// caso. Devolve `true` se o ficheiro removido estava equipado.
pub fn remove(settings_path: &Path, extension_id: &str, file_name: &str) -> Result<bool, String> {
    if !valid_file_name(file_name) {
        return Err(format!("nome de personalização inválido: '{file_name}'"));
    }
    let path = extension_dir(settings_path, extension_id)?.join(file_name);
    if !path.is_file() {
        return Err(format!("personalização inexistente: '{}'", path.display()));
    }
    let was_equipped = equipped(settings_path, extension_id).as_deref() == Some(file_name);
    fs::remove_file(&path)
        .map_err(|error| format!("não foi possível remover '{}': {error}", path.display()))?;
    if was_equipped {
        let mut state = load_state(settings_path);
        state.equipped.remove(extension_id);
        save_state(settings_path, &state)?;
    }
    Ok(was_equipped)
}

/// Snapshot dos ficheiros Lua e das escolhas equipadas para guardar em perfis.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomizationSnapshot {
    #[serde(default)]
    pub files: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    pub equipped: BTreeMap<String, String>,
}

impl CustomizationSnapshot {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.equipped.is_empty()
    }
}

const MAX_SNAPSHOT_LUA_BYTES: usize = 1_000_000;

/// Recolhe todos os ficheiros Lua de personalização e o estado equipado.
pub fn snapshot(settings_path: &Path) -> CustomizationSnapshot {
    let root = customizations_root(settings_path);
    let mut files: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !valid_extension_id(&id) || !entry.path().is_dir() {
                continue;
            }
            let mut per_extension = BTreeMap::new();
            if let Ok(children) = fs::read_dir(entry.path()) {
                for child in children.flatten() {
                    let Some(name) = child.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    if !valid_file_name(&name) || !child.path().is_file() {
                        continue;
                    }
                    if let Ok(text) = fs::read_to_string(child.path()) {
                        if text.len() <= MAX_SNAPSHOT_LUA_BYTES {
                            per_extension.insert(name, text);
                        }
                    }
                }
            }
            if !per_extension.is_empty() {
                files.insert(id, per_extension);
            }
        }
    }
    let mut equipped = load_state(settings_path).equipped;
    equipped.retain(|id, file| {
        files
            .get(id)
            .is_some_and(|per_extension| per_extension.contains_key(file))
    });
    CustomizationSnapshot { files, equipped }
}

/// Restaura os ficheiros Lua e as escolhas equipadas de um snapshot.
pub fn restore_snapshot(
    settings_path: &Path,
    snapshot: &CustomizationSnapshot,
) -> Result<(), String> {
    let root = customizations_root(settings_path);
    let mut restored: BTreeMap<String, BTreeMap<String, ()>> = BTreeMap::new();
    for (id, files) in &snapshot.files {
        if !valid_extension_id(id) {
            return Err(format!(
                "identificador de extensão inválido no perfil: '{id}'"
            ));
        }
        let directory = root.join(id);
        fs::create_dir_all(&directory).map_err(|error| {
            format!("não foi possível criar '{}': {error}", directory.display())
        })?;
        let mut names = BTreeMap::new();
        for (name, source) in files {
            if !valid_file_name(name) {
                return Err(format!("nome de personalização inválido: '{name}'"));
            }
            if source.len() > MAX_SNAPSHOT_LUA_BYTES {
                return Err(format!("personalização demasiado grande: '{name}'"));
            }
            fs::write(directory.join(name), source.as_bytes()).map_err(|error| {
                format!(
                    "não foi possível restaurar '{}': {error}",
                    directory.join(name).display()
                )
            })?;
            names.insert(name.clone(), ());
        }
        restored.insert(id.clone(), names);
    }
    let mut state = load_state(settings_path);
    state.equipped.clear();
    for (id, file) in &snapshot.equipped {
        if restored
            .get(id)
            .is_some_and(|names| names.contains_key(file))
        {
            state.equipped.insert(id.clone(), file.clone());
        }
    }
    save_state(settings_path, &state)
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_settings_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir()
            .join(format!(
                "paperpc-customizations-{name}-{}-{stamp}",
                std::process::id()
            ))
            .join("settings.json")
    }

    fn minimal_config() -> Config {
        paperpc_config::validate_lua(r#"return { schema_version = 1, theme = { mode = "dark" } }"#)
            .expect("configuração mínima válida")
    }

    #[test]
    fn templates_are_valid_and_only_one_is_equipped() {
        let settings = temp_settings_path("equip");
        let config = minimal_config();
        let first = create_template(&settings, "notchtiva", Some(&config), "dark")
            .expect("criar primeiro template");
        let second = create_template(&settings, "notchtiva", Some(&config), "dark")
            .expect("criar segundo template");
        assert_ne!(first, second);
        assert!(paperpc_config::validate_file(&first).is_ok());
        assert!(paperpc_config::validate_file(&second).is_ok());

        let mut active = config.clone();
        apply_file(&mut active, "notchtiva", &first, true).expect("equipar primeiro");
        assert!(active.plugins.enabled.iter().any(|id| id == "notchtiva"));
        assert!(active.widget_options.contains_key("notchtiva"));
        let first_name = first.file_name().unwrap().to_str().unwrap().to_owned();
        let second_name = second.file_name().unwrap().to_str().unwrap().to_owned();
        set_equipped(&settings, "notchtiva", Some(&first_name)).unwrap();
        let entries = list(&settings, "notchtiva");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries.iter().filter(|entry| entry.equipped).count(), 1);
        assert!(
            entries
                .iter()
                .find(|entry| entry.file_name == first_name)
                .unwrap()
                .equipped
        );

        set_equipped(&settings, "notchtiva", Some(&second_name)).unwrap();
        let entries = list(&settings, "notchtiva");
        assert_eq!(entries.iter().filter(|entry| entry.equipped).count(), 1);
        assert!(
            entries
                .iter()
                .find(|entry| entry.file_name == second_name)
                .unwrap()
                .equipped
        );
        assert_eq!(
            equipped(&settings, "notchtiva").as_deref(),
            Some(second_name.as_str())
        );

        assert!(remove(&settings, "notchtiva", &second_name).unwrap());
        assert!(equipped(&settings, "notchtiva").is_none());
        let remaining = list(&settings, "notchtiva");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].file_name, first_name);
        let parent = settings.parent().unwrap().to_path_buf();
        let _ = fs::remove_dir_all(parent);
    }

    #[test]
    fn both_supported_extensions_have_valid_templates() {
        let settings = temp_settings_path("templates");
        let config = minimal_config();
        for (id, is_plugin) in [("notchtiva", true), ("windows-no-bar-helper", false)] {
            let path = create_template(&settings, id, Some(&config), "light").unwrap();
            let parsed = paperpc_config::validate_file(&path).unwrap();
            assert!(parsed.widget_options.contains_key(id));
            let mut active = config.clone();
            apply_file(&mut active, id, &path, is_plugin).unwrap();
            assert!(active.widget_options.contains_key(id));
            let list = list(&settings, id);
            assert_eq!(list.len(), 1);
        }
        assert!(create_template(&settings, "desconhecido", Some(&config), "dark").is_err());
        let parent = settings.parent().unwrap().to_path_buf();
        let _ = fs::remove_dir_all(parent);
    }

    #[test]
    fn notchtiva_test_customization_scales_up_and_moves_down() {
        let config = paperpc_config::validate_lua(include_str!(
            "../../../examples/lua-templates/notchtiva-larger-lower.lua"
        ))
        .expect("Notchtiva Lua example should validate");
        let options = &config.widget_options["notchtiva"];
        assert_eq!(options["scale_percent"], WidgetOptionValue::Integer(130));
        assert_eq!(options["offset_y"], WidgetOptionValue::Integer(48));
        let host_settings = crate::plugin::embedded_settings_from_config(&config).notchtiva;
        assert!((host_settings.scale - 1.3).abs() < f64::EPSILON);
        assert_eq!(host_settings.offset_y, 48);
    }

    #[test]
    fn invalid_customization_does_not_change_active_config() {
        let settings = temp_settings_path("invalid");
        let directory = settings
            .parent()
            .unwrap()
            .join("customizations")
            .join("notchtiva");
        fs::create_dir_all(&directory).unwrap();
        let invalid = directory.join("invalid.lua");
        fs::write(
            &invalid,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { notchtiva = { scale_percent = 500 } } }"#,
        )
        .unwrap();
        let mut config = minimal_config();
        let original = config.clone();
        assert!(apply_file(&mut config, "notchtiva", &invalid, true).is_err());
        assert_eq!(config, original);
        let wrong = directory.join("wrong.lua");
        fs::write(
            &wrong,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["windows-no-bar-helper"] = { side = "left" } } }"#,
        )
        .unwrap();
        assert!(apply_file(&mut config, "notchtiva", &wrong, true).is_err());
        assert_eq!(config, original);
        let parent = settings.parent().unwrap().to_path_buf();
        let _ = fs::remove_dir_all(parent);
    }
    #[test]
    fn snapshot_and_restore_lua_customizations() {
        let dir =
            std::env::temp_dir().join(format!("paperpc-custom-snapshot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.json");
        let body = "return { widget_options = { notchtiva = { search_text = '#abc' } } }";
        let ext_dir = customizations_root(&settings).join("notchtiva");
        fs::create_dir_all(&ext_dir).unwrap();
        fs::write(ext_dir.join("custom-01.lua"), body).unwrap();
        set_equipped(&settings, "notchtiva", Some("custom-01.lua")).unwrap();
        let snapshot = snapshot(&settings);
        assert_eq!(
            snapshot.equipped.get("notchtiva").map(String::as_str),
            Some("custom-01.lua")
        );
        assert_eq!(snapshot.files["notchtiva"]["custom-01.lua"], body);

        let other = dir.join("other").join("settings.json");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        restore_snapshot(&other, &snapshot).unwrap();
        assert_eq!(
            fs::read_to_string(customizations_root(&other).join("notchtiva/custom-01.lua"))
                .unwrap(),
            body
        );
        assert_eq!(
            equipped(&other, "notchtiva").as_deref(),
            Some("custom-01.lua")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
