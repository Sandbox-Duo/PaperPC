//! Validação de configurações Lua sem as aplicar.
//!
//! O script é executado num estado Lua com bibliotecas mínimas, limites de
//! instruções e memória, e com as APIs de sistema removidas. Isto é uma
//! redução da superfície de ataque, não uma sandbox processual: ver o ADR 0002.

pub mod diagnose;
pub mod store;
pub mod watch;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

use mlua::{Error as LuaError, HookTriggers, Lua, LuaOptions, StdLib, Value, VmState};

/// Versão do schema aceite por esta fatia.
pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;

/// Tamanho máximo do ficheiro de configuração, em bytes.
pub const MAX_SOURCE_BYTES: u64 = 1024 * 1024;

/// Instruções VM máximas por validação.
pub const INSTRUCTION_LIMIT: u64 = 1_000_000;

/// O hook é chamado a cada N instruções; um valor baixo tem custo elevado.
const INSTRUCTION_HOOK_INTERVAL: u32 = 1024;

/// Limite de alocações da heap Lua, em bytes.
pub const MEMORY_LIMIT_BYTES: usize = 4 * 1024 * 1024;

/// Globais removidos antes de executar a configuração.
const DISABLED_GLOBALS: &[&str] = &[
    "io",
    "os",
    "package",
    "debug",
    "require",
    "load",
    "loadfile",
    "dofile",
    "print",
    "warn",
    "pcall",
    "xpcall",
    "coroutine",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub mode: ThemeMode,
}

/// Como a imagem se ajusta à superfície.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFit {
    Cover,
    Contain,
}

impl ImageFit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "cover" => Some(Self::Cover),
            "contain" => Some(Self::Contain),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageConfig {
    pub fit: ImageFit,
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            fit: ImageFit::Cover,
        }
    }
}

/// Lista ordenada de identificadores de extensões ativas (widgets/plugins).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveList {
    pub enabled: Vec<String>,
}

impl ActiveList {
    pub fn contains(&self, id: &str) -> bool {
        self.enabled.iter().any(|item| item == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetOptionValue {
    Text(String),
    Boolean(bool),
    Integer(i64),
}

pub type WidgetOptions = BTreeMap<String, BTreeMap<String, WidgetOptionValue>>;

impl WidgetOptionValue {
    pub(crate) fn as_store_text(&self) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Boolean(value) => value.to_string(),
            Self::Integer(value) => value.to_string(),
        }
    }
}

impl fmt::Display for WidgetOptionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_store_text())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub schema_version: u32,
    pub theme: Theme,
    pub image: ImageConfig,
    pub widgets: ActiveList,
    pub widget_options: WidgetOptions,
    pub plugins: ActiveList,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    message: String,
}

impl ConfigError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

/// Lê e valida um ficheiro de configuração. Não altera nada nem aplica a configuração.
pub fn validate_file(path: &Path) -> Result<Config, ConfigError> {
    let metadata = fs::metadata(path).map_err(|error| {
        ConfigError::new(format!(
            "não foi possível inspecionar '{}': {error}",
            path.display()
        ))
    })?;

    if metadata.len() > MAX_SOURCE_BYTES {
        return Err(ConfigError::new(format!(
            "'{}' excede o tamanho máximo de {MAX_SOURCE_BYTES} bytes",
            path.display()
        )));
    }

    let source = fs::read_to_string(path).map_err(|error| {
        ConfigError::new(format!(
            "não foi possível ler '{}' como UTF-8: {error}",
            path.display()
        ))
    })?;

    validate_lua(&source)
        .map_err(|error| ConfigError::new(format!("'{}': {error}", path.display())))
}

/// Valida o código Lua de uma configuração.
pub fn validate_lua(source: &str) -> Result<Config, ConfigError> {
    let lua = new_sandboxed_lua()?;

    let value = lua
        .load(source)
        .set_name("config")
        .eval::<Value>()
        .map_err(|error| {
            let message = error.to_string();
            if message.contains("limite de instruções") || message.contains("memory error") {
                ConfigError::new(format!("execução interrompida: {message}"))
            } else {
                ConfigError::new(format!("erro de sintaxe ou execução: {message}"))
            }
        })?;

    parse_config(value)
}

