use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread;
use std::time::Duration;

use crate::app_settings::AppSettings;
use crate::extension_catalog::{CatalogEntry, PLUGINS, WIDGETS};
use crate::library::{self, LibraryReport};
use crate::plugin::{
    extension_requires_host, NotchtivaPlugin, NotchtivaRuntimeState, NOTCHTIVA_PLUGIN_ID,
    WINDOWS_NO_BAR_HELPER_ID,
};
use crate::repkg::{self, ConversionReport};
use crate::wallpaper::{WallpaperHost, WallpaperOptions, WallpaperStatus};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Stroke, Vec2, Visuals};
use paperpc_config::{
    store::{ConfigStore, ExtensionKind},
    ActiveList, Config, ImageConfig, ImageFit, Theme, ThemeMode, WallpaperConfig, WallpaperGpu,
    WallpaperPlacement, WallpaperQuality, WALLPAPER_EFFECTS,
};
use paperpc_platform_windows::window::monitors;
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

const OPEN_MENU_ID: &str = "paperpc-open";
const QUIT_MENU_ID: &str = "paperpc-quit";
const STATUS_MENU_ID: &str = "paperpc-wallpaper-status";
const PAUSE_MENU_ID: &str = "paperpc-wallpaper-pause";
const STOP_MENU_ID: &str = "paperpc-wallpaper-stop";

static UI_DARK: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy)]
enum TrayCommand {
    TogglePause,
    Stop,
}

