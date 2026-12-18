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
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    pub mode: ThemeMode,
}

/// Como a imagem se ajusta à superfície.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Como o wallpaper se ajusta ao ecrã (ou ao conjunto de ecrãs em `Span`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WallpaperPlacement {
    Fill,
    Fit,
    Stretch,
    Center,
    Span,
}

impl WallpaperPlacement {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Fit => "fit",
            Self::Stretch => "stretch",
            Self::Center => "center",
            Self::Span => "span",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "fill" => Some(Self::Fill),
            "fit" => Some(Self::Fit),
            "stretch" => Some(Self::Stretch),
            "center" => Some(Self::Center),
            "span" => Some(Self::Span),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WallpaperQuality {
    Optimized,
    High,
    Low,
}

impl WallpaperQuality {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Optimized => "optimized",
            Self::High => "high",
            Self::Low => "low",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "optimized" => Some(Self::Optimized),
            "high" => Some(Self::High),
            "low" => Some(Self::Low),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WallpaperGpu {
    Auto,
    Integrated,
    Dedicated,
}

impl WallpaperGpu {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Integrated => "integrated",
            Self::Dedicated => "dedicated",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "integrated" => Some(Self::Integrated),
            "dedicated" => Some(Self::Dedicated),
            _ => None,
        }
    }
}

/// Modo de descodificação/streaming do vídeo do wallpaper.
///
/// O vídeo é sempre descodificado frame-a-frame (Media Foundation), nunca
/// carregado por inteiro; a diferença é a política de preparação do próximo
/// frame e a latência permitida.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WallpaperDecode {
    /// Comportamento atual (descodificar a pedido, com o throttle de FPS).
    Auto,
    /// Stream "sync": descodificar/upload a pedido, admitindo um pequeno atraso.
    Sync,
    /// Stream "sync 0ms": pré-descodifica o próximo frame (cache de 1 frame)
    /// para o upload nunca bloquear na descodificação.
    SyncZero,
}

impl WallpaperDecode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Sync => "sync",
            Self::SyncZero => "sync_zero",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "sync" => Some(Self::Sync),
            "sync_zero" => Some(Self::SyncZero),
            _ => None,
        }
    }
}

pub const WALLPAPER_EFFECTS: &[&str] = &[
    "none",
    "aurora",
    "plasma",
    "wave",
    "ripple",
    "kaleidoscope",
    "crt",
    "noir",
    "neon",
    "pixelate",
    "vignette",
    "mirror",
    "chroma",
    "drift",
    "zoom",
    "twilight",
    "vhs",
    "holo",
    "dream",
    "frost",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallpaperConfig {
    pub path: Option<String>,
    /// `all` ou índice positivo de ecrã (`1`, `2`, ...).
    pub display: String,
    pub placement: WallpaperPlacement,
    /// Frames por segundo; `0` significa ilimitado.
    pub fps: u32,
    pub quality: WallpaperQuality,
    pub gpu: WallpaperGpu,
    pub sound: bool,
    pub volume: u8,
    /// Efeito WGSL próprio do PaperPC (ver `WALLPAPER_EFFECTS`).
    pub effect: String,
    /// Modo de descodificação/streaming do vídeo.
    pub decode: WallpaperDecode,
    /// Redimensiona frames/imagem para a resolução do monitor antes do upload
    /// (poupa GPU/VRAM em fontes 4K), sem alterar a resolução do Windows.
    pub prescale: bool,
    /// Barra de tarefas transparente (mods): a faixa nunca conta como cobertura.
    #[serde(default)]
    pub taskbar_transparent: bool,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            path: None,
            display: "all".to_owned(),
            placement: WallpaperPlacement::Fill,
            fps: 30,
            quality: WallpaperQuality::Optimized,
            gpu: WallpaperGpu::Auto,
            sound: false,
            volume: 70,
            effect: "none".to_owned(),
            decode: WallpaperDecode::Auto,
            prescale: false,
            taskbar_transparent: false,
        }
    }
}