fn new_sandboxed_lua() -> Result<Lua, ConfigError> {
    let lua =
        Lua::new_with(StdLib::TABLE | StdLib::STRING, LuaOptions::new()).map_err(|error| {
            ConfigError::new(format!("falha ao criar o interpretador Lua: {error}"))
        })?;

    lua.set_memory_limit(MEMORY_LIMIT_BYTES)
        .map_err(|error| ConfigError::new(format!("falha ao limitar a memória: {error}")))?;

    let instructions = Cell::new(0u64);
    lua.set_global_hook(
        HookTriggers::new().every_nth_instruction(INSTRUCTION_HOOK_INTERVAL),
        move |_, _| {
            let used = instructions.get() + u64::from(INSTRUCTION_HOOK_INTERVAL);
            instructions.set(used);
            if used > INSTRUCTION_LIMIT {
                Err(LuaError::runtime("limite de instruções excedido"))
            } else {
                Ok(VmState::Continue)
            }
        },
    )
    .map_err(|error| ConfigError::new(format!("falha ao limitar instruções: {error}")))?;

    let globals = lua.globals();
    for name in DISABLED_GLOBALS {
        globals
            .set(*name, Value::Nil)
            .map_err(|error| ConfigError::new(format!("falha ao desativar '{name}': {error}")))?;
    }

    Ok(lua)
}

fn parse_config(value: Value) -> Result<Config, ConfigError> {
    let table = match value {
        Value::Table(table) => table,
        other => {
            return Err(ConfigError::new(format!(
                "a configuração deve devolver uma tabela (recebido {})",
                type_name(&other)
            )))
        }
    };

    let schema_version = match table
        .get::<Value>("schema_version")
        .map_err(|error| ConfigError::new(format!("schema_version: {error}")))?
    {
        Value::Integer(number) => u32::try_from(number).ok(),
        Value::Number(number)
            if number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&number) =>
        {
            Some(number as u32)
        }
        Value::Nil => return Err(ConfigError::new("schema_version em falta")),
        other => {
            return Err(ConfigError::new(format!(
                "schema_version deve ser um número inteiro (recebido {})",
                type_name(&other)
            )))
        }
    };

    let schema_version = schema_version.ok_or_else(|| {
        ConfigError::new(format!(
            "schema_version {SUPPORTED_SCHEMA_VERSION} é o único suportado; recebido um valor inválido"
        ))
    })?;

    if schema_version != SUPPORTED_SCHEMA_VERSION {
        return Err(ConfigError::new(format!(
            "schema_version {schema_version} não é suportado (suportado: {SUPPORTED_SCHEMA_VERSION})"
        )));
    }

    let theme_value = table
        .get::<Value>("theme")
        .map_err(|error| ConfigError::new(format!("theme: {error}")))?;
    let theme_table = match theme_value {
        Value::Table(table) => table,
        Value::Nil => return Err(ConfigError::new("theme em falta")),
        other => {
            return Err(ConfigError::new(format!(
                "theme deve ser uma tabela (recebido {})",
                type_name(&other)
            )))
        }
    };

    let mode_value = theme_table
        .get::<Value>("mode")
        .map_err(|error| ConfigError::new(format!("theme.mode: {error}")))?;
    let mode = match mode_value {
        Value::Nil => return Err(ConfigError::new("theme.mode em falta")),
        Value::String(text) => {
            let mode = text.to_str().map_err(|error| {
                ConfigError::new(format!("theme.mode não é UTF-8 válido: {error}"))
            })?;
            match ThemeMode::parse(mode.as_ref()) {
                Some(mode) => mode,
                None => {
                    return Err(ConfigError::new(format!(
                        "theme.mode inválido: '{}' (permitidos: system, light, dark)",
                        mode.as_ref()
                    )))
                }
            }
        }
        other => {
            return Err(ConfigError::new(format!(
                "theme.mode deve ser texto (recebido {})",
                type_name(&other)
            )))
        }
    };

    let image = match table
        .get::<Value>("image")
        .map_err(|error| ConfigError::new(format!("image: {error}")))?
    {
        Value::Nil => ImageConfig::default(),
        Value::Table(image_table) => {
            let fit = match image_table
                .get::<Value>("fit")
                .map_err(|error| ConfigError::new(format!("image.fit: {error}")))?
            {
                Value::Nil => ImageFit::Cover,
                Value::String(text) => {
                    let value = text.to_str().map_err(|error| {
                        ConfigError::new(format!("image.fit não é UTF-8 válido: {error}"))
                    })?;
                    ImageFit::parse(value.as_ref()).ok_or_else(|| {
                        ConfigError::new(format!(
                            "image.fit inválido: '{}' (permitidos: cover, contain)",
                            value.as_ref()
                        ))
                    })?
                }
                other => {
                    return Err(ConfigError::new(format!(
                        "image.fit deve ser texto (recebido {})",
                        type_name(&other)
                    )))
                }
            };
            ImageConfig { fit }
        }
        other => {
            return Err(ConfigError::new(format!(
                "image deve ser uma tabela (recebido {})",
                type_name(&other)
            )))
        }
    };

    let widgets = parse_active_list(&table, "widgets")?;
    let widget_options = parse_widget_options(&table)?;
    let plugins = parse_active_list(&table, "plugins")?;

    Ok(Config {
        schema_version,
        theme: Theme { mode },
        image,
        widgets,
        widget_options,
        plugins,
    })
}