struct TrayMenu {
    status: MenuItem,
    pause: MenuItem,
    stop: MenuItem,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Wallpapers,
    Widgets,
    Plugins,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatalogFilter {
    All,
    Active,
    Inactive,
}

impl CatalogFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::Active => "Ativos",
            Self::Inactive => "Inativos",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatalogScope {
    All,
    Widgets,
    Plugins,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UiIcon {
    Home,
    Wallpaper,
    Grid,
    Plugins,
    Settings,
    Search,
    Filter,
    List,
    GridLayout,
    Mods,
    Star,
    Version,
    Author,
    Scope,
    Users,
    Info,
    Trash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaterialPreset {
    Regular,
    Clear,
    Thick,
    Lens,
}

impl MaterialPreset {
    const ALL: [Self; 4] = [Self::Regular, Self::Clear, Self::Thick, Self::Lens];

    fn label(self) -> &'static str {
        match self {
            Self::Regular => "Regular",
            Self::Clear => "Clear",
            Self::Thick => "Thick",
            Self::Lens => "Lens",
        }
    }

    fn values(self) -> [f32; 18] {
        match self {
            Self::Regular => [
                0.20, 0.40, 0.55, 0.10, 0.22, 0.12, 0.35, 0.46, 0.68, 0.32, 0.22, 0.27, 0.42, 0.28,
                0.40, 0.35, 0.36, 0.68,
            ],
            Self::Clear => [
                0.08, 0.18, 0.24, 0.04, 0.08, 0.04, 0.20, 0.28, 0.42, 0.18, 0.10, 0.12, 0.20, 0.12,
                0.20, 0.20, 0.18, 0.55,
            ],
            Self::Thick => [
                0.32, 0.78, 0.76, 0.18, 0.44, 0.20, 0.42, 0.58, 0.88, 0.62, 0.52, 0.58, 0.72, 0.55,
                0.68, 0.52, 0.62, 0.76,
            ],
            Self::Lens => [
                0.82, 0.72, 0.92, 0.58, 0.12, 0.86, 0.56, 0.38, 0.94, 0.42, 0.26, 0.44, 0.72, 0.32,
                0.48, 0.32, 0.42, 0.82,
            ],
        }
    }
}

const MATERIAL_CONTROLS: [&str; 18] = [
    "Refração",
    "Profundidade",
    "Anel externo",
    "Dispersão",
    "Blur",
    "Ampliação",
    "Saturação",
    "Piso de luz",
    "Rim",
    "Largura do rim",
    "Borda escura",
    "Light spill",
    "Brilho interno",
    "Sombra interna",
    "Sombra",
    "Cor da sombra",
    "Tamanho da sombra",
    "Tamanho",
];

const MATERIAL_REFRACTION: usize = 0;
const MATERIAL_DEPTH: usize = 1;
const MATERIAL_DISPERSION: usize = 3;
const MATERIAL_MAGNIFICATION: usize = 5;
const MATERIAL_RIM: usize = 8;
const MATERIAL_RIM_WIDTH: usize = 9;
const MATERIAL_DARK_EDGE: usize = 10;
const MATERIAL_INNER_GLOW: usize = 12;
const MATERIAL_INNER_SHADE: usize = 13;
const MATERIAL_SHADOW: usize = 14;
const MATERIAL_SHADOW_SIZE: usize = 16;
const MATERIAL_SIZE: usize = 17;

struct LiquidMaterial {
    preset: MaterialPreset,
    controls: [f32; 18],
    tint: f32,
    lens_offset: Vec2,
}

impl Default for LiquidMaterial {
    fn default() -> Self {
        Self {
            preset: MaterialPreset::Regular,
            controls: MaterialPreset::Regular.values(),
            tint: 0.54,
            lens_offset: Vec2::ZERO,
        }
    }
}

impl LiquidMaterial {
    fn set_preset(&mut self, preset: MaterialPreset) {
        self.preset = preset;
        self.controls = preset.values();
    }
}

enum ConfigState {
    Missing,
    Ready(Config),
    Invalid(String),
}

struct SettingsApp {
    store: ConfigStore,
    settings_path: PathBuf,
    settings: AppSettings,
    reset_confirm: bool,
    hide_on_start: bool,
    state: ConfigState,
    page: Page,
    theme: ThemeMode,
    image_fit: ImageFit,
    material: LiquidMaterial,
    notchtiva: NotchtivaPlugin,
    wallpaper: WallpaperHost,
    wallpaper_status: WallpaperStatus,
    wallpaper_config: WallpaperConfig,
    wallpaper_path: String,
    repkg_input: String,
    repkg_report: Option<ConversionReport>,
    library_report: Option<LibraryReport>,
    library_job: Option<mpsc::Receiver<Result<LibraryReport, String>>>,
    search_query: String,
    catalog_filter: CatalogFilter,
    filter_open: bool,
    list_view: bool,
    details: Option<(ExtensionKind, &'static str)>,
    notice: Option<String>,
    tray: TrayIcon,
    tray_menu: TrayMenu,
    tray_command: Arc<Mutex<Option<TrayCommand>>>,
    quit_requested: Arc<AtomicBool>,
    menu_handler_installed: bool,
}

impl SettingsApp {
    fn new(
        store_path: PathBuf,
        settings_path: PathBuf,
        tray: TrayIcon,
        tray_menu: TrayMenu,
        hide_on_start: bool,
    ) -> Self {
        let mut wallpaper = WallpaperHost::new();
        let wallpaper_status = wallpaper.poll();
        let settings = AppSettings::load(&settings_path);
        if settings.auto_run {
            let _ = paperpc_platform_windows::system::set_autostart(true, settings.start_minimized);
        }
        let mut app = Self {
            store: ConfigStore::new(store_path),
            settings_path,
            settings,
            reset_confirm: false,
            hide_on_start,
            state: ConfigState::Missing,
            page: Page::Home,
            theme: ThemeMode::System,
            image_fit: ImageFit::Cover,
            material: LiquidMaterial::default(),
            notchtiva: NotchtivaPlugin::new(),
            wallpaper,
            wallpaper_status,
            wallpaper_config: WallpaperConfig::default(),
            wallpaper_path: String::new(),
            repkg_input: String::new(),
            repkg_report: None,
            library_report: None,
            library_job: None,
            search_query: String::new(),
            catalog_filter: CatalogFilter::All,
            filter_open: false,
            list_view: false,
            details: None,
            notice: None,
            tray,
            tray_menu,
            tray_command: Arc::new(Mutex::new(None)),
            quit_requested: Arc::new(AtomicBool::new(false)),
            menu_handler_installed: false,
        };
        app.reload();
        app.sync_embedded_host();
        app.start_configured_wallpaper();
        app
    }

    fn start_configured_wallpaper(&mut self) {
        if self.wallpaper_status.active() {
            return;
        }
        let Some(config) = self.current_config() else {
            return;
        };
        let Some(path) = config.wallpaper.path.as_ref() else {
            return;
        };
        if !std::path::Path::new(path).is_file() {
            return;
        }
        let options =
            WallpaperOptions::from_config(&config.wallpaper, self.settings.hardware_acceleration);
        if let Err(error) = self.wallpaper.start_with_options(&options) {
            self.notice = Some(format!("Wallpaper configurado não arrancou: {error}"));
        }
        self.wallpaper_status = self.wallpaper.poll();
    }

    fn reload(&mut self) {
        self.state = match self.store.current() {
            Ok(Some(config)) => {
                self.theme = config.theme.mode;
                self.image_fit = config.image.fit;
                self.wallpaper_config = config.wallpaper.clone();
                self.wallpaper_path = config.wallpaper.path.clone().unwrap_or_default();
                ConfigState::Ready(config)
            }
            Ok(None) => ConfigState::Missing,
            Err(error) => ConfigState::Invalid(error.to_string()),
        };
    }

    fn ui_dark(&self, ctx: &egui::Context) -> bool {
        match self.settings.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => ctx
                .system_theme()
                .map(|theme| theme == egui::Theme::Dark)
                .unwrap_or(true),
        }
    }

    fn tr(&self, pt: &'static str, en: &'static str) -> &'static str {
        if self.settings.is_english() {
            en
        } else {
            pt
        }
    }

    fn persist_settings(&mut self, before: &AppSettings) {
        if let Err(error) = self.settings.save(&self.settings_path) {
            self.notice = Some(format!("Definições: {error}"));
            self.settings = before.clone();
            return;
        }
        if before.auto_run != self.settings.auto_run
            || before.start_minimized != self.settings.start_minimized
        {
            if let Err(error) = paperpc_platform_windows::system::set_autostart(
                self.settings.auto_run,
                self.settings.start_minimized,
            ) {
                self.notice = Some(format!("Auto Run: {error}"));
                self.settings = before.clone();
                return;
            }
        }
        if before.device_changed(&self.settings) {
            self.notice = Some(
                self.tr(
                    "Definições guardadas; a aceleração de hardware aplica-se ao próximo wallpaper.",
                    "Settings saved; hardware acceleration applies to the next wallpaper.",
                )
                .to_owned(),
            );
        }
    }

    fn reset_all_settings(&mut self) {
        let _ = self.wallpaper.stop();
        self.wallpaper_status = self.wallpaper.poll();
        let _ = self.notchtiva.stop();
        let _ = paperpc_platform_windows::system::set_autostart(false, false);
        self.settings = AppSettings::default();
        let _ = self.settings.save(&self.settings_path);
        if let Err(error) = self.store.apply(&minimal_config()) {
            self.notice = Some(format!("Reset: {error}"));
            return;
        }
        self.reload();
        self.reset_confirm = false;
        self.notice = Some(
            self.tr(
                "Configurações repostas para os valores de fábrica.",
                "Settings reset to factory defaults.",
            )
            .to_owned(),
        );
    }

    fn sync_embedded_host(&mut self) {
        let Some(config) = self.current_config() else {
            if self.notchtiva.is_running() {
                let _ = self.notchtiva.stop();
            }
            return;
        };
        if extension_requires_host(&config) {
            if let Err(error) = self.notchtiva.start_with_config(&config) {
                self.notice = Some(format!("Host WebView2 embutido não arrancou: {error}"));
            }
        } else if self.notchtiva.is_running() {
            let _ = self.notchtiva.stop();
        }
        if self.notchtiva.is_running() {
            self.notchtiva.apply_config(&config);
        }
    }

    fn install_menu_handler(&mut self, ctx: &egui::Context) {
        if self.menu_handler_installed {
            return;
        }

        let context = ctx.clone();
        let quit_requested = Arc::clone(&self.quit_requested);
        let tray_command = Arc::clone(&self.tray_command);
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let id = event.id();
            if id.as_ref() == OPEN_MENU_ID {
                context.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                context.send_viewport_cmd(egui::ViewportCommand::Focus);
                context.request_repaint();
            } else if id.as_ref() == QUIT_MENU_ID {
                quit_requested.store(true, Ordering::Release);
                context.send_viewport_cmd(egui::ViewportCommand::Close);
                context.request_repaint();
            } else if id.as_ref() == PAUSE_MENU_ID || id.as_ref() == STOP_MENU_ID {
                let command = if id.as_ref() == PAUSE_MENU_ID {
                    TrayCommand::TogglePause
                } else {
                    TrayCommand::Stop
                };
                *tray_command
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(command);
                context.request_repaint();
            }
        }));
        let tray_context = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            let show = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if show {
                tray_context.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                tray_context.send_viewport_cmd(egui::ViewportCommand::Focus);
                tray_context.request_repaint();
            }
        }));
        self.menu_handler_installed = true;
    }

    fn drain_tray_commands(&mut self) {
        let command = self
            .tray_command
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        match command {
            Some(TrayCommand::TogglePause) => {
                if self.wallpaper_status.active() {
                    self.wallpaper.toggle_pause();
                }
            }
            Some(TrayCommand::Stop) => match self.wallpaper.stop() {
                Ok(()) => self.notice = Some("Wallpaper parado.".to_owned()),
                Err(error) => {
                    self.notice = Some(format!("Não foi possível parar o wallpaper: {error}"))
                }
            },
            None => {}
        }
    }

    fn sync_tray(&self, status: &WallpaperStatus) {
        let active = status.active();
        let label = wallpaper_status_label(status, self.settings.is_english());
        self.tray_menu
            .status
            .set_text(format!("Wallpaper: {label}"));
        self.tray_menu.pause.set_text(if status.paused {
            "Retomar wallpaper"
        } else {
            "Pausar wallpaper"
        });
        self.tray_menu.pause.set_enabled(active);
        self.tray_menu.stop.set_enabled(active);
        let _ = self.tray.set_tooltip(Some(format!("PaperPC — {label}")));
    }

    fn create_minimal_config(&mut self) {
        self.apply_config(minimal_config(), "Configuração mínima criada.");
    }

    fn save_settings(&mut self) {
        let Some(mut config) = self.current_config() else {
            return;
        };
        config.theme.mode = self.theme;
        config.image.fit = self.image_fit;
        self.apply_config(config, "Definições guardadas no estado activo.");
    }

    fn apply_config(&mut self, config: Config, success: &str) {
        match self.store.apply(&config) {
            Ok(()) => {
                self.reload();
                self.sync_embedded_host();
                self.notice = Some(success.to_owned());
            }
            Err(error) => self.notice = Some(format!("Não foi possível guardar: {error}")),
        }
    }

    fn change_extension(&mut self, kind: ExtensionKind, id: &str, enabled: bool) {
        let is_host_extension = (kind == ExtensionKind::Plugin && id == NOTCHTIVA_PLUGIN_ID)
            || (kind == ExtensionKind::Widget && id == WINDOWS_NO_BAR_HELPER_ID);
        if is_host_extension && enabled {
            let Some(mut next) = self.current_config() else {
                self.notice =
                    Some("Cria uma configuração ativa antes de ativar extensões.".to_owned());
                return;
            };
            match kind {
                ExtensionKind::Widget => {
                    if !next.widgets.contains(id) {
                        next.widgets.enabled.push(id.to_owned());
                    }
                }
                ExtensionKind::Plugin => {
                    if !next.plugins.contains(id) {
                        next.plugins.enabled.push(id.to_owned());
                    }
                }
            }
            if let Err(error) = self.notchtiva.start_with_config(&next) {
                self.notice = Some(format!("Não foi possível iniciar o host WebView2: {error}"));
                return;
            }
        }

        let result = if enabled {
            self.store.enable(kind, id)
        } else {
            self.store.disable(kind, id)
        };
        match result {
            Ok(_) => {
                self.reload();
                self.sync_embedded_host();
                self.notice = Some(format!(
                    "{} '{id}' {} na configuração.",
                    kind.label(),
                    if enabled { "activado" } else { "desactivado" }
                ));
            }
            Err(error) => {
                if is_host_extension && enabled {
                    self.sync_embedded_host();
                }
                self.notice = Some(error.to_string());
            }
        }
    }

    fn current_config(&self) -> Option<Config> {
        match &self.state {
            ConfigState::Ready(config) => Some(config.clone()),
            ConfigState::Missing | ConfigState::Invalid(_) => None,
        }
    }

    fn show_navigation(&mut self, ui: &mut egui::Ui) {
        let row_size = Vec2::new(ui.available_width(), 40.0);
        ui.allocate_ui_with_layout(row_size, Layout::left_to_right(Align::Center), |ui| {
            let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
            ui.painter().rect(
                logo_rect,
                CornerRadius::same(8),
                Color32::from_rgb(42, 42, 42),
                Stroke::new(1.0_f32, Color32::from_rgb(72, 72, 72)),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                logo_rect.center(),
                egui::Align2::CENTER_CENTER,
                "P",
                egui::FontId::proportional(22.0),
                Color32::from_rgb(246, 246, 246),
            );
            ui.add_space(10.0);
            ui.label(
                RichText::new("PaperPC").size(23.0).strong().color(
                    ui.visuals()
                        .override_text_color
                        .unwrap_or(Color32::from_rgb(244, 244, 244)),
                ),
            );
            let tabs = [
                (Page::Home, UiIcon::Home, self.tr("Início", "Home")),
                (
                    Page::Wallpapers,
                    UiIcon::Wallpaper,
                    self.tr("Wallpapers", "Wallpapers"),
                ),
                (Page::Widgets, UiIcon::Grid, "Widgets"),
                (Page::Plugins, UiIcon::Plugins, "Plugins"),
                (
                    Page::Settings,
                    UiIcon::Settings,
                    self.tr("Configuração", "Settings"),
                ),
            ];
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for &(page, icon, label) in tabs.iter().rev() {
                    let selected = self.page == page;
                    let width = if label.len() > 9 { 132.0 } else { 106.0 };
                    if painted_button(ui, icon, Some(label), width, 34.0, selected).clicked() {
                        self.page = page;
                    }
                }
            });
        });
    }

    fn show_app_settings(&mut self, ui: &mut egui::Ui) {
        let en = self.settings.is_english();
        ui.label(
            RichText::new(if en { "APPLICATION" } else { "APLICAÇÃO" })
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);
        let mut settings = self.settings.clone();
        let mut request_reset = false;
        let tint = self.material.tint;
        card_frame(tint).show(ui, |ui| {
            ui.label(
                RichText::new(if en {
                    "General settings"
                } else {
                    "Definições gerais"
                })
                .size(15.0)
                .strong(),
            );
            ui.add_space(8.0);
            ui.columns(2, |columns| {
                columns[0].checkbox(
                    &mut settings.auto_run,
                    if en {
                        "Auto Run (start with Windows)"
                    } else {
                        "Auto Run (iniciar com o Windows)"
                    },
                );
                columns[0].checkbox(
                    &mut settings.system_tray,
                    if en {
                        "System Tray (minimize to tray)"
                    } else {
                        "System Tray (minimizar para a bandeja)"
                    },
                );
                columns[0].checkbox(
                    &mut settings.start_minimized,
                    if en {
                        "Start Minimized"
                    } else {
                        "Iniciar minimizado"
                    },
                );
                columns[1].checkbox(
                    &mut settings.hardware_acceleration,
                    if en {
                        "Hardware Acceleration"
                    } else {
                        "Aceleração por hardware"
                    },
                );
                columns[1].checkbox(
                    &mut settings.auto_update,
                    if en {
                        "Auto Update (background check)"
                    } else {
                        "Auto Update (verificação em segundo plano)"
                    },
                );
                columns[1].label(
                    RichText::new(if en {
                        "Auto Update is stored; no update feed is configured yet."
                    } else {
                        "Auto Update fica guardado; ainda não há feed de atualizações configurado."
                    })
                    .size(10.5)
                    .color(Color32::from_rgb(145, 157, 175)),
                );
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(if en { "Language" } else { "Idioma" });
                egui::ComboBox::from_id_salt("app-language")
                    .selected_text(if settings.language == "en" {
                        "English"
                    } else {
                        "Português"
                    })
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.language,
                            "pt".to_owned(),
                            "Português",
                        );
                        ui.selectable_value(&mut settings.language, "en".to_owned(), "English");
                    });
                ui.add_space(16.0);
                ui.label(if en { "Theme" } else { "Tema" });
                egui::ComboBox::from_id_salt("app-theme")
                    .selected_text(app_theme_label(&settings.theme, en))
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.theme,
                            "system".to_owned(),
                            app_theme_label("system", en),
                        );
                        ui.selectable_value(
                            &mut settings.theme,
                            "light".to_owned(),
                            app_theme_label("light", en),
                        );
                        ui.selectable_value(
                            &mut settings.theme,
                            "dark".to_owned(),
                            app_theme_label("dark", en),
                        );
                    });
            });
            ui.add_space(10.0);
            if ui
                .button(if en {
                    "Reset Settings"
                } else {
                    "Reset Settings (repor tudo)"
                })
                .clicked()
            {
                request_reset = true;
            }
            if self.reset_confirm {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if en {
                        "Reset global settings and the active configuration? Wallpaper and plugins will be stopped."
                    } else {
                        "Repor as definições globais e a configuração ativa? O wallpaper e os plugins serão parados."
                    })
                    .color(Color32::from_rgb(255, 170, 150)),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(if en {
                                "Confirm reset"
                            } else {
                                "Confirmar reset"
                            })
                            .fill(Color32::from_rgb(170, 54, 54)),
                        )
                        .clicked()
                    {
                        request_reset = true;
                    }
                    if ui.button(if en { "Cancel" } else { "Cancelar" }).clicked() {
                        self.reset_confirm = false;
                    }
                });
            }
        });
        if settings != self.settings {
            let before = self.settings.clone();
            if settings.theme != self.settings.theme {
                self.theme = match settings.theme.as_str() {
                    "light" => ThemeMode::Light,
                    "dark" => ThemeMode::Dark,
                    _ => ThemeMode::System,
                };
            }
            self.settings = settings;
            self.persist_settings(&before);
        }
        if request_reset {
            if self.reset_confirm {
                self.reset_all_settings();
            } else {
                self.reset_confirm = true;
            }
        }
        ui.add_space(16.0);
    }

    fn show_wallpaper_controls(&mut self, ui: &mut egui::Ui) {
        let en = self.settings.is_english();
        ui.label(
            RichText::new("WALLPAPER")
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);
        let status = self.wallpaper_status.clone();
        let active = status.active();
        let monitor_count = monitors().map(|list| list.len()).unwrap_or(1);
        let tint = self.material.tint;
        let mut wp = self.wallpaper_config.clone();
        let mut path = self.wallpaper_path.clone();
        let mut action: Option<&'static str> = None;
        card_frame(tint).show(ui, |ui| {
            ui.label(
                RichText::new(if en {
                    "Wallpaper per monitor (image or MP4)"
                } else {
                    "Wallpaper por monitor (imagem ou MP4)"
                })
                .size(15.0)
                .strong(),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{}: {}",
                    if en { "Status" } else { "Estado" },
                    wallpaper_status_label(&status, en)
                ))
                .color(Color32::from_rgb(163, 181, 203)),
            );
            ui.add_space(8.0);
            ui.add_enabled_ui(!active, |ui| {
                ui.horizontal(|ui| {
                    ui.label(if en { "File:" } else { "Ficheiro:" });
                    ui.add(
                        egui::TextEdit::singleline(&mut path)
                            .hint_text("C:\\caminho\\wallpaper.bmp, .png, .jpg ou .mp4")
                            .desired_width(f32::INFINITY),
                    );
                });
                ui.columns(2, |columns| {
                    columns[0].label(if en { "Display" } else { "Display (monitor)" });
                    egui::ComboBox::from_id_salt("wp-display")
                        .selected_text(display_label(&wp.display, monitor_count, en))
                        .width(columns[0].available_width())
                        .show_ui(&mut columns[0], |ui| {
                            ui.selectable_value(
                                &mut wp.display,
                                "all".to_owned(),
                                if en {
                                    format!("All displays ({monitor_count})")
                                } else {
                                    format!("Todos os ecrãs ({monitor_count})")
                                },
                            );
                            for index in 1..=monitor_count {
                                ui.selectable_value(
                                    &mut wp.display,
                                    index.to_string(),
                                    if en {
                                        format!("Display {index}")
                                    } else {
                                        format!("Ecrã {index}")
                                    },
                                );
                            }
                        });
                    columns[1].label(if en { "Placement" } else { "Placement (posição)" });
                    egui::ComboBox::from_id_salt("wp-placement")
                        .selected_text(placement_label(wp.placement, en))
                        .width(columns[1].available_width())
                        .show_ui(&mut columns[1], |ui| {
                            for placement in [
                                WallpaperPlacement::Fill,
                                WallpaperPlacement::Fit,
                                WallpaperPlacement::Stretch,
                                WallpaperPlacement::Center,
                                WallpaperPlacement::Span,
                            ] {
                                ui.selectable_value(
                                    &mut wp.placement,
                                    placement,
                                    placement_label(placement, en),
                                );
                            }
                        });
                });
                ui.add_space(4.0);
                ui.columns(3, |columns| {
                    columns[0].label("FPS");
                    egui::ComboBox::from_id_salt("wp-fps")
                        .selected_text(fps_label(wp.fps, en))
                        .width(columns[0].available_width())
                        .show_ui(&mut columns[0], |ui| {
                            for fps in [30u32, 60, 120, 0] {
                                ui.selectable_value(&mut wp.fps, fps, fps_label(fps, en));
                            }
                        });
                    columns[1].label(if en { "Quality" } else { "Qualidade" });
                    egui::ComboBox::from_id_salt("wp-quality")
                        .selected_text(quality_label(wp.quality, en))
                        .width(columns[1].available_width())
                        .show_ui(&mut columns[1], |ui| {
                            for quality in [
                                WallpaperQuality::Optimized,
                                WallpaperQuality::High,
                                WallpaperQuality::Low,
                            ] {
                                ui.selectable_value(
                                    &mut wp.quality,
                                    quality,
                                    quality_label(quality, en),
                                );
                            }
                        });
                    columns[2].label("GPU");
                    egui::ComboBox::from_id_salt("wp-gpu")
                        .selected_text(gpu_label(wp.gpu, en))
                        .width(columns[2].available_width())
                        .show_ui(&mut columns[2], |ui| {
                            for gpu in [
                                WallpaperGpu::Auto,
                                WallpaperGpu::Integrated,
                                WallpaperGpu::Dedicated,
                            ] {
                                ui.selectable_value(&mut wp.gpu, gpu, gpu_label(gpu, en));
                            }
                        });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut wp.sound,
                        if en {
                            "Sound (video audio)"
                        } else {
                            "Som (áudio de vídeo)"
                        },
                    );
                    ui.add_enabled(
                        wp.sound,
                        egui::Slider::new(&mut wp.volume, 0..=100).text("Volume"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label(if en { "Shader effect" } else { "Efeito shader WGSL" });
                    egui::ComboBox::from_id_salt("wp-effect")
                        .selected_text(effect_label(&wp.effect, en))
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for effect in WALLPAPER_EFFECTS {
                                ui.selectable_value(
                                    &mut wp.effect,
                                    (*effect).to_owned(),
                                    effect_label(effect, en),
                                );
                            }
                        });
                    ui.label(
                        RichText::new(if en {
                            "20 built-in variations"
                        } else {
                            "20 variações próprias"
                        })
                        .size(10.5)
                        .color(Color32::from_rgb(145, 157, 175)),
                    );
                });
                ui.label(
                    RichText::new(if en {
                        "Suggested sites: moewalls.com · motionbgs.com · desktophut.com"
                    } else {
                        "Sites sugeridos: moewalls.com · motionbgs.com · desktophut.com"
                    })
                    .size(10.5)
                    .color(Color32::from_rgb(145, 157, 175)),
                );
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let can_start = !path.trim().is_empty();
                if ui
                    .add_enabled(
                        can_start,
                        egui::Button::new("Set wallpaper").fill(Color32::from_rgb(54, 117, 201)),
                    )
                    .clicked()
                {
                    action = Some("set");
                }
                if ui
                    .add_enabled(
                        active && !path.trim().is_empty(),
                        egui::Button::new("Remove"),
                    )
                    .clicked()
                {
                    action = Some("remove");
                }
                if ui
                    .add_enabled(
                        active,
                        egui::Button::new(if status.paused {
                            if en { "Resume" } else { "Retomar" }
                        } else if en {
                            "Pause"
                        } else {
                            "Pausar"
                        }),
                    )
                    .clicked()
                {
                    action = Some("pause");
                }
                if ui
                    .add_enabled(active, egui::Button::new("Stop"))
                    .clicked()
                {
                    action = Some("stop");
                }
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(
                RichText::new("Traduzir pacote (.pkg/.tex) ou pasta de wallpapers com RePKG externo")
                    .strong()
                    .color(Color32::from_rgb(190, 210, 235)),
            );
            ui.horizontal(|ui| {
                ui.label("Pacote ou pasta:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.repkg_input)
                        .hint_text("C:\\caminho\\scene.pkg ou C:\\caminho\\wallpapers")
                        .desired_width(f32::INFINITY),
                );
            });
            let can_convert =
                !self.repkg_input.trim().is_empty() && self.library_job.is_none();
            if ui
                .add_enabled(
                    can_convert,
                    egui::Button::new("Converter/analisar com RePKG"),
                )
                .clicked()
            {
                let input = PathBuf::from(self.repkg_input.trim());
                if input.is_dir() {
                    match repkg::default_library_output_root() {
                        Ok(output) => {
                            let (sender, receiver) = mpsc::channel();
                            thread::spawn(move || {
                                let _ =
                                    sender.send(library::convert_library(&input, &output, false));
                            });
                            self.library_job = Some(receiver);
                            self.notice = Some(
                                "Conversão/análise em lote iniciada em segundo plano…".to_owned(),
                            );
                        }
                        Err(error) => {
                            self.notice = Some(format!("Biblioteca: {error}"));
                            self.library_report = None;
                        }
                    }
                } else {
                    let result = repkg::default_output_dir(&input).and_then(|output| {
                        let is_scene_pkg = input
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.eq_ignore_ascii_case("scene.pkg"));
                        if let Some(parent) = input
                            .parent()
                            .filter(|dir| is_scene_pkg && dir.join("project.json").is_file())
                        {
                            library::convert_project(parent, &output, false).and_then(|analysis| {
                                if let Some(error) = analysis.conversion.error {
                                    return Err(error);
                                }
                                let conversion = analysis.conversion;
                                Ok((
                                    analysis.render_support,
                                    analysis.notes,
                                    ConversionReport {
                                        output_dir: conversion.output_dir,
                                        images: conversion.images,
                                        gifs: conversion.gifs,
                                        videos: conversion.videos,
                                        other_files: conversion.other_files,
                                        log_tail: String::new(),
                                    },
                                ))
                            })
                        } else {
                            repkg::convert(&input, &output).map(|report| {
                                (String::new(), Vec::new(), report)
                            })
                        }
                    });
                    match result {
                        Ok((support, notes, report)) => {
                            let mut message = format!("RePKG: {}", report.summary());
                            if !support.is_empty() {
                                message.push_str(&format!(" | {support}"));
                            }
                            if let Some(note) = notes.first() {
                                message.push_str(&format!(" | {note}"));
                            }
                            self.notice = Some(message);
                            self.repkg_report = Some(report);
                            self.library_report = None;
                        }
                        Err(error) => {
                            self.notice = Some(format!("RePKG: {error}"));
                            self.repkg_report = None;
                        }
                    }
                }
            }
            if self.library_job.is_some() {
                ui.small("Conversão/análise em lote em curso; podes continuar a usar a UI.");
            }
            let library_view = self.library_report.as_ref().map(|report| {
                let entries = report
                    .wallpapers
                    .iter()
                    .take(16)
                    .map(|wallpaper| {
                        (
                            wallpaper
                                .title
                                .clone()
                                .unwrap_or_else(|| wallpaper.folder_name.clone()),
                            wallpaper.project_type.clone(),
                            wallpaper.render_support.clone(),
                            wallpaper.conversion.recommended_image.clone(),
                        )
                    })
                    .collect::<Vec<_>>();
                (report.summary(), report.output_root.clone(), entries)
            });
            if let Some((summary, output_root, entries)) = library_view {
                ui.label(format!("Saída da biblioteca: {}", output_root.display()));
                ui.label(summary);
                ui.label(format!(
                    "Relatório: {}",
                    output_root.join("paperpc-library.json").display()
                ));
                for (title, kind, support, recommended) in entries {
                    ui.horizontal(|ui| {
                        ui.label(format!("{title} [{kind} | {support}]"));
                        if let Some(image) = recommended {
                            if ui.small_button("Usar imagem").clicked() {
                                path = image.display().to_string();
                                self.notice = Some(format!(
                                    "Wallpaper definido para {}",
                                    image.display()
                                ));
                            }
                        }
                    });
                }
                if self.library_report.as_ref().is_some_and(|report| report.total > 16) {
                    ui.small("Lista limitada a 16 entradas; consulta paperpc-library.json para todas.");
                }
            }
            if let Some(report) = self.repkg_report.clone() {
                ui.label(format!("Saída: {}", report.output_dir.display()));
                ui.label(report.summary());
                if report.images.is_empty() {
                    ui.small("Nenhuma imagem estática PNG/BMP/JPG extraída.");
                }
                for image in report.images.iter().take(8) {
                    let label = image
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("imagem");
                    if ui
                        .small_button(format!("Usar {label} como wallpaper"))
                        .clicked()
                    {
                        path = image.display().to_string();
                        self.notice = Some(format!(
                            "Wallpaper definido para {}",
                            image.display()
                        ));
                    }
                }
                for video in report.videos.iter().take(8) {
                    let label = video
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("vídeo");
                    if ui
                        .small_button(format!("Usar {label} como wallpaper"))
                        .clicked()
                    {
                        path = video.display().to_string();
                        self.notice = Some(format!(
                            "Wallpaper definido para {}",
                            video.display()
                        ));
                    }
                }
                if !report.gifs.is_empty() {
                    ui.small("GIFs foram extraídos para a pasta de saída, mas ainda não são reproduzidos.");
                }
            }
            ui.add_space(4.0);
            ui.small(
                "Aceita BMP, PNG, JPEG e vídeo MP4; o overlay pode cobrir os ícones e não altera o wallpaper do Windows. \
                 Pausar é uma preferência manual separada de fullscreen/energia.",
            );
            ui.small(
                "RePKG é uma CLI externa local (MIT) que interpreta .pkg/.tex por engenharia reversa independente; \
                 não é distribuída pelo PaperPC e não executa shaders .dxs nem cenas animadas.",
            );
        });
        self.wallpaper_config = wp;
        self.wallpaper_path = path;
        match action {
            Some("set") => {
                let trimmed = self.wallpaper_path.trim().to_owned();
                self.wallpaper_config.path = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
                if self.wallpaper_status.active() {
                    let _ = self.wallpaper.stop();
                }
                let next_config = self.wallpaper_config.clone();
                if let Some(mut config) = self.current_config() {
                    config.wallpaper = next_config.clone();
                    config.theme.mode = self.theme;
                    config.image.fit = self.image_fit;
                    if let Err(error) = self.store.apply(&config) {
                        self.notice = Some(format!("Wallpaper: {error}"));
                    } else {
                        self.reload();
                    }
                }
                let options = WallpaperOptions::from_config(
                    &next_config,
                    self.settings.hardware_acceleration,
                );
                match self.wallpaper.start_with_options(&options) {
                    Ok(()) => {
                        if self.notice.is_none() {
                            self.notice = Some("Wallpaper definido e iniciado.".to_owned());
                        }
                    }
                    Err(error) => {
                        self.notice =
                            Some(format!("Não foi possível iniciar o wallpaper: {error}"));
                    }
                }
                self.wallpaper_status = self.wallpaper.poll();
            }
            Some("remove") => {
                if let Err(error) = self.wallpaper.stop() {
                    self.notice = Some(format!("Não foi possível parar o wallpaper: {error}"));
                } else {
                    self.notice = Some("Wallpaper removido.".to_owned());
                }
                self.wallpaper_config.path = None;
                self.wallpaper_path.clear();
                if let Some(mut config) = self.current_config() {
                    config.wallpaper = self.wallpaper_config.clone();
                    config.theme.mode = self.theme;
                    config.image.fit = self.image_fit;
                    if let Err(error) = self.store.apply(&config) {
                        self.notice = Some(format!("Wallpaper: {error}"));
                    } else {
                        self.reload();
                    }
                }
                self.wallpaper_status = self.wallpaper.poll();
            }
            Some("pause") => {
                self.wallpaper.toggle_pause();
                self.wallpaper_status = self.wallpaper.poll();
            }
            Some("stop") => {
                self.notice = match self.wallpaper.stop() {
                    Ok(()) => Some("Wallpaper parado.".to_owned()),
                    Err(error) => Some(format!("Não foi possível parar o wallpaper: {error}")),
                };
                self.wallpaper_status = self.wallpaper.poll();
            }
            _ => {}
        }
        ui.add_space(14.0);
    }

    fn show_wallpapers(&mut self, ui: &mut egui::Ui) {
        let en = self.settings.is_english();
        let status = self.wallpaper_status.clone();
        page_heading(
            ui,
            if en {
                "DESKTOP"
            } else {
                "AMBIENTE DE TRABALHO"
            },
            "Wallpapers",
            if en {
                "Images, MP4 video, WGSL effects and display options."
            } else {
                "Imagens, vídeo MP4, efeitos WGSL e opções de monitor."
            },
            if status.active() {
                if status.paused {
                    if en {
                        "PAUSED"
                    } else {
                        "PAUSADO"
                    }
                } else if en {
                    "ACTIVE"
                } else {
                    "ATIVO"
                }
            } else if en {
                "STOPPED"
            } else {
                "PARADO"
            },
        );
        ui.add_space(20.0);
        self.show_wallpaper_controls(ui);
    }

    fn show_settings(&mut self, ui: &mut egui::Ui) {
        page_heading(
            ui,
            "PERSONALIZAÇÃO",
            "Configuração",
            "Controla o aspecto e o comportamento da configuração activa.",
            match &self.state {
                ConfigState::Ready(_) => "ESTADO ACTIVO",
                ConfigState::Missing => "INICIALIZAÇÃO",
                ConfigState::Invalid(_) => "ESTADO INVÁLIDO",
            },
        );
        ui.add_space(20.0);
        self.show_app_settings(ui);

        match &self.state {
            ConfigState::Missing => {
                card_frame(self.material.tint).show(ui, |ui| {
                    ui.label(
                        RichText::new("O teu espaço ainda está vazio")
                            .size(21.0)
                            .strong(),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        "Cria um estado inicial seguro para começares a definir as opções. "
                            .to_owned()
                            + "Widgets e plugins permanecem desactivados.",
                    );
                    ui.add_space(18.0);
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Criar configuração mínima").strong())
                                .fill(Color32::from_rgb(54, 117, 201)),
                        )
                        .clicked()
                    {
                        self.create_minimal_config();
                    }
                });
                ui.add_space(12.0);
                ui.columns(2, |columns| {
                    card_frame(self.material.tint).show(&mut columns[0], |ui| {
                        ui.label(RichText::new("Seguro por omissão").strong());
                        ui.add_space(5.0);
                        ui.label("A configuração inicial não activa widgets nem plugins.");
                    });
                    card_frame(self.material.tint).show(&mut columns[1], |ui| {
                        ui.label(RichText::new("Estado separado").strong());
                        ui.add_space(5.0);
                        ui.label("A interface não altera o ficheiro Lua original.");
                    });
                });
                return;
            }
            ConfigState::Invalid(error) => {
                let error = error.clone();
                card_frame(self.material.tint).show(ui, |ui| {
                    ui.label(
                        RichText::new("Não foi possível carregar a configuração")
                            .size(19.0)
                            .strong()
                            .color(Color32::from_rgb(255, 151, 156)),
                    );
                    ui.add_space(8.0);
                    ui.label(error);
                    ui.add_space(8.0);
                    ui.label("O estado inválido será preservado; não será substituído.");
                    ui.add_space(12.0);
                    if ui.button("Tentar novamente").clicked() {
                        self.reload();
                    }
                });
                return;
            }
            ConfigState::Ready(_) => {}
        }

        ui.label(
            RichText::new("APARÊNCIA")
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);
        ui.columns(2, |columns| {
            card_frame(self.material.tint).show(&mut columns[0], |ui| {
                ui.label(RichText::new("Tema global").size(15.0).strong());
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Idioma e tema são configurados em Definições gerais acima.")
                        .color(Color32::from_rgb(163, 181, 203)),
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new(app_theme_label(
                        &self.settings.theme,
                        self.settings.is_english(),
                    ))
                    .size(16.0)
                    .strong(),
                );
            });
            card_frame(self.material.tint).show(&mut columns[1], |ui| {
                ui.label(RichText::new("Ajuste da imagem").size(15.0).strong());
                ui.add_space(4.0);
                ui.label(RichText::new("Enquadramento").color(Color32::from_rgb(163, 181, 203)));
                ui.add_space(12.0);
                egui::ComboBox::from_id_salt("image-fit")
                    .selected_text(image_fit_label(self.image_fit))
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.image_fit,
                            ImageFit::Cover,
                            "Preencher (cover)",
                        );
                        ui.selectable_value(
                            &mut self.image_fit,
                            ImageFit::Contain,
                            "Conter (contain)",
                        );
                    });
            });
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new("As alterações são guardadas no estado activo, não no ficheiro Lua.")
                .size(12.0)
                .color(Color32::from_rgb(151, 172, 197)),
        );
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new("Guardar alterações").strong())
                        .fill(Color32::from_rgb(54, 117, 201)),
                )
                .clicked()
            {
                self.save_settings();
            }
            if ui.button("Repor valores guardados").clicked() {
                self.reload();
                self.notice = Some("Estado activo recarregado.".to_owned());
            }
        });
        ui.add_space(22.0);
        ui.separator();
        ui.add_space(12.0);
        self.show_material_lab(ui);
    }

    fn catalog_items(&self, scope: CatalogScope) -> Vec<(ExtensionKind, CatalogEntry)> {
        let mut items = Vec::new();
        if matches!(scope, CatalogScope::All | CatalogScope::Widgets) {
            items.extend(WIDGETS.iter().map(|entry| (ExtensionKind::Widget, *entry)));
        }
        if matches!(scope, CatalogScope::All | CatalogScope::Plugins) {
            items.extend(PLUGINS.iter().map(|entry| (ExtensionKind::Plugin, *entry)));
        }
        items
    }

    fn catalog_enabled(&self, kind: ExtensionKind, id: &str) -> Option<bool> {
        self.current_config().map(|config| match kind {
            ExtensionKind::Widget => config.widgets.contains(id),
            ExtensionKind::Plugin => config.plugins.contains(id),
        })
    }

    fn catalog_matches(&self, entry: &CatalogEntry, enabled: Option<bool>) -> bool {
        let query = self.search_query.trim().to_lowercase();
        if !query.is_empty() {
            let haystack = format!(
                "{} {} {} {}",
                entry.name, entry.id, entry.summary, entry.requirements
            )
            .to_lowercase();
            if !haystack.contains(&query) {
                return false;
            }
        }
        match self.catalog_filter {
            CatalogFilter::All => true,
            CatalogFilter::Active => enabled == Some(true),
            CatalogFilter::Inactive => enabled == Some(false),
        }
    }

    fn catalog_toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let button_size = 34.0_f32;
            let search_width = (ui.available_width() - button_size * 2.0 - 14.0).max(140.0);
            let (search_rect, _) =
                ui.allocate_exact_size(Vec2::new(search_width, 32.0), egui::Sense::hover());
            ui.painter().rect(
                search_rect,
                CornerRadius::same(6),
                Color32::from_rgb(24, 24, 24),
                Stroke::new(1.0_f32, Color32::from_rgb(52, 52, 52)),
                egui::StrokeKind::Inside,
            );
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(search_rect.left() + 17.0, search_rect.center().y),
                Vec2::splat(15.0),
            );
            paint_ui_icon(
                ui.painter(),
                icon_rect,
                UiIcon::Search,
                Color32::from_rgb(150, 153, 160),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(search_rect.shrink2(Vec2::new(29.0, 4.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            child.add(
                egui::TextEdit::singleline(&mut self.search_query)
                    .frame(false)
                    .hint_text("Pesquisar itens…")
                    .desired_width(f32::INFINITY),
            );
            let filter_button = painted_button(
                ui,
                UiIcon::Filter,
                None,
                button_size,
                32.0,
                self.catalog_filter != CatalogFilter::All,
            );
            if filter_button.clicked() {
                self.filter_open = !self.filter_open;
            }
            if self.filter_open {
                let popup_pos =
                    egui::pos2(filter_button.rect.left(), filter_button.rect.bottom() + 4.0);
                egui::Area::new(egui::Id::new("paperpc-filter-popup"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(popup_pos)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(28, 28, 28))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(62, 62, 62)))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.set_min_width(132.0);
                                for filter in [
                                    CatalogFilter::All,
                                    CatalogFilter::Active,
                                    CatalogFilter::Inactive,
                                ] {
                                    if ui
                                        .selectable_label(
                                            self.catalog_filter == filter,
                                            filter.label(),
                                        )
                                        .clicked()
                                    {
                                        self.catalog_filter = filter;
                                        self.filter_open = false;
                                    }
                                }
                            });
                    });
            }
            let layout_icon = if self.list_view {
                UiIcon::List
            } else {
                UiIcon::GridLayout
            };
            if painted_button(ui, layout_icon, None, button_size, 32.0, false).clicked() {
                self.list_view = !self.list_view;
            }
        });
    }

    fn show_active_card(&mut self, ui: &mut egui::Ui, kind: ExtensionKind, entry: CatalogEntry) {
        let enabled = self.catalog_enabled(kind, entry.id).unwrap_or(false);
        card_frame(0.0).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if self.list_view {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(entry.name).size(14.0).strong());
                        ui.label(
                            RichText::new(truncate_with_ellipsis(entry.summary, 84))
                                .size(11.0)
                                .color(Color32::from_rgb(160, 164, 172)),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut on = enabled;
                        if toggle_switch(ui, &mut on).clicked() {
                            self.change_extension(kind, entry.id, !enabled);
                        }
                        if action_button(ui, UiIcon::Trash, "Remover").clicked() {
                            self.change_extension(kind, entry.id, false);
                        }
                        if action_button(ui, UiIcon::Info, "Detalhes").clicked() {
                            self.details = Some((kind, entry.id));
                        }
                    });
                });
                return;
            }
            ui.label(RichText::new(entry.name).size(15.0).strong());
            ui.add_space(3.0);
            ui.label(
                RichText::new(truncate_with_ellipsis(entry.summary, 118))
                    .size(12.0)
                    .color(Color32::from_rgb(160, 164, 172)),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if action_button(ui, UiIcon::Info, "Detalhes").clicked() {
                    self.details = Some((kind, entry.id));
                }
                if action_button(ui, UiIcon::Trash, "Remover").clicked() {
                    self.change_extension(kind, entry.id, false);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut on = enabled;
                    if toggle_switch(ui, &mut on).clicked() {
                        self.change_extension(kind, entry.id, !enabled);
                    }
                });
            });
        });
    }

    fn show_featured_card(&mut self, ui: &mut egui::Ui, kind: ExtensionKind, entry: CatalogEntry) {
        let (version, author, scope) = catalog_metadata(kind, &entry);
        let users = catalog_users(entry.id);
        card_frame(0.0).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if self.list_view {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(entry.name).size(14.0).strong());
                        ui.horizontal(|ui| {
                            metadata_item(ui, UiIcon::Version, version);
                            ui.label(
                                RichText::new("|")
                                    .size(10.0)
                                    .color(Color32::from_rgb(90, 90, 90)),
                            );
                            metadata_item(ui, UiIcon::Author, author);
                            ui.label(
                                RichText::new("|")
                                    .size(10.0)
                                    .color(Color32::from_rgb(90, 90, 90)),
                            );
                            metadata_item(ui, UiIcon::Scope, &truncate_with_ellipsis(&scope, 22));
                        });
                        ui.label(
                            RichText::new(truncate_with_ellipsis(entry.summary, 74))
                                .size(11.0)
                                .color(Color32::from_rgb(160, 164, 172)),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        rating_stars(ui);
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                            paint_ui_icon(
                                ui.painter(),
                                rect,
                                UiIcon::Users,
                                Color32::from_rgb(145, 149, 158),
                            );
                            ui.label(
                                RichText::new(format!("{users} utilizadores"))
                                    .size(10.0)
                                    .color(Color32::from_rgb(145, 149, 158)),
                            );
                        });
                        if action_button(ui, UiIcon::Info, "Detalhes").clicked() {
                            self.details = Some((kind, entry.id));
                        }
                    });
                });
                return;
            }
            ui.label(RichText::new(entry.name).size(15.0).strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                metadata_item(ui, UiIcon::Version, version);
                ui.label(
                    RichText::new("|")
                        .size(10.0)
                        .color(Color32::from_rgb(90, 90, 90)),
                );
                metadata_item(ui, UiIcon::Author, author);
                ui.label(
                    RichText::new("|")
                        .size(10.0)
                        .color(Color32::from_rgb(90, 90, 90)),
                );
                metadata_item(ui, UiIcon::Scope, &truncate_with_ellipsis(&scope, 24));
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(truncate_with_ellipsis(entry.summary, 118))
                    .size(12.0)
                    .color(Color32::from_rgb(160, 164, 172)),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if action_button(ui, UiIcon::Info, "Detalhes").clicked() {
                    self.details = Some((kind, entry.id));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    rating_stars(ui);
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                        paint_ui_icon(
                            ui.painter(),
                            rect,
                            UiIcon::Users,
                            Color32::from_rgb(145, 149, 158),
                        );
                        ui.label(
                            RichText::new(format!("{users} utilizadores"))
                                .size(10.0)
                                .color(Color32::from_rgb(145, 149, 158)),
                        );
                    });
                });
            });
        });
    }

    fn show_mods_sections(&mut self, ui: &mut egui::Ui, scope: CatalogScope) {
        let entries = self.catalog_items(scope);
        let config = self.current_config();
        let enabled_for = |kind: ExtensionKind, id: &str| -> Option<bool> {
            config.as_ref().map(|config| match kind {
                ExtensionKind::Widget => config.widgets.contains(id),
                ExtensionKind::Plugin => config.plugins.contains(id),
            })
        };
        let active: Vec<(ExtensionKind, CatalogEntry)> = entries
            .iter()
            .copied()
            .filter(|(kind, entry)| {
                enabled_for(*kind, entry.id) == Some(true)
                    && self.catalog_matches(entry, Some(true))
            })
            .collect();
        let catalog: Vec<(ExtensionKind, CatalogEntry)> = entries
            .iter()
            .copied()
            .filter(|(kind, entry)| self.catalog_matches(entry, enabled_for(*kind, entry.id)))
            .collect();

        if config.is_none() {
            catalog_notice(
                ui,
                "Sem configuração ativa: podes consultar o catálogo, mas ativar itens exige criar uma configuração na página Configuração.",
            );
        }

        section_title(ui, UiIcon::Mods, "Itens ativos / instalados");
        ui.add_space(8.0);
        self.catalog_toolbar(ui);
        ui.add_space(10.0);
        if active.is_empty() {
            egui::Frame::new()
                .fill(Color32::from_rgb(25, 25, 25))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(45, 45, 45)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(14.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Nenhum item ativo corresponde à pesquisa/filtro.")
                            .size(12.0)
                            .color(Color32::from_rgb(150, 154, 162)),
                    );
                });
        } else if self.list_view {
            for (kind, entry) in &active {
                self.show_active_card(ui, *kind, *entry);
                ui.add_space(6.0);
            }
        } else {
            ui.columns(2, |columns| {
                for (index, (kind, entry)) in active.iter().enumerate() {
                    self.show_active_card(&mut columns[index % 2], *kind, *entry);
                    columns[index % 2].add_space(8.0);
                }
            });
        }

        ui.add_space(20.0);
        section_title(ui, UiIcon::Star, "Itens em destaque / catálogo");
        ui.add_space(10.0);
        if catalog.is_empty() {
            egui::Frame::new()
                .fill(Color32::from_rgb(25, 25, 25))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(45, 45, 45)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(14.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Nenhum item do catálogo corresponde à pesquisa/filtro.")
                            .size(12.0)
                            .color(Color32::from_rgb(150, 154, 162)),
                    );
                });
        } else if self.list_view {
            for (kind, entry) in &catalog {
                self.show_featured_card(ui, *kind, *entry);
                ui.add_space(6.0);
            }
        } else {
            ui.columns(2, |columns| {
                for (index, (kind, entry)) in catalog.iter().enumerate() {
                    self.show_featured_card(&mut columns[index % 2], *kind, *entry);
                    columns[index % 2].add_space(8.0);
                }
            });
        }
    }

    fn show_widgets(&mut self, ui: &mut egui::Ui) {
        self.show_mods_sections(ui, CatalogScope::Widgets);
    }

    fn show_plugins(&mut self, ui: &mut egui::Ui) {
        self.show_mods_sections(ui, CatalogScope::Plugins);
    }

    fn show_home(&mut self, ui: &mut egui::Ui) {
        self.show_mods_sections(ui, CatalogScope::All);
    }

    fn show_details_modal(&mut self, ctx: &egui::Context) {
        let Some((kind, id)) = self.details else {
            return;
        };
        let entry = match kind {
            ExtensionKind::Widget => WIDGETS.iter().find(|entry| entry.id == id),
            ExtensionKind::Plugin => PLUGINS.iter().find(|entry| entry.id == id),
        };
        let Some(entry) = entry.copied() else {
            self.details = None;
            return;
        };
        let enabled = self.catalog_enabled(kind, entry.id);
        let notchtiva_runtime = (kind == ExtensionKind::Plugin && entry.id == NOTCHTIVA_PLUGIN_ID)
            .then(|| self.notchtiva.runtime_state());
        let mut open = true;
        let mut close_requested = false;
        egui::Window::new(format!("Detalhes · {}", entry.name))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(kind.label().to_uppercase())
                        .size(9.0)
                        .strong()
                        .color(Color32::from_rgb(94, 160, 245)),
                );
                ui.add_space(3.0);
                ui.label(RichText::new(entry.summary).size(13.0));
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(RichText::new("Requisitos / escopo").strong());
                ui.label(
                    RichText::new(entry.requirements)
                        .size(12.0)
                        .color(Color32::from_rgb(160, 164, 172)),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Valores base").strong());
                for (key, value) in entry.defaults {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(*key).monospace().size(11.0));
                        ui.label(RichText::new("=").size(11.0));
                        ui.label(
                            RichText::new(*value)
                                .size(11.0)
                                .color(Color32::from_rgb(175, 179, 187)),
                        );
                    });
                }
                if let Some(runtime) = &notchtiva_runtime {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    let label = match runtime {
                        Ok(NotchtivaRuntimeState::Running) => "A EXECUTAR",
                        Ok(NotchtivaRuntimeState::Stopped) => "PARADO",
                        Ok(NotchtivaRuntimeState::Exited(_)) => "TERMINOU",
                        Ok(NotchtivaRuntimeState::ExternalInstance) => "INSTÂNCIA EXTERNA",
                        Err(_) => "ERRO",
                    };
                    ui.label(RichText::new(format!("Notchtiva embutido: {label}")).strong());
                    ui.horizontal(|ui| match runtime {
                        Ok(NotchtivaRuntimeState::Running) => {
                            if ui.button("Parar Notchtiva").clicked() {
                                self.notice = match self.notchtiva.stop() {
                                    Ok(()) => {
                                        Some("Notchtiva parado; plugin continua activo.".to_owned())
                                    }
                                    Err(error) => {
                                        Some(format!("Não foi possível parar Notchtiva: {error}"))
                                    }
                                };
                            }
                        }
                        Ok(NotchtivaRuntimeState::ExternalInstance) => {
                            ui.label("Fecha a instância standalone antes de iniciar.");
                        }
                        _ => {
                            if ui.button("Iniciar Notchtiva").clicked() {
                                let result = match self.current_config() {
                                    Some(config) => self.notchtiva.start_with_config(&config),
                                    None => self.notchtiva.start(),
                                };
                                self.notice = match result {
                                    Ok(()) => Some("Notchtiva iniciado.".to_owned()),
                                    Err(error) => {
                                        Some(format!("Não foi possível iniciar Notchtiva: {error}"))
                                    }
                                };
                            }
                        }
                    });
                }
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    match enabled {
                        Some(true) => {
                            if ui.button("Remover do estado ativo").clicked() {
                                self.change_extension(kind, entry.id, false);
                            }
                        }
                        Some(false) => {
                            if ui.button("Ativar").clicked() {
                                self.change_extension(kind, entry.id, true);
                            }
                        }
                        None => {
                            ui.label("Cria uma configuração para gerir este item.");
                        }
                    }
                    if ui.button("Fechar").clicked() {
                        close_requested = true;
                    }
                });
            });
        if !open || close_requested {
            self.details = None;
        }
    }

    fn show_material_lab(&mut self, ui: &mut egui::Ui) {
        page_heading(
            ui,
            "INTERFACE",
            "Material Lab",
            "Explora superfícies, reflexos e profundidade no PaperPC.",
            "PREVIEW",
        );
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Material").size(16.0).strong());
            ui.add_space(8.0);
            for preset in MaterialPreset::ALL {
                if ui
                    .selectable_label(self.material.preset == preset, preset.label())
                    .clicked()
                {
                    self.material.set_preset(preset);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::Slider::new(&mut self.material.tint, 0.0..=1.0)
                        .show_value(false)
                        .text("Tint"),
                );
            });
        });
        ui.add_space(8.0);

        let stage_width = ui.available_width();
        let (stage_rect, _) =
            ui.allocate_exact_size(Vec2::new(stage_width, 218.0), egui::Sense::hover());
        paint_material_stage(ui.painter(), stage_rect, &self.material);

        let card_width = (stage_rect.width() - 28.0).clamp(180.0, 330.0);
        let size = self.material.controls[MATERIAL_SIZE];
        let card_size = Vec2::new(card_width * (0.82 + size * 0.18), 130.0 + size * 28.0);
        let default_center = egui::pos2(
            stage_rect.right() - card_size.x * 0.5 - 16.0,
            stage_rect.center().y,
        );
        let mut center = default_center + self.material.lens_offset;
        center.x = center.x.clamp(
            stage_rect.left() + card_size.x * 0.5 + 6.0,
            stage_rect.right() - card_size.x * 0.5 - 6.0,
        );
        center.y = center.y.clamp(
            stage_rect.top() + card_size.y * 0.5 + 6.0,
            stage_rect.bottom() - card_size.y * 0.5 - 6.0,
        );
        let lens_rect = egui::Rect::from_center_size(center, card_size);
        paint_lens_preview(ui.painter(), lens_rect, &self.material);
        let response = ui.interact(
            lens_rect,
            ui.make_persistent_id("liquid-lens-preview"),
            egui::Sense::drag(),
        );
        if response.dragged() {
            center += response.drag_delta();
            center.x = center.x.clamp(
                stage_rect.left() + card_size.x * 0.5 + 6.0,
                stage_rect.right() - card_size.x * 0.5 - 6.0,
            );
            center.y = center.y.clamp(
                stage_rect.top() + card_size.y * 0.5 + 6.0,
                stage_rect.bottom() - card_size.y * 0.5 - 6.0,
            );
            self.material.lens_offset = center - default_center;
        }
        response.on_hover_text("Arrasta a lente para a mover.");

        ui.add_space(7.0);
        ui.label(
            RichText::new("Pré-visualização de material em egui; refração/blur de framebuffer ainda não fazem parte do renderer.")
                .size(10.0)
                .color(Color32::from_rgba_unmultiplied(244, 239, 230, 190)),
        );
        ui.add_space(14.0);
        card_frame(self.material.tint).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Parâmetros ópticos").size(15.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("18 CONTROLOS · PREVIEW LOCAL")
                            .size(9.0)
                            .color(Color32::from_rgba_unmultiplied(240, 236, 228, 160)),
                    );
                });
            });
            ui.add_space(14.0);
            ui.columns(3, |columns| {
                for (column_index, column) in columns.iter_mut().enumerate() {
                    column.vertical(|ui| {
                        for row in 0..6 {
                            let index = column_index * 6 + row;
                            material_slider(
                                ui,
                                MATERIAL_CONTROLS[index],
                                &mut self.material.controls[index],
                            );
                            ui.add_space(5.0);
                        }
                    });
                }
            });
        });
    }
}

