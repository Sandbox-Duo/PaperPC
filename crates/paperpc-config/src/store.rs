//! Guardar a última configuração válida e recuperá-la sem a aplicar ao sistema.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use paperpc_platform_windows::file_lock::{lock_file, lock_path_for, replace_file};

use super::{
    parse_widget_option_text, validate_file, validate_wallpaper_config, validate_widget_options,
    ActiveList, Config, ImageConfig, ImageFit, Theme, ThemeMode, WallpaperConfig, WallpaperDecode,
    WallpaperGpu, WallpaperPlacement, WallpaperQuality, WidgetOptions, SUPPORTED_SCHEMA_VERSION,
};

/// Tempo máximo de espera por outra aplicação em curso.
const APPLY_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// Que tipo de extensão ativa está a ser gerida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionKind {
    Widget,
    Plugin,
}

impl ExtensionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Widget => "widget",
            Self::Plugin => "plugin",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    message: String,
}

impl StoreError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

/// Armazenamento da configuração ativa.
///
/// O formato é deliberadamente simples e texto: `schema_version=N`,
/// `theme.mode=...`, `image.fit=...` (opcional em estados antigos) e listas
/// `widget=...`/`plugin=...` (repetíveis; ausência = lista vazia), mais
/// `widget-option.<id>.<chave>=<valor>` para opções explicitamente definidas.
/// O ficheiro só é substituído depois de a nova configuração
/// passar na validação e de a escrita temporária terminar sem erros.
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn current(&self) -> Result<Option<Config>, StoreError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => parse_snapshot(&text).map(Some),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(StoreError::new(format!(
                "não foi possível ler '{}': {error}",
                self.path.display()
            ))),
        }
    }

    /// Valida e, só em caso de sucesso, substitui a configuração ativa.
    pub fn apply_lua_file(&self, file: &Path) -> Result<Config, StoreError> {
        let config = validate_file(file)
            .map_err(|error| StoreError::new(format!("configuração inválida: {error}")))?;
        self.apply(&config)?;
        Ok(config)
    }

    /// Ativa um widget ou plugin no estado ativo. Idempotente.
    pub fn enable(&self, kind: ExtensionKind, id: &str) -> Result<Config, StoreError> {
        self.mutate_active(kind, id, true)
    }

    /// Desativa um widget ou plugin no estado ativo. Idempotente.
    pub fn disable(&self, kind: ExtensionKind, id: &str) -> Result<Config, StoreError> {
        self.mutate_active(kind, id, false)
    }

    fn mutate_active(
        &self,
        kind: ExtensionKind,
        id: &str,
        enabled: bool,
    ) -> Result<Config, StoreError> {
        if !super::is_extension_id(id) {
            return Err(StoreError::new(format!(
                "identificador inválido para {}: '{id}'",
                kind.label()
            )));
        }
        let mut config = self.current()?.ok_or_else(|| {
            StoreError::new("não existe configuração ativa; usa 'config apply' primeiro")
        })?;
        let list = match kind {
            ExtensionKind::Widget => &mut config.widgets,
            ExtensionKind::Plugin => &mut config.plugins,
        };
        let position = list.enabled.iter().position(|item| item == id);
        match (enabled, position) {
            (true, None) => list.enabled.push(id.to_owned()),
            (false, Some(index)) => {
                list.enabled.remove(index);
            }
            _ => {}
        }
        self.apply(&config)?;
        Ok(config)
    }

    pub fn apply(&self, config: &Config) -> Result<(), StoreError> {
        if config.schema_version != SUPPORTED_SCHEMA_VERSION {
            return Err(StoreError::new(format!(
                "schema_version {} não é suportado",
                config.schema_version
            )));
        }
        validate_active_list("widget", &config.widgets.enabled)?;
        validate_active_list("plugin", &config.plugins.enabled)?;
        validate_widget_options(&config.widget_options)
            .map_err(|error| StoreError::new(format!("opções de widget inválidas: {error}")))?;
        validate_wallpaper_config(&config.wallpaper)
            .map_err(|error| StoreError::new(format!("opções de wallpaper inválidas: {error}")))?;

        let mut text = format!(
            "schema_version={}\ntheme.mode={}\nimage.fit={}\nwallpaper.display={}\nwallpaper.placement={}\nwallpaper.fps={}\nwallpaper.quality={}\nwallpaper.gpu={}\nwallpaper.sound={}\nwallpaper.volume={}\nwallpaper.effect={}\nwallpaper.decode={}\nwallpaper.prescale={}\nwallpaper.taskbar_transparent={}\n",
            config.schema_version,
            config.theme.mode.as_str(),
            config.image.fit.as_str(),
            config.wallpaper.display,
            config.wallpaper.placement.as_str(),
            config.wallpaper.fps,
            config.wallpaper.quality.as_str(),
            config.wallpaper.gpu.as_str(),
            config.wallpaper.sound,
            config.wallpaper.volume,
            config.wallpaper.effect,
            config.wallpaper.decode.as_str(),
            config.wallpaper.prescale,
            config.wallpaper.taskbar_transparent
        );
        if let Some(path) = &config.wallpaper.path {
            text.push_str("wallpaper.path=");
            text.push_str(path);
            text.push('\n');
        }
        for widget in &config.widgets.enabled {
            text.push_str("widget=");
            text.push_str(widget);
            text.push('\n');
        }
        for (widget, settings) in &config.widget_options {
            for (key, value) in settings {
                text.push_str("widget-option.");
                text.push_str(widget);
                text.push('.');
                text.push_str(key);
                text.push('=');
                text.push_str(&value.as_store_text());
                text.push('\n');
            }
        }
        for plugin in &config.plugins.enabled {
            text.push_str("plugin=");
            text.push_str(plugin);
            text.push('\n');
        }
        let temporary = self.path.with_extension("tmp");

        if let Some(parent) = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|error| {
                StoreError::new(format!(
                    "não foi possível criar '{}': {error}",
                    parent.display()
                ))
            })?;
        }

        // Serializa aplicações concorrentes entre processos.
        let _lock =
            lock_file(&lock_path_for(&self.path), APPLY_LOCK_TIMEOUT).map_err(StoreError::new)?;

        fs::write(&temporary, &text).map_err(|error| {
            StoreError::new(format!(
                "não foi possível escrever '{}': {error}",
                temporary.display()
            ))
        })?;

        if let Err(error) = replace_file(&temporary, &self.path) {
            let _ = fs::remove_file(&temporary);
            return Err(StoreError::new(error));
        }

        Ok(())
    }
}

