use std::collections::BTreeMap;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use notchtiva_embedded::settings::{EmbeddedSettings, NoBarApp, NoBarSettings, NotchtivaSettings};
use notchtiva_embedded::{start_embedded, EmbeddedNotchtiva};
use paperpc_config::{Config, WidgetOptionValue};
use paperpc_platform_windows::managed_process::named_event_exists;

pub const NOTCHTIVA_PLUGIN_ID: &str = "notchtiva";
pub const WINDOWS_NO_BAR_HELPER_ID: &str = "windows-no-bar-helper";
pub const NOTCHTIVA_SINGLE_INSTANCE_EVENT: &str = r"Local\NotchtivaWakeIslandEvent";

pub fn extension_requires_host(config: &Config) -> bool {
    config.plugins.contains(NOTCHTIVA_PLUGIN_ID)
        || config.widgets.contains(WINDOWS_NO_BAR_HELPER_ID)
}

fn option_text<'a>(options: &'a BTreeMap<String, WidgetOptionValue>, key: &str) -> Option<&'a str> {
    match options.get(key) {
        Some(WidgetOptionValue::Text(value)) => Some(value.as_str()),
        _ => None,
    }
}

fn option_bool(options: &BTreeMap<String, WidgetOptionValue>, key: &str) -> Option<bool> {
    match options.get(key) {
        Some(WidgetOptionValue::Boolean(value)) => Some(*value),
        _ => None,
    }
}