fn catalog_notice(ui: &mut egui::Ui, message: &str) {
    egui::Frame::default()
        .fill(Color32::from_rgba_unmultiplied(48, 101, 153, 55))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(115, 176, 230, 75),
        ))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.label(RichText::new(message).color(Color32::from_rgb(196, 216, 240)));
        });
    ui.add_space(12.0);
}

fn page_heading(ui: &mut egui::Ui, eyebrow: &str, title: &str, subtitle: &str, status: &str) {
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(format!("▣  {eyebrow}"))
                    .size(10.0)
                    .strong()
                    .color(Color32::from_rgb(132, 147, 168)),
            );
            ui.add_space(4.0);
            ui.label(RichText::new(title).size(22.0).strong());
            ui.add_space(2.0);
            ui.label(
                RichText::new(subtitle)
                    .size(12.0)
                    .color(Color32::from_rgb(156, 162, 172)),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            status_badge(ui, status);
        });
    });
}

fn paint_ui_icon(painter: &egui::Painter, rect: egui::Rect, icon: UiIcon, color: Color32) {
    let p = |x: f32, y: f32| {
        egui::pos2(
            rect.left() + x * rect.width(),
            rect.top() + y * rect.height(),
        )
    };
    let unit = rect.width().min(rect.height());
    let stroke = Stroke::new((unit * 0.10).max(1.2), color);
    let line = |points: Vec<egui::Pos2>| {
        painter.add(egui::Shape::line(points, stroke));
    };
    let circle = |center: egui::Pos2, radius: f32| {
        painter.circle_stroke(center, radius, stroke);
    };
    match icon {
        UiIcon::Home => {
            line(vec![p(0.08, 0.46), p(0.5, 0.08), p(0.92, 0.46)]);
            line(vec![
                p(0.20, 0.42),
                p(0.20, 0.88),
                p(0.80, 0.88),
                p(0.80, 0.42),
            ]);
            line(vec![p(0.42, 0.88), p(0.42, 0.60), p(0.58, 0.60)]);
        }
        UiIcon::Wallpaper => {
            painter.rect_stroke(
                egui::Rect::from_min_max(p(0.10, 0.16), p(0.90, 0.84)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.circle_filled(p(0.68, 0.36), unit * 0.075, color);
            line(vec![
                p(0.16, 0.74),
                p(0.38, 0.50),
                p(0.54, 0.64),
                p(0.68, 0.46),
                p(0.86, 0.72),
            ]);
        }
        UiIcon::Grid | UiIcon::GridLayout => {
            let r = CornerRadius::same(1);
            for (x1, y1, x2, y2) in [
                (0.12, 0.12, 0.45, 0.45),
                (0.55, 0.12, 0.88, 0.45),
                (0.12, 0.55, 0.45, 0.88),
                (0.55, 0.55, 0.88, 0.88),
            ] {
                painter.rect_stroke(
                    egui::Rect::from_min_max(p(x1, y1), p(x2, y2)),
                    r,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
        UiIcon::Plugins => {
            let points = vec![
                p(0.5, 0.06),
                p(0.92, 0.28),
                p(0.92, 0.72),
                p(0.5, 0.94),
                p(0.08, 0.72),
                p(0.08, 0.28),
                p(0.5, 0.06),
            ];
            line(points);
            painter.circle_filled(p(0.5, 0.5), unit * 0.11, color);
        }
        UiIcon::Settings => {
            circle(p(0.5, 0.5), unit * 0.22);
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::TAU / 8.0;
                let inner = unit * 0.32;
                let outer = unit * 0.46;
                line(vec![
                    p(
                        0.5 + angle.cos() * inner / unit,
                        0.5 + angle.sin() * inner / unit,
                    ),
                    p(
                        0.5 + angle.cos() * outer / unit,
                        0.5 + angle.sin() * outer / unit,
                    ),
                ]);
            }
        }
        UiIcon::Search => {
            circle(p(0.42, 0.42), unit * 0.27);
            line(vec![p(0.62, 0.62), p(0.92, 0.92)]);
        }
        UiIcon::Filter => {
            line(vec![
                p(0.10, 0.16),
                p(0.90, 0.16),
                p(0.58, 0.54),
                p(0.58, 0.88),
                p(0.42, 0.78),
                p(0.42, 0.54),
                p(0.10, 0.16),
            ]);
        }
        UiIcon::List => {
            for y in [0.25, 0.5, 0.75] {
                painter.circle_filled(p(0.16, y), unit * 0.055, color);
                line(vec![p(0.32, y), p(0.90, y)]);
            }
        }
        UiIcon::Mods => {
            painter.rect_stroke(
                egui::Rect::from_min_max(p(0.10, 0.14), p(0.90, 0.86)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            line(vec![p(0.10, 0.38), p(0.90, 0.38)]);
            line(vec![p(0.38, 0.38), p(0.38, 0.86)]);
        }
        UiIcon::Star => paint_star(painter, rect, color),
        UiIcon::Version => {
            line(vec![
                p(0.10, 0.20),
                p(0.56, 0.20),
                p(0.92, 0.50),
                p(0.56, 0.80),
                p(0.10, 0.80),
                p(0.10, 0.20),
            ]);
            painter.circle_filled(p(0.30, 0.50), unit * 0.06, color);
        }
        UiIcon::Author => {
            circle(p(0.50, 0.30), unit * 0.16);
            line(vec![
                p(0.20, 0.88),
                p(0.30, 0.58),
                p(0.70, 0.58),
                p(0.80, 0.88),
            ]);
        }
        UiIcon::Scope => {
            circle(p(0.50, 0.50), unit * 0.32);
            painter.circle_filled(p(0.50, 0.50), unit * 0.07, color);
            line(vec![p(0.50, 0.02), p(0.50, 0.22)]);
            line(vec![p(0.50, 0.78), p(0.50, 0.98)]);
            line(vec![p(0.02, 0.50), p(0.22, 0.50)]);
            line(vec![p(0.78, 0.50), p(0.98, 0.50)]);
        }
        UiIcon::Users => {
            circle(p(0.38, 0.34), unit * 0.14);
            line(vec![
                p(0.10, 0.84),
                p(0.18, 0.58),
                p(0.58, 0.58),
                p(0.66, 0.84),
            ]);
            circle(p(0.70, 0.42), unit * 0.10);
            line(vec![p(0.70, 0.60), p(0.82, 0.72), p(0.86, 0.84)]);
        }
        UiIcon::Info => {
            circle(p(0.50, 0.50), unit * 0.38);
            line(vec![p(0.50, 0.46), p(0.50, 0.72)]);
            painter.circle_filled(p(0.50, 0.30), unit * 0.055, color);
        }
        UiIcon::Trash => {
            line(vec![p(0.16, 0.26), p(0.84, 0.26)]);
            line(vec![p(0.38, 0.16), p(0.62, 0.16)]);
            line(vec![
                p(0.24, 0.26),
                p(0.30, 0.88),
                p(0.70, 0.88),
                p(0.76, 0.26),
            ]);
            line(vec![p(0.42, 0.40), p(0.44, 0.74)]);
            line(vec![p(0.58, 0.40), p(0.56, 0.74)]);
        }
    }
}

fn paint_star(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let center = rect.center();
    let outer = rect.width().min(rect.height()) * 0.48;
    let inner = outer * 0.42;
    let mut points = Vec::with_capacity(10);
    for index in 0..10 {
        let angle = -std::f32::consts::FRAC_PI_2 + index as f32 * std::f32::consts::PI / 5.0;
        let radius = if index % 2 == 0 { outer } else { inner };
        points.push(egui::pos2(
            center.x + angle.cos() * radius,
            center.y + angle.sin() * radius,
        ));
    }
    for index in 0..10 {
        painter.add(egui::Shape::convex_polygon(
            vec![center, points[index], points[(index + 1) % 10]],
            color,
            Stroke::NONE,
        ));
    }
}

fn painted_button(
    ui: &mut egui::Ui,
    icon: UiIcon,
    label: Option<&str>,
    width: f32,
    height: f32,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    let hovered = response.hovered();
    let dark = UI_DARK.load(Ordering::Acquire);
    let bg = if selected {
        if dark {
            Color32::from_rgb(27, 50, 84)
        } else {
            Color32::from_rgb(214, 229, 250)
        }
    } else if hovered {
        if dark {
            Color32::from_rgb(37, 37, 37)
        } else {
            Color32::from_rgb(232, 237, 246)
        }
    } else if dark {
        Color32::from_rgb(27, 27, 27)
    } else {
        Color32::from_rgb(248, 249, 252)
    };
    let border = if selected {
        Color32::from_rgb(59, 130, 246)
    } else if hovered {
        if dark {
            Color32::from_rgb(72, 72, 72)
        } else {
            Color32::from_rgb(170, 182, 200)
        }
    } else if dark {
        Color32::from_rgb(48, 48, 48)
    } else {
        Color32::from_rgb(208, 216, 228)
    };
    let icon_color = if selected {
        Color32::from_rgb(79, 143, 247)
    } else if dark {
        Color32::from_rgb(180, 183, 190)
    } else {
        Color32::from_rgb(76, 88, 108)
    };
    let text_color = if selected {
        Color32::from_rgb(126, 178, 255)
    } else if dark {
        Color32::from_rgb(208, 210, 215)
    } else {
        Color32::from_rgb(40, 48, 62)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        bg,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    match label {
        Some(label) => {
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 19.0, rect.center().y),
                Vec2::splat(14.0),
            );
            paint_ui_icon(ui.painter(), icon_rect, icon, icon_color);
            ui.painter().text(
                egui::pos2(rect.left() + 33.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(12.5),
                text_color,
            );
        }
        None => {
            let icon_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(16.0));
            paint_ui_icon(ui.painter(), icon_rect, icon, icon_color);
        }
    }
    response
}

fn action_button(ui: &mut egui::Ui, icon: UiIcon, label: &str) -> egui::Response {
    let width = 34.0 + label.chars().count() as f32 * 6.7;
    painted_button(ui, icon, Some(label), width, 26.0, false)
}

fn metadata_item(ui: &mut egui::Ui, icon: UiIcon, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
    paint_ui_icon(ui.painter(), rect, icon, Color32::from_rgb(145, 149, 158));
    ui.label(
        RichText::new(text)
            .size(10.0)
            .color(Color32::from_rgb(145, 149, 158)),
    );
}

fn section_title(ui: &mut egui::Ui, icon: UiIcon, title: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
        paint_ui_icon(ui.painter(), rect, icon, Color32::from_rgb(226, 228, 232));
        ui.label(RichText::new(title).size(18.0).strong());
    });
}

fn truncate_with_ellipsis(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let prefix: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{prefix}…")
    }
}

fn catalog_metadata(
    kind: ExtensionKind,
    entry: &CatalogEntry,
) -> (&'static str, &'static str, String) {
    let version = if entry.id == "notchtiva" {
        "0.5.2"
    } else {
        "0.1.0"
    };
    let author = if entry.id == "notchtiva" {
        "JosuaZxz"
    } else {
        "PaperPC"
    };
    let scope = match kind {
        ExtensionKind::Widget => "PaperPC · local".to_owned(),
        ExtensionKind::Plugin if entry.id == "notchtiva" => "PaperPC · WebView2".to_owned(),
        ExtensionKind::Plugin => "PaperPC · declarativo".to_owned(),
    };
    (version, author, scope)
}

fn catalog_users(_id: &str) -> u32 {
    1
}

fn rating_stars(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for _ in 0..5 {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
            let expanded = egui::Rect::from_center_size(rect.center(), Vec2::splat(12.5));
            paint_star(ui.painter(), expanded, Color32::from_rgb(250, 204, 21));
        }
    });
}

fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(38.0, 20.0), egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let track = if *on {
        Color32::from_rgb(47, 111, 237)
    } else {
        Color32::from_rgb(72, 72, 72)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), track);
    let center_x = if *on {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    ui.painter().circle_filled(
        egui::pos2(center_x, rect.center().y),
        7.0,
        Color32::from_rgb(246, 246, 246),
    );
    response
}

fn status_badge(ui: &mut egui::Ui, label: &str) {
    egui::Frame::default()
        .fill(Color32::from_rgb(31, 62, 105))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(58, 117, 196)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .size(9.0)
                    .strong()
                    .color(Color32::from_rgb(190, 218, 255)),
            );
        });
}

fn card_frame(_tint: f32) -> egui::Frame {
    let dark = UI_DARK.load(Ordering::Acquire);
    liquid_card(_tint)
        .stroke(Stroke::new(
            1.0_f32,
            if dark {
                Color32::from_rgb(52, 52, 52)
            } else {
                Color32::from_rgb(210, 216, 226)
            },
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(16.0)
}

fn liquid_card(_tint: f32) -> egui::Frame {
    let dark = UI_DARK.load(Ordering::Acquire);
    egui::Frame::new()
        .fill(if dark {
            Color32::from_rgb(31, 31, 31)
        } else {
            Color32::from_rgb(255, 255, 255)
        })
        .stroke(Stroke::new(
            1.0_f32,
            if dark {
                Color32::from_rgb(48, 48, 48)
            } else {
                Color32::from_rgb(218, 224, 234)
            },
        ))
        .corner_radius(CornerRadius::same(10))
}

fn paint_liquid_backdrop(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect_filled(rect, 0.0, Color32::from_rgb(20, 20, 20));
    let top_highlight = egui::Rect::from_min_max(
        rect.left_top(),
        egui::pos2(rect.right(), rect.top() + rect.height() * 0.42),
    );
    painter.rect_filled(
        top_highlight,
        0.0,
        Color32::from_rgba_unmultiplied(38, 38, 38, 70),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, Color32::from_rgb(38, 38, 38)),
        egui::StrokeKind::Inside,
    );
}

fn bezier_points(rect: egui::Rect, controls: [Vec2; 4]) -> Vec<egui::Pos2> {
    (0..=48)
        .map(|step| {
            let t = step as f32 / 48.0;
            let inverse = 1.0 - t;
            let point = controls[0] * inverse.powi(3)
                + controls[1] * (3.0 * inverse.powi(2) * t)
                + controls[2] * (3.0 * inverse * t.powi(2))
                + controls[3] * t.powi(3);
            egui::pos2(
                rect.left() + point.x * rect.width(),
                rect.top() + point.y * rect.height(),
            )
        })
        .collect()
}

fn paint_polyline(painter: &egui::Painter, points: &[egui::Pos2], stroke: Stroke) {
    for segment in points.windows(2) {
        painter.line_segment([segment[0], segment[1]], stroke);
    }
}

fn paint_material_stage(painter: &egui::Painter, rect: egui::Rect, material: &LiquidMaterial) {
    let stage_painter = painter.with_clip_rect(rect);
    paint_liquid_backdrop(&stage_painter, rect);
    let saturation = material.controls[6];
    stage_painter.circle_filled(
        rect.left_bottom() + Vec2::new(rect.width() * 0.3, -rect.height() * 0.24),
        rect.height() * 0.7,
        Color32::from_rgba_unmultiplied(
            (54.0 + saturation * 32.0) as u8,
            (75.0 + saturation * 35.0) as u8,
            (91.0 + saturation * 48.0) as u8,
            (18.0 + saturation * 22.0) as u8,
        ),
    );
}

fn paint_lens_preview(painter: &egui::Painter, rect: egui::Rect, material: &LiquidMaterial) {
    let values = &material.controls;
    let shadow_color = Color32::from_rgba_unmultiplied(
        (3.0 + values[15] * 19.0) as u8,
        (4.0 + values[15] * 28.0) as u8,
        (5.0 + values[15] * 43.0) as u8,
        (28.0 + values[MATERIAL_SHADOW] * 100.0) as u8,
    );
    let shadow_offset = 4.0 + values[MATERIAL_SHADOW_SIZE] * 14.0;
    painter.rect_filled(
        rect.translate(Vec2::new(0.0, shadow_offset)),
        CornerRadius::same(32),
        shadow_color,
    );

    let spill = values[11];
    if spill > 0.02 {
        painter.rect_stroke(
            rect.expand(2.0 + spill * 7.0),
            CornerRadius::same(36),
            Stroke::new(
                2.0 + spill * 4.0,
                Color32::from_rgba_unmultiplied(209, 218, 228, (spill * 38.0) as u8),
            ),
            egui::StrokeKind::Inside,
        );
    }

    let lens_painter = painter.with_clip_rect(rect.shrink(2.0));
    let warp = values[MATERIAL_REFRACTION] * 0.28 + values[MATERIAL_MAGNIFICATION] * 0.06;
    let blur = values[4];
    for stripe in 0..5 {
        let y = stripe as f32 / 4.0;
        let bend = (y - 0.5) * warp;
        let points = bezier_points(
            rect,
            [
                Vec2::new(-0.08, y - bend),
                Vec2::new(0.34, y + bend),
                Vec2::new(0.66, y - bend),
                Vec2::new(1.08, y + bend),
            ],
        );
        paint_polyline(
            &lens_painter,
            &points,
            Stroke::new(
                17.0_f32,
                Color32::from_rgba_unmultiplied(8, 9, 10, (205.0 * (1.0 - blur * 0.55)) as u8),
            ),
        );
        paint_polyline(
            &lens_painter,
            &points,
            Stroke::new(
                2.5_f32,
                Color32::from_rgba_unmultiplied(225, 228, 224, (185.0 * (1.0 - blur * 0.45)) as u8),
            ),
        );
    }

    let fill_alpha = (42.0
        + material.tint * 72.0
        + values[MATERIAL_DEPTH] * 24.0
        + blur * 34.0
        + values[7] * 16.0)
        .clamp(35.0, 175.0) as u8;
    painter.rect_filled(
        rect,
        CornerRadius::same(32),
        Color32::from_rgba_unmultiplied(31, 30, 28, fill_alpha),
    );

    let outer_ring = values[2];
    painter.rect_stroke(
        rect.expand(outer_ring * 2.0),
        CornerRadius::same(34),
        Stroke::new(
            1.0 + outer_ring * 2.0,
            Color32::from_rgba_unmultiplied(240, 238, 231, (outer_ring * 100.0) as u8),
        ),
        egui::StrokeKind::Inside,
    );
    let rim_alpha = (70.0 + values[MATERIAL_RIM] * 170.0) as u8;
    let rim_width = 1.0 + values[MATERIAL_RIM_WIDTH] * 2.0;
    painter.rect_stroke(
        rect,
        CornerRadius::same(32),
        Stroke::new(
            rim_width,
            Color32::from_rgba_unmultiplied(248, 247, 241, rim_alpha),
        ),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        rect.shrink(3.0),
        CornerRadius::same(29),
        Stroke::new(
            1.0 + values[MATERIAL_DARK_EDGE],
            Color32::from_rgba_unmultiplied(
                0,
                0,
                0,
                50 + (values[MATERIAL_DARK_EDGE] * 90.0) as u8,
            ),
        ),
        egui::StrokeKind::Inside,
    );

    let glow_alpha = (25.0 + values[MATERIAL_INNER_GLOW] * 130.0 + values[7] * 40.0) as u8;
    painter.line_segment(
        [
            rect.left_top() + Vec2::new(30.0, 2.0),
            rect.right_top() + Vec2::new(-30.0, 2.0),
        ],
        Stroke::new(
            2.0 + values[MATERIAL_INNER_GLOW],
            Color32::from_rgba_unmultiplied(255, 255, 255, glow_alpha),
        ),
    );
    let shade_alpha = (15.0 + values[MATERIAL_INNER_SHADE] * 85.0) as u8;
    painter.line_segment(
        [
            rect.left_bottom() + Vec2::new(30.0, -3.0),
            rect.right_bottom() + Vec2::new(-30.0, -3.0),
        ],
        Stroke::new(
            3.0_f32,
            Color32::from_rgba_unmultiplied(0, 0, 0, shade_alpha),
        ),
    );
    let dispersion = values[MATERIAL_DISPERSION] * 4.0;
    let saturation = values[6];
    painter.line_segment(
        [
            rect.left_top() + Vec2::new(23.0, 5.0),
            rect.left_top() + Vec2::new(55.0 + dispersion, 5.0),
        ],
        Stroke::new(
            1.0 + dispersion,
            Color32::from_rgba_unmultiplied(
                (94.0 - saturation * 20.0) as u8,
                (167.0 + saturation * 42.0) as u8,
                255,
                (80.0 + saturation * 100.0) as u8,
            ),
        ),
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "Arraste-me",
        egui::FontId::proportional(16.0 + values[MATERIAL_MAGNIFICATION] * 3.0),
        Color32::from_rgb(248, 246, 240),
    );
    painter.text(
        rect.left_top() + Vec2::new(17.0, 15.0),
        egui::Align2::LEFT_TOP,
        "PAPERPC  ·  LENS",
        egui::FontId::proportional(9.0),
        Color32::from_rgba_unmultiplied(248, 246, 240, 178),
    );
}

fn material_slider(ui: &mut egui::Ui, label: &str, value: &mut f32) {
    ui.horizontal(|ui| {
        let label_width = ui.available_width().min(76.0);
        ui.add_sized(
            [label_width, 18.0],
            egui::Label::new(
                RichText::new(label)
                    .size(10.0)
                    .color(Color32::from_rgba_unmultiplied(240, 236, 228, 190)),
            ),
        );
        let width = ui.available_width().max(20.0);
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, 20.0), egui::Sense::click_and_drag());
        if response.dragged() || response.clicked() {
            if let Some(pointer) = response.interact_pointer_pos() {
                *value = ((pointer.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            }
        }
        let rail = rect.shrink2(Vec2::new(4.0, 0.0));
        let center_y = rail.center().y;
        ui.painter().line_segment(
            [
                egui::pos2(rail.left(), center_y),
                egui::pos2(rail.right(), center_y),
            ],
            Stroke::new(5.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 54)),
        );
        let thumb_x = egui::lerp(rail.left()..=rail.right(), *value);
        ui.painter().line_segment(
            [
                egui::pos2(rail.left(), center_y),
                egui::pos2(thumb_x, center_y),
            ],
            Stroke::new(5.0_f32, Color32::from_rgb(10, 132, 255)),
        );
        let thumb =
            egui::Rect::from_center_size(egui::pos2(thumb_x, center_y), Vec2::new(20.0, 18.0));
        ui.painter().rect_filled(
            thumb.translate(Vec2::new(0.0, 1.0)),
            CornerRadius::same(9),
            Color32::from_rgba_unmultiplied(0, 0, 0, 65),
        );
        ui.painter().rect_filled(
            thumb,
            CornerRadius::same(9),
            Color32::from_rgb(247, 247, 244),
        );
        response.on_hover_text(format!("{label}: {:.2}", *value));
    });
}

impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let _keep_tray_alive = &self.tray;
        self.install_menu_handler(ctx);
        if self.hide_on_start {
            self.hide_on_start = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        let dark = self.ui_dark(ctx);
        apply_liquid_style(ctx, self.material.tint, dark);
        self.wallpaper_status = self.wallpaper.poll();
        self.drain_tray_commands();
        self.wallpaper_status = self.wallpaper.poll();
        self.sync_tray(&self.wallpaper_status);
        if self.wallpaper_status.active() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let library_job_result = self.library_job.as_ref().map(mpsc::Receiver::try_recv);
        match library_job_result {
            Some(Ok(result)) => {
                self.library_job = None;
                match result {
                    Ok(report) => {
                        self.notice = Some(format!("Biblioteca: {}", report.summary()));
                        self.library_report = Some(report);
                        self.repkg_report = None;
                    }
                    Err(error) => {
                        self.notice = Some(format!("Biblioteca: {error}"));
                        self.library_report = None;
                    }
                }
            }
            Some(Err(mpsc::TryRecvError::Empty)) => {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.library_job = None;
                self.notice = Some("A análise da biblioteca terminou sem resultado.".to_owned());
            }
            None => {}
        }

        if ctx.input(|input| input.viewport().close_requested())
            && !self.quit_requested.load(Ordering::Acquire)
            && self.settings.system_tray
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        } else if ctx.input(|input| input.viewport().close_requested()) {
            self.quit_requested.store(true, Ordering::Release);
        }

        let nav_fill = if dark {
            Color32::from_rgb(22, 22, 22)
        } else {
            Color32::from_rgb(242, 244, 248)
        };
        let panel_fill = if dark {
            Color32::from_rgb(20, 20, 20)
        } else {
            Color32::from_rgb(248, 249, 252)
        };
        egui::TopBottomPanel::top("paperpc_nav_panel")
            .exact_height(64.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(nav_fill)
                    .inner_margin(egui::Margin::symmetric(22, 12)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(ui.available_width());
                self.show_navigation(ui);
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(panel_fill).inner_margin(0.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(22, 16))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let content_height = ui.available_height();
                        ui.set_min_height(content_height);
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .max_height(content_height)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                match self.page {
                                    Page::Home => self.show_home(ui),
                                    Page::Wallpapers => self.show_wallpapers(ui),
                                    Page::Widgets => self.show_widgets(ui),
                                    Page::Plugins => self.show_plugins(ui),
                                    Page::Settings => self.show_settings(ui),
                                }
                                if let Some(notice) = &self.notice {
                                    ui.add_space(10.0);
                                    egui::Frame::default()
                                        .fill(Color32::from_rgb(24, 45, 76))
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            Color32::from_rgb(56, 108, 176),
                                        ))
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(10.0)
                                        .show(ui, |ui| {
                                            ui.label(notice);
                                        });
                                }
                            });
                    });
            });
        self.show_details_modal(ctx);
    }
}

