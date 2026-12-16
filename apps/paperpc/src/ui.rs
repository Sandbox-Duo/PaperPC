use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread;
use std::time::Duration;

use crate::extension_catalog::{CatalogEntry, PLUGINS, WIDGETS};
use crate::library::{self, LibraryReport};
use crate::plugin::{
    NotchtivaPlugin, NotchtivaRuntimeState, NOTCHTIVA_EXE_ENV, NOTCHTIVA_PLUGIN_ID,
};
use crate::repkg::{self, ConversionReport};
use crate::wallpaper::{WallpaperHost, WallpaperStatus};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Stroke, Vec2, Visuals};
use paperpc_config::{
    store::{ConfigStore, ExtensionKind},
    ActiveList, Config, ImageConfig, ImageFit, Theme, ThemeMode, WidgetOptionValue,
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};

const OPEN_MENU_ID: &str = "paperpc-open";
const QUIT_MENU_ID: &str = "paperpc-quit";
const STATUS_MENU_ID: &str = "paperpc-wallpaper-status";
const PAUSE_MENU_ID: &str = "paperpc-wallpaper-pause";
const STOP_MENU_ID: &str = "paperpc-wallpaper-stop";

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
    Settings,
    Widgets,
    Plugins,
    MaterialLab,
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
    state: ConfigState,
    page: Page,
    theme: ThemeMode,
    image_fit: ImageFit,
    material: LiquidMaterial,
    notchtiva: NotchtivaPlugin,
    wallpaper: WallpaperHost,
    wallpaper_status: WallpaperStatus,
    wallpaper_path: String,
    wallpaper_contain: bool,
    repkg_input: String,
    repkg_report: Option<ConversionReport>,
    library_report: Option<LibraryReport>,
    library_job: Option<mpsc::Receiver<Result<LibraryReport, String>>>,
    notice: Option<String>,
    tray: TrayIcon,
    tray_menu: TrayMenu,
    tray_command: Arc<Mutex<Option<TrayCommand>>>,
    quit_requested: Arc<AtomicBool>,
    menu_handler_installed: bool,
}

impl SettingsApp {
    fn new(store_path: PathBuf, tray: TrayIcon, tray_menu: TrayMenu) -> Self {
        let mut wallpaper = WallpaperHost::new();
        let wallpaper_status = wallpaper.poll();
        let mut app = Self {
            store: ConfigStore::new(store_path),
            state: ConfigState::Missing,
            page: Page::Settings,
            theme: ThemeMode::System,
            image_fit: ImageFit::Cover,
            material: LiquidMaterial::default(),
            notchtiva: NotchtivaPlugin::new(),
            wallpaper,
            wallpaper_status,
            wallpaper_path: String::new(),
            wallpaper_contain: false,
            repkg_input: String::new(),
            repkg_report: None,
            library_report: None,
            library_job: None,
            notice: None,
            tray,
            tray_menu,
            tray_command: Arc::new(Mutex::new(None)),
            quit_requested: Arc::new(AtomicBool::new(false)),
            menu_handler_installed: false,
        };
        app.reload();
        if app
            .current_config()
            .is_some_and(|config| config.plugins.contains(NOTCHTIVA_PLUGIN_ID))
        {
            if let Err(error) = app.notchtiva.start() {
                app.notice = Some(format!("Notchtiva está activo, mas não arrancou: {error}"));
            }
        }
        app
    }