fn parse_widget_options(table: &mlua::Table) -> Result<WidgetOptions, ConfigError> {
    let value = table
        .get::<Value>("widget_options")
        .map_err(|error| ConfigError::new(format!("widget_options: {error}")))?;
    let options = match value {
        Value::Nil => return Ok(WidgetOptions::new()),
        Value::Table(options) => options,
        other => {
            return Err(ConfigError::new(format!(
                "widget_options deve ser uma tabela (recebido {})",
                type_name(&other)
            )))
        }
    };

    let mut parsed = WidgetOptions::new();
    for pair in options.pairs::<Value, Value>() {
        let (widget_value, settings_value) =
            pair.map_err(|error| ConfigError::new(format!("widget_options: {error}")))?;
        let widget = match widget_value {
            Value::String(text) => text.to_str().map_err(|error| {
                ConfigError::new(format!(
                    "widget_options tem um id que não é UTF-8 válido: {error}"
                ))
            })?,
            other => {
                return Err(ConfigError::new(format!(
                    "widget_options deve usar ids de widget como chaves (recebido {})",
                    type_name(&other)
                )))
            }
        };
        let widget = widget.as_ref();
        if !is_supported_widget(widget) {
            return Err(ConfigError::new(format!(
                "widget_options contém um widget não suportado: '{widget}'"
            )));
        }
        let settings = match settings_value {
            Value::Table(settings) => settings,
            other => {
                return Err(ConfigError::new(format!(
                    "widget_options.{widget} deve ser uma tabela (recebido {})",
                    type_name(&other)
                )))
            }
        };

        let mut parsed_settings = BTreeMap::new();
        for pair in settings.pairs::<Value, Value>() {
            let (key_value, value) = pair
                .map_err(|error| ConfigError::new(format!("widget_options.{widget}: {error}")))?;
            let key = match key_value {
                Value::String(text) => text.to_str().map_err(|error| {
                    ConfigError::new(format!(
                        "widget_options.{widget} tem uma chave que não é UTF-8 válida: {error}"
                    ))
                })?,
                other => {
                    return Err(ConfigError::new(format!(
                    "widget_options.{widget} deve usar nomes de opções como chaves (recebido {})",
                    type_name(&other)
                )))
                }
            };
            let key = key.as_ref();
            let path = format!("widget_options.{widget}.{key}");
            let value = parse_widget_option_value(&path, value)?;
            validate_widget_option(widget, key, &value)?;
            if parsed_settings.insert(key.to_owned(), value).is_some() {
                return Err(ConfigError::new(format!(
                    "{path} está definido mais do que uma vez"
                )));
            }
        }
        if parsed_settings.is_empty() {
            return Err(ConfigError::new(format!(
                "widget_options.{widget} não contém opções; omite a entrada até haver uma configuração explícita"
            )));
        }
        parsed.insert(widget.to_owned(), parsed_settings);
    }

    Ok(parsed)
}