pub fn run(store_path: PathBuf, minimized: bool, settings_path: PathBuf) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(Vec2::new(1180.0, 760.0))
            .with_min_inner_size(Vec2::new(900.0, 640.0))
            .with_title("PaperPC")
            .with_visible(!minimized),
        ..Default::default()
    };

    eframe::run_native(
        "PaperPC",
        options,
        Box::new(move |_| {
            let (tray, tray_menu) = build_tray()
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
            Ok(Box::new(SettingsApp::new(
                store_path,
                settings_path,
                tray,
                tray_menu,
                minimized,
            )))
        }),
    )
    .map_err(|error| error.to_string())
}

impl Drop for SettingsApp {
    fn drop(&mut self) {
        if let Err(error) = self.notchtiva.stop() {
            eprintln!("Não foi possível terminar o Notchtiva ao sair: {error}");
        }
        if let Err(error) = self.wallpaper.stop() {
            eprintln!("Não foi possível terminar o wallpaper ao sair: {error}");
        }
    }
}

fn wallpaper_status_label(status: &WallpaperStatus, en: bool) -> String {
    if status.active() {
        if status.paused {
            if en {
                format!("manually paused ({} display(s))", status.running)
            } else {
                format!("pausado manualmente ({} monitor(es))", status.running)
            }
        } else if en {
            format!("active on {} display(s)", status.running)
        } else {
            format!("ativo em {} monitor(es)", status.running)
        }
    } else if let Some(error) = &status.error {
        if en {
            format!("stopped with error: {error}")
        } else {
            format!("terminado com erro: {error}")
        }
    } else if en {
        "stopped".to_owned()
    } else {
        "parado".to_owned()
    }
}