fn validate_active_list(kind: &str, list: &[String]) -> Result<(), StoreError> {
    if list.len() > 256 {
        return Err(StoreError::new(format!(
            "demasiados {kind}s no estado ativo (máximo 256)"
        )));
    }
    let mut unique = Vec::with_capacity(list.len());
    for id in list {
        if !super::is_extension_id(id) {
            return Err(StoreError::new(format!(
                "identificador inválido para {kind}: '{id}'"
            )));
        }
        if unique.iter().any(|item: &String| item == id) {
            return Err(StoreError::new(format!(
                "identificador duplicado para {kind}: '{id}'"
            )));
        }
        unique.push(id.clone());
    }
    Ok(())
}

fn parse_snapshot(text: &str) -> Result<Config, StoreError> {
    let mut schema_version = None;
    let mut mode = None;
    let mut fit = None;
    let mut wallpaper = WallpaperConfig::default();
    let mut wallpaper_path_seen = false;
    let mut wallpaper_display_seen = false;
    let mut wallpaper_placement_seen = false;
    let mut wallpaper_fps_seen = false;
    let mut wallpaper_quality_seen = false;
    let mut wallpaper_gpu_seen = false;
    let mut wallpaper_sound_seen = false;
    let mut wallpaper_volume_seen = false;
    let mut wallpaper_effect_seen = false;
    let mut wallpaper_decode_seen = false;
    let mut wallpaper_prescale_seen = false;
    let mut wallpaper_taskbar_transparent_seen = false;
    let mut widgets: Vec<String> = Vec::new();
    let mut widget_options = WidgetOptions::new();
    let mut plugins: Vec<String> = Vec::new();

    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            StoreError::new(format!("linha {} do estado ativo é inválida", index + 1))
        })?;
        let value = value.trim();

        let key = key.trim();
        match key {
            "schema_version" => {
                if schema_version.is_some() {
                    return Err(StoreError::new("schema_version duplicado no estado ativo"));
                }
                let version = value.parse::<u32>().map_err(|_| {
                    StoreError::new(format!(
                        "schema_version inválido no estado ativo: '{value}'"
                    ))
                })?;
                if version != SUPPORTED_SCHEMA_VERSION {
                    return Err(StoreError::new(format!(
                        "schema_version {version} no estado ativo não é suportado"
                    )));
                }
                schema_version = Some(version);
            }
            "theme.mode" => {
                if mode.is_some() {
                    return Err(StoreError::new("theme.mode duplicado no estado ativo"));
                }
                mode = Some(ThemeMode::parse(value).ok_or_else(|| {
                    StoreError::new(format!("theme.mode inválido no estado ativo: '{value}'"))
                })?);
            }
            "image.fit" => {
                if fit.is_some() {
                    return Err(StoreError::new("image.fit duplicado no estado ativo"));
                }
                fit = Some(ImageFit::parse(value).ok_or_else(|| {
                    StoreError::new(format!("image.fit inválido no estado ativo: '{value}'"))
                })?);
            }
            "wallpaper.path" => {
                if wallpaper_path_seen {
                    return Err(StoreError::new("wallpaper.path duplicado no estado ativo"));
                }
                wallpaper_path_seen = true;
                wallpaper.path = Some(value.to_owned());
            }
            "wallpaper.display" => {
                if wallpaper_display_seen {
                    return Err(StoreError::new(
                        "wallpaper.display duplicado no estado ativo",
                    ));
                }
                wallpaper_display_seen = true;
                wallpaper.display = value.to_owned();
            }
            "wallpaper.placement" => {
                if wallpaper_placement_seen {
                    return Err(StoreError::new(
                        "wallpaper.placement duplicado no estado ativo",
                    ));
                }
                wallpaper_placement_seen = true;
                wallpaper.placement = WallpaperPlacement::parse(value).ok_or_else(|| {
                    StoreError::new(format!(
                        "wallpaper.placement inválido no estado ativo: '{value}'"
                    ))
                })?;
            }
            "wallpaper.fps" => {
                if wallpaper_fps_seen {
                    return Err(StoreError::new("wallpaper.fps duplicado no estado ativo"));
                }
                wallpaper_fps_seen = true;
                wallpaper.fps = value.parse::<u32>().map_err(|_| {
                    StoreError::new(format!("wallpaper.fps inválido no estado ativo: '{value}'"))
                })?;
            }
            "wallpaper.quality" => {
                if wallpaper_quality_seen {
                    return Err(StoreError::new(
                        "wallpaper.quality duplicado no estado ativo",
                    ));
                }
                wallpaper_quality_seen = true;
                wallpaper.quality = WallpaperQuality::parse(value).ok_or_else(|| {
                    StoreError::new(format!(
                        "wallpaper.quality inválido no estado ativo: '{value}'"
                    ))
                })?;
            }
            "wallpaper.gpu" => {
                if wallpaper_gpu_seen {
                    return Err(StoreError::new("wallpaper.gpu duplicado no estado ativo"));
                }
                wallpaper_gpu_seen = true;
                wallpaper.gpu = WallpaperGpu::parse(value).ok_or_else(|| {
                    StoreError::new(format!("wallpaper.gpu inválido no estado ativo: '{value}'"))
                })?;
            }
            "wallpaper.sound" => {
                if wallpaper_sound_seen {
                    return Err(StoreError::new("wallpaper.sound duplicado no estado ativo"));
                }
                wallpaper_sound_seen = true;
                wallpaper.sound = value.parse::<bool>().map_err(|_| {
                    StoreError::new(format!(
                        "wallpaper.sound inválido no estado ativo: '{value}'"
                    ))
                })?;
            }
            "wallpaper.volume" => {
                if wallpaper_volume_seen {
                    return Err(StoreError::new(
                        "wallpaper.volume duplicado no estado ativo",
                    ));
                }
                wallpaper_volume_seen = true;
                wallpaper.volume = value.parse::<u8>().map_err(|_| {
                    StoreError::new(format!(
                        "wallpaper.volume inválido no estado ativo: '{value}'"
                    ))
                })?;
            }
            "wallpaper.effect" => {
                if wallpaper_effect_seen {
                    return Err(StoreError::new(
                        "wallpaper.effect duplicado no estado ativo",
                    ));
                }
                wallpaper_effect_seen = true;
                wallpaper.effect = value.to_owned();
            }
            "wallpaper.decode" => {
                if wallpaper_decode_seen {
                    return Err(StoreError::new(
                        "wallpaper.decode duplicado no estado ativo",
                    ));
                }
                wallpaper_decode_seen = true;
                wallpaper.decode = WallpaperDecode::parse(value).ok_or_else(|| {
                    StoreError::new(format!(
                        "wallpaper.decode inválido no estado ativo: '{value}'"
                    ))
                })?;
            }
            "wallpaper.prescale" => {
                if wallpaper_prescale_seen {
                    return Err(StoreError::new(
                        "wallpaper.prescale duplicado no estado ativo",
                    ));
                }
                wallpaper_prescale_seen = true;
                wallpaper.prescale = value.parse::<bool>().map_err(|_| {
                    StoreError::new(format!(
                        "wallpaper.prescale inválido no estado ativo: '{value}'"
                    ))
                })?;
            }
            "wallpaper.taskbar_transparent" => {
                if wallpaper_taskbar_transparent_seen {
                    return Err(StoreError::new(
                        "wallpaper.taskbar_transparent duplicado no estado ativo",
                    ));
                }
                wallpaper_taskbar_transparent_seen = true;
                wallpaper.taskbar_transparent = value.parse::<bool>().map_err(|_| {
                    StoreError::new(format!(
                        "wallpaper.taskbar_transparent inválido no estado ativo: '{value}'"
                    ))
                })?;
            }
            "widget" | "plugin" => {
                if !super::is_extension_id(value) {
                    return Err(StoreError::new(format!(
                        "identificador inválido no estado ativo: '{value}'"
                    )));
                }
                let list = if key.trim() == "widget" {
                    &mut widgets
                } else {
                    &mut plugins
                };
                if list.iter().any(|item| item == value) {
                    return Err(StoreError::new(format!(
                        "identificador duplicado no estado ativo: '{value}'"
                    )));
                }
                if list.len() >= 256 {
                    return Err(StoreError::new(
                        "demasiadas entradas no estado ativo (máximo 256 por lista)",
                    ));
                }
                list.push(value.to_owned());
            }
            _ if key.starts_with("widget-option.") => {
                let option = key.trim_start_matches("widget-option.");
                let (widget, setting) = option.split_once('.').ok_or_else(|| {
                    StoreError::new(format!("opção de widget inválida no estado ativo: '{key}'"))
                })?;
                let parsed = parse_widget_option_text(widget, setting, value)
                    .map_err(|error| StoreError::new(error.to_string()))?;
                let settings = widget_options.entry(widget.to_owned()).or_default();
                if settings.insert(setting.to_owned(), parsed).is_some() {
                    return Err(StoreError::new(format!(
                        "opção de widget duplicada no estado ativo: '{key}'"
                    )));
                }
            }
            other => {
                return Err(StoreError::new(format!(
                    "chave desconhecida no estado ativo: '{other}'"
                )))
            }
        }
    }

    let schema_version =
        schema_version.ok_or_else(|| StoreError::new("schema_version em falta no estado ativo"))?;
    let mode = mode.ok_or_else(|| StoreError::new("theme.mode em falta no estado ativo"))?;
    validate_widget_options(&widget_options)
        .map_err(|error| StoreError::new(format!("opções de widget inválidas: {error}")))?;
    validate_wallpaper_config(&wallpaper)
        .map_err(|error| StoreError::new(format!("opções de wallpaper inválidas: {error}")))?;

    Ok(Config {
        schema_version,
        theme: Theme { mode },
        image: ImageConfig {
            fit: fit.unwrap_or(ImageFit::Cover),
        },
        wallpaper,
        widgets: ActiveList { enabled: widgets },
        widget_options,
        plugins: ActiveList { enabled: plugins },
    })
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::WidgetOptionValue;

    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "paperpc-store-{name}-{}-{stamp}.conf",
            std::process::id()
        ))
    }

    fn config(mode: ThemeMode) -> Config {
        Config {
            schema_version: SUPPORTED_SCHEMA_VERSION,
            theme: Theme { mode },
            image: ImageConfig::default(),
            wallpaper: WallpaperConfig::default(),
            widgets: ActiveList::default(),
            widget_options: WidgetOptions::default(),
            plugins: ActiveList::default(),
        }
    }

    #[test]
    fn missing_store_has_no_active_config() {
        let store = ConfigStore::new(temp_path("missing"));
        assert_eq!(store.current().unwrap(), None);
    }

    #[test]
    fn applies_and_reads_back_active_config() {
        let store = ConfigStore::new(temp_path("apply"));
        let expected = config(ThemeMode::Dark);
        store.apply(&expected).unwrap();
        assert_eq!(store.current().unwrap(), Some(expected));
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn invalid_config_does_not_replace_active_config() {
        let store = ConfigStore::new(temp_path("rollback"));
        let original = config(ThemeMode::Light);
        store.apply(&original).unwrap();

        let invalid = temp_path("invalid.lua");
        fs::write(
            &invalid,
            r#"return { schema_version = 99, theme = { mode = "dark" } }"#,
        )
        .unwrap();
        assert!(store.apply_lua_file(&invalid).is_err());
        assert_eq!(store.current().unwrap(), Some(original));

        let temporary = store.path().with_extension("tmp");
        let _ = fs::remove_file(temporary);
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(invalid);
    }

    #[test]
    fn malformed_active_config_is_reported() {
        let store = ConfigStore::new(temp_path("malformed"));
        fs::write(store.path(), "schema_version=1\n").unwrap();
        let error = store.current().unwrap_err();
        assert!(
            error.message().contains("theme.mode"),
            "erro inesperado: {error}"
        );
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn image_fit_roundtrips_in_active_state() {
        let store = ConfigStore::new(temp_path("fit"));
        let expected = Config {
            image: ImageConfig {
                fit: ImageFit::Contain,
            },
            ..config(ThemeMode::Light)
        };
        store.apply(&expected).unwrap();
        assert_eq!(store.current().unwrap(), Some(expected));
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn legacy_fake_widget_options_are_rejected() {
        let store = ConfigStore::new(temp_path("widget-options"));
        let mut legacy = config(ThemeMode::Dark);
        legacy.widget_options.insert(
            "clock".to_owned(),
            [("show_seconds".to_owned(), WidgetOptionValue::Boolean(true))]
                .into_iter()
                .collect(),
        );
        assert!(store.apply(&legacy).is_err());
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(lock_path_for(store.path()));
    }

    #[test]
    fn wallpaper_configuration_roundtrips_in_active_state() {
        let store = ConfigStore::new(temp_path("wallpaper"));
        let expected = Config {
            wallpaper: WallpaperConfig {
                path: Some("C:\\wallpapers\\video.mp4".to_owned()),
                display: "2".to_owned(),
                placement: WallpaperPlacement::Span,
                fps: 120,
                quality: WallpaperQuality::High,
                gpu: WallpaperGpu::Integrated,
                sound: true,
                volume: 42,
                effect: "vhs".to_owned(),
                decode: WallpaperDecode::SyncZero,
                prescale: true,
                taskbar_transparent: true,
            },
            ..config(ThemeMode::Dark)
        };
        store.apply(&expected).unwrap();
        assert_eq!(store.current().unwrap(), Some(expected));
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(lock_path_for(store.path()));
    }

    #[test]
    fn concurrent_applies_are_serialized() {
        let store = ConfigStore::new(temp_path("concurrent"));
        let modes = [ThemeMode::Light, ThemeMode::Dark];
        let handles: Vec<_> = modes
            .iter()
            .copied()
            .map(|mode| {
                let store = ConfigStore::new(store.path());
                std::thread::spawn(move || store.apply(&config(mode)).unwrap())
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        // O estado final tem de ser um snapshot completo e válido de alguma das escritas.
        let current = store.current().unwrap().unwrap();
        assert!(modes.contains(&current.theme.mode));
        assert_eq!(current.image.fit, ImageFit::Cover);
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(lock_path_for(store.path()));
    }

    fn ids(list: &ActiveList) -> Vec<&str> {
        list.enabled.iter().map(String::as_str).collect()
    }

    #[test]
    fn enables_and_disables_widgets_idempotently() {
        let store = ConfigStore::new(temp_path("widgets"));
        store.apply(&config(ThemeMode::Dark)).unwrap();

        store.enable(ExtensionKind::Widget, "clock").unwrap();
        store.enable(ExtensionKind::Widget, "clock").unwrap();
        store
            .enable(ExtensionKind::Widget, "system-monitor")
            .unwrap();
        let current = store.current().unwrap().unwrap();
        assert_eq!(ids(&current.widgets), vec!["clock", "system-monitor"]);
        assert!(current.plugins.enabled.is_empty());

        store.disable(ExtensionKind::Widget, "clock").unwrap();
        store.disable(ExtensionKind::Widget, "clock").unwrap();
        let current = store.current().unwrap().unwrap();
        assert_eq!(ids(&current.widgets), vec!["system-monitor"]);

        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(lock_path_for(store.path()));
    }

    #[test]
    fn enables_plugins_separately_from_widgets() {
        let store = ConfigStore::new(temp_path("plugins"));
        store.apply(&config(ThemeMode::Light)).unwrap();
        store.enable(ExtensionKind::Plugin, "theme-engine").unwrap();
        let current = store.current().unwrap().unwrap();
        assert_eq!(ids(&current.plugins), vec!["theme-engine"]);
        assert!(current.widgets.enabled.is_empty());
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(lock_path_for(store.path()));
    }

    #[test]
    fn enable_rejects_invalid_id_and_missing_active_state() {
        let store = ConfigStore::new(temp_path("enable-invalid"));
        assert!(store.enable(ExtensionKind::Widget, "clock").is_err());
        store.apply(&config(ThemeMode::Dark)).unwrap();
        assert!(store.enable(ExtensionKind::Plugin, "Bad Id").is_err());
        assert!(store.enable(ExtensionKind::Widget, "").is_err());
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(lock_path_for(store.path()));
    }

    #[test]
    fn persistent_lists_roundtrip() {
        let store = ConfigStore::new(temp_path("lists"));
        let expected = Config {
            widgets: ActiveList {
                enabled: vec!["clock".to_owned(), "weather".to_owned()],
            },
            plugins: ActiveList {
                enabled: vec!["theme-engine".to_owned()],
            },
            ..config(ThemeMode::Dark)
        };
        store.apply(&expected).unwrap();
        assert_eq!(store.current().unwrap(), Some(expected));
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn apply_rejects_invalid_or_duplicate_extension_lists() {
        let store = ConfigStore::new(temp_path("invalid-lists"));

        let invalid = Config {
            widgets: ActiveList {
                enabled: vec!["Bad Id".to_owned()],
            },
            ..config(ThemeMode::Dark)
        };
        assert!(store.apply(&invalid).is_err());

        let duplicate = Config {
            plugins: ActiveList {
                enabled: vec!["theme-engine".to_owned(), "theme-engine".to_owned()],
            },
            ..config(ThemeMode::Dark)
        };
        assert!(store.apply(&duplicate).is_err());

        let too_many = Config {
            widgets: ActiveList {
                enabled: (0..257).map(|index| format!("widget-{index}")).collect(),
            },
            ..config(ThemeMode::Dark)
        };
        assert!(store.apply(&too_many).is_err());

        let unsafe_text = Config {
            widget_options: [(
                "weather".to_owned(),
                [(
                    "location".to_owned(),
                    WidgetOptionValue::Text("Porto\nmalformed".to_owned()),
                )]
                .into_iter()
                .collect(),
            )]
            .into_iter()
            .collect(),
            ..config(ThemeMode::Dark)
        };
        assert!(store.apply(&unsafe_text).is_err());
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(lock_path_for(store.path()));
    }

    #[test]
    fn legacy_state_defaults_to_cover() {
        let store = ConfigStore::new(temp_path("legacy"));
        fs::write(store.path(), "schema_version=1\ntheme.mode=dark\n").unwrap();
        let current = store.current().unwrap().unwrap();
        assert_eq!(current.image.fit, ImageFit::Cover);
        let _ = fs::remove_file(store.path());
    }
}