fn parse_widget_option_value(path: &str, value: Value) -> Result<WidgetOptionValue, ConfigError> {
    match value {
        Value::String(text) => {
            let text = text
                .to_str()
                .map_err(|error| ConfigError::new(format!("{path} não é UTF-8 válido: {error}")))?;
            let text = text.as_ref();
            if text.is_empty()
                || text.len() > 128
                || text.trim() != text
                || text.chars().any(char::is_control)
            {
                return Err(ConfigError::new(format!(
                    "{path} deve ser texto sem espaços exteriores, controlos ou exceder 128 bytes"
                )));
            }
            Ok(WidgetOptionValue::Text(text.to_owned()))
        }
        Value::Boolean(value) => Ok(WidgetOptionValue::Boolean(value)),
        Value::Integer(value) => Ok(WidgetOptionValue::Integer(value)),
        Value::Number(value) if value.fract() == 0.0 && value.is_finite() => {
            if value < i64::MIN as f64 || value >= -(i64::MIN as f64) {
                return Err(ConfigError::new(format!(
                    "{path} excede o intervalo de inteiros suportado"
                )));
            }
            Ok(WidgetOptionValue::Integer(value as i64))
        }
        other => Err(ConfigError::new(format!(
            "{path} deve ser texto, booleano ou inteiro (recebido {})",
            type_name(&other)
        ))),
    }
}

pub(crate) fn parse_widget_option_text(
    widget: &str,
    key: &str,
    value: &str,
) -> Result<WidgetOptionValue, ConfigError> {
    let path = format!("widget_options.{widget}.{key}");
    let option = match option_kind(widget, key) {
        Some(WidgetOptionKind::Text) => WidgetOptionValue::Text(value.to_owned()),
        Some(WidgetOptionKind::Boolean) => WidgetOptionValue::Boolean(
            value
                .parse()
                .map_err(|_| ConfigError::new(format!("{path} deve ser true ou false")))?,
        ),
        Some(WidgetOptionKind::Integer) => WidgetOptionValue::Integer(
            value
                .parse()
                .map_err(|_| ConfigError::new(format!("{path} deve ser um inteiro")))?,
        ),
        None => {
            return Err(ConfigError::new(format!(
                "{path} não é uma opção reconhecida"
            )))
        }
    };
    validate_widget_option(widget, key, &option)?;
    Ok(option)
}