fn build_tray() -> Result<(TrayIcon, TrayMenu), String> {
    let open = MenuItem::with_id(OPEN_MENU_ID, "Abrir PaperPC", true, None);
    let status = MenuItem::with_id(STATUS_MENU_ID, "Wallpaper: parado", false, None);
    let pause = MenuItem::with_id(PAUSE_MENU_ID, "Pausar wallpaper", false, None);
    let stop = MenuItem::with_id(STOP_MENU_ID, "Parar wallpaper", false, None);
    let quit = MenuItem::with_id(QUIT_MENU_ID, "Sair", true, None);
    let menu = Menu::with_items(&[&open, &status, &pause, &stop, &quit])
        .map_err(|error| error.to_string())?;
    let icon = Icon::from_rgba(tray_icon_pixels(), 16, 16).map_err(|error| error.to_string())?;

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_icon(icon)
        .with_tooltip("PaperPC")
        .build()
        .map_err(|error| error.to_string())?;
    Ok((
        tray,
        TrayMenu {
            status,
            pause,
            stop,
        },
    ))
}

fn tray_icon_pixels() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let dx = x as i32 - 7;
            let dy = y as i32 - 7;
            let inside = dx * dx + dy * dy <= 40;
            pixels.extend_from_slice(if inside {
                &[102, 166, 255, 255]
            } else {
                &[0, 0, 0, 0]
            });
        }
    }
    pixels
}