fn option_int(options: &BTreeMap<String, WidgetOptionValue>, key: &str) -> Option<i64> {
    match options.get(key) {
        Some(WidgetOptionValue::Integer(value)) => Some(*value),
        _ => None,
    }
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parse_apps(value: &str) -> Vec<NoBarApp> {
    value
        .split('|')
        .filter_map(|entry| {
            let mut parts = entry.splitn(3, '=');
            let id = parts.next()?.trim();
            let name = parts.next()?.trim();
            let target = parts.next()?.trim();
            if id.is_empty() || name.is_empty() {
                return None;
            }
            let (builtin, target) = if target == "builtin:trash" {
                (Some("trash".to_owned()), String::new())
            } else if target == "builtin:last_screenshot" {
                (Some("last_screenshot".to_owned()), String::new())
            } else {
                (None, target.to_owned())
            };
            Some(NoBarApp {
                id: id.to_owned(),
                name: name.to_owned(),
                target,
                icon: None,
                builtin,
            })
        })
        .collect()
}

pub fn embedded_settings_from_config(config: &Config) -> EmbeddedSettings {
    let mut settings = EmbeddedSettings::default();
    settings.notchtiva = NotchtivaSettings {
        enabled: config.plugins.contains(NOTCHTIVA_PLUGIN_ID),
        ..NotchtivaSettings::default()
    };
    settings.nobar = NoBarSettings {
        enabled: config.widgets.contains(WINDOWS_NO_BAR_HELPER_ID),
        ..NoBarSettings::default()
    };
    if let Some(options) = config.widget_options.get(NOTCHTIVA_PLUGIN_ID) {
        if let Some(value) = option_int(options, "scale_percent") {
            settings.notchtiva.scale = (value.clamp(50, 200) as f64) / 100.0;
        }
        if let Some(value) = option_text(options, "alignment") {
            settings.notchtiva.alignment = value.to_owned();
        }
        if let Some(value) = option_int(options, "offset_x") {
            settings.notchtiva.offset_x = value.clamp(-2000, 2000) as i32;
        }
        if let Some(value) = option_int(options, "offset_y") {
            settings.notchtiva.offset_y = value.clamp(0, 4000) as i32;
        }
        if let Some(value) = option_text(options, "hidden_tabs") {
            settings.notchtiva.hidden_tabs = split_list(value);
        }
        if let Some(value) = option_text(options, "tab_order") {
            settings.notchtiva.tab_order = split_list(value);
        }
        settings.notchtiva.bar_style = option_text(options, "bar_style").map(str::to_owned);
        settings.notchtiva.theme = option_text(options, "theme").map(str::to_owned);
        settings.notchtiva.app_search_enabled =
            option_bool(options, "search_enabled").unwrap_or(true);
        settings.notchtiva.app_search_desktop =
            option_bool(options, "search_desktop").unwrap_or(true);
        settings.notchtiva.app_search_program_files =
            option_bool(options, "search_program_files").unwrap_or(true);
        settings.notchtiva.app_search_c_root =
            option_bool(options, "search_c_root").unwrap_or(true);
        settings.notchtiva.app_search_background =
            option_text(options, "search_background").map(str::to_owned);
        settings.notchtiva.app_search_text = option_text(options, "search_text").map(str::to_owned);
        settings.notchtiva.app_search_accent =
            option_text(options, "search_accent").map(str::to_owned);
    }
    if let Some(options) = config.widget_options.get(WINDOWS_NO_BAR_HELPER_ID) {
        if let Some(value) = option_text(options, "side") {
            settings.nobar.side = value.to_owned();
        }
        if let Some(value) = option_int(options, "width") {
            settings.nobar.width = value.clamp(140, 480) as u32;
        }
        if let Some(value) = option_int(options, "height") {
            settings.nobar.height = value.clamp(180, 1400) as u32;
        }
        if let Some(value) = option_text(options, "font_family") {
            settings.nobar.font_family = value.to_owned();
        }
        if let Some(value) = option_int(options, "font_size") {
            settings.nobar.font_size = value.clamp(9, 32) as u32;
        }
        if let Some(value) = option_bool(options, "require_fullscreen") {
            settings.nobar.require_fullscreen = value;
        }
        if let Some(value) = option_int(options, "edge_trigger_px") {
            settings.nobar.edge_trigger_px = value.clamp(4, 80) as i32;
        }
        if let Some(value) = option_text(options, "apps") {
            let apps = parse_apps(value);
            if !apps.is_empty() {
                settings.nobar.apps = apps;
            }
        }
        if let Some(value) = option_text(options, "icons") {
            for pair in value.split('|') {
                let Some((id, icon)) = pair.split_once('=') else {
                    continue;
                };
                let id = id.trim();
                let icon = icon.trim();
                if id.is_empty() || icon.is_empty() {
                    continue;
                }
                for app in &mut settings.nobar.apps {
                    if app.id == id {
                        app.icon = Some(icon.to_owned());
                    }
                }
            }
        }
    }
    settings
}

/// Notchtiva embedded in the PaperPC process (own Tauri/WebView2 event-loop
/// thread). No separate notchtiva.exe is launched or managed.
pub struct NotchtivaPlugin {
    runtime: Option<EmbeddedNotchtiva>,
    last_exit: Option<Option<i32>>,
    pending_start: Option<mpsc::Receiver<Result<EmbeddedNotchtiva, String>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotchtivaRuntimeState {
    Stopped,
    Running,
    Exited(Option<i32>),
    ExternalInstance,
}

impl NotchtivaPlugin {
    pub fn new() -> Self {
        Self {
            runtime: None,
            last_exit: None,
            pending_start: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(EmbeddedNotchtiva::is_running)
    }

    pub fn runtime_state(&mut self) -> Result<NotchtivaRuntimeState, String> {
        if let Some(runtime) = &self.runtime {
            if runtime.is_running() {
                return Ok(NotchtivaRuntimeState::Running);
            }
            self.runtime.take();
            self.last_exit = Some(None);
            return Ok(NotchtivaRuntimeState::Exited(None));
        }
        if named_event_exists(NOTCHTIVA_SINGLE_INSTANCE_EVENT) {
            return Ok(NotchtivaRuntimeState::ExternalInstance);
        }
        if let Some(code) = self.last_exit {
            return Ok(NotchtivaRuntimeState::Exited(code));
        }
        Ok(NotchtivaRuntimeState::Stopped)
    }

    pub fn start(&mut self) -> Result<(), String> {
        self.start_embedded_with(EmbeddedSettings::default())
    }

    pub fn start_with_config(&mut self, config: &Config) -> Result<(), String> {
        self.start_embedded_with(embedded_settings_from_config(config))
    }

    /// Arranca o host embutido num fio separatado para não bloquear a UI
    /// enquanto o WebView2/Tauri fica pronto. O resultado é recolhido por
    /// [`Self::poll_pending_start`].
    pub fn start_with_config_async(&mut self, config: &Config) -> Result<(), String> {
        match self.runtime_state()? {
            NotchtivaRuntimeState::Running => {
                if let Some(runtime) = &self.runtime {
                    runtime.apply_settings(embedded_settings_from_config(config));
                }
                return Ok(());
            }
            NotchtivaRuntimeState::ExternalInstance => {
                return Err(
                    "já existe uma instância Notchtiva em execução fora do PaperPC; fecha-a antes de activar a instância embutida"
                        .to_owned(),
                );
            }
            NotchtivaRuntimeState::Stopped | NotchtivaRuntimeState::Exited(_) => {}
        }
        if self.pending_start.is_some() {
            return Ok(());
        }
        let settings = embedded_settings_from_config(config);
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("notchtiva-embedded-start".to_owned())
            .spawn(move || {
                let _ = tx.send(start_embedded(settings));
            })
            .map_err(|error| format!("não foi possível iniciar o arranque do host: {error}"))?;
        self.pending_start = Some(rx);
        Ok(())
    }

    pub fn is_starting(&self) -> bool {
        self.pending_start.is_some()
    }

    /// Recolhe o resultado de um arranque assíncrono, se já terminou.
    pub fn poll_pending_start(&mut self) -> Option<Result<(), String>> {
        let receiver = self.pending_start.as_ref()?;
        match receiver.try_recv() {
            Ok(Ok(runtime)) => {
                self.pending_start = None;
                if runtime.is_running() {
                    self.runtime = Some(runtime);
                    self.last_exit = None;
                    Some(Ok(()))
                } else {
                    Some(Err(
                        "o Notchtiva embutido terminou durante o arranque; verifica o WebView2 e tenta novamente"
                            .to_owned(),
                    ))
                }
            }
            Ok(Err(error)) => {
                self.pending_start = None;
                Some(Err(error))
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending_start = None;
                Some(Err(
                    "o arranque do Notchtiva embutido terminou sem resposta".to_owned(),
                ))
            }
        }
    }

    fn start_embedded_with(&mut self, settings: EmbeddedSettings) -> Result<(), String> {
        match self.runtime_state()? {
            NotchtivaRuntimeState::Running => {
                if let Some(runtime) = &self.runtime {
                    runtime.apply_settings(settings);
                }
                return Ok(());
            }
            NotchtivaRuntimeState::ExternalInstance => {
                return Err(
                    "já existe uma instância Notchtiva em execução fora do PaperPC; fecha-a antes de activar a instância embutida".to_owned(),
                )
            }
            NotchtivaRuntimeState::Stopped | NotchtivaRuntimeState::Exited(_) => {}
        }
        let runtime = start_embedded(settings)?;
        // Give the WebView2 window a moment to fail fast if setup was incomplete.
        thread::sleep(Duration::from_millis(250));
        if !runtime.is_running() {
            return Err(
                "o Notchtiva embutido terminou durante o arranque; verifica o WebView2 e tenta novamente"
                    .to_owned(),
            );
        }
        self.last_exit = None;
        self.runtime = Some(runtime);
        Ok(())
    }

    pub fn apply_config(&mut self, config: &Config) {
        if let Some(runtime) = &self.runtime {
            runtime.apply_settings(embedded_settings_from_config(config));
        }
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.last_exit = None;
        if let Some(mut runtime) = self.runtime.take() {
            runtime.stop();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use paperpc_config::{ActiveList, Config, ImageConfig, Theme, ThemeMode, WidgetOptionValue};

    use super::{
        embedded_settings_from_config, extension_requires_host, NotchtivaPlugin,
        NotchtivaRuntimeState,
    };

    #[test]
    fn maps_lua_options_to_embedded_host_settings() {
        let mut config = Config {
            schema_version: 1,
            theme: Theme {
                mode: ThemeMode::Dark,
            },
            image: ImageConfig::default(),
            wallpaper: paperpc_config::WallpaperConfig::default(),
            widgets: ActiveList {
                enabled: vec!["windows-no-bar-helper".to_owned()],
            },
            widget_options: Default::default(),
            plugins: ActiveList {
                enabled: vec!["notchtiva".to_owned()],
            },
        };
        config.widget_options.insert(
            "notchtiva".to_owned(),
            [
                ("scale_percent".to_owned(), WidgetOptionValue::Integer(120)),
                (
                    "alignment".to_owned(),
                    WidgetOptionValue::Text("left".to_owned()),
                ),
                ("offset_x".to_owned(), WidgetOptionValue::Integer(24)),
                ("offset_y".to_owned(), WidgetOptionValue::Integer(48)),
                (
                    "hidden_tabs".to_owned(),
                    WidgetOptionValue::Text("web, calls".to_owned()),
                ),
                (
                    "tab_order".to_owned(),
                    WidgetOptionValue::Text("music,transcribe".to_owned()),
                ),
                (
                    "bar_style".to_owned(),
                    WidgetOptionValue::Text("comet".to_owned()),
                ),
                (
                    "theme".to_owned(),
                    WidgetOptionValue::Text("obsidian".to_owned()),
                ),
            ]
            .into_iter()
            .collect(),
        );
        config.widget_options.insert(
            "windows-no-bar-helper".to_owned(),
            [
                ("side".to_owned(), WidgetOptionValue::Text("left".to_owned())),
                ("width".to_owned(), WidgetOptionValue::Integer(300)),
                ("height".to_owned(), WidgetOptionValue::Integer(500)),
                ("font_family".to_owned(), WidgetOptionValue::Text("Segoe UI".to_owned())),
                ("font_size".to_owned(), WidgetOptionValue::Integer(15)),
                ("require_fullscreen".to_owned(), WidgetOptionValue::Boolean(false)),
                ("edge_trigger_px".to_owned(), WidgetOptionValue::Integer(12)),
                (
                    "apps".to_owned(),
                    WidgetOptionValue::Text(
                        "trash=Lixeira=builtin:trash|calc=Calculadora=calc.exe|shot=Captura=builtin:last_screenshot"
                            .to_owned(),
                    ),
                ),
            ]
            .into_iter()
            .collect(),
        );
        assert!(extension_requires_host(&config));
        let settings = embedded_settings_from_config(&config);
        assert!(settings.notchtiva.enabled);
        assert!((settings.notchtiva.scale - 1.2).abs() < f64::EPSILON);
        assert_eq!(settings.notchtiva.alignment, "left");
        assert_eq!(settings.notchtiva.offset_x, 24);
        assert_eq!(settings.notchtiva.offset_y, 48);
        assert_eq!(settings.notchtiva.hidden_tabs, vec!["web", "calls"]);
        assert_eq!(settings.notchtiva.bar_style.as_deref(), Some("comet"));
        assert!(settings.nobar.enabled);
        assert_eq!(settings.nobar.side, "left");
        assert_eq!(settings.nobar.width, 300);
        assert_eq!(settings.nobar.height, 500);
        assert_eq!(settings.nobar.font_size, 15);
        assert!(!settings.nobar.require_fullscreen);
        assert_eq!(settings.nobar.edge_trigger_px, 12);
        assert_eq!(settings.nobar.apps.len(), 3);
        assert_eq!(settings.nobar.apps[0].builtin.as_deref(), Some("trash"));
        assert_eq!(settings.nobar.apps[1].target, "calc.exe");
        assert_eq!(
            settings.nobar.apps[2].builtin.as_deref(),
            Some("last_screenshot")
        );
    }

    #[test]
    fn starts_stopped_without_launching_anything() {
        let mut plugin = NotchtivaPlugin::new();
        let state = plugin.runtime_state().expect("estado deve ser consultável");
        assert!(
            matches!(
                state,
                NotchtivaRuntimeState::Stopped | NotchtivaRuntimeState::ExternalInstance
            ),
            "estado inesperado: {state:?}"
        );
    }

    #[test]
    #[ignore = "abre a janela WebView2 embutida do Notchtiva"]
    fn starts_and_stops_embedded_runtime() {
        let mut plugin = NotchtivaPlugin::new();
        plugin.stop().expect("paragem inicial");
        for _ in 0..2 {
            plugin.start().expect("deve arrancar embutido");
            assert_eq!(
                plugin.runtime_state().unwrap(),
                NotchtivaRuntimeState::Running
            );
            thread::sleep(Duration::from_millis(750));
            assert_eq!(
                plugin.runtime_state().unwrap(),
                NotchtivaRuntimeState::Running
            );
            plugin.stop().expect("deve parar");
            assert!(matches!(
                plugin.runtime_state().unwrap(),
                NotchtivaRuntimeState::Stopped | NotchtivaRuntimeState::ExternalInstance
            ));
        }
    }
}
