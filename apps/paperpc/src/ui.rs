use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use crate::extension_catalog::{CatalogEntry, PLUGINS, WIDGETS};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Stroke, Vec2, Visuals};
use paperpc_config::{
    store::{ConfigStore, ExtensionKind},
    ActiveList, Config, ImageConfig, ImageFit, Theme, ThemeMode,
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};

const OPEN_MENU_ID: &str = "paperpc-open";
const QUIT_MENU_ID: &str = "paperpc-quit";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Settings,
    Widgets,
    Plugins,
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
    notice: Option<String>,
    tray: TrayIcon,
    quit_requested: Arc<AtomicBool>,
    menu_handler_installed: bool,
}

impl SettingsApp {
    fn new(store_path: PathBuf, tray: TrayIcon) -> Self {
        let mut app = Self {
            store: ConfigStore::new(store_path),
            state: ConfigState::Missing,
            page: Page::Settings,
            theme: ThemeMode::System,
            image_fit: ImageFit::Cover,
            notice: None,
            tray,
            quit_requested: Arc::new(AtomicBool::new(false)),
            menu_handler_installed: false,
        };
        app.reload();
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
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id().as_ref() == OPEN_MENU_ID {
                context.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                context.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else if event.id().as_ref() == QUIT_MENU_ID {
                quit_requested.store(true, Ordering::Release);
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }));
        self.menu_handler_installed = true;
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
        let result = if enabled {
            self.store.enable(kind, id)
        } else {
            self.store.disable(kind, id)
        };
        match result {
            Ok(_) => {
                self.reload();
                self.notice = Some(format!(
                    "{} '{id}' {} na configuração.",
                    kind.label(),
                    if enabled { "activado" } else { "desactivado" }
                ));
            }
            Err(error) => self.notice = Some(error.to_string()),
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
            egui::Frame::default()
                .fill(Color32::from_rgb(61, 125, 211))
                .corner_radius(CornerRadius::same(13))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.label(RichText::new("P").size(21.0).strong().color(Color32::WHITE));
                });
            ui.vertical(|ui| {
                ui.label(RichText::new("PaperPC").size(20.0).strong());
                ui.label(
                    RichText::new("CENTRO DE CONTROLO")
                        .size(9.0)
                        .strong()
                        .color(Color32::from_rgb(135, 155, 181)),
                );
            });
        });
        ui.add_space(28.0);
        ui.label(
            RichText::new("ESPAÇO DE TRABALHO")
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(129, 151, 180)),
        );
        ui.add_space(10.0);
        for (page, label) in [
            (Page::Settings, "01   Configuração"),
            (Page::Widgets, "02   Widgets"),
            (Page::Plugins, "03   Plugins"),
        ] {
            if ui
                .add_sized(
                    [ui.available_width(), 40.0],
                    egui::Button::new(label).selected(self.page == page),
                )
                .clicked()
            {
                self.page = page;
            }
        }
        ui.add_space(20.0);
        let state_label = match &self.state {
            ConfigState::Ready(_) => "Estado activo",
            ConfigState::Missing => "Sem configuração",
            ConfigState::Invalid(_) => "Estado inválido",
        };
        egui::Frame::default()
            .fill(Color32::from_rgba_unmultiplied(38, 53, 73, 190))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(133, 163, 199, 45),
            ))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new("ESTADO DO SISTEMA")
                        .size(9.0)
                        .strong()
                        .color(Color32::from_rgb(137, 161, 190)),
                );
                ui.add_space(5.0);
                ui.label(RichText::new(state_label).strong());
                ui.add_space(10.0);
                ui.label(RichText::new("Em segundo plano").color(Color32::from_rgb(181, 198, 219)));
                ui.small("Fechar esconde na bandeja. Sem arranque automático.");
            });
        ui.add_space(12.0);
        ui.small("PERSONALIZAÇÃO SEGURA DO WINDOWS");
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

        match &self.state {
            ConfigState::Missing => {
                card_frame().show(ui, |ui| {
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
                    card_frame().show(&mut columns[0], |ui| {
                        ui.label(RichText::new("Seguro por omissão").strong());
                        ui.add_space(5.0);
                        ui.label("A configuração inicial não activa widgets nem plugins.");
                    });
                    card_frame().show(&mut columns[1], |ui| {
                        ui.label(RichText::new("Estado separado").strong());
                        ui.add_space(5.0);
                        ui.label("A interface não altera o ficheiro Lua original.");
                    });
                });
                return;
            }
            ConfigState::Invalid(error) => {
                let error = error.clone();
                card_frame().show(ui, |ui| {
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
            card_frame().show(&mut columns[0], |ui| {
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
            card_frame().show(&mut columns[1], |ui| {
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
            "Os valores base são informativos. Declarar um ID só altera a lista no estado activo; não executa o widget nem concede capacidades.",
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
            self.show_catalog_entry(ui, entry, ExtensionKind::Widget, enabled);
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
                card_frame().show(ui, |ui| {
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
            "Identidades e valores base para os plugins planeados.",
            "CATÁLOGO",
        );
        ui.add_space(20.0);

        let config = self.current_config();
        catalog_notice(
            ui,
            "Os plugins ainda não têm runtime. Os valores base são sugestões informativas; declarar um ID não carrega código nem concede permissões.",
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
            self.show_catalog_entry(ui, entry, ExtensionKind::Plugin, enabled);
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
                card_frame().show(ui, |ui| {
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

    fn show_catalog_entry(
        &mut self,
        ui: &mut egui::Ui,
        entry: &CatalogEntry,
        kind: ExtensionKind,
        enabled: Option<bool>,
    ) {
        let unavailable_status = match &self.state {
            ConfigState::Missing => "SEM CONFIG",
            ConfigState::Invalid(_) => "ESTADO INVÁLIDO",
            ConfigState::Ready(_) => "DISPONÍVEL",
        };
        card_frame().show(ui, |ui| {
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
            egui::CollapsingHeader::new("Ver valores base sugeridos")
                .id_salt((kind.label(), entry.id))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Informativos; não são guardados no Lua nem executados.")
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
        card_frame().show(ui, |ui| {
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

fn card_frame() -> egui::Frame {
    egui::Frame::default()
        .fill(Color32::from_rgba_unmultiplied(31, 41, 58, 205))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(157, 183, 212, 43),
        ))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(18.0)
}

impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let _keep_tray_alive = &self.tray;
        self.install_menu_handler(ctx);
        apply_liquid_style(ctx);

        if ctx.input(|input| input.viewport().close_requested())
            && !self.quit_requested.load(Ordering::Acquire)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(Color32::from_rgb(12, 17, 27))
                    .inner_margin(20.0),
            )
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                let painter = ui.painter();
                for (radius, alpha) in [
                    (260.0, 1),
                    (230.0, 1),
                    (200.0, 1),
                    (170.0, 2),
                    (140.0, 2),
                    (110.0, 2),
                    (80.0, 3),
                ] {
                    painter.circle_filled(
                        egui::pos2(bounds.right() - 70.0, bounds.top() + 55.0),
                        radius,
                        Color32::from_rgba_unmultiplied(43, 112, 190, alpha),
                    );
                }
                for (radius, alpha) in [
                    (230.0, 1),
                    (200.0, 1),
                    (170.0, 1),
                    (140.0, 2),
                    (110.0, 2),
                    (80.0, 2),
                    (50.0, 3),
                ] {
                    painter.circle_filled(
                        egui::pos2(bounds.left() + 25.0, bounds.bottom() - 30.0),
                        radius,
                        Color32::from_rgba_unmultiplied(32, 132, 131, alpha),
                    );
                }
                let panel_height = ui.available_height();
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(210.0, panel_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            egui::Frame::default()
                                .fill(Color32::from_rgba_unmultiplied(21, 30, 45, 224))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    Color32::from_rgba_unmultiplied(161, 187, 217, 46),
                                ))
                                .corner_radius(CornerRadius::same(20))
                                .inner_margin(18.0)
                                .show(ui, |ui| self.show_navigation(ui));
                        },
                    );
                    ui.add_space(14.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), panel_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            egui::Frame::default()
                                .fill(Color32::from_rgba_unmultiplied(22, 31, 47, 218))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    Color32::from_rgba_unmultiplied(161, 187, 217, 46),
                                ))
                                .corner_radius(CornerRadius::same(20))
                                .inner_margin(22.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    egui::ScrollArea::vertical()
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| match self.page {
                                            Page::Settings => self.show_settings(ui),
                                            Page::Widgets => self.show_widgets(ui),
                                            Page::Plugins => self.show_plugins(ui),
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
            .with_inner_size(Vec2::new(960.0, 640.0))
            .with_min_inner_size(Vec2::new(720.0, 480.0))
            .with_title("PaperPC — Definições"),
        ..Default::default()
    };

    eframe::run_native(
        "PaperPC",
        options,
        Box::new(move |_| {
            let tray = build_tray()
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
            Ok(Box::new(SettingsApp::new(store_path, tray)))
        }),
    )
    .map_err(|error| error.to_string())
}

fn build_tray() -> Result<TrayIcon, String> {
    let open = MenuItem::with_id(OPEN_MENU_ID, "Abrir PaperPC", true, None);
    let quit = MenuItem::with_id(QUIT_MENU_ID, "Sair", true, None);
    let menu = Menu::with_items(&[&open, &quit]).map_err(|error| error.to_string())?;
    let icon = Icon::from_rgba(tray_icon_pixels(), 16, 16).map_err(|error| error.to_string())?;

    Ok(TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_tooltip("PaperPC")
        .build()
        .map_err(|error| error.to_string())?)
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

fn apply_liquid_style(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.window_fill = Color32::from_rgb(12, 17, 27);
    visuals.panel_fill = Color32::from_rgb(12, 17, 27);
    visuals.override_text_color = Some(Color32::from_rgb(231, 238, 247));
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(26, 36, 52);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(33, 47, 67);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(45, 71, 101);
    visuals.widgets.active.bg_fill = Color32::from_rgb(54, 117, 201);
    visuals.widgets.noninteractive.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(166, 192, 221, 38));
    visuals.widgets.inactive.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(166, 192, 221, 48));
    visuals.widgets.hovered.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(139, 190, 245, 130));
    visuals.widgets.active.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(155, 204, 255, 170));
    visuals.widgets.inactive.corner_radius = CornerRadius::same(10);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(10);
    visuals.widgets.active.corner_radius = CornerRadius::same(10);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);
    visuals.selection.bg_fill = Color32::from_rgb(49, 104, 173);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(143, 193, 246));

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(12.0, 11.0);
    style.spacing.button_padding = Vec2::new(13.0, 9.0);
    style.spacing.interact_size.y = 38.0;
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