    fn reload(&mut self) {
        self.state = match self.store.current() {
            Ok(Some(config)) => {
                self.theme = config.theme.mode;
                self.image_fit = config.image.fit;
                ConfigState::Ready(config)
            }
            Ok(None) => ConfigState::Missing,
            Err(error) => ConfigState::Invalid(error.to_string()),
        };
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
            } else if id.as_ref() == QUIT_MENU_ID {
                quit_requested.store(true, Ordering::Release);
                context.send_viewport_cmd(egui::ViewportCommand::Close);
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
        let label = wallpaper_status_label(status);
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
                self.notice = Some(success.to_owned());
            }
            Err(error) => self.notice = Some(format!("Não foi possível guardar: {error}")),
        }
    }

    fn change_extension(&mut self, kind: ExtensionKind, id: &str, enabled: bool) {
        let is_notchtiva = kind == ExtensionKind::Plugin && id == NOTCHTIVA_PLUGIN_ID;
        if is_notchtiva && enabled {
            if let Err(error) = self.notchtiva.start() {
                self.notice = Some(format!("Não foi possível iniciar Notchtiva: {error}"));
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
                if is_notchtiva && !enabled {
                    self.notice = match self.notchtiva.stop() {
                        Ok(()) => Some("Notchtiva desactivado e terminado.".to_owned()),
                        Err(error) => Some(format!(
                            "Notchtiva foi desactivado, mas não terminou correctamente: {error}"
                        )),
                    };
                } else {
                    self.notice = Some(format!(
                        "{} '{id}' {} na configuração.",
                        kind.label(),
                        if enabled { "activado" } else { "desactivado" }
                    ));
                }
            }
            Err(error) => {
                let message = if is_notchtiva && enabled {
                    match self.notchtiva.stop() {
                        Ok(()) => error.to_string(),
                        Err(stop_error) => {
                            format!(
                                "{error}; também não foi possível terminar Notchtiva: {stop_error}"
                            )
                        }
                    }
                } else {
                    error.to_string()
                };
                self.notice = Some(message);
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
        ui.horizontal(|ui| {
            egui::Frame::new()
                .fill(Color32::from_rgb(10, 132, 255))
                .corner_radius(CornerRadius::same(13))
                .inner_margin(9.0)
                .show(ui, |ui| ui.label(RichText::new("P").size(20.0).strong()));
            ui.vertical(|ui| {
                ui.label(RichText::new("PaperPC").size(19.0).strong());
                ui.label(
                    RichText::new("LIQUID DESKTOP")
                        .size(9.0)
                        .strong()
                        .color(Color32::from_rgb(177, 175, 168)),
                );
            });
        });
        ui.add_space(27.0);
        ui.label(
            RichText::new("WORKSPACE")
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(188, 184, 176)),
        );
        ui.add_space(10.0);
        for (page, label) in [
            (Page::Settings, ("◉", "Configuração")),
            (Page::Widgets, ("▦", "Widgets")),
            (Page::Plugins, ("⬡", "Plugins")),
            (Page::MaterialLab, ("◈", "Material Lab")),
        ] {
            if ui
                .add_sized(
                    [ui.available_width(), 38.0],
                    egui::Button::new(format!("{}    {}", label.0, label.1))
                        .selected(self.page == page),
                )
                .clicked()
            {
                self.page = page;
            }
        }
        ui.add_space(15.0);
        let state_label = match &self.state {
            ConfigState::Ready(_) => "Estado activo",
            ConfigState::Missing => "Sem configuração",
            ConfigState::Invalid(_) => "Estado inválido",
        };
        liquid_card(self.material.tint).show(ui, |ui| {
            ui.label(
                RichText::new("CONFIGURAÇÃO")
                    .size(9.0)
                    .strong()
                    .color(Color32::from_rgb(190, 186, 178)),
            );
            ui.add_space(5.0);
            ui.label(RichText::new(state_label).strong());
            ui.add_space(7.0);
            ui.small("Widgets e plugins só ficam declarados quando os activas.");
        });
        ui.add_space(15.0);
        ui.label(
            RichText::new("MATERIAL")
                .size(9.0)
                .strong()
                .color(Color32::from_rgb(188, 184, 176)),
        );
        ui.add(
            egui::Slider::new(&mut self.material.tint, 0.0..=1.0)
                .show_value(false)
                .text("Tint"),
        );
        ui.horizontal(|ui| {
            for (mode, label) in [
                (ThemeMode::System, "Auto"),
                (ThemeMode::Light, "Light"),
                (ThemeMode::Dark, "Dark"),
            ] {
                if ui
                    .add_sized(
                        [ui.available_width() / 3.2, 27.0],
                        egui::Button::new(label).selected(self.theme == mode),
                    )
                    .clicked()
                {
                    self.theme = mode;
                }
            }
        });
        egui::ComboBox::from_id_salt("sidebar-material-preset")
            .selected_text(format!("{} material", self.material.preset.label()))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for preset in MaterialPreset::ALL {
                    if ui
                        .selectable_value(&mut self.material.preset, preset, preset.label())
                        .clicked()
                    {
                        self.material.controls = preset.values();
                    }
                }
            });
        ui.add_space(8.0);
        ui.label(
            RichText::new("egui · bandeja · sessão local")
                .size(9.0)
                .color(Color32::from_rgba_unmultiplied(240, 236, 228, 145)),
        );
    }

    fn show_wallpaper_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("WALLPAPER")
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);
        let status = self.wallpaper_status.clone();
        let active = status.active();
        card_frame(self.material.tint).show(ui, |ui| {
            ui.label(RichText::new("Overlay BMP por monitor").size(15.0).strong());
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("Estado: {}", wallpaper_status_label(&status)))
                    .color(Color32::from_rgb(163, 181, 203)),
            );
            ui.add_space(8.0);
            ui.add_enabled_ui(!active, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Ficheiro BMP:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.wallpaper_path)
                            .hint_text("C:\\caminho\\imagem.bmp, .png ou .jpg")
                            .desired_width(f32::INFINITY),
                    );
                });
                ui.checkbox(
                    &mut self.wallpaper_contain,
                    "Conter (contain) em vez de preencher (cover)",
                );
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let can_start = !active && !self.wallpaper_path.trim().is_empty();
                if ui
                    .add_enabled(
                        can_start,
                        egui::Button::new("Iniciar").fill(Color32::from_rgb(54, 117, 201)),
                    )
                    .clicked()
                {
                    let path = PathBuf::from(self.wallpaper_path.trim());
                    self.notice = match self.wallpaper.start(&path, self.wallpaper_contain) {
                        Ok(()) => Some("Wallpaper iniciado.".to_owned()),
                        Err(error) => {
                            Some(format!("Não foi possível iniciar o wallpaper: {error}"))
                        }
                    };
                    self.wallpaper_status = self.wallpaper.poll();
                }
                if ui
                    .add_enabled(
                        active,
                        egui::Button::new(if status.paused { "Retomar" } else { "Pausar" }),
                    )
                    .clicked()
                {
                    self.wallpaper.toggle_pause();
                    self.wallpaper_status = self.wallpaper.poll();
                }
                if ui.add_enabled(active, egui::Button::new("Parar")).clicked() {
                    self.notice = match self.wallpaper.stop() {
                        Ok(()) => Some("Wallpaper parado.".to_owned()),
                        Err(error) => Some(format!("Não foi possível parar o wallpaper: {error}")),
                    };
                    self.wallpaper_status = self.wallpaper.poll();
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
                                self.wallpaper_path = image.display().to_string();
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
                        self.wallpaper_path = image.display().to_string();
                        self.notice = Some(format!(
                            "Wallpaper definido para {}",
                            image.display()
                        ));
                    }
                }
                if !report.gifs.is_empty() || !report.videos.is_empty() {
                    ui.small(
                        "GIF e vídeos foram extraídos para a pasta de saída, mas o PaperPC ainda não os reproduz.",
                    );
                }
            }
            ui.add_space(4.0);
            ui.small(
                "Aceita BMP, PNG e JPEG estáticos; o overlay pode cobrir os ícones e não altera o wallpaper do Windows. \
                 Pausar é uma preferência manual separada de fullscreen/energia.",
            );
            ui.small(
                "RePKG é uma CLI externa local (MIT) que interpreta .pkg/.tex por engenharia reversa independente; \
                 não é distribuída pelo PaperPC e não executa shaders .dxs nem cenas animadas.",
            );
        });
        ui.add_space(14.0);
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
        self.show_wallpaper_controls(ui);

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
                ui.label(RichText::new("Tema").size(15.0).strong());
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Paleta da configuração").color(Color32::from_rgb(163, 181, 203)),
                );
                ui.add_space(12.0);
                egui::ComboBox::from_id_salt("theme")
                    .selected_text(theme_label(self.theme))
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.theme, ThemeMode::System, "Sistema");
                        ui.selectable_value(&mut self.theme, ThemeMode::Light, "Claro");
                        ui.selectable_value(&mut self.theme, ThemeMode::Dark, "Escuro");
                    });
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
    }

    fn show_widgets(&mut self, ui: &mut egui::Ui) {
        page_heading(
            ui,
            "EXTENSÕES",
            "Widgets",
            "Identidades e valores base para os widgets previstos.",
            "CATÁLOGO",
        );
        ui.add_space(20.0);

        let config = self.current_config();
        catalog_notice(
            ui,
            "Edite opções em widget_options no ficheiro Lua e aplique com config apply/watch. A UI mostra as opções ativas; declarar um ID não executa o widget nem concede capacidades.",
        );
        if config.is_none() {
            self.show_config_unavailable(ui);
        }
        ui.label(
            RichText::new(format!("CATÁLOGO  ·  {}", WIDGETS.len()))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);

        for entry in WIDGETS {
            let enabled = config
                .as_ref()
                .map(|config| config.widgets.contains(entry.id));
            let options = config
                .as_ref()
                .and_then(|config| config.widget_options.get(entry.id));
            self.show_catalog_entry(ui, entry, ExtensionKind::Widget, enabled, options);
        }

        if let Some(config) = config {
            let unknown_ids: Vec<_> = config
                .widgets
                .enabled
                .iter()
                .filter(|id| !WIDGETS.iter().any(|entry| entry.id == id.as_str()))
                .cloned()
                .collect();
            if !unknown_ids.is_empty() {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("IDS FORA DO CATÁLOGO")
                        .size(10.0)
                        .strong()
                        .color(Color32::from_rgb(139, 165, 195)),
                );
            }
            for id in unknown_ids {
                ui.add_space(8.0);
                card_frame(self.material.tint).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&id).size(15.0).strong());
                            ui.label("Sem implementação disponível");
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Desactivar").clicked() {
                                self.change_extension(ExtensionKind::Widget, &id, false);
                            }
                            status_badge(ui, "NÃO SUPORTADO");
                        });
                    });
                });
            }
        }
    }

    fn show_plugins(&mut self, ui: &mut egui::Ui) {
        page_heading(
            ui,
            "EXTENSÕES",
            "Plugins",
            "Notchtiva é um processo externo gerido; os restantes plugins são declarativos.",
            "CATÁLOGO",
        );
        ui.add_space(20.0);

        let config = self.current_config();
        catalog_notice(
            ui,
            "Notchtiva é executado como processo Tauri/React separado; os restantes plugins continuam declarativos. Activá-lo concede ao processo as permissões normais do utilizador, sem sandbox de ficheiros/rede.",
        );
        if config.is_none() {
            self.show_config_unavailable(ui);
        }
        ui.label(
            RichText::new(format!("CATÁLOGO  ·  {}", PLUGINS.len()))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);

        for entry in PLUGINS {
            let enabled = config
                .as_ref()
                .map(|config| config.plugins.contains(entry.id));
            if entry.id == NOTCHTIVA_PLUGIN_ID {
                self.show_notchtiva_entry(ui, entry, enabled);
            } else {
                self.show_catalog_entry(ui, entry, ExtensionKind::Plugin, enabled, None);
            }
        }

        if let Some(config) = config {
            let unknown_ids: Vec<_> = config
                .plugins
                .enabled
                .iter()
                .filter(|id| !PLUGINS.iter().any(|entry| entry.id == id.as_str()))
                .cloned()
                .collect();
            if !unknown_ids.is_empty() {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("IDS FORA DO CATÁLOGO")
                        .size(10.0)
                        .strong()
                        .color(Color32::from_rgb(139, 165, 195)),
                );
            }
            for id in unknown_ids {
                card_frame(self.material.tint).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&id).size(15.0).strong());
                            ui.label("Apenas declarado  ·  não está a ser executado");
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Desactivar").clicked() {
                                self.change_extension(ExtensionKind::Plugin, &id, false);
                            }
                            status_badge(ui, "DECLARADO");
                        });
                    });
                });
                ui.add_space(8.0);
            }
        }
    }

    fn show_notchtiva_entry(
        &mut self,
        ui: &mut egui::Ui,
        entry: &CatalogEntry,
        enabled: Option<bool>,
    ) {
        let runtime = self.notchtiva.runtime_state();
        let (runtime_label, location) = match &runtime {
            Ok(NotchtivaRuntimeState::Missing(path)) => {
                ("NÃO INSTALADO", path.display().to_string())
            }
            Ok(NotchtivaRuntimeState::Stopped) => ("PARADO", String::new()),
            Ok(NotchtivaRuntimeState::Running) => ("A EXECUTAR", String::new()),
            Ok(NotchtivaRuntimeState::Exited(code)) => (
                "TERMINOU",
                format!(
                    "código de saída: {}",
                    code.map_or_else(|| "desconhecido".to_owned(), |value| value.to_string())
                ),
            ),
            Ok(NotchtivaRuntimeState::ExternalInstance) => (
                "INSTÂNCIA EXTERNA",
                "Notchtiva já está aberto fora do PaperPC; fecha essa instância antes de activar a instância gerida.".to_owned(),
            ),
            Err(error) => ("ERRO", error.clone()),
        };
        let unavailable_status = match &self.state {
            ConfigState::Missing => "SEM CONFIG",
            ConfigState::Invalid(_) => "ESTADO INVÁLIDO",
            ConfigState::Ready(_) => "DISPONÍVEL",
        };
        let is_running = matches!(&runtime, Ok(NotchtivaRuntimeState::Running));
        let is_external = matches!(&runtime, Ok(NotchtivaRuntimeState::ExternalInstance));

        card_frame(self.material.tint).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(entry.name).size(16.0).strong());
                    ui.label(entry.summary);
                    ui.label(
                        RichText::new(format!("ID  {}", entry.id))
                            .monospace()
                            .size(10.0)
                            .color(Color32::from_rgb(145, 169, 197)),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match enabled {
                    Some(true) => {
                        if is_running {
                            if ui.button("Desactivar e parar").clicked() {
                                self.change_extension(ExtensionKind::Plugin, entry.id, false);
                            }
                            if ui.button("Parar").clicked() {
                                self.notice = match self.notchtiva.stop() {
                                    Ok(()) => Some(
                                        "Notchtiva parado; o plugin continua activo.".to_owned(),
                                    ),
                                    Err(error) => Some(format!(
                                        "Não foi possível parar Notchtiva: {error}"
                                    )),
                                };
                            }
                        } else {
                            ui.horizontal(|ui| {
                                let start = ui
                                    .add_enabled(!is_external, egui::Button::new("Iniciar"))
                                    .on_disabled_hover_text(
                                        "Fecha a instância Notchtiva standalone antes de iniciar a instância gerida.",
                                    );
                                if start.clicked() {
                                    match self.notchtiva.start() {
                                        Ok(()) => {
                                            self.notice = Some("Notchtiva iniciado.".to_owned())
                                        }
                                        Err(error) => {
                                            self.notice = Some(format!(
                                                "Não foi possível iniciar Notchtiva: {error}"
                                            ))
                                        }
                                    }
                                }
                                if ui.button("Desactivar").clicked() {
                                    self.change_extension(
                                        ExtensionKind::Plugin,
                                        entry.id,
                                        false,
                                    );
                                }
                            });
                        }
                        status_badge(ui, runtime_label);
                    }
                    Some(false) => {
                        let activate = ui
                            .add_enabled(!is_external, egui::Button::new("Activar e iniciar"))
                            .on_disabled_hover_text(
                                "Fecha a instância Notchtiva standalone antes de activar a instância gerida.",
                            );
                        if activate.clicked() {
                            self.change_extension(ExtensionKind::Plugin, entry.id, true);
                        }
                        status_badge(ui, "DESACTIVADO");
                    }
                    None => status_badge(ui, unavailable_status),
                });
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new(entry.requirements)
                    .size(11.0)
                    .color(Color32::from_rgb(159, 178, 200)),
            );
            if !location.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(location).monospace().size(10.0));
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "A activação autoriza este processo a usar as permissões normais da conta: clipboard, controlos do sistema, atalhos, abertura de aplicações e partilha LAN quando iniciada no próprio Notchtiva. O PaperPC não bloqueia acesso a ficheiros ou rede.",
                )
                .size(10.0)
                .color(Color32::from_rgb(220, 190, 155)),
            );
            ui.add_space(10.0);
            ui.label(
                RichText::new("INSTALAÇÃO LOCAL")
                    .size(9.0)
                    .strong()
                    .color(Color32::from_rgb(139, 165, 195)),
            );
            ui.add_space(3.0);
            match NotchtivaPlugin::default_install_path() {
                Ok(path) => {
                    ui.label(
                        RichText::new(format!("Executável esperado: {}", path.display()))
                            .monospace()
                            .size(10.0),
                    );
                }
                Err(error) => {
                    ui.label(
                        RichText::new(error)
                            .size(10.0)
                            .color(Color32::from_rgb(255, 151, 156)),
                    );
                }
            }
            ui.label(
                RichText::new(format!(
                    "Alternativa: define {NOTCHTIVA_EXE_ENV} com o caminho completo de um notchtiva.exe já instalado."
                ))
                .size(10.0)
                .color(Color32::from_rgb(159, 178, 200)),
            );
            ui.label(
                RichText::new(
                    "A partir da source local fornecida (fora deste repositório), na raiz do PaperPC:",
                )
                .size(10.0)
                .color(Color32::from_rgb(159, 178, 200)),
            );
            ui.label(
                RichText::new(
                    r#"powershell -ExecutionPolicy Bypass -File scripts\install-notchtiva-local.ps1 -Source "C:\caminho\Notchtiva-main\Notchtiva-main""#,
                )
                .monospace()
                .size(10.0)
                .color(Color32::from_rgb(196, 216, 240)),
            );
            ui.label(
                RichText::new(
                    "O PaperPC não descarrega nem instala Notchtiva e não redistribui binários. O script copia apenas o executável e a licença para este perfil; a licença Source-Available permanece junto da source. Requer o runtime WebView2 do Windows.",
                )
                .size(10.0)
                .color(Color32::from_rgb(159, 178, 200)),
            );
            ui.label(
                RichText::new(
                    "Antes de activar, fecha instâncias standalone: a protecção single-instance do Notchtiva pode acordar uma instância fora do controlo do PaperPC.",
                )
                .size(10.0)
                .color(Color32::from_rgb(159, 178, 200)),
            );
        });
    }

    fn show_catalog_entry(
        &mut self,
        ui: &mut egui::Ui,
        entry: &CatalogEntry,
        kind: ExtensionKind,
        enabled: Option<bool>,
        options: Option<&BTreeMap<String, WidgetOptionValue>>,
    ) {
        let unavailable_status = match &self.state {
            ConfigState::Missing => "SEM CONFIG",
            ConfigState::Invalid(_) => "ESTADO INVÁLIDO",
            ConfigState::Ready(_) => "DISPONÍVEL",
        };
        card_frame(self.material.tint).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(entry.name).size(16.0).strong());
                    ui.label(entry.summary);
                    ui.label(
                        RichText::new(format!("ID  {}", entry.id))
                            .monospace()
                            .size(10.0)
                            .color(Color32::from_rgb(145, 169, 197)),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match enabled {
                    Some(mut enabled) => {
                        if ui.checkbox(&mut enabled, "Declarar").changed() {
                            self.change_extension(kind, entry.id, enabled);
                        }
                        status_badge(ui, if enabled { "DECLARADO" } else { "DESACTIVADO" });
                    }
                    None => {
                        status_badge(ui, unavailable_status);
                    }
                });
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new(entry.requirements)
                    .size(11.0)
                    .color(Color32::from_rgb(159, 178, 200)),
            );
            if let Some(options) = options {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("OPÇÕES EXPLÍCITAS NO LUA")
                        .size(10.0)
                        .strong()
                        .color(Color32::from_rgb(139, 165, 195)),
                );
                for (key, value) in options {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(key).monospace().size(11.0));
                        ui.label(value.to_string());
                    });
                }
            }
            egui::CollapsingHeader::new("Ver valores base sugeridos")
                .id_salt((kind.label(), entry.id))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Sugestões apenas; o runtime dos widgets ainda não aplica estes valores.")
                            .size(10.0)
                            .color(Color32::from_rgb(145, 169, 197)),
                    );
                    for (key, value) in entry.defaults {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(*key).monospace());
                            ui.label("=");
                            ui.label(RichText::new(*value).strong());
                        });
                    }
                });
        });
    }

    fn show_config_unavailable(&self, ui: &mut egui::Ui) {
        card_frame(self.material.tint).show(ui, |ui| {
            ui.label(RichText::new("Sem configuração activa").size(15.0).strong());
            ui.add_space(5.0);
            match &self.state {
                ConfigState::Missing => {
                    ui.label("Cria uma configuração mínima para poderes declarar IDs do catálogo.");
                }
                ConfigState::Invalid(error) => {
                    ui.colored_label(Color32::LIGHT_RED, format!("Estado inválido: {error}"));
                    ui.label("O catálogo continua visível; corrige o estado antes de declarar extensões.");
                }
                ConfigState::Ready(_) => {}
            }
        });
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
                RichText::new(eyebrow)
                    .size(10.0)
                    .strong()
                    .color(Color32::from_rgb(128, 157, 190)),
            );
            ui.add_space(5.0);
            ui.label(RichText::new(title).size(27.0).strong());
            ui.add_space(3.0);
            ui.label(RichText::new(subtitle).color(Color32::from_rgb(164, 182, 205)));
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            status_badge(ui, status);
        });
    });
}