pub(crate) fn validate_widget_options(options: &WidgetOptions) -> Result<(), ConfigError> {
    for (widget, settings) in options {
        if !is_supported_widget(widget) {
            return Err(ConfigError::new(format!(
                "widget_options contém um widget não suportado: '{widget}'"
            )));
        }
        if settings.is_empty() {
            return Err(ConfigError::new(format!(
                "widget_options.{widget} não contém opções explícitas"
            )));
        }
        for (key, value) in settings {
            validate_widget_option(widget, key, value)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum WidgetOptionKind {
    Text,
    Boolean,
    Integer,
}

fn option_kind(widget: &str, key: &str) -> Option<WidgetOptionKind> {
    use WidgetOptionKind::{Boolean, Integer, Text};

    match (widget, key) {
        ("clock", "time_format" | "timezone")
        | ("calendar", "week_starts_on" | "source")
        | ("weather", "units" | "location" | "network")
        | ("system-monitor", "metrics")
        | ("volume-mixer", "scope")
        | ("media-controls", "source") => Some(Text),
        ("clock", "show_seconds")
        | ("calendar", "show_week_numbers")
        | ("battery-power", "automatic_actions")
        | ("volume-mixer", "remember_app_levels" | "automatic_changes")
        | ("media-controls", "show_album_art" | "autoplay") => Some(Boolean),
        ("weather", "refresh_minutes")
        | ("system-monitor", "refresh_seconds")
        | ("battery-power", "refresh_seconds")
        | ("battery-power", "low_battery_percent") => Some(Integer),
        _ => None,
    }
}

fn is_supported_widget(widget: &str) -> bool {
    matches!(
        widget,
        "clock"
            | "calendar"
            | "weather"
            | "system-monitor"
            | "battery-power"
            | "volume-mixer"
            | "media-controls"
    )
}

fn validate_widget_option(
    widget: &str,
    key: &str,
    value: &WidgetOptionValue,
) -> Result<(), ConfigError> {
    use WidgetOptionValue::{Boolean, Integer, Text};

    let path = format!("widget_options.{widget}.{key}");
    if let Text(value) = value {
        if value.is_empty()
            || value.len() > 128
            || value.trim() != value
            || value.chars().any(char::is_control)
        {
            return Err(ConfigError::new(format!(
                "{path} deve ser texto sem espaços exteriores, controlos ou exceder 128 bytes"
            )));
        }
    }
    let invalid = || {
        ConfigError::new(format!(
            "{path} tem um valor inválido ou ainda não suportado"
        ))
    };
    let valid = match (widget, key, value) {
        ("clock", "time_format", Text(value)) => matches!(value.as_str(), "12h" | "24h"),
        ("clock", "timezone", Text(value)) => value == "local",
        ("clock", "show_seconds", Boolean(_)) => true,
        ("calendar", "week_starts_on", Text(value)) => {
            matches!(value.as_str(), "monday" | "sunday")
        }
        ("calendar", "show_week_numbers", Boolean(_)) => true,
        ("calendar", "source", Text(value)) => value == "local",
        ("weather", "units", Text(value)) => matches!(value.as_str(), "metric" | "imperial"),
        ("weather", "location", Text(_)) => true,
        ("weather", "refresh_minutes", Integer(value)) => (5..=120).contains(value),
        ("weather", "network", Text(value)) => value == "off",
        ("system-monitor", "metrics", Text(value)) => valid_metrics(value),
        ("system-monitor", "refresh_seconds", Integer(value)) => (1..=60).contains(value),
        ("battery-power", "refresh_seconds", Integer(value)) => (1..=300).contains(value),
        ("battery-power", "low_battery_percent", Integer(value)) => (1..=100).contains(value),
        ("battery-power", "automatic_actions", Boolean(value)) => !value,
        ("volume-mixer", "scope", Text(value)) => value == "active_apps",
        ("volume-mixer", "remember_app_levels" | "automatic_changes", Boolean(value)) => !value,
        ("media-controls", "source", Text(value)) => value == "system_media_sessions",
        ("media-controls", "show_album_art", Boolean(_)) => true,
        ("media-controls", "autoplay", Boolean(value)) => !value,
        _ => {
            return Err(ConfigError::new(format!(
                "{path} não é uma opção reconhecida"
            )))
        }
    };
    if valid {
        Ok(())
    } else {
        Err(invalid())
    }
}

fn valid_metrics(value: &str) -> bool {
    let metrics: Vec<_> = value.split(',').collect();
    !metrics.is_empty()
        && metrics
            .iter()
            .all(|metric| matches!(*metric, "cpu" | "memory"))
        && metrics
            .iter()
            .enumerate()
            .all(|(index, metric)| metrics[..index].iter().all(|previous| previous != metric))
}

/// Valida uma lista de identificadores: tabela de sequência de textos, sem duplicados.
fn parse_active_list(table: &mlua::Table, field: &str) -> Result<ActiveList, ConfigError> {
    let value = table
        .get::<Value>(field)
        .map_err(|error| ConfigError::new(format!("{field}: {error}")))?;
    let list = match value {
        Value::Nil => return Ok(ActiveList::default()),
        Value::Table(list) => list,
        other => {
            return Err(ConfigError::new(format!(
                "{field} deve ser uma lista de identificadores (recebido {})",
                type_name(&other)
            )))
        }
    };

    let length = list.raw_len();
    if length > 256 {
        return Err(ConfigError::new(format!(
            "{field} excede o máximo de 256 entradas"
        )));
    }

    let mut enabled: Vec<String> = Vec::with_capacity(length);
    for index in 1..=length {
        let value = list
            .get::<Value>(index)
            .map_err(|error| ConfigError::new(format!("{field}[{index}]: {error}")))?;
        let text = match value {
            Value::String(text) => text.to_str().map_err(|error| {
                ConfigError::new(format!("{field}[{index}] não é UTF-8 válido: {error}"))
            })?,
            other => {
                return Err(ConfigError::new(format!(
                    "{field}[{index}] deve ser texto (recebido {})",
                    type_name(&other)
                )))
            }
        };
        let id = text.as_ref();
        if !is_extension_id(id) {
            return Err(ConfigError::new(format!(
                "{field}[{index}] é um identificador inválido: '{id}' (use minúsculas, dígitos, '-' e '_')"
            )));
        }
        if enabled.iter().any(|item| item == id) {
            return Err(ConfigError::new(format!(
                "{field} contém o identificador duplicado '{id}'"
            )));
        }
        enabled.push(id.to_owned());
    }

    // Rejeita chaves que não façam parte da sequência (1..=len).
    // Nota: `raw_len` pode ser 0 apesar de existirem chaves; iterar `pairs`
    // apanha esse caso e verifica cada índice.
    let mut count = 0usize;
    for entry in list.pairs::<Value, Value>() {
        let (key, _) = entry.map_err(|error| ConfigError::new(format!("{field}: {error}")))?;
        let is_index =
            matches!(key, Value::Integer(index) if index >= 1 && (index as usize) <= length);
        if !is_index {
            return Err(ConfigError::new(format!(
                "{field} deve ser uma lista de identificadores, sem chaves nomeadas"
            )));
        }
        count += 1;
    }
    if count != length {
        return Err(ConfigError::new(format!(
            "{field} deve ser uma sequência contínua de identificadores"
        )));
    }

    Ok(ActiveList { enabled })
}

pub(crate) fn is_extension_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
        })
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Nil => "nil",
        Value::Boolean(_) => "booleano",
        Value::Integer(_) | Value::Number(_) => "número",
        Value::String(_) => "texto",
        Value::Table(_) => "tabela",
        Value::Function(_) => "função",
        Value::Thread(_) => "corrotina",
        Value::UserData(_) => "userdata",
        _ => "outro",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_CONFIG: &str = r#"
        return {
            schema_version = 1,
            theme = { mode = "system" }
        }
    "#;

    #[test]
    fn accepts_minimal_config() {
        let config = validate_lua(MINIMAL_CONFIG).expect("configuração mínima válida");
        assert_eq!(
            config,
            Config {
                schema_version: 1,
                theme: Theme {
                    mode: ThemeMode::System,
                },
                image: ImageConfig::default(),
                widgets: ActiveList::default(),
                widget_options: WidgetOptions::default(),
                plugins: ActiveList::default(),
            }
        );
    }

    #[test]
    fn accepts_all_allowed_modes() {
        for (source, expected) in [
            ("light", ThemeMode::Light),
            ("dark", ThemeMode::Dark),
            ("system", ThemeMode::System),
        ] {
            let config = validate_lua(&format!(
                r#"return {{ schema_version = 1, theme = {{ mode = "{source}" }} }}"#
            ))
            .unwrap();
            assert_eq!(config.theme.mode, expected);
        }
    }

    #[test]
    fn accepts_image_fit_with_default() {
        let config = validate_lua(
            r#"return { schema_version = 1, theme = { mode = "dark" }, image = { fit = "contain" } }"#,
        )
        .unwrap();
        assert_eq!(config.image.fit, ImageFit::Contain);

        let config = validate_lua(MINIMAL_CONFIG).unwrap();
        assert_eq!(config.image.fit, ImageFit::Cover);
    }

    #[test]
    fn example_configs_in_repository_are_valid() {
        for example in [
            "../../examples/minimal.lua",
            "../../examples/dark-contain.lua",
        ] {
            let config = validate_file(std::path::Path::new(example))
                .unwrap_or_else(|error| panic!("{example}: {error}"));
            assert_eq!(config.schema_version, SUPPORTED_SCHEMA_VERSION);
            assert!(
                config.widgets.enabled.is_empty(),
                "{example} activa widgets"
            );
            assert!(
                config.plugins.enabled.is_empty(),
                "{example} activa plugins"
            );
        }
    }

    #[test]
    fn accepts_active_widget_and_plugin_lists() {
        let config = validate_lua(
            r#"return {
                schema_version = 1,
                theme = { mode = "dark" },
                widgets = { "clock", "system-monitor" },
                plugins = { "theme-engine" },
            }"#,
        )
        .unwrap();
        assert_eq!(config.widgets.enabled, vec!["clock", "system-monitor"]);
        assert_eq!(config.plugins.enabled, vec!["theme-engine"]);

        let minimal = validate_lua(MINIMAL_CONFIG).unwrap();
        assert!(minimal.widgets.enabled.is_empty());
        assert!(minimal.plugins.enabled.is_empty());
    }

    #[test]
    fn accepts_explicit_options_for_all_catalog_widgets_without_activating_them() {
        let config = validate_lua(
            r#"return {
                schema_version = 1,
                theme = { mode = "dark" },
                widgets = {},
                widget_options = {
                    clock = { time_format = "12h", timezone = "local", show_seconds = true },
                    calendar = { week_starts_on = "sunday", show_week_numbers = true, source = "local" },
                    weather = { units = "imperial", location = "Porto", refresh_minutes = 45, network = "off" },
                    ["system-monitor"] = { metrics = "cpu", refresh_seconds = 5 },
                    ["battery-power"] = { refresh_seconds = 15, low_battery_percent = 25, automatic_actions = false },
                    ["volume-mixer"] = { scope = "active_apps", remember_app_levels = false, automatic_changes = false },
                    ["media-controls"] = { source = "system_media_sessions", show_album_art = true, autoplay = false },
                },
            }"#,
        )
        .unwrap();

        assert!(config.widgets.enabled.is_empty());
        assert_eq!(config.widget_options.len(), 7);
        assert_eq!(
            config.widget_options["clock"]["show_seconds"],
            WidgetOptionValue::Boolean(true)
        );
        assert_eq!(
            config.widget_options["weather"]["refresh_minutes"],
            WidgetOptionValue::Integer(45)
        );
    }

    #[test]
    fn rejects_unknown_widget_options_and_unsupported_actions() {
        for source in [
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { unknown = { value = true } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { clock = { show_seconds = "true" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["media-controls"] = { autoplay = true } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { weather = { refresh_minutes = 2 } } }"#,
        ] {
            assert!(validate_lua(source).is_err(), "devia rejeitar: {source}");
        }
    }

    #[test]
    fn rejects_empty_or_unknown_widget_option_tables() {
        // `widget_options = {}` é uma tabela explícita sem entradas: equivalente
        // a omitir `widget_options` (nenhuma opção definida).
        assert!(validate_lua(
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = {} }"#
        )
        .is_ok());
        for source in [
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { clock = {} } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { clock = { unknown = "value" } } }"#,
        ] {
            let result = validate_lua(source);
            if source.contains("clock = {}") {
                assert!(result.unwrap_err().message().contains("não contém opções"));
            } else {
                assert!(result.is_err(), "devia rejeitar: {source}");
            }
        }
    }

    #[test]
    fn rejects_invalid_active_lists() {
        for source in [
            r#"return { schema_version = 1, theme = { mode = "dark" }, widgets = "clock" }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widgets = { "Clock" } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widgets = { "clock", "clock" } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widgets = { 1 } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, plugins = { name = "x" } }"#,
        ] {
            assert!(validate_lua(source).is_err(), "devia rejeitar: {source}");
        }
        // Lista vazia é válida.
        assert!(validate_lua(
            r#"return { schema_version = 1, theme = { mode = "dark" }, widgets = {} }"#
        )
        .is_ok());
    }

    #[test]
    fn rejects_invalid_image_fit() {
        let error = validate_lua(
            r#"return { schema_version = 1, theme = { mode = "dark" }, image = { fit = "stretch" } }"#,
        )
        .unwrap_err();
        assert!(
            error.message().contains("image.fit inválido"),
            "mensagem inesperada: {error}"
        );
    }

    #[test]
    fn reports_syntax_errors() {
        let error = validate_lua("return { schema_version = 1, ").unwrap_err();
        assert!(
            error.message().contains("erro de sintaxe"),
            "mensagem inesperada: {error}"
        );
    }

    #[test]
    fn rejects_unsupported_schema_version() {
        let error = validate_lua(r#"return { schema_version = 2, theme = { mode = "system" } }"#)
            .unwrap_err();
        assert!(
            error.message().contains("não é suportado"),
            "mensagem inesperada: {error}"
        );
    }

    #[test]
    fn rejects_invalid_theme_mode() {
        let error = validate_lua(r#"return { schema_version = 1, theme = { mode = "sepia" } }"#)
            .unwrap_err();
        assert!(
            error.message().contains("theme.mode inválido"),
            "mensagem inesperada: {error}"
        );
    }

    #[test]
    fn rejects_wrong_types_and_missing_fields() {
        assert!(validate_lua("return 42").is_err());
        assert!(validate_lua(r#"return { theme = { mode = "dark" } }"#).is_err());
        assert!(validate_lua(r#"return { schema_version = 1 }"#).is_err());
        assert!(
            validate_lua(r#"return { schema_version = "1", theme = { mode = "dark" } }"#).is_err()
        );
        assert!(validate_lua(r#"return { schema_version = 1, theme = "dark" }"#).is_err());
    }

    #[test]
    fn disabled_apis_are_nil() {
        let config = validate_lua(
            r#"
            local blocked = { "io", "os", "package", "debug", "require", "load" }
            for _, name in ipairs(blocked) do
                assert(type(_G[name]) == "nil", name)
            end
            return { schema_version = 1, theme = { mode = "dark" } }
            "#,
        )
        .expect("as APIs desativadas devem estar ausentes");
        assert_eq!(config.theme.mode, ThemeMode::Dark);
    }

    #[test]
    fn using_disabled_api_fails() {
        let error = validate_lua(
            r#"
            return {
                schema_version = 1,
                theme = { mode = io.open("segredo.txt") and "dark" or "light" }
            }
            "#,
        )
        .unwrap_err();
        assert!(
            error.message().contains("io"),
            "mensagem inesperada: {error}"
        );
    }

    #[test]
    fn stops_infinite_loops() {
        let error = validate_lua("while true do end").unwrap_err();
        assert!(
            error.message().contains("limite de instruções"),
            "mensagem inesperada: {error}"
        );
    }

    #[test]
    fn stops_excessive_allocation() {
        let error =
            validate_lua(r#"return { blob = string.rep("a", 64 * 1024 * 1024) }"#).unwrap_err();
        assert!(
            error.message().contains("execução interrompida"),
            "mensagem inesperada: {error}"
        );
    }
}
