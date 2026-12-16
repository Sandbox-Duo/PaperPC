//! Validação de configurações Lua sem as aplicar.
//!
//! O script é executado num estado Lua com bibliotecas mínimas, limites de
//! instruções e memória, e com as APIs de sistema removidas. Isto é uma
//! redução da superfície de ataque, não uma sandbox processual: ver o ADR 0002.

pub mod diagnose;
pub mod store;
pub mod watch;

use std::cell::Cell;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub schema_version: u32,
    pub theme: Theme,
    pub image: ImageConfig,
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

    Ok(Config {
        schema_version,
        theme: Theme { mode },
        image,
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
        }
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