fn status_badge(ui: &mut egui::Ui, label: &str) {
    egui::Frame::default()
        .fill(Color32::from_rgba_unmultiplied(57, 123, 194, 48))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(115, 176, 230, 82),
        ))
        .corner_radius(CornerRadius::same(20))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .size(9.0)
                    .strong()
                    .color(Color32::from_rgb(164, 205, 248)),
            );
        });
}

fn card_frame(tint: f32) -> egui::Frame {
    liquid_card(tint)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(244, 241, 234, 48),
        ))
        .corner_radius(CornerRadius::same(18))
        .inner_margin(18.0)
}

fn liquid_card(tint: f32) -> egui::Frame {
    let opacity = (102.0 + tint.clamp(0.0, 1.0) * 92.0) as u8;
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(27, 27, 26, opacity))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(244, 241, 234, 52),
        ))
        .corner_radius(CornerRadius::same(22))
}

fn paint_liquid_backdrop(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect_filled(rect, 0.0, Color32::from_rgb(122, 116, 105));
    let paths = [
        [
            Vec2::new(-0.15, 0.16),
            Vec2::new(0.18, -0.10),
            Vec2::new(0.47, 0.37),
            Vec2::new(0.73, 0.04),
        ],
        [
            Vec2::new(0.45, -0.18),
            Vec2::new(0.54, 0.27),
            Vec2::new(0.88, 0.16),
            Vec2::new(1.13, 0.54),
        ],
        [
            Vec2::new(-0.12, 0.57),
            Vec2::new(0.23, 0.36),
            Vec2::new(0.40, 0.90),
            Vec2::new(0.82, 0.72),
        ],
        [
            Vec2::new(0.11, 1.15),
            Vec2::new(0.29, 0.63),
            Vec2::new(0.67, 1.22),
            Vec2::new(1.13, 0.79),
        ],
    ];
    for (index, controls) in paths.into_iter().enumerate() {
        let points = bezier_points(rect, controls);
        paint_chrome_ribbon(painter, &points, index);
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(22),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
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

fn paint_chrome_ribbon(painter: &egui::Painter, points: &[egui::Pos2], index: usize) {
    let shadow: Vec<_> = points
        .iter()
        .map(|point| *point + Vec2::new(0.0, 8.0))
        .collect();
    paint_polyline(
        painter,
        &shadow,
        Stroke::new(68.0_f32, Color32::from_rgba_unmultiplied(20, 19, 17, 150)),
    );
    paint_polyline(
        painter,
        points,
        Stroke::new(58.0_f32, Color32::from_rgb(7, 8, 9)),
    );
    paint_polyline(
        painter,
        points,
        Stroke::new(43.0_f32, Color32::from_rgb(37, 39, 39)),
    );
    paint_polyline(
        painter,
        points,
        Stroke::new(31.0_f32, Color32::from_rgb(9, 10, 11)),
    );
    let highlight: Vec<_> = points
        .iter()
        .map(|point| *point + Vec2::new(0.0, -8.0))
        .collect();
    paint_polyline(
        painter,
        &highlight,
        Stroke::new(5.5_f32, Color32::from_rgba_unmultiplied(222, 226, 225, 215)),
    );
    paint_polyline(
        painter,
        &highlight,
        Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 240)),
    );
    if index == 1 || index == 3 {
        let chromatic: Vec<_> = points
            .iter()
            .map(|point| *point + Vec2::new(0.0, 13.0))
            .collect();
        paint_polyline(
            painter,
            &chromatic,
            Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(91, 166, 255, 145)),
        );
    }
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
        apply_liquid_style(ctx, self.material.tint);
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
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(16.0),
            )
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                paint_liquid_backdrop(ui.painter(), bounds);
                let panel_height = ui.available_height();
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(210.0, panel_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            liquid_card(self.material.tint)
                                .inner_margin(16.0)
                                .show(ui, |ui| self.show_navigation(ui));
                        },
                    );
                    ui.add_space(14.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), panel_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            liquid_card(self.material.tint)
                                .inner_margin(20.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    egui::ScrollArea::vertical()
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| match self.page {
                                            Page::Settings => self.show_settings(ui),
                                            Page::Widgets => self.show_widgets(ui),
                                            Page::Plugins => self.show_plugins(ui),
                                            Page::MaterialLab => self.show_material_lab(ui),
                                        });
                                });
                        },
                    );
                });
                if let Some(notice) = &self.notice {
                    ui.add_space(10.0);
                    egui::Frame::default()
                        .fill(Color32::from_rgba_unmultiplied(57, 123, 194, 43))
                        .stroke(Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(115, 176, 230, 68),
                        ))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.label(notice);
                        });
                }
            });
    }
}