/// Lista ordenada de identificadores de extensões ativas (widgets/plugins).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveList {
    pub enabled: Vec<String>,
}

impl ActiveList {
    pub fn contains(&self, id: &str) -> bool {
        self.enabled.iter().any(|item| item == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub schema_version: u32,
    pub theme: Theme,
    pub image: ImageConfig,
    pub wallpaper: WallpaperConfig,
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

    reject_unknown_keys(
        &table,
        "config",
        &[
            "schema_version",
            "theme",
            "image",
            "wallpaper",
            "widgets",
            "widget_options",
            "plugins",
        ],
    )?;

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
    reject_unknown_keys(&theme_table, "theme", &["mode"])?;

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
            reject_unknown_keys(&image_table, "image", &["fit"])?;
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

    let wallpaper = parse_wallpaper_config(&table)?;
    let widgets = parse_active_list(&table, "widgets")?;
    let widget_options = parse_widget_options(&table)?;
    let plugins = parse_active_list(&table, "plugins")?;

    Ok(Config {
        schema_version,
        theme: Theme { mode },
        image,
        wallpaper,
        widgets,
        widget_options,
        plugins,
    })
}

fn reject_unknown_keys(
    table: &mlua::Table,
    path: &str,
    allowed: &[&str],
) -> Result<(), ConfigError> {
    for pair in table.pairs::<Value, Value>() {
        let (key, _) = pair.map_err(|error| ConfigError::new(format!("{path}: {error}")))?;
        let key = match key {
            Value::String(text) => text.to_str().map_err(|error| {
                ConfigError::new(format!("{path} tem uma chave inválida: {error}"))
            })?,
            other => {
                return Err(ConfigError::new(format!(
                    "{path} deve usar nomes de opções como chaves (recebido {})",
                    type_name(&other)
                )))
            }
        };
        if !allowed.contains(&key.as_ref()) {
            return Err(ConfigError::new(format!(
                "{path} contém uma opção não reconhecida: '{}'",
                key.as_ref()
            )));
        }
    }
    Ok(())
}

pub fn validate_display_selection(value: &str) -> bool {
    if value == "all" {
        return true;
    }
    value
        .parse::<u32>()
        .ok()
        .is_some_and(|index| (1..=16).contains(&index) && index.to_string() == value)
}

pub fn validate_wallpaper_config(config: &WallpaperConfig) -> Result<(), ConfigError> {
    if let Some(path) = &config.path {
        if path.trim().is_empty()
            || path.trim() != path
            || path.len() > 1024
            || path.chars().any(char::is_control)
        {
            return Err(ConfigError::new(
                "wallpaper.path deve ser um caminho não vazio sem controlos e até 1024 bytes",
            ));
        }
    }
    if !validate_display_selection(&config.display) {
        return Err(ConfigError::new(format!(
            "wallpaper.display inválido: '{}' (usa all ou 1..16)",
            config.display
        )));
    }
    if config.fps != 0 && !(1..=240).contains(&config.fps) {
        return Err(ConfigError::new(
            "wallpaper.fps deve ser 0 (ilimitado) ou 1..240",
        ));
    }
    if config.volume > 100 {
        return Err(ConfigError::new(
            "wallpaper.volume deve estar entre 0 e 100",
        ));
    }
    if !WALLPAPER_EFFECTS.contains(&config.effect.as_str()) {
        return Err(ConfigError::new(format!(
            "wallpaper.effect inválido: '{}' (permitidos: {})",
            config.effect,
            WALLPAPER_EFFECTS.join(", ")
        )));
    }
    Ok(())
}

/// Valida uma `Config` já construída (não a aplica). Usada por perfis/importação
/// `.ppc` para confirmar a configuração antes de a devolver à UI; `ConfigStore::apply`
/// usa as mesmas regras ao guardar.
pub fn validate_config(config: &Config) -> Result<(), ConfigError> {
    if config.schema_version != SUPPORTED_SCHEMA_VERSION {
        return Err(ConfigError::new(format!(
            "schema_version {} não é suportado",
            config.schema_version
        )));
    }
    validate_extension_list("widget", &config.widgets.enabled)?;
    validate_extension_list("plugin", &config.plugins.enabled)?;
    validate_widget_options(&config.widget_options)
        .map_err(|error| ConfigError::new(format!("opções de widget inválidas: {error}")))?;
    validate_wallpaper_config(&config.wallpaper)
        .map_err(|error| ConfigError::new(format!("opções de wallpaper inválidas: {error}")))?;
    Ok(())
}

fn validate_extension_list(kind: &str, list: &[String]) -> Result<(), ConfigError> {
    if list.len() > 256 {
        return Err(ConfigError::new(format!(
            "demasiados {kind}s no estado ativo (máximo 256)"
        )));
    }
    let mut unique = Vec::with_capacity(list.len());
    for id in list {
        if !is_extension_id(id) {
            return Err(ConfigError::new(format!(
                "identificador inválido para {kind}: '{id}'"
            )));
        }
        if unique.iter().any(|item: &String| item == id) {
            return Err(ConfigError::new(format!(
                "identificador duplicado para {kind}: '{id}'"
            )));
        }
        unique.push(id.clone());
    }
    Ok(())
}

fn parse_wallpaper_config(table: &mlua::Table) -> Result<WallpaperConfig, ConfigError> {
    let value = table
        .get::<Value>("wallpaper")
        .map_err(|error| ConfigError::new(format!("wallpaper: {error}")))?;
    let mut config = WallpaperConfig::default();
    let wallpaper_table = match value {
        Value::Nil => return Ok(config),
        Value::Table(table) => table,
        other => {
            return Err(ConfigError::new(format!(
                "wallpaper deve ser uma tabela (recebido {})",
                type_name(&other)
            )))
        }
    };
    reject_unknown_keys(
        &wallpaper_table,
        "wallpaper",
        &[
            "path",
            "display",
            "placement",
            "fps",
            "quality",
            "gpu",
            "sound",
            "volume",
            "effect",
            "decode",
            "prescale",
            "taskbar_transparent",
        ],
    )?;

    let path_value = wallpaper_table
        .get::<Value>("path")
        .map_err(|error| ConfigError::new(format!("wallpaper.path: {error}")))?;
    match path_value {
        Value::Nil => {}
        Value::String(text) => {
            let path = text.to_str().map_err(|error| {
                ConfigError::new(format!("wallpaper.path não é UTF-8 válido: {error}"))
            })?;
            config.path = Some(path.as_ref().to_owned());
        }
        other => {
            return Err(ConfigError::new(format!(
                "wallpaper.path deve ser texto (recebido {})",
                type_name(&other)
            )))
        }
    }

    let display_value = wallpaper_table
        .get::<Value>("display")
        .map_err(|error| ConfigError::new(format!("wallpaper.display: {error}")))?;
    match display_value {
        Value::Nil => {}
        Value::String(text) => {
            let display = text.to_str().map_err(|error| {
                ConfigError::new(format!("wallpaper.display não é UTF-8 válido: {error}"))
            })?;
            config.display = display.as_ref().to_owned();
        }
        Value::Integer(index) if (1..=16).contains(&index) => {
            config.display = index.to_string();
        }
        Value::Number(index)
            if index.is_finite() && index.fract() == 0.0 && (1.0..=16.0).contains(&index) =>
        {
            config.display = (index as u32).to_string();
        }
        other => {
            return Err(ConfigError::new(format!(
                "wallpaper.display deve ser 'all' ou um índice 1..16 (recebido {})",
                type_name(&other)
            )))
        }
    }

    let placement_value = wallpaper_table
        .get::<Value>("placement")
        .map_err(|error| ConfigError::new(format!("wallpaper.placement: {error}")))?;
    if !matches!(placement_value, Value::Nil) {
        let text = match placement_value {
            Value::String(text) => text.to_str().map_err(|error| {
                ConfigError::new(format!("wallpaper.placement não é UTF-8 válido: {error}"))
            })?,
            other => {
                return Err(ConfigError::new(format!(
                    "wallpaper.placement deve ser texto (recebido {})",
                    type_name(&other)
                )))
            }
        };
        config.placement = WallpaperPlacement::parse(text.as_ref()).ok_or_else(|| {
            ConfigError::new(format!(
                "wallpaper.placement inválido: '{}' (permitidos: fill, fit, stretch, center, span)",
                text.as_ref()
            ))
        })?;
    }

    let fps_value = wallpaper_table
        .get::<Value>("fps")
        .map_err(|error| ConfigError::new(format!("wallpaper.fps: {error}")))?;
    match fps_value {
        Value::Nil => {}
        Value::Integer(value) if (0..=240).contains(&value) => config.fps = value as u32,
        Value::Number(value)
            if value.is_finite() && value.fract() == 0.0 && (0.0..=240.0).contains(&value) =>
        {
            config.fps = value as u32;
        }
        other => {
            return Err(ConfigError::new(format!(
                "wallpaper.fps deve ser um inteiro 0..240 (recebido {})",
                type_name(&other)
            )))
        }
    }

    let quality_value = wallpaper_table
        .get::<Value>("quality")
        .map_err(|error| ConfigError::new(format!("wallpaper.quality: {error}")))?;
    if !matches!(quality_value, Value::Nil) {
        let text = match quality_value {
            Value::String(text) => text.to_str().map_err(|error| {
                ConfigError::new(format!("wallpaper.quality não é UTF-8 válido: {error}"))
            })?,
            other => {
                return Err(ConfigError::new(format!(
                    "wallpaper.quality deve ser texto (recebido {})",
                    type_name(&other)
                )))
            }
        };
        config.quality = WallpaperQuality::parse(text.as_ref()).ok_or_else(|| {
            ConfigError::new(format!(
                "wallpaper.quality inválido: '{}' (permitidos: optimized, high, low)",
                text.as_ref()
            ))
        })?;
    }

    let gpu_value = wallpaper_table
        .get::<Value>("gpu")
        .map_err(|error| ConfigError::new(format!("wallpaper.gpu: {error}")))?;
    if !matches!(gpu_value, Value::Nil) {
        let text = match gpu_value {
            Value::String(text) => text.to_str().map_err(|error| {
                ConfigError::new(format!("wallpaper.gpu não é UTF-8 válido: {error}"))
            })?,
            other => {
                return Err(ConfigError::new(format!(
                    "wallpaper.gpu deve ser texto (recebido {})",
                    type_name(&other)
                )))
            }
        };
        config.gpu = WallpaperGpu::parse(text.as_ref()).ok_or_else(|| {
            ConfigError::new(format!(
                "wallpaper.gpu inválido: '{}' (permitidos: auto, integrated, dedicated)",
                text.as_ref()
            ))
        })?;
    }

    let sound_value = wallpaper_table
        .get::<Value>("sound")
        .map_err(|error| ConfigError::new(format!("wallpaper.sound: {error}")))?;
    match sound_value {
        Value::Nil => {}
        Value::Boolean(value) => config.sound = value,
        Value::String(text) => {
            let text = text.to_str().map_err(|error| {
                ConfigError::new(format!("wallpaper.sound não é UTF-8 válido: {error}"))
            })?;
            config.sound = match text.as_ref() {
                "on" => true,
                "off" => false,
                _ => {
                    return Err(ConfigError::new(
                        "wallpaper.sound deve ser booleano, 'on' ou 'off'",
                    ))
                }
            };
        }
        other => {
            return Err(ConfigError::new(format!(
                "wallpaper.sound deve ser booleano, 'on' ou 'off' (recebido {})",
                type_name(&other)
            )))
        }
    }

    let volume_value = wallpaper_table
        .get::<Value>("volume")
        .map_err(|error| ConfigError::new(format!("wallpaper.volume: {error}")))?;
    match volume_value {
        Value::Nil => {}
        Value::Integer(value) if (0..=100).contains(&value) => config.volume = value as u8,
        Value::Number(value)
            if value.is_finite() && value.fract() == 0.0 && (0.0..=100.0).contains(&value) =>
        {
            config.volume = value as u8;
        }
        other => {
            return Err(ConfigError::new(format!(
                "wallpaper.volume deve ser um inteiro 0..100 (recebido {})",
                type_name(&other)
            )))
        }
    }

    let effect_value = wallpaper_table
        .get::<Value>("effect")
        .map_err(|error| ConfigError::new(format!("wallpaper.effect: {error}")))?;
    if !matches!(effect_value, Value::Nil) {
        let text = match effect_value {
            Value::String(text) => text.to_str().map_err(|error| {
                ConfigError::new(format!("wallpaper.effect não é UTF-8 válido: {error}"))
            })?,
            other => {
                return Err(ConfigError::new(format!(
                    "wallpaper.effect deve ser texto (recebido {})",
                    type_name(&other)
                )))
            }
        };
        config.effect = text.as_ref().to_owned();
    }

    let decode_value = wallpaper_table
        .get::<Value>("decode")
        .map_err(|error| ConfigError::new(format!("wallpaper.decode: {error}")))?;
    if !matches!(decode_value, Value::Nil) {
        let text = match decode_value {
            Value::String(text) => text.to_str().map_err(|error| {
                ConfigError::new(format!("wallpaper.decode não é UTF-8 válido: {error}"))
            })?,
            other => {
                return Err(ConfigError::new(format!(
                    "wallpaper.decode deve ser texto (recebido {})",
                    type_name(&other)
                )))
            }
        };
        config.decode = WallpaperDecode::parse(text.as_ref()).ok_or_else(|| {
            ConfigError::new(format!(
                "wallpaper.decode inválido: '{}' (permitidos: auto, sync, sync_zero)",
                text.as_ref()
            ))
        })?;
    }

    let prescale_value = wallpaper_table
        .get::<Value>("prescale")
        .map_err(|error| ConfigError::new(format!("wallpaper.prescale: {error}")))?;
    match prescale_value {
        Value::Nil => {}
        Value::Boolean(value) => config.prescale = value,
        other => {
            return Err(ConfigError::new(format!(
                "wallpaper.prescale deve ser booleano (recebido {})",
                type_name(&other)
            )))
        }
    }

    let taskbar_value = wallpaper_table
        .get::<Value>("taskbar_transparent")
        .map_err(|error| ConfigError::new(format!("wallpaper.taskbar_transparent: {error}")))?;
    match taskbar_value {
        Value::Nil => {}
        Value::Boolean(value) => config.taskbar_transparent = value,
        other => {
            return Err(ConfigError::new(format!(
                "wallpaper.taskbar_transparent deve ser booleano (recebido {})",
                type_name(&other)
            )))
        }
    }

    validate_wallpaper_config(&config)?;
    Ok(config)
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
                || text.len() > 2048
                || text.trim() != text
                || text.chars().any(char::is_control)
            {
                return Err(ConfigError::new(format!(
                    "{path} deve ser texto sem espaços exteriores, controlos ou exceder 2048 bytes"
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

#[derive(Clone, Copy)]
enum WidgetOptionKind {
    Text,
    Boolean,
    Integer,
}

fn option_kind(widget: &str, key: &str) -> Option<WidgetOptionKind> {
    use WidgetOptionKind::{Boolean, Integer, Text};
    match (widget, key) {
        ("windows-no-bar-helper", "side" | "font_family" | "apps" | "icons")
        | (
            "notchtiva",
            "alignment" | "hidden_tabs" | "tab_order" | "bar_style" | "theme" | "search_background"
            | "search_text" | "search_accent",
        ) => Some(Text),
        ("windows-no-bar-helper", "require_fullscreen")
        | (
            "notchtiva",
            "search_enabled" | "search_desktop" | "search_program_files" | "search_c_root",
        ) => Some(Boolean),
        ("windows-no-bar-helper", "width" | "height" | "font_size" | "edge_trigger_px")
        | ("notchtiva", "scale_percent" | "offset_x" | "offset_y") => Some(Integer),
        _ => None,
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

fn is_supported_widget(widget: &str) -> bool {
    matches!(widget, "windows-no-bar-helper" | "notchtiva")
}

const NOTCHTIVA_TABS: &[&str] = &[
    "music",
    "web",
    "notifications",
    "widgets",
    "shelf",
    "clipboard",
    "controls",
    "launcher",
    "calls",
    "agents",
    "transcribe",
];

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
}

fn validate_tab_list(path: &str, value: &str) -> Result<(), ConfigError> {
    let mut seen = std::collections::BTreeSet::new();
    for part in value.split(',') {
        let item = part.trim();
        if !NOTCHTIVA_TABS.contains(&item) {
            return Err(ConfigError::new(format!(
                "{path} contém um separador inválido ou desconhecido: '{item}'"
            )));
        }
        if !seen.insert(item) {
            return Err(ConfigError::new(format!(
                "{path} contém o separador duplicado: '{item}'"
            )));
        }
    }
    Ok(())
}

fn validate_no_bar_apps(path: &str, value: &str) -> Result<(), ConfigError> {
    let mut seen = std::collections::BTreeSet::new();
    for entry in value.split('|') {
        let mut parts = entry.splitn(3, '=');
        let id = parts.next().unwrap_or_default().trim();
        let name = parts.next().unwrap_or_default().trim();
        let target = parts.next().unwrap_or_default().trim();
        if !valid_identifier(id) {
            return Err(ConfigError::new(format!(
                "{path} contém uma aplicação com id inválido: '{id}'"
            )));
        }
        if !seen.insert(id.to_owned()) {
            return Err(ConfigError::new(format!(
                "{path} contém a aplicação duplicada: '{id}'"
            )));
        }
        if name.is_empty() || name.chars().count() > 80 {
            return Err(ConfigError::new(format!(
                "{path} contém uma aplicação sem nome ou com nome demasiado longo"
            )));
        }
        let builtin = matches!(target, "builtin:trash" | "builtin:last_screenshot");
        if !builtin && (target.is_empty() || target.len() > 1024 || target.starts_with("builtin:"))
        {
            return Err(ConfigError::new(format!(
                "{path} contém um destino inválido para '{id}'; usa builtin:trash, builtin:last_screenshot ou um executável/caminho"
            )));
        }
    }
    Ok(())
}

fn validate_no_bar_icons(path: &str, value: &str) -> Result<(), ConfigError> {
    let mut seen = std::collections::BTreeSet::new();
    for entry in value.split('|') {
        let (id, icon) = entry.split_once('=').ok_or_else(|| {
            ConfigError::new(format!(
                "{path} deve usar o formato id=ícone separado por |"
            ))
        })?;
        let id = id.trim();
        let icon = icon.trim();
        if !valid_identifier(id) || icon.is_empty() || icon.chars().count() > 32 {
            return Err(ConfigError::new(format!(
                "{path} contém um ícone inválido para '{id}'"
            )));
        }
        if !seen.insert(id.to_owned()) {
            return Err(ConfigError::new(format!(
                "{path} contém o ícone duplicado: '{id}'"
            )));
        }
    }
    Ok(())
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
            || value.len() > 2048
            || value.trim() != value
            || value.chars().any(char::is_control)
        {
            return Err(ConfigError::new(format!(
                "{path} deve ser texto sem espaços exteriores, controlos ou exceder 2048 bytes"
            )));
        }
    }
    let valid = match (widget, key, value) {
        ("windows-no-bar-helper", "side", Text(value)) => {
            matches!(value.as_str(), "left" | "right")
        }
        ("windows-no-bar-helper", "width", Integer(value)) => (140..=480).contains(value),
        ("windows-no-bar-helper", "height", Integer(value)) => (180..=1400).contains(value),
        ("windows-no-bar-helper", "font_family", Text(_)) => true,
        ("windows-no-bar-helper", "font_size", Integer(value)) => (9..=32).contains(value),
        ("windows-no-bar-helper", "require_fullscreen", Boolean(_)) => true,
        ("windows-no-bar-helper", "edge_trigger_px", Integer(value)) => (4..=80).contains(value),
        ("windows-no-bar-helper", "apps", Text(value)) => {
            validate_no_bar_apps(&path, value)?;
            true
        }
        ("windows-no-bar-helper", "icons", Text(value)) => {
            validate_no_bar_icons(&path, value)?;
            true
        }
        ("notchtiva", "scale_percent", Integer(value)) => (50..=200).contains(value),
        ("notchtiva", "alignment", Text(value)) => {
            matches!(value.as_str(), "left" | "center" | "right")
        }
        ("notchtiva", "offset_x", Integer(value)) => (-2000..=2000).contains(value),
        ("notchtiva", "offset_y", Integer(value)) => (0..=4000).contains(value),
        (
            "notchtiva",
            "search_enabled" | "search_desktop" | "search_program_files" | "search_c_root",
            Boolean(_),
        ) => true,
        ("notchtiva", "hidden_tabs", Text(value)) => {
            validate_tab_list(&path, value)?;
            true
        }
        ("notchtiva", "tab_order", Text(value)) => {
            validate_tab_list(&path, value)?;
            true
        }
        ("notchtiva", "bar_style", Text(value)) => matches!(
            value.as_str(),
            "wave" | "pixels" | "comet" | "shape" | "simple" | "hearts"
        ),
        ("notchtiva", "theme", Text(value)) => matches!(
            value.as_str(),
            "obsidian" | "graphite" | "liquid-glass" | "rose" | "lavender" | "peach" | "sakura"
        ),
        ("notchtiva", "search_background" | "search_text" | "search_accent", Text(value)) => {
            value.len() == 7
                && value.starts_with('#')
                && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
        }
        _ => {
            return Err(ConfigError::new(format!(
                "{path} não é uma opção reconhecida"
            )))
        }
    };
    if valid {
        Ok(())
    } else {
        Err(ConfigError::new(format!(
            "{path} tem um valor inválido ou ainda não suportado"
        )))
    }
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
                wallpaper: WallpaperConfig::default(),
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
    fn accepts_and_validates_wallpaper_configuration() {
        let config = validate_lua(
            r#"return {
                schema_version = 1,
                theme = { mode = "dark" },
                wallpaper = {
                    path = "C:\\Videos\\wallpaper.mp4",
                    display = 1,
                    placement = "span",
                    fps = 60,
                    quality = "high",
                    gpu = "dedicated",
                    sound = "on",
                    volume = 75,
                    effect = "aurora",
                    decode = "sync_zero",
                    prescale = true,
                },
            }"#,
        )
        .unwrap();
        assert_eq!(
            config.wallpaper.path.as_deref(),
            Some("C:\\Videos\\wallpaper.mp4")
        );
        assert_eq!(config.wallpaper.display, "1");
        assert_eq!(config.wallpaper.placement, WallpaperPlacement::Span);
        assert_eq!(config.wallpaper.fps, 60);
        assert_eq!(config.wallpaper.quality, WallpaperQuality::High);
        assert_eq!(config.wallpaper.gpu, WallpaperGpu::Dedicated);
        assert!(config.wallpaper.sound);
        assert_eq!(config.wallpaper.volume, 75);
        assert_eq!(config.wallpaper.effect, "aurora");
        assert_eq!(config.wallpaper.decode, WallpaperDecode::SyncZero);
        assert!(config.wallpaper.prescale);

        let defaults =
            validate_lua(r#"return { schema_version = 1, theme = { mode = "dark" } }"#).unwrap();
        assert_eq!(defaults.wallpaper, WallpaperConfig::default());

        for source in [
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { fps = 999 } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { display = "0" } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { placement = "diagonal" } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { effect = "unknown" } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { volume = 150 } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { decode = "instant" } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { prescale = "yes" } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { unsafe = true } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, wallpaper = { path = "bad\npath" } }"#,
        ] {
            assert!(validate_lua(source).is_err(), "devia rejeitar: {source}");
        }
    }

    #[test]
    fn accepts_real_windows_no_bar_helper_and_notchtiva_options() {
        let config = validate_lua(
            r##"return {
                schema_version = 1,
                theme = { mode = "dark" },
                widgets = { "windows-no-bar-helper" },
                plugins = { "notchtiva" },
                widget_options = {
                    ["windows-no-bar-helper"] = {
                        side = "right",
                        width = 300,
                        height = 500,
                        font_family = "Segoe UI",
                        font_size = 14,
                        require_fullscreen = true,
                        edge_trigger_px = 8,
                        apps = "trash=Lixeira=builtin:trash|taskmgr=Gestor=taskmgr.exe",
                    },
                    notchtiva = {
                        scale_percent = 120,
                        alignment = "center",
                        offset_x = 10,
                        offset_y = 20,
                        hidden_tabs = "web,calls",
                        tab_order = "music,transcribe",
                        bar_style = "wave",
                        theme = "obsidian",
                        search_enabled = true,
                        search_desktop = true,
                        search_program_files = false,
                        search_c_root = true,
                        search_background = "#17191f",
                        search_text = "#f5f6fa",
                        search_accent = "#79a8ff",
                    },
                },
            }"##,
        )
        .unwrap();
        assert!(config.widgets.contains("windows-no-bar-helper"));
        assert!(config.plugins.contains("notchtiva"));
        assert_eq!(
            config.widget_options["notchtiva"]["scale_percent"],
            WidgetOptionValue::Integer(120)
        );
        assert_eq!(
            config.widget_options["windows-no-bar-helper"]["side"],
            WidgetOptionValue::Text("right".to_owned())
        );
        assert_eq!(
            config.widget_options["notchtiva"]["search_program_files"],
            WidgetOptionValue::Boolean(false)
        );
    }

    #[test]
    fn rejects_invalid_options_for_real_extensions() {
        for source in [
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["windows-no-bar-helper"] = { side = "top" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["windows-no-bar-helper"] = { width = 20 } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { notchtiva = { scale_percent = 500 } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { notchtiva = { alignment = "diagonal" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { notchtiva = { bar_style = "unknown" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { notchtiva = { hidden_tabs = "web,unknown" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { notchtiva = { tab_order = "web,web" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { notchtiva = { search_enabled = "yes" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { notchtiva = { search_accent = "blue" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["windows-no-bar-helper"] = { apps = "trash sem igual" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["windows-no-bar-helper"] = { apps = "trash=Lixeira=builtin:unknown" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["windows-no-bar-helper"] = { icons = "trash" } } }"#,
        ] {
            assert!(validate_lua(source).is_err(), "devia rejeitar: {source}");
        }
    }

    #[test]
    fn rejects_legacy_fake_widget_options_without_activating_them() {
        for source in [
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { clock = { time_format = "12h" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { calendar = { week_starts_on = "sunday" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { weather = { units = "metric" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["system-monitor"] = { metrics = "cpu" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["battery-power"] = { refresh_seconds = 15 } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["volume-mixer"] = { scope = "active_apps" } } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { ["media-controls"] = { source = "system_media_sessions" } } }"#,
        ] {
            assert!(validate_lua(source).is_err(), "devia rejeitar: {source}");
        }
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
        assert!(validate_lua(
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = {} }"#
        )
        .is_ok());
        for source in [
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { clock = {} } }"#,
            r#"return { schema_version = 1, theme = { mode = "dark" }, widget_options = { clock = { unknown = "value" } } }"#,
        ] {
            assert!(validate_lua(source).is_err(), "devia rejeitar: {source}");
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