fn apply_liquid_style(ctx: &egui::Context, _tint: f32, dark: bool) {
    UI_DARK.store(dark, Ordering::Release);
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    if dark {
        visuals.window_fill = Color32::from_rgb(20, 20, 20);
        visuals.panel_fill = Color32::from_rgb(20, 20, 20);
        visuals.override_text_color = Some(Color32::from_rgb(232, 232, 232));
        visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(26, 26, 26);
        visuals.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(45, 45, 45));
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(29, 29, 29);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(58, 58, 58));
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(42, 42, 42);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(92, 92, 92));
        visuals.widgets.active.bg_fill = Color32::from_rgb(50, 50, 50);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(112, 112, 112));
        visuals.selection.bg_fill = Color32::from_rgb(31, 62, 105);
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(58, 117, 196));
    } else {
        visuals.window_fill = Color32::from_rgb(248, 249, 252);
        visuals.panel_fill = Color32::from_rgb(248, 249, 252);
        visuals.override_text_color = Some(Color32::from_rgb(28, 32, 40));
        visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(255, 255, 255);
        visuals.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(212, 218, 228));
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(255, 255, 255);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(205, 212, 224));
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(232, 238, 248);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(150, 170, 200));
        visuals.widgets.active.bg_fill = Color32::from_rgb(220, 230, 246);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(90, 130, 190));
        visuals.selection.bg_fill = Color32::from_rgb(196, 218, 248);
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(57, 110, 190));
    }
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(9.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 7.0);
    style.spacing.interact_size.y = 33.0;
    style.spacing.slider_width = 170.0;
    ctx.set_style(style);
}

fn app_theme_label(theme: &str, en: bool) -> &'static str {
    match (theme, en) {
        ("light", false) => "Claro",
        ("dark", false) => "Escuro",
        ("light", true) => "Light",
        ("dark", true) => "Dark",
        (_, false) => "Sistema",
        (_, true) => "System",
    }
}

fn display_label(display: &str, monitor_count: usize, en: bool) -> String {
    if display == "all" {
        if en {
            format!("All displays ({monitor_count})")
        } else {
            format!("Todos os ecrãs ({monitor_count})")
        }
    } else if en {
        format!("Display {display}")
    } else {
        format!("Ecrã {display}")
    }
}

fn placement_label(placement: WallpaperPlacement, en: bool) -> &'static str {
    match (placement, en) {
        (WallpaperPlacement::Fill, false) => "Fill (preencher/cortar)",
        (WallpaperPlacement::Fill, true) => "Fill (crop to screen)",
        (WallpaperPlacement::Fit, false) => "Fit (ajustar)",
        (WallpaperPlacement::Fit, true) => "Fit",
        (WallpaperPlacement::Stretch, false) => "Stretch (esticar)",
        (WallpaperPlacement::Stretch, true) => "Stretch",
        (WallpaperPlacement::Center, false) => "Center (centrar)",
        (WallpaperPlacement::Center, true) => "Center",
        (WallpaperPlacement::Span, false) => "Expandir entre monitores",
        (WallpaperPlacement::Span, true) => "Span across displays",
    }
}

fn fps_label(fps: u32, en: bool) -> String {
    if fps == 0 {
        if en {
            "Unlimited".to_owned()
        } else {
            "Ilimitado".to_owned()
        }
    } else {
        fps.to_string()
    }
}

fn quality_label(quality: WallpaperQuality, en: bool) -> &'static str {
    match (quality, en) {
        (WallpaperQuality::Optimized, false) => "Optimized",
        (WallpaperQuality::Optimized, true) => "Optimized",
        (WallpaperQuality::High, false) => "Alto",
        (WallpaperQuality::High, true) => "High",
        (WallpaperQuality::Low, false) => "Baixo",
        (WallpaperQuality::Low, true) => "Low",
    }
}

fn gpu_label(gpu: WallpaperGpu, en: bool) -> &'static str {
    match (gpu, en) {
        (WallpaperGpu::Auto, _) => "Auto",
        (WallpaperGpu::Integrated, false) => "Integrada",
        (WallpaperGpu::Integrated, true) => "Integrated",
        (WallpaperGpu::Dedicated, false) => "Dedicada",
        (WallpaperGpu::Dedicated, true) => "Dedicated",
    }
}

fn effect_label(effect: &str, en: bool) -> String {
    if effect == "none" {
        return if en {
            "None".to_owned()
        } else {
            "Nenhum".to_owned()
        };
    }
    let mut chars = effect.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn image_fit_label(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "Preencher (cover)",
        ImageFit::Contain => "Conter (contain)",
    }
}

fn minimal_config() -> Config {
    Config {
        schema_version: paperpc_config::SUPPORTED_SCHEMA_VERSION,
        theme: Theme {
            mode: ThemeMode::System,
        },
        image: ImageConfig::default(),
        wallpaper: paperpc_config::WallpaperConfig::default(),
        widgets: ActiveList::default(),
        widget_options: paperpc_config::WidgetOptions::default(),
        plugins: ActiveList::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_ui_config_does_not_activate_extensions() {
        let config = minimal_config();
        assert!(config.widgets.enabled.is_empty());
        assert!(config.plugins.enabled.is_empty());
    }
}