pub fn run(store_path: PathBuf) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(Vec2::new(1180.0, 760.0))
            .with_min_inner_size(Vec2::new(900.0, 640.0))
            .with_title("PaperPC — Definições"),
        ..Default::default()
    };

    eframe::run_native(
        "PaperPC",
        options,
        Box::new(move |_| {
            let (tray, tray_menu) = build_tray()
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
            Ok(Box::new(SettingsApp::new(store_path, tray, tray_menu)))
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

fn wallpaper_status_label(status: &WallpaperStatus) -> String {
    if status.active() {
        if status.paused {
            format!("pausado manualmente ({} monitor(es))", status.running)
        } else {
            format!("ativo em {} monitor(es)", status.running)
        }
    } else if let Some(error) = &status.error {
        format!("terminado com erro: {error}")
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

fn apply_liquid_style(ctx: &egui::Context, tint: f32) {
    let mut visuals = Visuals::dark();
    let control_opacity = (115.0 + tint.clamp(0.0, 1.0) * 55.0) as u8;
    visuals.window_fill = Color32::from_rgba_unmultiplied(25, 25, 24, 150);
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.override_text_color = Some(Color32::from_rgb(245, 243, 237));
    visuals.widgets.noninteractive.bg_fill =
        Color32::from_rgba_unmultiplied(36, 35, 33, control_opacity);
    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(45, 44, 42, control_opacity);
    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(75, 74, 70, 190);
    visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(104, 104, 100, 210);
    visuals.widgets.noninteractive.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 242, 234, 40));
    visuals.widgets.inactive.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 242, 234, 55));
    visuals.widgets.hovered.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(242, 240, 233, 150));
    visuals.widgets.active.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 190));
    visuals.widgets.inactive.corner_radius = CornerRadius::same(10);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(10);
    visuals.widgets.active.corner_radius = CornerRadius::same(10);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(245, 243, 237, 57);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(10, 132, 255));

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(11.0, 10.0);
    style.spacing.button_padding = Vec2::new(12.0, 8.0);
    style.spacing.interact_size.y = 36.0;
    style.spacing.slider_width = 170.0;
    ctx.set_style(style);
}

fn theme_label(theme: ThemeMode) -> &'static str {
    match theme {
        ThemeMode::System => "Sistema",
        ThemeMode::Light => "Claro",
        ThemeMode::Dark => "Escuro",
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
