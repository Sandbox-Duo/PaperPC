use std::collections::{BTreeSet, HashMap};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::app_settings::AppSettings;
use crate::customizations;
use crate::discord_rpc::DiscordRpcController;
use crate::extension_catalog::{CatalogEntry, PLUGINS, WIDGETS};
use crate::paperpc_mods;
use crate::plugin::{
    extension_requires_host, NotchtivaPlugin, NotchtivaRuntimeState, NOTCHTIVA_PLUGIN_ID,
    WINDOWS_NO_BAR_HELPER_ID,
};
use crate::profiles;
use crate::wallpaper::{is_video_path, WallpaperHost, WallpaperOptions, WallpaperStatus};
use crate::wallpaper_library::{
    large_preview_image, preview_image, WallpaperEntry, WallpaperLibrary,
};
use crate::windhawk_catalog;
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Stroke, Vec2, Visuals};
use paperpc_config::{
    store::{ConfigStore, ExtensionKind},
    ActiveList, Config, ImageConfig, ImageFit, Theme, ThemeMode, WallpaperConfig, WallpaperGpu,
    WallpaperPlacement, WallpaperQuality, WALLPAPER_EFFECTS,
};
use paperpc_platform_windows::video::Mp4Decoder;
use paperpc_platform_windows::window::monitors;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const WALLPAPER_SITES: [(&str, &str); 3] = [
    ("Moewalls", "https://moewalls.com/"),
    ("MotionBGs", "https://motionbgs.com/"),
    ("DesktopHut", "https://www.desktophut.com/"),
];

/// Limite acima do qual a UI recomenda o modo de descodificação "sync".
const LARGE_WALLPAPER_BYTES: u64 = 100 * 1024 * 1024;

static UI_DARK: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy)]
enum TrayCommand {
    ShowPanel,
    TogglePause,
    ToggleMute,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WallpaperSort {
    Newest,
    Name,
    Size,
}

impl WallpaperSort {
    fn label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::Newest, false) => "Adicionados recentemente",
            (Self::Newest, true) => "Newest added",
            (Self::Name, false) => "Nome",
            (Self::Name, true) => "Name",
            (Self::Size, false) => "Tamanho",
            (Self::Size, true) => "File size",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Wallpapers,
    Widgets,
    Plugins,
    Mods,
    Windhawk,
    Profiles,
    Settings,
}

impl Page {
    fn from_setting(value: &str) -> Self {
        match value {
            "wallpapers" => Self::Wallpapers,
            "widgets" => Self::Widgets,
            "plugins" => Self::Plugins,
            "mods" => Self::Mods,
            "windhawk" => Self::Windhawk,
            "profiles" => Self::Profiles,
            "settings" => Self::Settings,
            _ => Self::Home,
        }
    }

    fn setting_key(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Wallpapers => "wallpapers",
            Self::Widgets => "widgets",
            Self::Plugins => "plugins",
            Self::Mods => "mods",
            Self::Windhawk => "windhawk",
            Self::Profiles => "profiles",
            Self::Settings => "settings",
        }
    }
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
    Code,
}

struct LiquidMaterial {
    tint: f32,
}

impl Default for LiquidMaterial {
    fn default() -> Self {
        Self { tint: 0.54 }
    }
}

enum ConfigState {
    Missing,
    Ready(Config),
    Invalid(String),
}

fn local_app_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("AppData")
                .join("Local")
        })
}

fn update_check_marker_path(pid: u32) -> PathBuf {
    local_app_data_dir()
        .join("PaperPC")
        .join(format!("update-check-{pid}.active"))
}

struct VideoPreview {
    path: PathBuf,
    frames: mpsc::Receiver<Result<egui::ColorImage, String>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl VideoPreview {
    fn start(path: PathBuf) -> Result<Self, String> {
        let (sender, frames) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker_path = path.clone();
        let worker = thread::Builder::new()
            .name("paperpc-video-preview".to_owned())
            .spawn(move || {
                let mut decoder = match Mp4Decoder::open(&worker_path) {
                    Ok(decoder) => decoder,
                    Err(error) => {
                        let _ = sender.try_send(Err(error));
                        return;
                    }
                };
                while !worker_stop.load(Ordering::Acquire) {
                    let frame = match decoder.next_frame() {
                        Ok(frame) => frame,
                        Err(error) => {
                            let _ = sender.try_send(Err(error));
                            return;
                        }
                    };
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [frame.width as usize, frame.height as usize],
                        &frame.pixels,
                    );
                    match sender.try_send(Ok(image)) {
                        Ok(()) | Err(mpsc::TrySendError::Full(_)) => {}
                        Err(mpsc::TrySendError::Disconnected(_)) => return,
                    }
                    thread::park_timeout(Duration::from_millis(33));
                }
            })
            .map_err(|error| format!("Não foi possível iniciar o preview de vídeo: {error}"))?;

        Ok(Self {
            path,
            frames,
            stop,
            worker: Some(worker),
        })
    }

    fn stop(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            worker
                .join()
                .map_err(|_| "O worker do preview de vídeo terminou inesperadamente.".to_owned())?;
        }
        Ok(())
    }
}

impl Drop for VideoPreview {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

struct SettingsApp {
    store: ConfigStore,
    settings_path: PathBuf,
    settings: AppSettings,
    reset_confirm: bool,
    hide_on_start: bool,
    state: ConfigState,
    page: Page,
    brand_icon: egui::TextureHandle,
    discord_rpc: DiscordRpcController,
    theme: ThemeMode,
    image_fit: ImageFit,
    material: LiquidMaterial,
    notchtiva: NotchtivaPlugin,
    wallpaper: WallpaperHost,
    wallpaper_status: WallpaperStatus,
    wallpaper_config: WallpaperConfig,
    wallpaper_path: String,
    wallpaper_library: WallpaperLibrary,
    wallpaper_library_path: PathBuf,
    selected_wallpaper: Option<String>,
    wallpaper_search: String,
    wallpaper_sort: WallpaperSort,
    wallpaper_folder_filter: Option<PathBuf>,
    wallpaper_page: usize,
    wallpaper_textures: HashMap<String, egui::TextureHandle>,
    wallpaper_preview_errors: HashMap<String, String>,
    show_wallpaper_sites: bool,
    wallpaper_preview_enlarged: bool,
    video_preview: Option<VideoPreview>,
    video_preview_texture: Option<egui::TextureHandle>,
    search_query: String,
    catalog_filter: CatalogFilter,
    filter_open: bool,
    list_view: bool,
    details: Option<(ExtensionKind, &'static str)>,
    customizations_for: Option<(ExtensionKind, &'static str)>,
    customization_delete_confirm: Option<String>,
    customization_notice: Option<String>,
    profile_name_input: String,
    profile_export_path: String,
    profile_import_path: String,
    profile_export_widgets: bool,
    profile_export_widget_options: bool,
    profile_export_plugins: bool,
    profile_export_wallpapers: bool,
    profile_export_settings: bool,
    profile_delete_confirm: Option<String>,
    profile_import: Option<profiles::PpcArchive>,
    windhawk_status: Option<crate::modifications::WindhawkStatus>,
    windhawk_mods: Vec<crate::modifications::WindhawkMod>,
    windhawk_catalog: Vec<windhawk_catalog::CuratedMod>,
    windhawk_catalog_cache: Option<windhawk_catalog::CatalogCache>,
    windhawk_catalog_fetch: Option<mpsc::Receiver<Result<windhawk_catalog::CatalogCache, String>>>,
    windhawk_catalog_status: Option<String>,
    windhawk_catalog_error: Option<String>,
    windhawk_catalog_search: String,
    windhawk_catalog_filter: u8,
    windhawk_selected_curated: Option<String>,
    windhawk_operation_confirm: Option<(windhawk_catalog::Operation, String)>,
    windhawk_operation_notice: Option<String>,
    windhawk_operation_log: Vec<String>,
    theme_yaml_text: String,
    theme_yaml_name: Option<String>,
    theme_yaml_error: Option<String>,
    mods_state: paperpc_mods::ModsState,
    mods_notice: Option<String>,
    mods_preview: Option<String>,
    notice: Option<String>,
    tray: TrayIcon,
    tray_command: Arc<Mutex<Option<TrayCommand>>>,
    quit_requested: Arc<AtomicBool>,
    tray_handler_installed: bool,
    tray_panel: bool,
}

impl SettingsApp {
    fn new(
        store_path: PathBuf,
        settings_path: PathBuf,
        tray: TrayIcon,
        brand_icon: egui::TextureHandle,
        hide_on_start: bool,
    ) -> Self {
        let mut wallpaper = WallpaperHost::new();
        let wallpaper_status = wallpaper.poll();
        let settings = AppSettings::load(&settings_path);
        let discord_rpc = DiscordRpcController::new(settings.discord_rpc);
        let page = Page::from_setting(&settings.last_page);
        if settings.auto_run {
            let _ = paperpc_platform_windows::system::set_autostart(true, settings.start_minimized);
        }
        let wallpaper_library_path = settings_path.with_file_name("wallpapers-library.json");
        let wallpaper_library = WallpaperLibrary::load(&wallpaper_library_path);
        let selected_wallpaper = wallpaper_library
            .entries
            .first()
            .map(|entry| entry.id.clone());
        let mods_state = paperpc_mods::load(&settings_path);
        let windhawk_catalog_cache = windhawk_catalog::load_catalog_cache(&settings_path);
        let windhawk_catalog = windhawk_catalog::curated_mods();
        let mut app = Self {
            store: ConfigStore::new(store_path),
            settings_path,
            settings,
            reset_confirm: false,
            hide_on_start,
            state: ConfigState::Missing,
            page,
            brand_icon,
            discord_rpc,
            theme: ThemeMode::System,
            image_fit: ImageFit::Cover,
            material: LiquidMaterial::default(),
            notchtiva: NotchtivaPlugin::new(),
            wallpaper,
            wallpaper_status,
            wallpaper_config: WallpaperConfig::default(),
            wallpaper_path: String::new(),
            wallpaper_library,
            wallpaper_library_path,
            selected_wallpaper,
            wallpaper_search: String::new(),
            wallpaper_sort: WallpaperSort::Newest,
            wallpaper_folder_filter: None,
            wallpaper_page: 0,
            wallpaper_textures: HashMap::new(),
            wallpaper_preview_errors: HashMap::new(),
            show_wallpaper_sites: false,
            wallpaper_preview_enlarged: false,
            video_preview: None,
            video_preview_texture: None,
            search_query: String::new(),
            catalog_filter: CatalogFilter::All,
            filter_open: false,
            list_view: false,
            details: None,
            customizations_for: None,
            customization_delete_confirm: None,
            customization_notice: None,
            profile_name_input: String::new(),
            profile_export_path: profiles::default_export_path("paperpc-profile")
                .to_string_lossy()
                .into_owned(),
            profile_import_path: String::new(),
            profile_export_widgets: true,
            profile_export_widget_options: true,
            profile_export_plugins: true,
            profile_export_wallpapers: true,
            profile_export_settings: true,
            profile_delete_confirm: None,
            profile_import: None,
            windhawk_status: None,
            windhawk_mods: Vec::new(),
            windhawk_catalog,
            windhawk_catalog_cache,
            windhawk_catalog_fetch: None,
            windhawk_catalog_status: None,
            windhawk_catalog_error: None,
            windhawk_catalog_search: String::new(),
            windhawk_catalog_filter: 0,
            windhawk_selected_curated: None,
            windhawk_operation_confirm: None,
            windhawk_operation_notice: None,
            windhawk_operation_log: Vec::new(),
            theme_yaml_text: String::new(),
            theme_yaml_name: None,
            theme_yaml_error: None,
            mods_state,
            mods_notice: None,
            mods_preview: None,
            notice: None,
            tray,
            tray_command: Arc::new(Mutex::new(None)),
            quit_requested: Arc::new(AtomicBool::new(false)),
            tray_handler_installed: false,
            tray_panel: false,
        };
        app.reload();
        app.select_active_library_entry();
        app.start_auto_update_check();
        app.sync_embedded_host();
        app.start_configured_wallpaper();
        app
    }

    fn select_active_library_entry(&mut self) {
        let Some(path) = self.wallpaper_config.path.as_ref() else {
            return;
        };
        if let Some(entry) = self
            .wallpaper_library
            .entries
            .iter()
            .find(|entry| entry.render_path.to_string_lossy() == path.as_str())
        {
            self.selected_wallpaper = Some(entry.id.clone());
        }
    }

    fn save_wallpaper_library(&mut self) {
        if let Err(error) = self.wallpaper_library.save(&self.wallpaper_library_path) {
            self.notice = Some(format!("Biblioteca de wallpapers: {error}"));
        }
    }

    fn ensure_wallpaper_texture(
        &mut self,
        ctx: &egui::Context,
        entry: &WallpaperEntry,
    ) -> Option<egui::TextureId> {
        self.ensure_wallpaper_texture_with(ctx, entry, entry.id.clone(), 480, 270, false)
    }

    fn ensure_wallpaper_texture_with(
        &mut self,
        ctx: &egui::Context,
        entry: &WallpaperEntry,
        key: String,
        max_width: u32,
        max_height: u32,
        prefer_render: bool,
    ) -> Option<egui::TextureId> {
        if let Some(texture) = self.wallpaper_textures.get(&key) {
            return Some(texture.id());
        }
        if self.wallpaper_preview_errors.contains_key(&key) {
            return None;
        }
        if entry.preview_source().is_none() {
            return None;
        }
        let image = if prefer_render {
            large_preview_image(entry, max_width, max_height)
        } else {
            preview_image(entry, max_width, max_height)
        };
        match image {
            Ok(image) => {
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width as usize, image.height as usize],
                    &image.pixels,
                );
                let texture = ctx.load_texture(
                    format!("paperpc-wallpaper-{key}"),
                    color,
                    egui::TextureOptions::LINEAR,
                );
                let id = texture.id();
                self.wallpaper_textures.insert(key, texture);
                Some(id)
            }
            Err(error) => {
                self.wallpaper_preview_errors.insert(key, error);
                None
            }
        }
    }

    fn remove_wallpaper_texture_cache(&mut self, id: &str) {
        self.wallpaper_textures.remove(id);
        self.wallpaper_textures.remove(&format!("{id}:large"));
        self.wallpaper_preview_errors.remove(id);
        self.wallpaper_preview_errors.remove(&format!("{id}:large"));
    }

    fn import_wallpaper_file(&mut self, path: PathBuf) {
        if path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
        {
            self.import_wallpaper_zip(path);
            return;
        }
        match self.wallpaper_library.add_path(&path) {
            Ok(entry) => {
                self.selected_wallpaper = Some(entry.id.clone());
                self.wallpaper_page = 0;
                self.wallpaper_folder_filter = None;
                self.remove_wallpaper_texture_cache(&entry.id);
                self.save_wallpaper_library();
                let detail = entry
                    .error
                    .as_ref()
                    .map(|error| format!(" ({error})"))
                    .unwrap_or_default();
                self.notice = Some(format!("Wallpaper adicionado: {}{detail}", entry.name));
            }
            Err(error) => self.notice = Some(format!("Adicionar wallpaper: {error}")),
        }
    }

    fn import_wallpaper_folder(&mut self, folder: PathBuf) {
        let before: BTreeSet<String> = self
            .wallpaper_library
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        let mut progress = |_directory: &std::path::Path| {};
        match self.wallpaper_library.add_folder(&folder, &mut progress) {
            Ok(errors) => {
                let added: Vec<WallpaperEntry> = self
                    .wallpaper_library
                    .entries
                    .iter()
                    .filter(|entry| !before.contains(&entry.id))
                    .cloned()
                    .collect();
                if let Some(entry) = added.last() {
                    self.selected_wallpaper = Some(entry.id.clone());
                }
                self.wallpaper_page = 0;
                self.wallpaper_folder_filter = None;
                self.wallpaper_textures.clear();
                self.wallpaper_preview_errors.clear();
                self.save_wallpaper_library();
                let mut message =
                    format!("Pasta adicionada: {} wallpaper(s) novo(s).", added.len());
                if !errors.is_empty() {
                    message.push_str(&format!(
                        " {} erro(s); primeiro: {}",
                        errors.len(),
                        errors[0]
                    ));
                }
                self.notice = Some(message);
            }
            Err(error) => self.notice = Some(format!("Adicionar pasta: {error}")),
        }
    }

    fn import_wallpaper_zip(&mut self, path: PathBuf) {
        let before: BTreeSet<String> = self
            .wallpaper_library
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        match self.wallpaper_library.add_zip(&path) {
            Ok(errors) => {
                let added: Vec<WallpaperEntry> = self
                    .wallpaper_library
                    .entries
                    .iter()
                    .filter(|entry| !before.contains(&entry.id))
                    .cloned()
                    .collect();
                if let Some(entry) = added.last() {
                    self.selected_wallpaper = Some(entry.id.clone());
                }
                self.wallpaper_page = 0;
                self.wallpaper_folder_filter = None;
                self.wallpaper_textures.clear();
                self.wallpaper_preview_errors.clear();
                self.save_wallpaper_library();
                let mut message = format!("ZIP importado: {} wallpaper(s) novo(s).", added.len());
                if !errors.is_empty() {
                    message.push_str(&format!(
                        " {} erro(s); primeiro: {}",
                        errors.len(),
                        errors[0]
                    ));
                }
                self.notice = Some(message);
            }
            Err(error) => self.notice = Some(format!("Importar ZIP: {error}")),
        }
    }

    fn apply_wallpaper_entry(&mut self, entry: &WallpaperEntry) {
        if !entry.render_path.is_file() {
            self.notice = Some(format!(
                "Wallpaper indisponível: {}",
                entry.render_path.display()
            ));
            return;
        }
        let render_text = entry.render_path.to_string_lossy().into_owned();
        self.wallpaper_config.path = Some(render_text.clone());
        self.wallpaper_path = render_text;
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
        if self.wallpaper_status.active() {
            let _ = self.wallpaper.stop();
        }
        let options = WallpaperOptions::from_config(
            &self.wallpaper_config,
            self.settings.hardware_acceleration,
        );
        match self.wallpaper.start_with_options(&options) {
            Ok(()) => {
                self.notice = Some(format!("Wallpaper definido: {}", entry.name));
            }
            Err(error) => {
                self.notice = Some(format!("Não foi possível iniciar o wallpaper: {error}"));
            }
        }
        self.wallpaper_status = self.wallpaper.poll();
    }

    fn clear_active_wallpaper(&mut self) {
        self.notice = match self.wallpaper.stop() {
            Ok(()) => Some("Wallpaper removido do ambiente de trabalho.".to_owned()),
            Err(error) => Some(format!("Não foi possível parar o wallpaper: {error}")),
        };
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

    fn remove_library_entry(&mut self, id: &str) {
        let removed = self.wallpaper_library.entry(id).cloned();
        if self.wallpaper_library.remove(id) {
            self.remove_wallpaper_texture_cache(id);
            if removed.as_ref().is_some_and(|entry| {
                self.wallpaper_config
                    .path
                    .as_deref()
                    .is_some_and(|path| std::path::Path::new(path) == entry.render_path)
            }) {
                self.clear_active_wallpaper();
            }
            self.save_wallpaper_library();
            if self.selected_wallpaper.as_deref() == Some(id) {
                self.selected_wallpaper = self
                    .wallpaper_library
                    .entries
                    .first()
                    .map(|entry| entry.id.clone());
            }
            self.notice = Some("Wallpaper removido da biblioteca.".to_owned());
        }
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
        if !before.auto_update && self.settings.auto_update {
            self.start_auto_update_check();
        }
        if before.discord_rpc != self.settings.discord_rpc {
            self.discord_rpc.set_enabled(self.settings.discord_rpc);
        }
    }

    fn start_auto_update_check(&mut self) {
        if !self.settings.auto_update {
            return;
        }
        let executable = match std::env::current_exe() {
            Ok(path) => path,
            Err(error) => {
                self.notice = Some(format!(
                    "Auto Update: não foi possível localizar PaperPC.exe: {error}"
                ));
                return;
            }
        };
        let Some(install_dir) = executable.parent() else {
            self.notice =
                Some("Auto Update: não foi possível localizar a pasta de instalação.".into());
            return;
        };
        let setup = install_dir.join("PaperPC-Setup.exe");
        if !setup.is_file() {
            return;
        }
        let marker = update_check_marker_path(std::process::id());
        if let Err(error) =
            std::fs::create_dir_all(marker.parent().unwrap_or_else(|| std::path::Path::new(".")))
                .and_then(|()| std::fs::write(&marker, std::process::id().to_string()))
        {
            self.notice = Some(format!(
                "Auto Update: não foi possível preparar a verificação: {error}"
            ));
            return;
        }
        if let Err(error) = std::process::Command::new(setup)
            .arg("--check-update")
            .arg("--install-dir")
            .arg(install_dir)
            .arg("--current-version")
            .arg(env!("CARGO_PKG_VERSION"))
            .arg("--parent-pid")
            .arg(std::process::id().to_string())
            .spawn()
        {
            let cleanup = std::fs::remove_file(marker);
            self.notice = Some(match cleanup {
                Ok(()) => format!("Auto Update: não foi possível iniciar a verificação: {error}"),
                Err(cleanup_error) => format!(
                    "Auto Update: não foi possível iniciar a verificação: {error}; \
                     também não foi possível remover o marcador: {cleanup_error}"
                ),
            });
        }
    }

    fn poll_update_quit_request(&mut self, ctx: &egui::Context) {
        let app_data = local_app_data_dir().join("PaperPC");
        let request_path = app_data.join(format!("update-quit-{}.request", std::process::id()));
        match std::fs::read_to_string(&request_path) {
            Ok(content) if content.trim() == std::process::id().to_string() => {
                if let Err(error) = std::fs::remove_file(&request_path) {
                    self.notice = Some(format!(
                        "Auto Update: não foi possível consumir o pedido de fecho: {error}"
                    ));
                    return;
                }
                self.quit_requested.store(true, Ordering::Release);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                self.notice = Some(format!(
                    "Auto Update: falha ao consultar o pedido de fecho: {error}"
                ));
            }
        }
        match update_check_marker_path(std::process::id()).try_exists() {
            Ok(true) => ctx.request_repaint_after(Duration::from_secs(1)),
            Ok(false) => {}
            Err(error) => {
                self.notice = Some(format!("Auto Update: falha ao consultar o estado: {error}"));
            }
        }
    }

    fn reset_all_settings(&mut self) {
        let _ = self.wallpaper.stop();
        self.wallpaper_status = self.wallpaper.poll();
        let _ = self.notchtiva.stop();
        let _ = paperpc_platform_windows::system::set_autostart(false, false);
        self.settings = AppSettings::default();
        self.discord_rpc.set_enabled(false);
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

    fn install_tray_handler(&mut self, ctx: &egui::Context) {
        if self.tray_handler_installed {
            return;
        }

        let tray_context = ctx.clone();
        let tray_command = Arc::clone(&self.tray_command);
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
                } | TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Up,
                    ..
                }
            );
            if show {
                *tray_command
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(TrayCommand::ShowPanel);
                tray_context.request_repaint();
            }
        }));
        self.tray_handler_installed = true;
    }

    fn drain_tray_commands(&mut self, ctx: &egui::Context) {
        let command = self
            .tray_command
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        match command {
            Some(TrayCommand::ShowPanel) => self.set_tray_panel(ctx, true),
            Some(TrayCommand::TogglePause) => {
                if self.wallpaper_status.active() {
                    self.wallpaper.toggle_pause();
                }
            }
            Some(TrayCommand::ToggleMute) => {
                if let Some(muted) = self.wallpaper.toggle_mute() {
                    self.notice = Some(if muted {
                        self.tr("Áudio do wallpaper silenciado.", "Wallpaper audio muted.")
                            .to_owned()
                    } else {
                        self.tr("Áudio do wallpaper reativado.", "Wallpaper audio unmuted.")
                            .to_owned()
                    });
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

    fn set_tray_panel(&mut self, ctx: &egui::Context, show: bool) {
        self.tray_panel = show;
        if show {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(340.0, 400.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(380.0, 450.0)));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(900.0, 640.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(1180.0, 760.0)));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn queue_tray_command(&self, command: TrayCommand) {
        *self
            .tray_command
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(command);
    }

    fn set_page(&mut self, page: Page) {
        self.page = page;
        self.settings.last_page = page.setting_key().to_owned();
        if let Err(error) = self.settings.save(&self.settings_path) {
            self.notice = Some(format!("Não foi possível guardar a última aba: {error}"));
        }
    }

    fn stop_video_preview(&mut self) {
        self.video_preview_texture = None;
        if let Some(mut preview) = self.video_preview.take() {
            if let Err(error) = preview.stop() {
                self.notice = Some(format!("Preview de vídeo: {error}"));
            }
        }
    }

    fn show_tray_panel(&mut self, ctx: &egui::Context) {
        let dark = self.ui_dark(ctx);
        let active = self.wallpaper_status.active();
        let paused = self.wallpaper_status.paused;
        let muted = self.wallpaper.is_muted();
        let can_mute = active && self.wallpaper_config.sound && self.wallpaper_config.volume > 0;
        let en = self.settings.is_english();
        let status = wallpaper_status_label(&self.wallpaper_status, en);
        let pause_label = match (paused, en) {
            (true, false) => "Retomar wallpaper",
            (true, true) => "Resume wallpaper",
            (false, false) => "Pausar wallpaper",
            (false, true) => "Pause wallpaper",
        };
        let mute_label = match (muted, en) {
            (true, false) => "Reativar áudio",
            (true, true) => "Unmute audio",
            (false, false) => "Silenciar áudio",
            (false, true) => "Mute audio",
        };
        let subtitle = self.tr(
            "Controlos rápidos em segundo plano",
            "Quick background controls",
        );
        let wallpaper_title = self.tr("Wallpaper", "Wallpaper");
        let stop_label = self.tr("Parar wallpaper", "Stop wallpaper");
        let open_label = self.tr("Abrir interface", "Open interface");
        let quit_label = self.tr("Fechar aplicação", "Quit application");
        let unavailable = self.tr("Não há wallpaper activo", "No wallpaper is active");
        let fill = if dark {
            Color32::from_rgb(18, 21, 28)
        } else {
            Color32::from_rgb(242, 245, 250)
        };
        let card_fill = if dark {
            Color32::from_rgb(29, 34, 43)
        } else {
            Color32::WHITE
        };
        let text = if dark {
            Color32::from_rgb(239, 242, 248)
        } else {
            Color32::from_rgb(31, 39, 51)
        };

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    ui.heading(RichText::new("PaperPC").size(23.0).strong().color(text));
                    ui.label(RichText::new(subtitle).color(if dark {
                        Color32::from_rgb(164, 174, 190)
                    } else {
                        Color32::from_rgb(100, 111, 128)
                    }));
                    ui.add_space(13.0);

                    egui::Frame::new()
                        .fill(card_fill)
                        .stroke(Stroke::new(
                            1.0_f32,
                            if dark {
                                Color32::from_rgb(53, 62, 76)
                            } else {
                                Color32::from_rgb(222, 228, 237)
                            },
                        ))
                        .corner_radius(CornerRadius::same(11))
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.label(RichText::new(wallpaper_title).strong().color(text));
                            ui.add_space(3.0);
                            ui.label(if active {
                                status
                            } else {
                                unavailable.to_owned()
                            });
                        });

                    ui.add_space(12.0);
                    if ui
                        .add_enabled(
                            active,
                            egui::Button::new(pause_label)
                                .min_size(Vec2::new(ui.available_width(), 36.0)),
                        )
                        .clicked()
                    {
                        self.queue_tray_command(TrayCommand::TogglePause);
                        ctx.request_repaint();
                    }
                    ui.add_space(6.0);
                    if ui
                        .add_enabled(
                            can_mute,
                            egui::Button::new(mute_label)
                                .min_size(Vec2::new(ui.available_width(), 36.0)),
                        )
                        .clicked()
                    {
                        self.queue_tray_command(TrayCommand::ToggleMute);
                        ctx.request_repaint();
                    }
                    ui.add_space(7.0);
                    if ui
                        .add_enabled(
                            active,
                            egui::Button::new(stop_label)
                                .min_size(Vec2::new(ui.available_width(), 36.0)),
                        )
                        .clicked()
                    {
                        self.queue_tray_command(TrayCommand::Stop);
                        ctx.request_repaint();
                    }

                    ui.add_space(10.0);
                    if ui
                        .add_sized(
                            Vec2::new(ui.available_width(), 40.0),
                            egui::Button::new(RichText::new(open_label).strong())
                                .fill(Color32::from_rgb(38, 111, 206)),
                        )
                        .clicked()
                    {
                        self.set_tray_panel(ctx, false);
                    }
                    ui.add_space(5.0);
                    if ui
                        .add_sized(
                            Vec2::new(ui.available_width(), 34.0),
                            egui::Button::new(quit_label),
                        )
                        .clicked()
                    {
                        self.quit_requested.store(true, Ordering::Release);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
    }

    fn sync_tray(&self, status: &WallpaperStatus) {
        let label = wallpaper_status_label(status, self.settings.is_english());
        let muted = self.wallpaper.is_muted();
        let _ = self.tray.set_tooltip(Some(format!(
            "PaperPC — {label}{}",
            if muted {
                self.tr(" · sem som", " · muted")
            } else {
                ""
            }
        )));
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
            ui.painter().image(
                self.brand_icon.id(),
                logo_rect.shrink(4.0),
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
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
                (Page::Mods, UiIcon::Mods, "Mods"),
                (Page::Windhawk, UiIcon::Mods, "Windhawk"),
                (Page::Profiles, UiIcon::Users, self.tr("Perfis", "Profiles")),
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
                        self.set_page(page);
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
                        "Checks stable GitHub releases; asks before installing and restarting."
                    } else {
                        "Verifica releases estáveis e pede confirmação antes de instalar e reiniciar."
                    })
                    .size(10.5)
                    .color(Color32::from_rgb(145, 157, 175)),
                );
                columns[1].checkbox(&mut settings.discord_rpc, "Discord Rich Presence");
                columns[1].label(
                    RichText::new(if en {
                        "Optional activity with website and GitHub buttons; no Discord server is required."
                    } else {
                        "Actividade opcional com botões para o site e GitHub; não requer servidor Discord."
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
        ui.add_space(12.0);
        if self.windhawk_status.is_none() {
            let status = crate::modifications::detect_installation();
            if matches!(
                &status,
                crate::modifications::WindhawkStatus::Installed { .. }
            ) {
                self.windhawk_mods = crate::modifications::list_mods(&status);
            }
            self.windhawk_status = Some(status);
        }
        let windhawk_status = self
            .windhawk_status
            .clone()
            .unwrap_or(crate::modifications::WindhawkStatus::NotInstalled);
        let windhawk_line = match &windhawk_status {
            crate::modifications::WindhawkStatus::Installed { root, portable, .. } => {
                if en {
                    format!(
                        "Windhawk detected: {} ({})",
                        root.display(),
                        if *portable { "portable" } else { "registry" }
                    )
                } else {
                    format!(
                        "Windhawk detetado: {} ({})",
                        root.display(),
                        if *portable { "portátil" } else { "registo" }
                    )
                }
            }
            _ => {
                if en {
                    "Windhawk not detected. Install Windhawk (GPL-3.0) separately to use modifications; PaperPC does not redistribute it.".to_owned()
                } else {
                    "Windhawk não detetado. Instala o Windhawk (GPL-3.0) separadamente para usar modificações; o PaperPC não o redistribui.".to_owned()
                }
            }
        };
        let mut open_windhawk_page = false;
        card_frame(tint).show(ui, |ui| {
            ui.label(
                RichText::new(if en {
                    "Modifications"
                } else {
                    "Modificações"
                })
                .size(15.0)
                .strong(),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(if en {
                    "Enabling modifications allows hooking/DLL injection into Explorer, the taskbar, the Start menu, the cursor and other system components through Windhawk integration. Use at your own risk: it may cause instability or security problems, and PaperPC is not responsible for viruses or damage. It remains disabled by default."
                } else {
                    "Ligar modificações permite hooking/DLL injection no Explorer, taskbar, menu Iniciar, cursor e outros componentes do sistema através da integração Windhawk. É usado por tua conta e risco: pode causar instabilidade ou problemas de segurança, e o PaperPC não se responsabiliza por vírus ou danos. Mantém-se desligado por omissão."
                })
                .size(11.0)
                .color(Color32::from_rgb(255, 190, 150)),
            );
            ui.add_space(8.0);
            ui.checkbox(
                &mut settings.modifications_acknowledged,
                if en {
                    "I understand the risks and want to enable modifications"
                } else {
                    "Entendo os riscos e quero ativar as modificações"
                },
            );
            if !settings.modifications_acknowledged {
                settings.modifications_enabled = false;
            }
            ui.add_enabled(
                settings.modifications_acknowledged,
                egui::Checkbox::new(
                    &mut settings.modifications_enabled,
                    if en {
                        "Enable modifications (hooking/DLL injection via Windhawk)"
                    } else {
                        "Ativar modificações (hooking/DLL injection via Windhawk)"
                    },
                ),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(if settings.modifications_enabled {
                    if en {
                        "Modifications enabled - use the Windhawk page to manage mods; every operation still requires explicit confirmation."
                    } else {
                        "Modificações ativadas - usa a página Windhawk para gerir mods; cada operação continua a exigir confirmação explícita."
                    }
                } else if en {
                    "Modifications disabled (project rule: no hooks by default)"
                } else {
                    "Modificações desativadas (regra do projeto: sem hooks por omissão)"
                })
                    .size(11.0)
                    .color(Color32::from_rgb(151, 172, 197)),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(windhawk_line)
                    .size(11.0)
                    .color(Color32::from_rgb(151, 172, 197)),
            );
            if matches!(
                &windhawk_status,
                crate::modifications::WindhawkStatus::Installed { .. }
            ) {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(
                    RichText::new(if en {
                        format!(
                            "{} mod(s) installed in Windhawk (read-only inventory).",
                            self.windhawk_mods.len()
                        )
                    } else {
                        format!(
                            "{} mod(s) instalados no Windhawk (inventário só de leitura).",
                            self.windhawk_mods.len()
                        )
                    })
                    .size(11.0)
                    .color(Color32::from_rgb(163, 181, 203)),
                );
                ui.label(
                    RichText::new(if en {
                        "Use the Windhawk page to browse the verified catalog, inspect installed mods and open Windhawk for manual operations. PaperPC does not write to Windhawk's registry or internal storage."
                    } else {
                        "Usa a página Windhawk para consultar o catálogo verificado, ver os mods instalados e abrir o Windhawk para operações manuais. A PaperPC não escreve no registo nem no armazenamento interno do Windhawk."
                    })
                    .size(11.0)
                    .color(Color32::from_rgb(151, 172, 197)),
                );
                ui.add_space(6.0);
                if action_button(
                    ui,
                    UiIcon::Mods,
                    if en {
                        "Open Windhawk page"
                    } else {
                        "Abrir página Windhawk"
                    },
                )
                .clicked()
                {
                    open_windhawk_page = true;
                }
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
        if open_windhawk_page {
            self.set_page(Page::Windhawk);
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
        let status = self.wallpaper_status.clone();
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new("Add wallpaper").strong())
                        .fill(Color32::from_rgb(214, 94, 38)),
                )
                .clicked()
            {
                if let Some(path) = paperpc_platform_windows::system::pick_file_dialog(if en {
                    "Add wallpaper"
                } else {
                    "Adicionar wallpaper"
                }) {
                    self.import_wallpaper_file(path);
                }
            }
            if ui.button("Add folder").clicked() {
                if let Some(folder) = paperpc_platform_windows::system::pick_folder_dialog(if en {
                    "Add wallpapers folder"
                } else {
                    "Adicionar pasta de wallpapers"
                }) {
                    self.import_wallpaper_folder(folder);
                }
            }
            if ui
                .button(if en {
                    "Where to find wallpapers"
                } else {
                    "Onde encontrar wallpapers"
                })
                .clicked()
            {
                self.show_wallpaper_sites = true;
            }
        });
        ui.add_space(8.0);
        let total_w = ui.available_width();
        let right_w = (total_w * 0.36)
            .clamp(310.0, 430.0)
            .min((total_w - 300.0).max(260.0));
        let left_w = (total_w - right_w - 16.0).max(280.0);
        let panel_height = ui.available_height().max(560.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, panel_height),
                Layout::top_down(Align::Min),
                |ui| {
                    self.show_wallpaper_library_panel(ui, left_w);
                },
            );
            ui.add_space(16.0);
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, panel_height),
                Layout::top_down(Align::Min),
                |ui| {
                    self.show_selected_wallpaper_panel(ui, right_w, &status);
                },
            );
        });
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(4.0);
        let running = if en {
            format!("{} playing/paused monitor(s)", status.running)
        } else {
            format!("{} monitor(es) em reprodução/pausa", status.running)
        };
        ui.label(
            RichText::new(format!(
                "{} · {} · {}",
                wallpaper_status_label(&status, en),
                running,
                if self.wallpaper_config.sound {
                    if en {
                        "Sound: On"
                    } else {
                        "Som: Ligado"
                    }
                } else if en {
                    "Sound: Off"
                } else {
                    "Som: Desligado"
                }
            ))
            .size(11.0),
        );
        if let Some(entry) = self
            .selected_wallpaper
            .as_deref()
            .and_then(|id| self.wallpaper_library.entry(id))
            .cloned()
        {
            ui.label(
                RichText::new(format!(
                    "{} · FPS configurado: {}{}",
                    format_entry_summary(&entry, en),
                    fps_label(self.wallpaper_config.fps, en),
                    if entry.shader_count > 0 {
                        format!(" · {} shader(s)", entry.shader_count)
                    } else {
                        String::new()
                    }
                ))
                .size(10.0)
                .color(Color32::from_rgb(150, 156, 170)),
            );
        }
    }

    fn show_wallpaper_library_panel(&mut self, ui: &mut egui::Ui, width: f32) {
        let en = self.settings.is_english();
        ui.label(
            RichText::new(if en { "Library" } else { "Biblioteca" })
                .size(20.0)
                .strong(),
        );
        ui.label(
            RichText::new(if en {
                "Bring your own live wallpapers."
            } else {
                "Adiciona os teus wallpapers (imagens, vídeo, GIF, PKG ou projetos)."
            })
            .size(10.5)
            .color(Color32::from_rgb(150, 156, 170)),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let search_w = (width * 0.42).clamp(130.0, 250.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.wallpaper_search)
                    .hint_text(if en {
                        "Search by filename"
                    } else {
                        "Pesquisar por nome"
                    })
                    .desired_width(search_w),
            );
            egui::ComboBox::from_id_salt("wallpaper-sort")
                .selected_text(self.wallpaper_sort.label(en))
                .width(150.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.wallpaper_sort,
                        WallpaperSort::Newest,
                        WallpaperSort::Newest.label(en),
                    );
                    ui.selectable_value(
                        &mut self.wallpaper_sort,
                        WallpaperSort::Name,
                        WallpaperSort::Name.label(en),
                    );
                    ui.selectable_value(
                        &mut self.wallpaper_sort,
                        WallpaperSort::Size,
                        WallpaperSort::Size.label(en),
                    );
                });
        });
        let folders: BTreeSet<PathBuf> = self
            .wallpaper_library
            .entries
            .iter()
            .map(|entry| entry.folder.clone())
            .collect();
        if self
            .wallpaper_folder_filter
            .as_ref()
            .is_some_and(|folder| !folders.contains(folder))
        {
            self.wallpaper_folder_filter = None;
        }
        egui::ComboBox::from_id_salt("wallpaper-folder")
            .selected_text(
                self.wallpaper_folder_filter
                    .as_ref()
                    .map(|folder| folder_label(folder))
                    .unwrap_or_else(|| {
                        if en {
                            "All folders".to_owned()
                        } else {
                            "Todas as pastas".to_owned()
                        }
                    }),
            )
            .width((width - 8.0).max(160.0))
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.wallpaper_folder_filter,
                    None,
                    if en { "All folders" } else { "Todas as pastas" },
                );
                for folder in &folders {
                    ui.selectable_value(
                        &mut self.wallpaper_folder_filter,
                        Some(folder.clone()),
                        folder_label(folder),
                    );
                }
            });
        ui.add_space(6.0);

        let query = self.wallpaper_search.trim().to_lowercase();
        let mut entries: Vec<WallpaperEntry> = self
            .wallpaper_library
            .entries
            .iter()
            .filter(|entry| {
                let matches_query = query.is_empty()
                    || entry.name.to_lowercase().contains(&query)
                    || entry
                        .render_path
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&query);
                let matches_folder = self
                    .wallpaper_folder_filter
                    .as_ref()
                    .is_none_or(|folder| &entry.folder == folder);
                matches_query && matches_folder
            })
            .cloned()
            .collect();
        match self.wallpaper_sort {
            WallpaperSort::Newest => entries.sort_by(|a, b| {
                b.added_at
                    .cmp(&a.added_at)
                    .then_with(|| a.name.cmp(&b.name))
            }),
            WallpaperSort::Name => {
                entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            }
            WallpaperSort::Size => entries.sort_by(|a, b| {
                b.file_size
                    .cmp(&a.file_size)
                    .then_with(|| a.name.cmp(&b.name))
            }),
        }
        if entries.is_empty() {
            card_frame(self.material.tint).show(ui, |ui| {
                ui.label(
                    RichText::new(if self.wallpaper_library.entries.is_empty() {
                        if en {
                            "Your library is empty. Use Add wallpaper or Add folder."
                        } else {
                            "A biblioteca está vazia. Usa Add wallpaper ou Add folder."
                        }
                    } else if en {
                        "No wallpapers match the search/filter."
                    } else {
                        "Nenhum wallpaper corresponde à pesquisa/filtro."
                    })
                    .size(12.0),
                );
            });
            return;
        }
        let page_size = 24usize;
        let pages = entries.len().div_ceil(page_size).max(1);
        if self.wallpaper_page >= pages {
            self.wallpaper_page = pages - 1;
        }
        let start = self.wallpaper_page * page_size;
        let end = (start + page_size).min(entries.len());
        let page_entries: Vec<WallpaperEntry> = entries[start..end].to_vec();
        let ctx = ui.ctx().clone();
        for entry in &page_entries {
            let _ = self.ensure_wallpaper_texture(&ctx, entry);
        }

        let dark = UI_DARK.load(Ordering::Acquire);
        let tile_w = 146.0_f32;
        let tile_h = 124.0_f32;
        let gap = 10.0_f32;
        let cols = (((width + gap) / (tile_w + gap)).floor() as usize).max(1);
        let mut clicked_selection: Option<String> = None;
        for chunk in page_entries.chunks(cols) {
            ui.horizontal(|ui| {
                for entry in chunk {
                    let selected = self.selected_wallpaper.as_deref() == Some(entry.id.as_str());
                    let active_entry =
                        self.wallpaper_status.active()
                            && self.wallpaper_config.path.as_deref().is_some_and(|path| {
                                std::path::Path::new(path) == entry.render_path
                            });
                    let texture_id = self
                        .wallpaper_textures
                        .get(&entry.id)
                        .map(|texture| texture.id());
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(tile_w, tile_h), egui::Sense::click());
                    let painter = ui.painter_at(rect);
                    let background = if dark {
                        Color32::from_rgb(28, 29, 34)
                    } else {
                        Color32::from_rgb(255, 255, 255)
                    };
                    let border = if selected {
                        Color32::from_rgb(232, 108, 48)
                    } else if response.hovered() {
                        Color32::from_rgb(120, 132, 152)
                    } else if dark {
                        Color32::from_rgb(55, 58, 68)
                    } else {
                        Color32::from_rgb(205, 212, 224)
                    };
                    painter.rect(
                        rect,
                        CornerRadius::same(9),
                        background,
                        Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, border),
                        egui::StrokeKind::Inside,
                    );
                    let thumb_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 6.0, rect.top() + 6.0),
                        egui::pos2(rect.right() - 6.0, rect.top() + 86.0),
                    );
                    painter.rect_filled(
                        thumb_rect,
                        CornerRadius::same(6),
                        Color32::from_rgb(10, 11, 15),
                    );
                    if let Some(texture_id) = texture_id {
                        painter.image(
                            texture_id,
                            thumb_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        painter.text(
                            thumb_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            if en { "No preview" } else { "Sem preview" },
                            egui::FontId::proportional(10.0),
                            Color32::from_rgb(145, 152, 166),
                        );
                    }
                    if active_entry {
                        let badge_rect = egui::Rect::from_min_size(
                            egui::pos2(thumb_rect.right() - 48.0, thumb_rect.top() + 5.0),
                            Vec2::new(43.0, 17.0),
                        );
                        painter.rect_filled(
                            badge_rect,
                            CornerRadius::same(4),
                            Color32::from_rgb(224, 104, 42),
                        );
                        painter.text(
                            badge_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            if en { "Active" } else { "Ativo" },
                            egui::FontId::proportional(9.0),
                            Color32::WHITE,
                        );
                    }
                    let text_color = ui
                        .visuals()
                        .override_text_color
                        .unwrap_or_else(|| ui.visuals().text_color());
                    painter.text(
                        egui::pos2(rect.left() + 8.0, rect.bottom() - 22.0),
                        egui::Align2::LEFT_CENTER,
                        truncate_with_ellipsis(&entry.name, 19),
                        egui::FontId::proportional(11.0),
                        text_color,
                    );
                    painter.text(
                        egui::pos2(rect.left() + 8.0, rect.bottom() - 8.0),
                        egui::Align2::LEFT_CENTER,
                        format!(
                            "{} · {}x{}",
                            media_kind_label(&entry.kind, en),
                            entry.width,
                            entry.height
                        ),
                        egui::FontId::proportional(8.8),
                        Color32::from_rgb(140, 147, 160),
                    );
                    if response.clicked() {
                        clicked_selection = Some(entry.id.clone());
                    }
                }
            });
            ui.add_space(gap);
        }
        if let Some(id) = clicked_selection {
            self.selected_wallpaper = Some(id);
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.wallpaper_page > 0,
                    egui::Button::new(if en { "Previous" } else { "Anterior" }),
                )
                .clicked()
            {
                self.wallpaper_page -= 1;
            }
            if ui
                .add_enabled(
                    self.wallpaper_page + 1 < pages,
                    egui::Button::new(if en { "Next" } else { "Seguinte" }),
                )
                .clicked()
            {
                self.wallpaper_page += 1;
            }
            ui.label(format!(
                "{} {} {}",
                if en { "Page" } else { "Página" },
                self.wallpaper_page + 1,
                if en {
                    format!("of {pages}")
                } else {
                    format!("de {pages}")
                }
            ));
        });
    }

    fn show_selected_wallpaper_panel(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        status: &WallpaperStatus,
    ) {
        let en = self.settings.is_english();
        let monitor_count = monitors().map(|list| list.len()).unwrap_or(1);
        let Some(entry) = self
            .selected_wallpaper
            .as_deref()
            .and_then(|id| self.wallpaper_library.entry(id))
            .cloned()
        else {
            ui.label(
                RichText::new(if en {
                    "Selected wallpaper"
                } else {
                    "Wallpaper selecionado"
                })
                .size(16.0)
                .strong(),
            );
            ui.label(
                RichText::new(if en {
                    "Select or add a wallpaper to preview it."
                } else {
                    "Seleciona ou adiciona um wallpaper para ver o preview."
                })
                .size(11.0)
                .color(Color32::from_rgb(150, 156, 170)),
            );
            return;
        };
        let ctx = ui.ctx().clone();
        let preview_id = self.ensure_wallpaper_texture(&ctx, &entry);
        let audio_badge = wallpaper_audio_badge(&entry, &self.wallpaper_config, en);
        let shader_badge = wallpaper_shader_badge(&entry, &self.wallpaper_config, en);

        let mut enlarge_requested = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if en {
                    "Selected wallpaper"
                } else {
                    "Wallpaper selecionado"
                })
                .size(16.0)
                .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(if en { "Enlarge" } else { "Ampliar" })
                    .on_hover_text(if en {
                        "Open a larger preview window"
                    } else {
                        "Abrir uma janela de pré-visualização maior"
                    })
                    .clicked()
                {
                    enlarge_requested = true;
                }
            });
        });
        if enlarge_requested {
            self.wallpaper_preview_enlarged = true;
        }
        ui.add_space(4.0);
        let preview_h = (width * 0.56).clamp(150.0, 230.0);
        let (preview_rect, _) =
            ui.allocate_exact_size(Vec2::new(width, preview_h), egui::Sense::hover());
        let painter = ui.painter_at(preview_rect);
        painter.rect_filled(
            preview_rect,
            CornerRadius::same(8),
            Color32::from_rgb(10, 11, 15),
        );
        if let Some(texture_id) = preview_id {
            painter.image(
                texture_id,
                preview_rect.shrink(2.0),
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let error_text = self
                .wallpaper_preview_errors
                .get(&entry.id)
                .cloned()
                .unwrap_or_else(|| {
                    if en {
                        "No preview available".to_owned()
                    } else {
                        "Sem pré-visualização disponível".to_owned()
                    }
                });
            painter.text(
                preview_rect.center(),
                egui::Align2::CENTER_CENTER,
                truncate_with_ellipsis(&error_text, 42),
                egui::FontId::proportional(10.5),
                Color32::from_rgb(150, 156, 170),
            );
        }
        paint_preview_audio_shader_badges(&painter, preview_rect, &audio_badge, &shader_badge);
        ui.add_space(4.0);
        ui.label(
            RichText::new(truncate_with_ellipsis(&entry.name, 38))
                .size(12.5)
                .strong(),
        );
        ui.label(
            RichText::new(format_entry_summary(&entry, en))
                .size(10.0)
                .color(Color32::from_rgb(150, 156, 170)),
        );
        if let Some(error) = &entry.error {
            ui.label(
                RichText::new(error)
                    .size(10.0)
                    .color(Color32::from_rgb(242, 156, 120)),
            );
        }
        if !entry.details.is_empty() {
            ui.label(
                RichText::new(&entry.details)
                    .size(10.0)
                    .color(Color32::from_rgb(150, 156, 170)),
            );
        }
        if entry.file_size > LARGE_WALLPAPER_BYTES {
            ui.label(
                RichText::new(if en {
                    format!(
                        "Wallpaper grande ({:.1} MB): considera o modo de descodificação \"sync\" para poupar RAM.",
                        entry.file_size as f64 / 1_048_576.0
                    )
                } else {
                    format!(
                        "Wallpaper grande ({:.1} MB): considera o modo de descodificação \"sync\" para poupar RAM.",
                        entry.file_size as f64 / 1_048_576.0
                    )
                })
                .size(10.0)
                .color(Color32::from_rgb(242, 190, 110)),
            );
        }
        ui.add_space(6.0);

        let mut wp = self.wallpaper_config.clone();
        let tint = self.material.tint;
        card_frame(tint).show(ui, |ui| {
            ui.label(if en { "Display" } else { "Display (monitor)" });
            egui::ComboBox::from_id_salt("wp-library-display")
                .selected_text(display_label(&wp.display, monitor_count, en))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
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
            ui.add_space(4.0);
            ui.label(if en {
                "Placement"
            } else {
                "Placement (posição)"
            });
            egui::ComboBox::from_id_salt("wp-library-placement")
                .selected_text(placement_label(wp.placement, en))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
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
            ui.add_space(4.0);
            ui.columns(2, |columns| {
                columns[0].label("FPS");
                egui::ComboBox::from_id_salt("wp-library-fps")
                    .selected_text(fps_label(wp.fps, en))
                    .width(columns[0].available_width())
                    .show_ui(&mut columns[0], |ui| {
                        for fps in [30u32, 60, 120, 0] {
                            ui.selectable_value(&mut wp.fps, fps, fps_label(fps, en));
                        }
                    });
                columns[1].label(if en { "Quality" } else { "Qualidade" });
                egui::ComboBox::from_id_salt("wp-library-quality")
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
            });
            ui.add_space(4.0);
            ui.label("GPU");
            egui::ComboBox::from_id_salt("wp-library-gpu")
                .selected_text(gpu_label(wp.gpu, en))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for gpu in [
                        WallpaperGpu::Auto,
                        WallpaperGpu::Integrated,
                        WallpaperGpu::Dedicated,
                    ] {
                        ui.selectable_value(&mut wp.gpu, gpu, gpu_label(gpu, en));
                    }
                });
            ui.add_space(4.0);
            let previous_volume = self.wallpaper_config.volume;
            ui.horizontal(|ui| {
                ui.checkbox(&mut wp.sound, if en { "Sound" } else { "Som" });
                ui.add_enabled(
                    wp.sound,
                    egui::Slider::new(&mut wp.volume, 0..=100).show_value(false),
                );
                ui.label(format!("{}%", wp.volume));
            });
            if wp.volume != previous_volume {
                self.wallpaper.set_volume(wp.volume);
            }
            if ui
                .button(if self.wallpaper.is_muted() {
                    if en {
                        "Unmute audio"
                    } else {
                        "Reativar áudio"
                    }
                } else {
                    if en {
                        "Mute audio"
                    } else {
                        "Silenciar áudio"
                    }
                })
                .on_hover_text(if en {
                    "Applies immediately, including when the window is in the background."
                } else {
                    "Aplica de imediato, mesmo com a janela em segundo plano."
                })
                .clicked()
            {
                if let Some(muted) = self.wallpaper.toggle_mute() {
                    self.notice = Some(if muted {
                        self.tr("Áudio do wallpaper silenciado.", "Wallpaper audio muted.")
                            .to_owned()
                    } else {
                        self.tr("Áudio do wallpaper reativado.", "Wallpaper audio unmuted.")
                            .to_owned()
                    });
                }
            }
            ui.add_space(4.0);
            ui.label(if en {
                "Shader effect"
            } else {
                "Efeito shader WGSL"
            });
            egui::ComboBox::from_id_salt("wp-library-effect")
                .selected_text(effect_label(&wp.effect, en))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for effect in WALLPAPER_EFFECTS {
                        ui.selectable_value(
                            &mut wp.effect,
                            (*effect).to_owned(),
                            effect_label(effect, en),
                        );
                    }
                });
        });
        self.wallpaper_config = wp;
        ui.add_space(8.0);
        let mut action: Option<&'static str> = None;
        let can_set = entry.exists();
        if ui
            .add_enabled(
                can_set,
                egui::Button::new(
                    RichText::new(if en { "Set wallpaper" } else { "Set wallpaper" }).strong(),
                )
                .fill(Color32::from_rgb(214, 94, 38)),
            )
            .clicked()
        {
            action = Some("set");
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(status.active(), egui::Button::new("Remove"))
                .clicked()
            {
                action = Some("remove");
            }
            if ui
                .add_enabled(
                    status.active(),
                    egui::Button::new(if status.paused {
                        if en {
                            "Resume"
                        } else {
                            "Retomar"
                        }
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
                .add_enabled(status.active(), egui::Button::new("Stop"))
                .clicked()
            {
                action = Some("stop");
            }
            if ui
                .add_enabled(
                    status.active() && self.wallpaper_config.sound,
                    egui::Button::new(if self.wallpaper.is_muted() {
                        if en {
                            "Unmute"
                        } else {
                            "Reativar som"
                        }
                    } else {
                        if en {
                            "Mute"
                        } else {
                            "Silenciar"
                        }
                    }),
                )
                .clicked()
            {
                if let Some(muted) = self.wallpaper.toggle_mute() {
                    self.notice = Some(if muted {
                        self.tr("Áudio do wallpaper silenciado.", "Wallpaper audio muted.")
                            .to_owned()
                    } else {
                        self.tr("Áudio do wallpaper reativado.", "Wallpaper audio unmuted.")
                            .to_owned()
                    });
                }
            }
        });
        if ui
            .button(if en {
                "Remove from library"
            } else {
                "Remover da biblioteca"
            })
            .clicked()
        {
            action = Some("delete");
        }
        match action {
            Some("set") => self.apply_wallpaper_entry(&entry),
            Some("remove") => self.clear_active_wallpaper(),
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
            Some("delete") => self.remove_library_entry(&entry.id),
            _ => {}
        }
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
    }

    fn refresh_windhawk_inventory(&mut self) -> usize {
        let status = crate::modifications::detect_installation();
        if matches!(
            &status,
            crate::modifications::WindhawkStatus::Installed { .. }
        ) {
            self.windhawk_mods = crate::modifications::list_mods(&status);
        } else {
            self.windhawk_mods.clear();
        }
        self.windhawk_status = Some(status);
        self.windhawk_mods.len()
    }

    fn show_windhawk(&mut self, ui: &mut egui::Ui) {
        use windhawk_catalog::{
            installed_mod, installed_state, update_available, InstalledState, Operation,
        };

        let en = self.settings.is_english();
        page_heading(
            ui,
            "WINDHAWK",
            "Windhawk",
            if en {
                "Windhawk executes the mods. PaperPC is the discovery, read-only inventory and hand-off interface: no registry/INI writes, no injection and no mods loaded into PaperPC."
            } else {
                "O Windhawk executa os mods. A PaperPC é a interface de descoberta, inventário só de leitura e encaminhamento: sem escrita no registo/INI, sem injeção e sem mods carregados na PaperPC."
            },
            "WINDHAWK",
        );
        let tint = self.material.tint;

        // Resultado de uma atualização de catálogo lançada em segundo plano.
        let mut fetch_result: Option<Result<windhawk_catalog::CatalogCache, String>> = None;
        let mut fetch_disconnected = false;
        if let Some(receiver) = &self.windhawk_catalog_fetch {
            match receiver.try_recv() {
                Ok(result) => fetch_result = Some(result),
                Err(mpsc::TryRecvError::Empty) => {
                    ui.ctx().request_repaint_after(Duration::from_millis(150));
                }
                Err(mpsc::TryRecvError::Disconnected) => fetch_disconnected = true,
            }
        }
        if let Some(result) = fetch_result {
            self.windhawk_catalog_fetch = None;
            match result {
                Ok(cache) => {
                    let count = cache.entries.len();
                    let missing = windhawk_catalog::missing_curated_ids(&cache);
                    self.windhawk_catalog_cache = Some(cache);
                    self.windhawk_catalog_error = None;
                    let message = if missing.is_empty() {
                        format!(
                            "{} {count}/{}",
                            self.tr("Catálogo oficial atualizado:", "Official catalog updated:"),
                            self.windhawk_catalog.len()
                        )
                    } else {
                        format!(
                            "{} {count}/{}; {}: {}",
                            self.tr("Catálogo oficial atualizado:", "Official catalog updated:"),
                            self.windhawk_catalog.len(),
                            self.tr("ausentes no catálogo", "missing from catalog"),
                            missing.join(", ")
                        )
                    };
                    self.windhawk_catalog_status = Some(message.clone());
                    self.windhawk_operation_log.push(message);
                }
                Err(error) => {
                    self.windhawk_catalog_status = None;
                    self.windhawk_catalog_error = Some(error.clone());
                    self.windhawk_operation_notice = Some(format!(
                        "{}: {error}",
                        self.tr("Falha no catálogo", "Catalog failure")
                    ));
                }
            }
        }
        if fetch_disconnected {
            self.windhawk_catalog_fetch = None;
            self.windhawk_catalog_error = Some(
                self.tr(
                    "A atualização do catálogo foi interrompida inesperadamente.",
                    "The catalog update was interrupted unexpectedly.",
                )
                .to_owned(),
            );
        }

        if self.windhawk_status.is_none() {
            self.refresh_windhawk_inventory();
        }
        let status = self
            .windhawk_status
            .clone()
            .unwrap_or(crate::modifications::WindhawkStatus::NotInstalled);
        let installed = self.windhawk_mods.clone();
        let cache = self.windhawk_catalog_cache.clone();
        let modifications_enabled = self.settings.modifications_enabled;

        let mut start_catalog_fetch = false;
        let mut cancel_catalog_fetch = false;
        let mut refresh_inventory = false;
        let mut select_mod: Option<String> = None;
        let mut request_operation: Option<Operation> = None;
        let mut confirm_operation = false;
        let mut cancel_operation = false;

        if let Some(notice) = self.windhawk_operation_notice.clone() {
            ui.add_space(10.0);
            egui::Frame::default()
                .fill(Color32::from_rgba_unmultiplied(48, 101, 153, 55))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(115, 176, 230, 75),
                ))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(notice).color(Color32::from_rgb(196, 216, 240)));
                });
        }

        // Consentimento explícito por operação, com passos manuais oficiais.
        if let Some((operation, target_id)) = self.windhawk_operation_confirm.clone() {
            if let Some(target) = self
                .windhawk_catalog
                .iter()
                .find(|candidate| candidate.id == target_id)
                .cloned()
            {
                ui.add_space(10.0);
                let mut confirmed = false;
                let mut cancelled = false;
                egui::Frame::default()
                    .fill(Color32::from_rgba_unmultiplied(120, 68, 24, 80))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(214, 143, 76)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(operation.title(en, &target.name))
                                .size(14.0)
                                .strong()
                                .color(Color32::from_rgb(255, 214, 170)),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(operation.consent_warning(en, &target.id))
                                .size(11.0)
                                .color(Color32::from_rgb(255, 205, 160)),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(if en {
                                "Manual steps in Windhawk (PaperPC does not perform the operation):"
                            } else {
                                "Passos manuais no Windhawk (a PaperPC não executa a operação):"
                            })
                            .size(11.0)
                            .strong(),
                        );
                        for step in operation.manual_steps(en, &target.id) {
                            ui.label(
                                RichText::new(step)
                                    .size(10.5)
                                    .color(Color32::from_rgb(205, 216, 232)),
                            );
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if action_button(
                                ui,
                                UiIcon::Mods,
                                if en {
                                    "Confirm and open Windhawk"
                                } else {
                                    "Confirmar e abrir Windhawk"
                                },
                            )
                            .clicked()
                            {
                                confirmed = true;
                            }
                            if action_button(
                                ui,
                                UiIcon::Trash,
                                if en { "Cancel" } else { "Cancelar" },
                            )
                            .clicked()
                            {
                                cancelled = true;
                            }
                        });
                    });
                if confirmed {
                    confirm_operation = true;
                }
                if cancelled {
                    cancel_operation = true;
                }
            } else {
                self.windhawk_operation_confirm = None;
            }
        }

        // 1. Estado e inventário read-only.
        ui.add_space(14.0);
        card_frame(tint).show(ui, |ui| {
            section_title(
                ui,
                UiIcon::Mods,
                self.tr("Estado do Windhawk", "Windhawk status"),
            );
            ui.add_space(6.0);
            let status_line = match &status {
                crate::modifications::WindhawkStatus::Installed { root, portable, .. } => {
                    if en {
                        format!(
                            "Windhawk detected at {} ({}). Engine version/path: {}",
                            root.display(),
                            if *portable { "portable" } else { "registry" },
                            match &status {
                                crate::modifications::WindhawkStatus::Installed { ini, .. } => ini
                                    .engine_path
                                    .as_deref()
                                    .unwrap_or("—"),
                                _ => "—",
                            }
                        )
                    } else {
                        format!(
                            "Windhawk detetado em {} ({}). Versão/caminho do motor: {}",
                            root.display(),
                            if *portable { "portátil" } else { "registo" },
                            match &status {
                                crate::modifications::WindhawkStatus::Installed { ini, .. } => ini
                                    .engine_path
                                    .as_deref()
                                    .unwrap_or("—"),
                                _ => "—",
                            }
                        )
                    }
                }
                crate::modifications::WindhawkStatus::NotInstalled => self
                    .tr(
                        "Windhawk não detetado. Instala o Windhawk (GPL-3.0) separadamente; a PaperPC não o redistribui nem executa mods.",
                        "Windhawk not detected. Install Windhawk (GPL-3.0) separately; PaperPC does not redistribute it or run mods.",
                    )
                    .to_owned(),
            };
            ui.label(
                RichText::new(status_line)
                    .size(11.0)
                    .color(Color32::from_rgb(186, 196, 210)),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(if en {
                    format!(
                        "Read-only local inventory: {} mod(s) installed. Windhawk executes the mods; PaperPC does not inject code, hook processes or load mods into its own processes.",
                        installed.len()
                    )
                } else {
                    format!(
                        "Inventário local só de leitura: {} mod(s) instalados. O Windhawk executa os mods; a PaperPC não injeta código, não faz hooks em processos nem carrega mods nos seus processos.",
                        installed.len()
                    )
                })
                .size(11.0)
                .color(Color32::from_rgb(151, 172, 197)),
            );
            ui.add_space(6.0);
            if action_button(
                ui,
                UiIcon::Mods,
                self.tr("Atualizar inventário", "Refresh inventory"),
            )
            .clicked()
            {
                refresh_inventory = true;
            }
        });

        // 2. Interface pública e limites honestos.
        ui.add_space(12.0);
        card_frame(tint).show(ui, |ui| {
            section_title(
                ui,
                UiIcon::Info,
                self.tr("Interface usada e limites", "Interface used and limits"),
            );
            ui.add_space(6.0);
            let lines: [&str; 4] = if en {
                [
                    "Catalog: official endpoint https://mods.windhawk.net/catalog.json, fetched only when you click the refresh button and cached locally.",
                    "Inventory: read-only observation of the local Windhawk installation (engine version and installed mod IDs/status); works offline for installed mods.",
                    "Management: Windhawk 1.7.3 exposes no documented CLI/API to install, enable, configure, update or remove mods; windhawk://mods/<id> only opens a mod in Windhawk 2.0+.",
                    "Therefore PaperPC never writes Windhawk's registry, INI or private storage. Each operation requires explicit confirmation, opens the official Windhawk app and shows the manual steps; the result is only confirmed by refreshing the read-only inventory.",
                ]
            } else {
                [
                    "Catálogo: endpoint oficial https://mods.windhawk.net/catalog.json, obtido apenas ao clicar em atualizar e guardado em cache local.",
                    "Inventário: observação só de leitura da instalação local do Windhawk (versão do motor e IDs/estado dos mods instalados); funciona offline para mods instalados.",
                    "Gestão: o Windhawk 1.7.3 não expõe CLI/API documentada para instalar, ativar, configurar, atualizar ou remover mods; windhawk://mods/<id> só abre um mod no Windhawk 2.0+.",
                    "Por isso a PaperPC nunca escreve no registo, INI ou armazenamento privado do Windhawk. Cada operação exige confirmação explícita, abre a aplicação oficial Windhawk e mostra os passos manuais; o resultado só é confirmado ao atualizar o inventário read-only.",
                ]
            };
            for line in lines {
                ui.label(
                    RichText::new(format!("• {line}"))
                        .size(10.5)
                        .color(Color32::from_rgb(163, 181, 203)),
                );
            }
        });

        // 3. Catálogo oficial (20 mods verificados).
        ui.add_space(12.0);
        card_frame(tint).show(ui, |ui| {
            section_title(
                ui,
                UiIcon::Search,
                self.tr("Catálogo oficial Windhawk", "Official Windhawk catalog"),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(if en {
                    "20 real mods verified against the official catalog and each mod's official source (ID, version, author, license, origin). Online refresh is optional and explicit; mods are never downloaded or run by PaperPC."
                } else {
                    "20 mods reais verificados no catálogo oficial e no código-fonte oficial de cada mod (ID, versão, autor, licença, origem). A atualização online é opcional e explícita; a PaperPC nunca descarrega nem executa os mods."
                })
                .size(11.0)
                .color(Color32::from_rgb(151, 172, 197)),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if self.windhawk_catalog_fetch.is_some() {
                    ui.spinner();
                    ui.label(
                        RichText::new(self.tr(
                            "A obter catálogo oficial…",
                            "Fetching official catalog…",
                        ))
                        .size(11.0)
                        .color(Color32::from_rgb(196, 216, 240)),
                    );
                    if action_button(ui, UiIcon::Trash, self.tr("Cancelar", "Cancel")).clicked() {
                        cancel_catalog_fetch = true;
                    }
                } else if action_button(
                    ui,
                    UiIcon::Search,
                    self.tr("Atualizar catálogo (online)", "Refresh catalog (online)"),
                )
                .clicked()
                {
                    start_catalog_fetch = true;
                }
                if let Some(cache) = &cache {
                    ui.label(
                        RichText::new(if en {
                            format!(
                                "Local cache: {}/{} mods",
                                cache.entries.len(),
                                self.windhawk_catalog.len()
                            )
                        } else {
                            format!(
                                "Cache local: {}/{} mods",
                                cache.entries.len(),
                                self.windhawk_catalog.len()
                            )
                        })
                        .size(10.5)
                        .color(Color32::from_rgb(145, 157, 175)),
                    );
                }
            });
            if let Some(status_text) = &self.windhawk_catalog_status {
                ui.label(
                    RichText::new(status_text)
                        .size(10.5)
                        .color(Color32::from_rgb(140, 210, 150)),
                );
            }
            if let Some(error) = &self.windhawk_catalog_error {
                ui.label(
                    RichText::new(error)
                        .size(11.0)
                        .color(Color32::from_rgb(255, 150, 130)),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(self.tr("Pesquisar", "Search"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.windhawk_catalog_search)
                        .desired_width(180.0)
                        .hint_text("ID, nome, autor"),
                );
                ui.add_space(8.0);
                let filter_label = match (self.windhawk_catalog_filter, en) {
                    (1, false) => "Instalados",
                    (1, true) => "Installed",
                    (2, false) => "Não instalados",
                    (2, true) => "Not installed",
                    (3, false) => "Com atualização",
                    (3, true) => "Update available",
                    (_, false) => "Todos",
                    (_, true) => "All",
                };
                let mut selected_filter = self.windhawk_catalog_filter;
                egui::ComboBox::from_id_salt("windhawk-curated-filter")
                    .selected_text(filter_label)
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        let labels: [&str; 4] = if en {
                            ["All", "Installed", "Not installed", "Update available"]
                        } else {
                            ["Todos", "Instalados", "Não instalados", "Com atualização"]
                        };
                        for (value, label) in labels.iter().enumerate() {
                            ui.selectable_value(&mut selected_filter, value as u8, *label);
                        }
                    });
                self.windhawk_catalog_filter = selected_filter;
            });
        });

        // Lista filtrada.
        let query = self.windhawk_catalog_search.trim().to_lowercase();
        let filter = self.windhawk_catalog_filter;
        let visible: Vec<windhawk_catalog::CuratedMod> = self
            .windhawk_catalog
            .iter()
            .filter(|entry| {
                let live = cache.as_ref().and_then(|cache| cache.live(&entry.id));
                let name = live
                    .map(|info| info.name.as_str())
                    .filter(|value| !value.is_empty())
                    .unwrap_or(entry.name.as_str());
                let author = live
                    .map(|info| info.author.as_str())
                    .filter(|value| !value.is_empty())
                    .unwrap_or(entry.author.as_str());
                let version = live
                    .map(|info| info.version.as_str())
                    .filter(|value| !value.is_empty())
                    .unwrap_or(entry.version.as_str());
                let matches_query = query.is_empty()
                    || entry.id.to_lowercase().contains(&query)
                    || name.to_lowercase().contains(&query)
                    || author.to_lowercase().contains(&query);
                let state = installed_state(&installed, &entry.id);
                let installed_version =
                    installed_mod(&installed, &entry.id).and_then(|item| item.version.as_deref());
                let has_update = update_available(installed_version, version);
                let matches_filter = match filter {
                    1 => state != InstalledState::NotInstalled,
                    2 => state == InstalledState::NotInstalled,
                    3 => has_update,
                    _ => true,
                };
                matches_query && matches_filter
            })
            .cloned()
            .collect();

        ui.add_space(12.0);
        card_frame(tint).show(ui, |ui| {
            ui.label(
                RichText::new(if en {
                    format!(
                        "{} mod(s) shown of {} verified; {} installed in the local Windhawk inventory.",
                        visible.len(),
                        self.windhawk_catalog.len(),
                        installed.len()
                    )
                } else {
                    format!(
                        "{} mod(s) mostrados de {} verificados; {} instalados no inventário local do Windhawk.",
                        visible.len(),
                        self.windhawk_catalog.len(),
                        installed.len()
                    )
                })
                .size(10.5)
                .color(Color32::from_rgb(145, 157, 175)),
            );
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("windhawk-curated-list")
                .max_height(300.0)
                .show(ui, |ui| {
                    for entry in &visible {
                        let live = cache.as_ref().and_then(|cache| cache.live(&entry.id));
                        let name = live
                            .map(|info| info.name.as_str())
                            .filter(|value| !value.is_empty())
                            .unwrap_or(entry.name.as_str());
                        let version = live
                            .map(|info| info.version.as_str())
                            .filter(|value| !value.is_empty())
                            .unwrap_or(entry.version.as_str());
                        let author = live
                            .map(|info| info.author.as_str())
                            .filter(|value| !value.is_empty())
                            .unwrap_or(entry.author.as_str());
                        let license = live
                            .and_then(|info| info.license.as_deref())
                            .filter(|value| !value.is_empty())
                            .unwrap_or(entry.license.as_str());
                        let state = installed_state(&installed, &entry.id);
                        let installed_version = installed_mod(&installed, &entry.id)
                            .and_then(|item| item.version.as_deref());
                        let has_update = update_available(installed_version, version);
                        let selected = self
                            .windhawk_selected_curated
                            .as_deref()
                            .is_some_and(|id| id == entry.id);
                        let row_frame = egui::Frame::default()
                            .fill(if selected {
                                Color32::from_rgb(79, 143, 247).gamma_multiply(0.18)
                            } else {
                                Color32::from_rgb(255, 255, 255).gamma_multiply(0.03)
                            })
                            .stroke(if selected {
                                Stroke::new(1.0_f32, Color32::from_rgb(79, 143, 247))
                            } else {
                                Stroke::NONE
                            })
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 6));
                        row_frame.show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if action_button(
                                    ui,
                                    UiIcon::Mods,
                                    if selected {
                                        if en { "Selected" } else { "Selecionado" }
                                    } else if en {
                                        "Select"
                                    } else {
                                        "Selecionar"
                                    },
                                )
                                .clicked()
                                {
                                    select_mod = Some(entry.id.clone());
                                }
                                ui.label(RichText::new(name).strong().size(12.5));
                                ui.label(
                                    RichText::new(format!("v{version}"))
                                        .size(10.5)
                                        .color(Color32::from_rgb(145, 149, 158)),
                                );
                                ui.label(
                                    RichText::new(entry.id.as_str())
                                        .monospace()
                                        .size(10.5)
                                        .color(Color32::from_rgb(151, 172, 197)),
                                );
                                status_badge(ui, state.label(en));
                                if has_update {
                                    status_badge(
                                        ui,
                                        if en {
                                            "Update available"
                                        } else {
                                            "Atualização disponível"
                                        },
                                    );
                                }
                                ui.label(
                                    RichText::new(if en {
                                        "Windhawk runtime"
                                    } else {
                                        "Runtime Windhawk"
                                    })
                                    .size(10.0)
                                    .color(Color32::from_rgb(151, 172, 197)),
                                );
                                ui.label(
                                    RichText::new(format!("{author} · {license}"))
                                        .size(10.0)
                                        .color(Color32::from_rgb(145, 157, 175)),
                                );
                            });
                        });
                        ui.add_space(4.0);
                    }
                    if visible.is_empty() {
                        ui.label(
                            RichText::new(self.tr(
                                "Nenhum mod corresponde ao filtro.",
                                "No mod matches the filter.",
                            ))
                            .size(11.0)
                            .color(Color32::from_rgb(151, 172, 197)),
                        );
                    }
                });
        });

        if let Some(id) = select_mod {
            let changed = self.windhawk_selected_curated.as_deref() != Some(id.as_str());
            self.windhawk_selected_curated = Some(id);
            self.windhawk_operation_confirm = None;
            if changed {
                self.theme_yaml_text.clear();
                self.theme_yaml_name = None;
                self.theme_yaml_error = None;
            }
        }

        // 4. Detalhes e operações manuais com consentimento.
        let selected = self
            .windhawk_selected_curated
            .as_deref()
            .and_then(|id| self.windhawk_catalog.iter().find(|entry| entry.id == id))
            .cloned();
        if let Some(entry) = selected {
            let live = cache
                .as_ref()
                .and_then(|cache| cache.live(&entry.id))
                .cloned();
            let name = live
                .as_ref()
                .map(|info| info.name.as_str())
                .filter(|value| !value.is_empty())
                .unwrap_or(entry.name.as_str())
                .to_owned();
            let version = live
                .as_ref()
                .map(|info| info.version.as_str())
                .filter(|value| !value.is_empty())
                .unwrap_or(entry.version.as_str())
                .to_owned();
            let verified_version = entry.version.clone();
            let author = live
                .as_ref()
                .map(|info| info.author.as_str())
                .filter(|value| !value.is_empty())
                .unwrap_or(entry.author.as_str())
                .to_owned();
            let license = live
                .as_ref()
                .and_then(|info| info.license.as_deref())
                .filter(|value| !value.is_empty())
                .unwrap_or(entry.license.as_str())
                .to_owned();
            let description = live
                .as_ref()
                .map(|info| info.description.as_str())
                .filter(|value| !value.is_empty())
                .unwrap_or(entry.description.as_str())
                .to_owned();
            let include = live
                .as_ref()
                .map(|info| info.include.clone())
                .filter(|items| !items.is_empty())
                .unwrap_or_else(|| entry.include.clone());
            let architecture = live
                .as_ref()
                .map(|info| info.architecture.clone())
                .filter(|items| !items.is_empty())
                .unwrap_or_else(|| entry.architecture.clone());
            let users = live.as_ref().map(|info| info.users).unwrap_or(entry.users);
            let rating = live
                .as_ref()
                .map(|info| info.rating)
                .unwrap_or(entry.rating);
            let state = installed_state(&installed, &entry.id);
            let installed_version = installed_mod(&installed, &entry.id)
                .and_then(|item| item.version.as_deref())
                .map(str::to_owned);
            let has_update = update_available(installed_version.as_deref(), &version);

            ui.add_space(12.0);
            card_frame(tint).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(name.as_str()).size(16.0).strong());
                    status_badge(ui, state.label(en));
                    status_badge(
                        ui,
                        if en {
                            "Executed by Windhawk"
                        } else {
                            "Executado pelo Windhawk"
                        },
                    );
                });
                ui.label(
                    RichText::new(format!("{}: {}", self.tr("ID", "ID"), entry.id))
                        .monospace()
                        .size(11.0)
                        .color(Color32::from_rgb(151, 172, 197)),
                );
                if !description.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(description.as_str())
                            .size(12.0)
                            .color(Color32::from_rgb(196, 206, 220)),
                    );
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "{}: {version}  ·  {}: {author}  ·  {}: {license}",
                        self.tr("Versão", "Version"),
                        self.tr("Autor", "Author"),
                        self.tr("Licença", "License"),
                    ))
                    .size(11.0),
                );
                if version != verified_version {
                    ui.label(
                        RichText::new(format!(
                            "{}: {} {} → {}",
                            self.tr("Catálogo oficial", "Official catalog"),
                            self.tr("versão verificada", "verified version"),
                            verified_version,
                            version
                        ))
                        .size(10.5)
                        .color(Color32::from_rgb(151, 172, 197)),
                    );
                }
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        self.tr("Origem da licença", "License source"),
                        entry.license_source
                    ))
                    .size(10.5)
                    .color(Color32::from_rgb(151, 172, 197)),
                );
                if let Some(installed_version) = &installed_version {
                    ui.label(
                        RichText::new(format!(
                            "{}: {installed_version}{}",
                            self.tr(
                                "Versão instalada (inventário local)",
                                "Installed version (local inventory)"
                            ),
                            if has_update {
                                if en {
                                    " — update available in catalog"
                                } else {
                                    " — atualização disponível no catálogo"
                                }
                            } else {
                                ""
                            }
                        ))
                        .size(11.0)
                        .color(if has_update {
                            Color32::from_rgb(240, 190, 120)
                        } else {
                            Color32::from_rgb(163, 181, 203)
                        }),
                    );
                }
                ui.label(
                    RichText::new(format!(
                        "{}: {}  ·  {}: {}  ·  {}: {users}  ·  {}: {rating}/10",
                        self.tr("Processos alvo", "Target processes"),
                        if include.is_empty() {
                            "—".to_owned()
                        } else {
                            include.join(", ")
                        },
                        self.tr("Arquitetura", "Architecture"),
                        if architecture.is_empty() {
                            "—".to_owned()
                        } else {
                            architecture.join(", ")
                        },
                        self.tr("Utilizadores (snapshot)", "Users (snapshot)"),
                        self.tr("Avaliação", "Rating"),
                    ))
                    .size(10.5)
                    .color(Color32::from_rgb(151, 172, 197)),
                );
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        self.tr("Página oficial", "Official page"),
                        entry.page_url
                    ))
                    .size(10.5)
                    .color(Color32::from_rgb(163, 181, 203)),
                );
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        self.tr("Código-fonte oficial", "Official source code"),
                        entry.source_url
                    ))
                    .size(10.5)
                    .color(Color32::from_rgb(163, 181, 203)),
                );
                if let Some(github) = &entry.github {
                    ui.label(
                        RichText::new(format!("GitHub: {github}"))
                            .size(10.5)
                            .color(Color32::from_rgb(145, 157, 175)),
                    );
                }
                if let Some(homepage) = &entry.homepage {
                    ui.label(
                        RichText::new(format!("Homepage: {homepage}"))
                            .size(10.5)
                            .color(Color32::from_rgb(145, 157, 175)),
                    );
                }
                ui.add_space(6.0);
                let validation = if state != InstalledState::NotInstalled {
                    if en {
                        "Tested on this machine: local inventory observed (read-only). Management operations through a supported Windhawk interface: blocked (Windhawk 1.7.3 has no such CLI/API)."
                    } else {
                        "Testado nesta máquina: inventário local observado (só leitura). Operações de gestão através de interface suportada do Windhawk: bloqueadas (o Windhawk 1.7.3 não tem essa CLI/API)."
                    }
                } else if en {
                    "Not tested on this machine (not in the local inventory). Metadata verified in the official catalog and source; manual operations were not executed."
                } else {
                    "Não testado nesta máquina (não está no inventário local). Metadados verificados no catálogo e fonte oficiais; as operações manuais não foram executadas."
                };
                ui.label(
                    RichText::new(validation)
                        .size(10.5)
                        .color(Color32::from_rgb(196, 216, 240)),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(if en {
                        "Management operations (Windhawk is the executor; each operation asks for explicit confirmation and opens Windhawk for manual completion):"
                    } else {
                        "Operações de gestão (o Windhawk é o executor; cada operação pede confirmação explícita e abre o Windhawk para conclusão manual):"
                    })
                    .size(11.0)
                    .color(Color32::from_rgb(163, 181, 203)),
                );
                if !modifications_enabled {
                    ui.label(
                        RichText::new(if en {
                            "Modifications are disabled. Accept the risk warning and enable Modifications in Settings before any install/enable/update/remove operation."
                        } else {
                            "As modificações estão desligadas. Aceita o aviso de risco e ativa Modificações em Configuração antes de qualquer operação de instalação/ativação/atualização/remoção."
                        })
                        .size(10.5)
                        .color(Color32::from_rgb(255, 190, 150)),
                    );
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let mut add_operation = |ui: &mut egui::Ui, operation: Operation, label: &str| {
                        if action_button(ui, UiIcon::Mods, label).clicked() {
                            request_operation = Some(operation);
                        }
                    };
                    if Operation::Install.available(state, has_update) {
                        add_operation(
                            ui,
                            Operation::Install,
                            self.tr("Instalar…", "Install…"),
                        );
                    }
                    if Operation::Enable.available(state, has_update) {
                        add_operation(ui, Operation::Enable, self.tr("Ativar…", "Enable…"));
                    }
                    if Operation::Disable.available(state, has_update) {
                        add_operation(
                            ui,
                            Operation::Disable,
                            self.tr("Desativar…", "Disable…"),
                        );
                    }
                    if Operation::Update.available(state, has_update) {
                        add_operation(
                            ui,
                            Operation::Update,
                            self.tr("Atualizar…", "Update…"),
                        );
                    }
                    if Operation::Configure.available(state, has_update) {
                        add_operation(
                            ui,
                            Operation::Configure,
                            self.tr("Configurar…", "Configure…"),
                        );
                    }
                    if Operation::Remove.available(state, has_update) {
                        add_operation(ui, Operation::Remove, self.tr("Remover…", "Remove…"));
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(
                    RichText::new(self.tr(
                        "Configuração YAML (dados; não aplicada)",
                        "YAML configuration (data; not applied)",
                    ))
                    .size(12.0)
                    .strong(),
                );
                ui.label(
                    RichText::new(if en {
                        format!(
                            "A YAML theme/configuration loaded here is associated with `{}` only as data. PaperPC never applies it or writes Windhawk settings; copy it and paste it into Windhawk's Settings tab under the mod's theme field (e.g. `theme`).",
                            entry.id
                        )
                    } else {
                        format!(
                            "Um tema/configuração YAML carregado aqui fica associado a `{}` apenas como dados. A PaperPC nunca o aplica nem escreve definições do Windhawk; copia-o e cola-o no separador Settings do Windhawk no campo de tema do mod (ex.: `theme`).",
                            entry.id
                        )
                    })
                    .size(11.0)
                    .color(Color32::from_rgb(151, 172, 197)),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if action_button(ui, UiIcon::Search, self.tr("Carregar YAML…", "Load YAML…"))
                        .clicked()
                    {
                        if let Some(path) =
                            paperpc_platform_windows::system::pick_theme_file_dialog(if en {
                                "Choose a YAML theme/configuration file"
                            } else {
                                "Escolher ficheiro YAML de tema/configuração"
                            })
                        {
                            match crate::modifications::load_theme_file(&path) {
                                Ok(text) => {
                                    self.theme_yaml_text = text;
                                    self.theme_yaml_name = path
                                        .file_name()
                                        .map(|name| name.to_string_lossy().into_owned());
                                    self.theme_yaml_error = None;
                                }
                                Err(error) => self.theme_yaml_error = Some(error),
                            }
                        }
                    }
                    if !self.theme_yaml_text.is_empty() {
                        if action_button(ui, UiIcon::Code, self.tr("Copiar YAML", "Copy YAML"))
                            .clicked()
                        {
                            ui.ctx().copy_text(self.theme_yaml_text.clone());
                            self.windhawk_operation_notice = Some(format!(
                                "{}: {} — {} `{}`",
                                self.tr(
                                    "YAML copiado (não aplicado)",
                                    "YAML copied (not applied)"
                                ),
                                self.theme_yaml_name.as_deref().unwrap_or("YAML"),
                                self.tr("associado a", "associated with"),
                                entry.id
                            ));
                        }
                        if action_button(ui, UiIcon::Trash, self.tr("Limpar YAML", "Clear YAML"))
                            .clicked()
                        {
                            self.theme_yaml_text.clear();
                            self.theme_yaml_name = None;
                            self.theme_yaml_error = None;
                        }
                    }
                });
                if let Some(name) = &self.theme_yaml_name {
                    ui.label(
                        RichText::new(if en {
                            format!(
                                "Loaded file: {name} — associated with `{}` (not applied)",
                                entry.id
                            )
                        } else {
                            format!(
                                "Ficheiro carregado: {name} — associado a `{}` (não aplicado)",
                                entry.id
                            )
                        })
                        .size(11.0)
                        .color(Color32::from_rgb(240, 190, 120)),
                    );
                }
                if let Some(error) = &self.theme_yaml_error {
                    ui.label(
                        RichText::new(error.as_str())
                            .size(11.0)
                            .color(Color32::from_rgb(255, 150, 130)),
                    );
                }
                if !self.theme_yaml_text.is_empty() {
                    let mut preview = self.theme_yaml_text.clone();
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("windhawk-curated-yaml-preview")
                        .max_height(140.0)
                        .show(ui, |ui| {
                            ui.add_enabled(
                                false,
                                egui::TextEdit::multiline(&mut preview)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(8),
                            );
                        });
                }
            });

            if let Some(operation) = request_operation {
                if !modifications_enabled {
                    self.windhawk_operation_confirm = None;
                    self.windhawk_operation_notice = Some(
                        self.tr(
                            "Operação bloqueada: aceita o aviso de risco e ativa Modificações em Configuração primeiro.",
                            "Operation blocked: accept the risk warning and enable Modifications in Settings first.",
                        )
                        .to_owned(),
                    );
                } else {
                    self.windhawk_operation_confirm = Some((operation, entry.id.clone()));
                    self.windhawk_operation_notice = Some(format!(
                        "{}: {} — {}",
                        self.tr(
                            "À espera de confirmação explícita",
                            "Waiting for explicit confirmation"
                        ),
                        operation.label(en),
                        entry.id
                    ));
                }
            }
        }

        // 5. Registo de resultados por operação desta sessão.
        ui.add_space(12.0);
        card_frame(tint).show(ui, |ui| {
            section_title(
                ui,
                UiIcon::Info,
                self.tr("Resultados das operações", "Operation results"),
            );
            if self.windhawk_operation_log.is_empty() {
                ui.label(
                    RichText::new(self.tr(
                        "Sem operações registadas nesta sessão.",
                        "No operations recorded in this session.",
                    ))
                    .size(11.0)
                    .color(Color32::from_rgb(151, 172, 197)),
                );
            } else {
                let start = self.windhawk_operation_log.len().saturating_sub(6);
                for line in &self.windhawk_operation_log[start..] {
                    ui.label(
                        RichText::new(line)
                            .size(10.5)
                            .color(Color32::from_rgb(186, 196, 210)),
                    );
                }
            }
        });

        // Aplicar ações depois de fechar os empréstimos da UI.
        if cancel_catalog_fetch {
            self.windhawk_catalog_fetch = None;
            self.windhawk_catalog_status = None;
            self.windhawk_catalog_error = None;
            self.windhawk_operation_notice = Some(
                self.tr(
                    "Atualização do catálogo cancelada; a cache anterior foi mantida.",
                    "Catalog refresh cancelled; the previous cache was kept.",
                )
                .to_owned(),
            );
        }
        if start_catalog_fetch && self.windhawk_catalog_fetch.is_none() {
            let (sender, receiver) = mpsc::channel();
            let settings_path = self.settings_path.clone();
            thread::spawn(move || {
                let result = windhawk_catalog::refresh_catalog_with(&settings_path, |url| {
                    paperpc_platform_windows::http::get_text_ok(
                        url,
                        windhawk_catalog::MAX_CATALOG_BYTES,
                        15_000,
                    )
                });
                let _ = sender.send(result);
            });
            self.windhawk_catalog_fetch = Some(receiver);
            self.windhawk_catalog_status = Some(
                self.tr("A obter catálogo oficial…", "Fetching official catalog…")
                    .to_owned(),
            );
            self.windhawk_catalog_error = None;
        }
        if refresh_inventory {
            let count = self.refresh_windhawk_inventory();
            let message = format!(
                "{}: {count} {}",
                self.tr(
                    "Inventário atualizado (read-only)",
                    "Inventory refreshed (read-only)"
                ),
                self.tr("mod(s) instalados", "mod(s) installed")
            );
            self.windhawk_operation_notice = Some(message.clone());
            self.windhawk_operation_log.push(message);
        }
        if cancel_operation {
            self.windhawk_operation_confirm = None;
            self.windhawk_operation_notice = Some(
                self.tr(
                    "Operação cancelada; nada foi alterado.",
                    "Operation cancelled; nothing was changed.",
                )
                .to_owned(),
            );
        }
        if confirm_operation {
            let pending = self.windhawk_operation_confirm.take();
            if let Some((operation, target_id)) = pending {
                if !self.settings.modifications_enabled {
                    self.windhawk_operation_notice = Some(
                        self.tr(
                            "Operação bloqueada: ativa Modificações em Configuração primeiro.",
                            "Operation blocked: enable Modifications in Settings first.",
                        )
                        .to_owned(),
                    );
                } else {
                    let root = match &status {
                        crate::modifications::WindhawkStatus::Installed { root, .. } => {
                            Some(root.clone())
                        }
                        crate::modifications::WindhawkStatus::NotInstalled => None,
                    };
                    let Some(root) = root else {
                        let message = self
                            .tr(
                                "Windhawk não instalado/detetado; nenhuma operação foi feita.",
                                "Windhawk not installed/detected; no operation was performed.",
                            )
                            .to_owned();
                        self.windhawk_operation_notice = Some(message.clone());
                        self.windhawk_operation_log.push(message);
                        return;
                    };
                    let name = self
                        .windhawk_catalog
                        .iter()
                        .find(|entry| entry.id == target_id)
                        .map(|entry| entry.name.clone())
                        .unwrap_or_else(|| target_id.clone());
                    self.windhawk_operation_notice = Some(format!(
                        "{} {} — {}",
                        self.tr("A abrir o Windhawk para", "Opening Windhawk for"),
                        operation.label(en),
                        name
                    ));
                    match paperpc_platform_windows::system::open_windhawk(&root) {
                        Ok(()) => {
                            let message = format!(
                                "{}: {} → {}. {}",
                                self.tr("Operação", "Operation"),
                                operation.label(en),
                                target_id,
                                self.tr(
                                    "Windhawk aberto; conclui os passos manuais e clica em Atualizar inventário. A PaperPC não alterou o mod.",
                                    "Windhawk opened; complete the manual steps and click Refresh inventory. PaperPC did not change the mod."
                                )
                            );
                            self.windhawk_operation_notice = Some(message.clone());
                            self.windhawk_operation_log.push(message);
                        }
                        Err(error) => {
                            let message = format!(
                                "{} ({}): {error}",
                                self.tr("Falha ao abrir o Windhawk", "Failed to open Windhawk"),
                                operation.label(en)
                            );
                            self.windhawk_operation_notice = Some(message.clone());
                            self.windhawk_operation_log.push(message);
                        }
                    }
                }
            }
        }
    }

    fn show_mods(&mut self, ui: &mut egui::Ui) {
        let en = self.settings.is_english();
        page_heading(
            ui,
            "PAPERPC",
            if en { "PaperPC Mods" } else { "Mods PaperPC" },
            if en {
                "PaperPC declarative mods, imported Windhawk themes/configurations (data only) and honest Windhawk compatibility."
            } else {
                "Mods declarativos PaperPC, temas/configurações Windhawk importados (apenas dados) e compatibilidade honesta com o Windhawk."
            },
            "MODS",
        );
        let tint = self.material.tint;
        if let Some(notice) = self.mods_notice.clone() {
            ui.add_space(10.0);
            egui::Frame::default()
                .fill(Color32::from_rgba_unmultiplied(48, 101, 153, 55))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(115, 176, 230, 75),
                ))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(notice).color(Color32::from_rgb(196, 216, 240)));
                });
        }

        // 1. Importar.
        ui.add_space(14.0);
        card_frame(tint).show(ui, |ui| {
            section_title(ui, UiIcon::Mods, self.tr("Importar", "Import"));
            ui.label(
                RichText::new(self.tr(
                    "Importa um mod declarativo PaperPC (.json) ou um tema/configuração Windhawk (.yaml, .yml, .json, .txt). Importar nunca ativa nada automaticamente.",
                    "Import a PaperPC declarative mod (.json) or a Windhawk theme/configuration (.yaml, .yml, .json, .txt). Importing never activates anything automatically.",
                ))
                .size(11.0)
                .color(Color32::from_rgb(151, 172, 197)),
            );
            ui.add_space(8.0);
            if action_button(
                ui,
                UiIcon::Search,
                self.tr("Importar ficheiro…", "Import file…"),
            )
            .clicked()
            {
                if let Some(path) = paperpc_platform_windows::system::pick_mod_file_dialog(
                    self.tr("Escolher mod ou tema", "Choose a mod or theme"),
                ) {
                    match paperpc_mods::import_file(&self.settings_path, &path) {
                        Ok(entry) => {
                            self.mods_state = paperpc_mods::load(&self.settings_path);
                            self.mods_preview = None;
                            self.mods_notice = Some(format!(
                                "{}: {} ({})",
                                self.tr("Importado", "Imported"),
                                entry.name,
                                entry.class.label(en)
                            ));
                        }
                        Err(error) => {
                            self.mods_state = paperpc_mods::load(&self.settings_path);
                            self.mods_notice = Some(format!(
                                "{}: {error}",
                                self.tr("Importação rejeitada", "Import rejected")
                            ));
                        }
                    }
                }
            }
        });

        let entries = self.mods_state.entries.clone();
        let active_mod = self.mods_state.active_mod.clone();

        // 2. Mods PaperPC (executáveis).
        ui.add_space(18.0);
        ui.label(
            RichText::new(self.tr("MODS PAPERPC (EXECUTÁVEIS)", "PAPERPC MODS (EXECUTABLE)"))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);
        let executables: Vec<&paperpc_mods::PaperpcModEntry> = entries
            .iter()
            .filter(|entry| entry.class == paperpc_mods::CompatibilityClass::Executable)
            .collect();
        let mut mod_action: Option<(u8, String)> = None;
        if executables.is_empty() {
            card_frame(tint).show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr(
                        "Ainda não há mods PaperPC importados. Importa um manifesto declarativo com allow-list (tema, image.fit e opções de wallpaper); nunca executa código, hooks ou DLLs.",
                        "No PaperPC mods imported yet. Import a declarative manifest with an allow-list (theme, image.fit and wallpaper options); it never runs code, hooks or DLLs.",
                    ))
                    .color(Color32::from_rgb(151, 172, 197)),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(self.tr("Exemplo: ", "Example: "))
                        .size(11.0)
                        .color(Color32::from_rgb(151, 172, 197)),
                );
                ui.label(
                    RichText::new("examples/mods/aurora-soft.ppcmod.json")
                        .monospace()
                        .size(11.0)
                        .color(Color32::from_rgb(190, 218, 255)),
                );
            });
        } else {
            for entry in executables {
                let active = active_mod.as_deref() == Some(entry.id.as_str());
                card_frame(tint).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(entry.name.as_str()).size(15.0).strong());
                        status_badge(
                            ui,
                            if active {
                                self.tr("Ativo", "Active")
                            } else {
                                self.tr("Inativo", "Inactive")
                            },
                        );
                    });
                    ui.label(
                        RichText::new(format!("id: {} · v{}", entry.id, entry.version))
                            .size(11.0)
                            .color(Color32::from_rgb(151, 172, 197)),
                    );
                    if !entry.description.is_empty() {
                        ui.label(
                            RichText::new(entry.description.as_str())
                                .size(12.0)
                                .color(Color32::from_rgb(186, 196, 210)),
                        );
                    }
                    if !entry.summary.is_empty() {
                        ui.label(
                            RichText::new(entry.summary.as_str())
                                .monospace()
                                .size(11.0)
                                .color(Color32::from_rgb(163, 181, 203)),
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if active {
                            if action_button(ui, UiIcon::Star, self.tr("Desativar", "Deactivate"))
                                .clicked()
                            {
                                mod_action = Some((1, entry.id.clone()));
                            }
                        } else if action_button(ui, UiIcon::Star, self.tr("Ativar", "Activate"))
                            .clicked()
                        {
                            mod_action = Some((0, entry.id.clone()));
                        }
                        if action_button(ui, UiIcon::Trash, self.tr("Remover", "Remove")).clicked()
                        {
                            mod_action = Some((2, entry.id.clone()));
                        }
                    });
                });
                ui.add_space(8.0);
            }
        }
        if let Some((action, id)) = mod_action {
            let result = match action {
                0 => paperpc_mods::activate(&self.store, &self.settings_path, &id),
                1 => paperpc_mods::deactivate(&self.store, &self.settings_path),
                _ => paperpc_mods::remove(&self.store, &self.settings_path, &id),
            };
            match result {
                Ok(()) => {
                    self.reload();
                    self.sync_embedded_host();
                    self.mods_state = paperpc_mods::load(&self.settings_path);
                    if action == 2 && self.mods_preview.as_deref() == Some(id.as_str()) {
                        self.mods_preview = None;
                    }
                    self.mods_notice = Some(match action {
                        0 => format!("{}: {id}", self.tr("Mod ativado", "Mod activated")),
                        1 => self
                            .tr(
                                "Mod desativado; configuração anterior restaurada.",
                                "Mod deactivated; previous configuration restored.",
                            )
                            .to_owned(),
                        _ => format!("{}: {id}", self.tr("Mod removido", "Mod removed")),
                    });
                }
                Err(error) => {
                    self.mods_state = paperpc_mods::load(&self.settings_path);
                    self.mods_notice = Some(error);
                }
            }
        }

        // 3. Temas e configurações Windhawk (dados).
        let data_entries: Vec<&paperpc_mods::PaperpcModEntry> = entries
            .iter()
            .filter(|entry| entry.class == paperpc_mods::CompatibilityClass::DataOnly)
            .collect();
        if !data_entries.is_empty() {
            ui.add_space(18.0);
            ui.label(
                RichText::new(self.tr(
                    "TEMAS E CONFIGURAÇÕES WINDHAWK (DADOS)",
                    "WINDHAWK THEMES AND CONFIGURATIONS (DATA)",
                ))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(self.tr(
                    "Estes ficheiros são apenas DADOS importados: a PaperPC não os executa nem os aplica. Podes associá-los ao mod Windhawk correto (ex.: windows-11-taskbar-styler para temas YAML como LayerMicaUI) para copiar e colar no separador Settings desse mod no Windhawk. A PaperPC não escreve definições do Windhawk.",
                    "These files are imported DATA only: PaperPC does not execute or apply them. You can associate them with the correct Windhawk mod (e.g. windows-11-taskbar-styler for YAML themes such as LayerMicaUI) so you can copy and paste them into that mod's Settings tab in Windhawk. PaperPC does not write Windhawk settings.",
                ))
                .size(11.0)
                .color(Color32::from_rgb(151, 172, 197)),
            );
            ui.add_space(8.0);
            let curated_targets: Vec<(String, String)> = self
                .windhawk_catalog
                .iter()
                .map(|entry| (entry.id.clone(), entry.name.clone()))
                .collect();
            let mut remove_data: Option<String> = None;
            let mut associate_action: Option<(String, Option<String>)> = None;
            for entry in data_entries {
                let previewing = self.mods_preview.as_deref() == Some(entry.id.as_str());
                card_frame(tint).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(entry.file_name.as_str()).strong());
                        status_badge(
                            ui,
                            self.tr("Dados (não executável)", "Data (not executable)"),
                        );
                    });
                    if !entry.summary.is_empty() {
                        ui.label(
                            RichText::new(entry.summary.as_str())
                                .size(11.0)
                                .color(Color32::from_rgb(151, 172, 197)),
                        );
                    }
                    ui.add_space(4.0);
                    let mut target = entry.associated_mod_id.clone();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(self.tr(
                                "Mod Windhawk associado:",
                                "Associated Windhawk mod:",
                            ))
                            .size(10.5),
                        );
                        let selected_label = match &target {
                            Some(id) => curated_targets
                                .iter()
                                .find(|(mid, _)| mid == id)
                                .map(|(mid, name)| format!("{name} ({mid})"))
                                .unwrap_or_else(|| id.clone()),
                            None => self.tr("Nenhum", "None").to_owned(),
                        };
                        egui::ComboBox::from_id_salt(format!("data-assoc-{}", entry.id))
                            .selected_text(selected_label)
                            .width(300.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut target,
                                    None,
                                    self.tr("Nenhum", "None"),
                                );
                                for (mid, name) in &curated_targets {
                                    ui.selectable_value(
                                        &mut target,
                                        Some(mid.clone()),
                                        format!("{name} ({mid})"),
                                    );
                                }
                            });
                        if target != entry.associated_mod_id {
                            associate_action = Some((entry.id.clone(), target.clone()));
                        }
                    });
                    if let Some(associated) = &entry.associated_mod_id {
                        let display = curated_targets
                            .iter()
                            .find(|(mid, _)| mid == associated)
                            .map(|(mid, name)| format!("{name} ({mid})"))
                            .unwrap_or_else(|| associated.clone());
                        ui.label(
                            RichText::new(format!(
                                "{} {} — {}",
                                self.tr("Associado a", "Associated with"),
                                display,
                                self.tr(
                                    "NÃO aplicado; copia o conteúdo e cola no separador Settings do Windhawk (campo de tema).",
                                    "NOT applied; copy the contents and paste into Windhawk's Settings tab (theme field)."
                                )
                            ))
                            .size(10.5)
                            .color(Color32::from_rgb(240, 190, 120)),
                        );
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if action_button(
                            ui,
                            UiIcon::Search,
                            if previewing {
                                self.tr("Ocultar", "Hide")
                            } else {
                                self.tr("Pré-visualizar", "Preview")
                            },
                        )
                        .clicked()
                        {
                            if previewing {
                                self.mods_preview = None;
                            } else {
                                self.mods_preview = Some(entry.id.clone());
                            }
                        }
                        if action_button(ui, UiIcon::Code, self.tr("Copiar", "Copy")).clicked() {
                            match paperpc_mods::read_stored_full(entry) {
                                Ok(text) => {
                                    ui.ctx().copy_text(text);
                                    self.mods_notice = Some(format!(
                                        "{}: {}",
                                        self.tr("Copiado", "Copied"),
                                        entry.file_name
                                    ));
                                }
                                Err(error) => self.mods_notice = Some(error),
                            }
                        }
                        if action_button(ui, UiIcon::Trash, self.tr("Remover", "Remove")).clicked()
                        {
                            remove_data = Some(entry.id.clone());
                        }
                    });
                    if previewing {
                        match paperpc_mods::read_stored_text(entry, 2000) {
                            Ok(text) => {
                                let mut preview = text;
                                ui.add_space(4.0);
                                egui::ScrollArea::vertical()
                                    .id_salt(format!("mod-theme-preview-{}", entry.id))
                                    .max_height(140.0)
                                    .show(ui, |ui| {
                                        ui.add_enabled(
                                            false,
                                            egui::TextEdit::multiline(&mut preview)
                                                .font(egui::TextStyle::Monospace)
                                                .desired_width(f32::INFINITY)
                                                .desired_rows(8),
                                        );
                                    });
                            }
                            Err(error) => {
                                ui.label(
                                    RichText::new(error)
                                        .size(11.0)
                                        .color(Color32::from_rgb(255, 150, 130)),
                                );
                            }
                        }
                    }
                });
                ui.add_space(8.0);
            }
            if let Some((entry_id, mod_id)) = associate_action {
                match paperpc_mods::set_associated_mod(
                    &self.settings_path,
                    &entry_id,
                    mod_id.as_deref(),
                ) {
                    Ok(()) => {
                        self.mods_state = paperpc_mods::load(&self.settings_path);
                        self.mods_notice = Some(match mod_id {
                            Some(id) => format!(
                                "{} {id}; {}",
                                self.tr("Associado a", "Associated with"),
                                self.tr(
                                    "não aplicado — copia e cola no Windhawk.",
                                    "not applied — copy and paste in Windhawk."
                                )
                            ),
                            None => self
                                .tr(
                                    "Associação removida; nada foi aplicado.",
                                    "Association removed; nothing was applied.",
                                )
                                .to_owned(),
                        });
                    }
                    Err(error) => self.mods_notice = Some(error),
                }
            }
            if let Some(id) = remove_data {
                match paperpc_mods::remove(&self.store, &self.settings_path, &id) {
                    Ok(()) => {
                        self.mods_state = paperpc_mods::load(&self.settings_path);
                        if self.mods_preview.as_deref() == Some(id.as_str()) {
                            self.mods_preview = None;
                        }
                        self.mods_notice =
                            Some(self.tr("Tema removido.", "Theme removed.").to_owned());
                    }
                    Err(error) => {
                        self.mods_state = paperpc_mods::load(&self.settings_path);
                        self.mods_notice = Some(error);
                    }
                }
            }
        }

        // 4. Compatibilidade Windhawk (informativo).
        ui.add_space(18.0);
        ui.label(
            RichText::new(self.tr("COMPATIBILIDADE WINDHAWK", "WINDHAWK COMPATIBILITY"))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);
        card_frame(tint).show(ui, |ui| {
            section_title(
                ui,
                UiIcon::Info,
                self.tr("Classificação honesta", "Honest classification"),
            );
            ui.add_space(6.0);
            let categories: [(&str, &str); 3] = if en {
                [
                    (
                        "Executable by PaperPC",
                        "Only declarative PaperPC mods (JSON with an allow-list: theme, image.fit and wallpaper effect/placement/fps/quality/gpu/decode/prescale/sound/volume). No hooks, DLLs or injection.",
                    ),
                    (
                        "Importable as data",
                        "Themes/configurations in YAML, JSON or TXT (e.g. LayerMicaUI for `windows-11-taskbar-styler`). Stored, previewed, associated and copied only; not executable or applied by PaperPC.",
                    ),
                    (
                        "Executed by Windhawk (PaperPC manages catalog/inventory)",
                        "Windhawk C++ mods (`.wh.cpp` with `==WindhawkMod==`) require the Windhawk compiler/engine (injection and hooking). The Windhawk page lists 20 verified real mods, reads the local inventory offline and opens Windhawk for manual operations after explicit confirmation; PaperPC never writes Windhawk's registry/INI/storage.",
                    ),
                ]
            } else {
                [
                    (
                        "Executável pela PaperPC",
                        "Só mods declarativos PaperPC (JSON com allow-list: theme, image.fit e wallpaper effect/placement/fps/quality/gpu/decode/prescale/sound/volume). Sem hooks, DLLs ou injeção.",
                    ),
                    (
                        "Importável como dados",
                        "Temas/configurações em YAML, JSON ou TXT (ex.: LayerMicaUI para `windows-11-taskbar-styler`). Só são guardados, pré-visualizados, associados e copiados; não são executados nem aplicados pela PaperPC.",
                    ),
                    (
                        "Executado pelo Windhawk (a PaperPC gere catálogo/inventário)",
                        "Mods C++ do Windhawk (`.wh.cpp` com `==WindhawkMod==`) exigem o compilador/engine do Windhawk (injeção e hooking). A página Windhawk lista 20 mods reais verificados, lê o inventário local offline e abre o Windhawk para operações manuais após confirmação explícita; a PaperPC nunca escreve no registo/INI/armazenamento do Windhawk.",
                    ),
                ]
            };
            for (index, (title, body)) in categories.iter().enumerate() {
                ui.label(
                    RichText::new(format!("{}. {title}", index + 1))
                        .strong()
                        .size(12.0),
                );
                ui.label(
                    RichText::new(*body)
                        .size(11.0)
                        .color(Color32::from_rgb(163, 181, 203)),
                );
                ui.add_space(6.0);
            }
            ui.label(
                RichText::new(self.tr(
                    "Os mods Windhawk são geridos na página Windhawk (catálogo verificado, inventário read-only e abertura do Windhawk com confirmação explícita). Em Configuração → Modificações fica o aviso de risco opt-in; nada é ativado automaticamente.",
                    "Windhawk mods are managed on the Windhawk page (verified catalog, read-only inventory and opening Windhawk with explicit confirmation). Settings → Modifications holds the opt-in risk warning; nothing is enabled automatically.",
                ))
                .size(11.0)
                .color(Color32::from_rgb(151, 172, 197)),
            );
        });
    }

    fn show_profiles(&mut self, ui: &mut egui::Ui) {
        let en = self.settings.is_english();
        page_heading(
            ui,
            if en { "PROFILES" } else { "PERFIS" },
            if en { "Profiles" } else { "Perfis" },
            if en {
                "Save and switch between full configuration sets, or export/import a .ppc file."
            } else {
                "Guarda e alterna entre conjuntos completos de configuração, ou exporta/importa um ficheiro .ppc."
            },
            if en { "PROFILES" } else { "PERFIS" },
        );
        self.show_profiles_section(ui);
    }

    fn show_profiles_section(&mut self, ui: &mut egui::Ui) {
        let english = self.settings.is_english();
        let tr = |pt: &'static str, en: &'static str| if english { en } else { pt };
        ui.add_space(22.0);
        ui.separator();
        ui.add_space(12.0);
        ui.label(
            RichText::new(tr("PERFIS", "PROFILES"))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);
        card_frame(self.material.tint).show(ui, |ui| {
            section_title(
                ui,
                UiIcon::Users,
                tr("Perfis de personalização", "Personalization profiles"),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr(
                    "Guarda e alterna entre conjuntos completos de configuração, ou exporta/importa um ficheiro .ppc.",
                    "Save and switch between full configuration sets, or export/import a .ppc file.",
                ))
                .color(Color32::from_rgb(163, 181, 203)),
            );
            ui.add_space(12.0);

            // Criar perfil.
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.profile_name_input)
                        .desired_width(210.0)
                        .hint_text(tr("Nome do perfil…", "Profile name…")),
                );
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(tr("Criar perfil", "Create profile")).strong(),
                        )
                        .fill(Color32::from_rgb(54, 117, 201)),
                    )
                    .clicked()
                {
                    self.create_profile();
                }
            });

            // Lista de perfis.
            let summaries = profiles::list(&self.settings_path);
            ui.add_space(10.0);
            if summaries.is_empty() {
                ui.label(
                    RichText::new(tr(
                        "Ainda não há perfis guardados.",
                        "No profiles saved yet.",
                    ))
                    .color(Color32::from_rgb(151, 172, 197)),
                );
            } else {
                for summary in summaries {
                    ui.horizontal(|ui| {
                        if summary.active {
                            ui.label(
                                RichText::new(format!("● {}", summary.name))
                                    .strong()
                                    .color(Color32::from_rgb(126, 178, 255)),
                            );
                        } else {
                            ui.label(RichText::new(&summary.name).strong());
                        }
                        ui.add_space(8.0);
                        if !summary.active {
                            if action_button(ui, UiIcon::Star, tr("Ativar", "Activate")).clicked() {
                                self.activate_profile(&summary.name);
                            }
                        } else {
                            ui.label(
                                RichText::new(tr("ativo", "active"))
                                    .size(11.0)
                                    .color(Color32::from_rgb(79, 143, 247)),
                            );
                        }
                        let deleting =
                            self.profile_delete_confirm.as_deref() == Some(summary.name.as_str());
                        if action_button(ui, UiIcon::Trash, tr("Apagar", "Delete")).clicked() {
                            self.profile_delete_confirm = Some(summary.name.clone());
                        }
                        if deleting {
                            ui.label(tr("Confirmar?", "Confirm?"));
                            if ui.button(tr("Sim", "Yes")).clicked() {
                                self.delete_profile(&summary.name);
                            }
                            if ui.button(tr("Não", "No")).clicked() {
                                self.profile_delete_confirm = None;
                            }
                        }
                    });
                }
            }

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);

            // Exportar .ppc.
            ui.label(RichText::new(tr("Exportar .ppc", "Export .ppc")).strong());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.profile_export_widgets, tr("Widgets", "Widgets"));
                ui.checkbox(
                    &mut self.profile_export_widget_options,
                    tr("Personalizações", "Customizations"),
                );
                ui.checkbox(&mut self.profile_export_plugins, tr("Plugins", "Plugins"));
                ui.checkbox(
                    &mut self.profile_export_wallpapers,
                    tr("Wallpapers", "Wallpapers"),
                );
                ui.checkbox(
                    &mut self.profile_export_settings,
                    tr("Definições", "Settings"),
                );
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.profile_export_path)
                        .desired_width(f32::INFINITY),
                );
                if ui
                    .add(
                        egui::Button::new(RichText::new(tr("Exportar", "Export")).strong())
                            .fill(Color32::from_rgb(54, 117, 201)),
                    )
                    .clicked()
                {
                    self.export_profile_ppc();
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(10.0);

            // Importar .ppc.
            ui.label(RichText::new(tr("Importar .ppc", "Import .ppc")).strong());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.profile_import_path)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr("Caminho para .ppc…", "Path to .ppc…")),
                );
                if ui.button(tr("Procurar", "Browse")).clicked() {
                    if let Some(path) = paperpc_platform_windows::system::pick_file_dialog(
                        tr("Escolher ficheiro .ppc", "Choose a .ppc file"),
                    ) {
                        self.profile_import_path = path.to_string_lossy().into_owned();
                    }
                }
            });
            if let Some(archive) = &self.profile_import {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(tr("A importar:", "Will import:"))
                        .color(Color32::from_rgb(190, 218, 255)),
                );
                ui.label(archive.summary());
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tr("Aplicar importação", "Apply import")).strong(),
                            )
                            .fill(Color32::from_rgb(54, 117, 201)),
                        )
                        .clicked()
                    {
                        self.apply_profile_import();
                    }
                    if ui.button(tr("Cancelar", "Cancel")).clicked() {
                        self.profile_import = None;
                    }
                });
            } else if ui.button(tr("Importar", "Import")).clicked() {
                self.import_profile_ppc();
            }
        });
    }

    fn create_profile(&mut self) {
        let name = match profiles::sanitize_profile_name(&self.profile_name_input) {
            Ok(name) => name,
            Err(error) => {
                self.notice = Some(format!("Perfil: {error}"));
                return;
            }
        };
        let data = profiles::ProfileData {
            config: self.current_config(),
            settings: self.settings.clone(),
            wallpaper_library: Some(self.wallpaper_library.clone()),
        };
        match profiles::create(&self.settings_path, &name, &data) {
            Ok(()) => {
                self.profile_name_input.clear();
                self.notice = Some(self.tr("Perfil criado.", "Profile created.").to_owned());
            }
            Err(error) => self.notice = Some(error),
        }
    }

    fn activate_profile(&mut self, name: &str) {
        let data = match profiles::load(&self.settings_path, name) {
            Ok(data) => data,
            Err(error) => {
                self.notice = Some(error);
                return;
            }
        };
        if let Some(config) = data.config {
            self.apply_config(config, "");
        }
        if let Some(library) = data.wallpaper_library {
            self.wallpaper_library = library;
            self.save_wallpaper_library();
        }
        let before = self.settings.clone();
        self.settings = data.settings.clone();
        self.persist_settings(&before);
        if let Err(error) = profiles::set_active(&self.settings_path, name) {
            self.notice = Some(error);
            return;
        }
        self.notice = Some(format!(
            "{} '{name}'.",
            self.tr("Perfil ativado", "Profile activated")
        ));
    }

    fn delete_profile(&mut self, name: &str) {
        match profiles::remove(&self.settings_path, name) {
            Ok(_) => {
                self.profile_delete_confirm = None;
                self.notice = Some(self.tr("Perfil apagado.", "Profile deleted.").to_owned());
            }
            Err(error) => self.notice = Some(error),
        }
    }

    fn export_profile_ppc(&mut self) {
        let path = PathBuf::from(self.profile_export_path.trim());
        let selection = profiles::ExportSelection {
            widgets: self.profile_export_widgets,
            widget_options: self.profile_export_widget_options,
            plugins: self.profile_export_plugins,
            wallpapers: self.profile_export_wallpapers,
            settings: self.profile_export_settings,
        };
        let config = self.current_config();
        match profiles::export_ppc(
            &path,
            &selection,
            config.as_ref(),
            &self.settings,
            Some(&self.wallpaper_library),
        ) {
            Ok(includes) => {
                let text = if includes.is_empty() {
                    self.tr("nada", "nothing").to_owned()
                } else {
                    includes.join(", ")
                };
                self.notice = Some(format!(
                    "{} ({text})",
                    self.tr("Exportação concluída", "Export complete")
                ));
            }
            Err(error) => self.notice = Some(error),
        }
    }

    fn import_profile_ppc(&mut self) {
        let path = PathBuf::from(self.profile_import_path.trim());
        match profiles::read_ppc(&path) {
            Ok(archive) => self.profile_import = Some(archive),
            Err(error) => self.notice = Some(error),
        }
    }

    fn apply_profile_import(&mut self) {
        let Some(archive) = self.profile_import.take() else {
            return;
        };
        let summary = archive.summary();
        if let Some(config) = archive.config {
            self.apply_config(config, "");
        }
        if let Some(library) = archive.wallpaper_library {
            self.wallpaper_library = library;
            self.save_wallpaper_library();
        }
        if let Some(settings) = archive.settings {
            let before = self.settings.clone();
            self.settings = settings;
            self.persist_settings(&before);
        }
        self.notice = Some(format!(
            "{} ({summary})",
            self.tr("Importação aplicada", "Import applied")
        ));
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
                        if action_button(ui, UiIcon::Code, "Lua").clicked() {
                            self.open_customizations_modal(kind, entry.id);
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
                if action_button(ui, UiIcon::Code, "Lua").clicked() {
                    self.open_customizations_modal(kind, entry.id);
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
                        if action_button(ui, UiIcon::Code, "Lua").clicked() {
                            self.open_customizations_modal(kind, entry.id);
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
                if action_button(ui, UiIcon::Code, "Lua").clicked() {
                    self.open_customizations_modal(kind, entry.id);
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
                    if ui.button("Personalizações Lua").clicked() {
                        self.open_customizations_modal(kind, entry.id);
                        close_requested = true;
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

    fn open_customizations_modal(&mut self, kind: ExtensionKind, id: &'static str) {
        self.customizations_for = Some((kind, id));
        self.customization_delete_confirm = None;
        self.customization_notice = None;
    }

    fn create_lua_customization(&mut self, id: &str) {
        let config = self.current_config();
        let theme = config
            .as_ref()
            .map(|config| config.theme.mode.as_str())
            .unwrap_or("dark");
        let message = match customizations::create_template(
            &self.settings_path,
            id,
            config.as_ref(),
            theme,
        ) {
            Ok(path) => match paperpc_platform_windows::system::open_file(&path) {
                Ok(()) => format!("Template Lua criado e aberto: {}", path.display()),
                Err(error) => format!(
                    "Template Lua criado em '{}'; não foi possível abri-lo: {error}",
                    path.display()
                ),
            },
            Err(error) => format!("Personalização Lua: {error}"),
        };
        self.customization_notice = Some(message.clone());
        self.notice = Some(message);
    }

    fn equip_lua_customization(&mut self, kind: ExtensionKind, id: &str, file_name: &str) {
        let message = (|| -> Result<String, String> {
            let mut config = self.current_config().ok_or_else(|| {
                "cria uma configuração ativa antes de equipar personalizações.".to_owned()
            })?;
            let path = customizations::file_path(&self.settings_path, id, file_name)?;
            customizations::apply_file(&mut config, id, &path, kind == ExtensionKind::Plugin)?;
            self.store
                .apply(&config)
                .map_err(|error| format!("não foi possível guardar o estado ativo: {error}"))?;
            let mut message = format!("Personalização '{}' equipada e aplicada.", file_name);
            if let Err(error) =
                customizations::set_equipped(&self.settings_path, id, Some(file_name))
            {
                message.push_str(&format!(" (aviso ao guardar estado: {error})"));
            }
            self.reload();
            self.sync_embedded_host();
            Ok(message)
        })();
        let message = match message {
            Ok(message) => message,
            Err(error) => format!("Equipar personalização: {error}"),
        };
        self.customization_notice = Some(message.clone());
        self.notice = Some(message);
    }

    fn unequip_lua_customization(&mut self, id: &str) {
        let message = (|| -> Result<String, String> {
            let mut config = self
                .current_config()
                .ok_or_else(|| "não existe configuração ativa.".to_owned())?;
            let removed = config.widget_options.remove(id).is_some();
            if removed {
                self.store
                    .apply(&config)
                    .map_err(|error| format!("não foi possível guardar o estado ativo: {error}"))?;
            }
            let mut message =
                "Personalização desequipada; opções desta extensão removeram-se do estado ativo."
                    .to_owned();
            if let Err(error) = customizations::set_equipped(&self.settings_path, id, None) {
                message.push_str(&format!(" (aviso ao guardar estado: {error})"));
            }
            self.reload();
            self.sync_embedded_host();
            Ok(message)
        })();
        let message = match message {
            Ok(message) => message,
            Err(error) => format!("Desequipar personalização: {error}"),
        };
        self.customization_notice = Some(message.clone());
        self.notice = Some(message);
    }

    fn delete_lua_customization(&mut self, id: &str, file_name: &str) {
        let message = match customizations::remove(&self.settings_path, id, file_name) {
            Ok(was_equipped) => {
                let mut warning = None;
                if was_equipped {
                    if let Some(mut config) = self.current_config() {
                        config.widget_options.remove(id);
                        if let Err(error) = self.store.apply(&config) {
                            warning = Some(error.to_string());
                        }
                        self.reload();
                        self.sync_embedded_host();
                    }
                }
                let mut message = format!("Personalização '{}' apagada.", file_name);
                if let Some(warning) = warning {
                    message.push_str(&format!(" Aviso ao atualizar o estado ativo: {warning}"));
                }
                message
            }
            Err(error) => format!("Apagar personalização: {error}"),
        };
        self.customization_notice = Some(message.clone());
        self.notice = Some(message);
    }

    fn show_customizations_modal(&mut self, ctx: &egui::Context) {
        let Some((kind, id)) = self.customizations_for else {
            return;
        };
        let entry = match kind {
            ExtensionKind::Widget => WIDGETS.iter().find(|entry| entry.id == id),
            ExtensionKind::Plugin => PLUGINS.iter().find(|entry| entry.id == id),
        }
        .copied();
        let Some(entry) = entry else {
            self.customizations_for = None;
            return;
        };
        let en = self.settings.is_english();
        let entries = customizations::list(&self.settings_path, id);
        let delete_confirm = self.customization_delete_confirm.clone();
        let notice = self.customization_notice.clone();
        let mut open = true;
        let mut close_requested = false;
        let mut create_requested = false;
        let mut equip_requested: Option<String> = None;
        let mut unequip_requested = false;
        let mut open_requested: Option<PathBuf> = None;
        let mut request_delete: Option<String> = None;
        let mut confirm_delete: Option<String> = None;
        let mut cancel_delete = false;

        egui::Window::new(format!("Personalizações Lua · {}", entry.name))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(kind.label().to_uppercase())
                        .size(9.0)
                        .strong()
                        .color(Color32::from_rgb(94, 160, 245)),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(if en {
                        format!(
                            "Each {} can have several .lua customizations, but only one can be equipped at a time. Equipping validates the file in the isolated Lua VM, applies only widget_options[\"{id}\"] and keeps the item active.",
                            kind.label()
                        )
                    } else {
                        format!(
                            "Cada {} pode ter várias personalizações .lua, mas só uma pode estar equipada de cada vez. Equipar valida o ficheiro na VM Lua isolada, aplica apenas widget_options[\"{id}\"] e mantém o item ativo.",
                            kind.label()
                        )
                    })
                    .size(11.5)
                    .color(Color32::from_rgb(165, 172, 186)),
                );
                ui.add_space(8.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(if en {
                                "New Lua customization (.lua)"
                            } else {
                                "Nova personalização Lua (.lua)"
                            })
                            .strong(),
                        )
                        .fill(Color32::from_rgb(54, 117, 201)),
                    )
                    .clicked()
                {
                    create_requested = true;
                }
                if let Some(notice) = &notice {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(notice)
                            .size(11.0)
                            .color(Color32::from_rgb(170, 205, 245)),
                    );
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                if entries.is_empty() {
                    ui.label(
                        RichText::new(if en {
                            "No customizations yet. Create one to generate and open a .lua template."
                        } else {
                            "Ainda não há personalizações. Cria uma para gerar e abrir um ficheiro .lua de template."
                        })
                        .size(12.0)
                        .color(Color32::from_rgb(155, 162, 176)),
                    );
                } else {
                    for item in &entries {
                        card_frame(0.0).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&item.file_name).size(13.0).strong(),
                                );
                                if item.equipped {
                                    ui.label(
                                        RichText::new(if en { "EQUIPPED" } else { "EQUIPADA" })
                                            .size(9.0)
                                            .strong()
                                            .color(Color32::from_rgb(112, 220, 154)),
                                    );
                                }
                            });
                            ui.label(
                                RichText::new(truncate_with_ellipsis(
                                    &item.path.display().to_string(),
                                    92,
                                ))
                                .size(9.5)
                                .color(Color32::from_rgb(140, 148, 164)),
                            )
                            .on_hover_text(item.path.display().to_string());
                            ui.add_space(5.0);
                            ui.horizontal(|ui| {
                                if item.equipped {
                                    if ui
                                        .button(if en {
                                            "Unequip"
                                        } else {
                                            "Desequipar"
                                        })
                                        .clicked()
                                    {
                                        unequip_requested = true;
                                    }
                                } else if ui
                                    .add(
                                        egui::Button::new(if en {
                                            "Equip"
                                        } else {
                                            "Equipar"
                                        })
                                        .fill(Color32::from_rgb(47, 110, 190)),
                                    )
                                    .clicked()
                                {
                                    equip_requested = Some(item.file_name.clone());
                                }
                                if ui
                                    .button(if en { "Open" } else { "Abrir" })
                                    .clicked()
                                {
                                    open_requested = Some(item.path.clone());
                                }
                                if delete_confirm.as_deref() == Some(item.file_name.as_str()) {
                                    ui.label(
                                        RichText::new(if en {
                                            "Delete this file?"
                                        } else {
                                            "Apagar este ficheiro?"
                                        })
                                        .size(10.5)
                                        .color(Color32::from_rgb(255, 170, 150)),
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(if en {
                                                "Confirm delete"
                                            } else {
                                                "Confirmar apagar"
                                            })
                                            .fill(Color32::from_rgb(170, 54, 54)),
                                        )
                                        .clicked()
                                    {
                                        confirm_delete = Some(item.file_name.clone());
                                    }
                                    if ui
                                        .button(if en { "Cancel" } else { "Cancelar" })
                                        .clicked()
                                    {
                                        cancel_delete = true;
                                    }
                                } else if ui
                                    .button(if en { "Delete" } else { "Apagar" })
                                    .clicked()
                                {
                                    request_delete = Some(item.file_name.clone());
                                }
                            });
                        });
                        ui.add_space(5.0);
                    }
                }
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if en {
                            format!(
                                "{} customization(s) · max 1 equipped",
                                entries.len()
                            )
                        } else {
                            format!(
                                "{} personalização(ões) · máximo 1 equipada",
                                entries.len()
                            )
                        })
                        .size(10.0)
                        .color(Color32::from_rgb(145, 152, 166)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(if en { "Close" } else { "Fechar" })
                            .clicked()
                        {
                            close_requested = true;
                        }
                    });
                });
            });

        if !open || close_requested {
            self.customizations_for = None;
            self.customization_delete_confirm = None;
            self.customization_notice = None;
            return;
        }
        if let Some(file_name) = request_delete {
            self.customization_delete_confirm = Some(file_name);
            return;
        }
        if cancel_delete {
            self.customization_delete_confirm = None;
            return;
        }
        if create_requested {
            self.create_lua_customization(id);
        }
        if let Some(file_name) = equip_requested {
            self.equip_lua_customization(kind, id, &file_name);
        }
        if unequip_requested {
            self.unequip_lua_customization(id);
        }
        if let Some(path) = open_requested {
            let message = match paperpc_platform_windows::system::open_file(&path) {
                Ok(()) => format!("Personalização aberta: {}", path.display()),
                Err(error) => format!("Abrir personalização: {error}"),
            };
            self.customization_notice = Some(message.clone());
            self.notice = Some(message);
        }
        if let Some(file_name) = confirm_delete {
            self.customization_delete_confirm = None;
            self.delete_lua_customization(id, &file_name);
        }
    }

    fn show_wallpaper_sites_modal(&mut self, ctx: &egui::Context) {
        if !self.show_wallpaper_sites {
            return;
        }
        let en = self.settings.is_english();
        let mut open = true;
        let mut close_requested = false;
        let mut open_url: Option<&'static str> = None;
        egui::Window::new(if en {
            "Where to find wallpapers"
        } else {
            "Onde encontrar wallpapers"
        })
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .default_width(460.0)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(if en {
                    "Choose a site to open in your browser. PaperPC does not download files automatically."
                } else {
                    "Escolhe um site para abrir no navegador. O PaperPC não descarrega ficheiros automaticamente."
                })
                .size(11.0)
                .color(Color32::from_rgb(160, 168, 182)),
            );
            ui.add_space(8.0);
            for (name, url) in WALLPAPER_SITES {
                card_frame(0.0).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(name).size(13.5).strong());
                            ui.label(
                                RichText::new(url)
                                    .size(10.0)
                                    .color(Color32::from_rgb(140, 150, 168)),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(if en { "Open" } else { "Abrir" })
                                        .fill(Color32::from_rgb(47, 110, 190)),
                                )
                                .clicked()
                            {
                                open_url = Some(url);
                            }
                        });
                    });
                });
                ui.add_space(5.0);
            }
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .button(if en { "Close" } else { "Fechar" })
                    .clicked()
                {
                    close_requested = true;
                }
            });
        });
        if let Some(url) = open_url {
            if let Err(error) = paperpc_platform_windows::system::open_url(url) {
                self.notice = Some(format!("Abrir site: {error}"));
            }
        }
        if !open || close_requested {
            self.show_wallpaper_sites = false;
        }
    }

    fn show_enlarged_wallpaper_preview(&mut self, ctx: &egui::Context) {
        if !self.wallpaper_preview_enlarged {
            return;
        }
        let en = self.settings.is_english();
        let Some(entry) = self
            .selected_wallpaper
            .as_deref()
            .and_then(|id| self.wallpaper_library.entry(id))
            .cloned()
        else {
            self.wallpaper_preview_enlarged = false;
            self.stop_video_preview();
            return;
        };
        let large_key = format!("{}:large", entry.id);
        let preview_id =
            self.ensure_wallpaper_texture_with(ctx, &entry, large_key.clone(), 1280, 720, true);
        let is_video = is_video_path(&entry.render_path);
        if is_video {
            let same_video = self
                .video_preview
                .as_ref()
                .is_some_and(|preview| preview.path.as_path() == entry.render_path.as_path());
            if !same_video {
                self.stop_video_preview();
                self.wallpaper_preview_errors.remove(&large_key);
                match VideoPreview::start(entry.render_path.clone()) {
                    Ok(preview) => self.video_preview = Some(preview),
                    Err(error) => {
                        self.wallpaper_preview_errors
                            .insert(large_key.clone(), error);
                    }
                }
            }
            if let Some(preview) = self.video_preview.as_ref() {
                ctx.request_repaint_after(Duration::from_millis(33));
                let next_frame = match preview.frames.try_recv() {
                    Ok(frame) => Some(frame),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => Some(Err(
                        "O worker do preview de vídeo terminou inesperadamente.".to_owned(),
                    )),
                };
                if let Some(frame) = next_frame {
                    match frame {
                        Ok(image) => {
                            if let Some(texture) = self.video_preview_texture.as_mut() {
                                texture.set(image, egui::TextureOptions::LINEAR);
                            } else {
                                self.video_preview_texture = Some(ctx.load_texture(
                                    format!("paperpc-video-preview-{}", entry.id),
                                    image,
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                        }
                        Err(error) => {
                            self.wallpaper_preview_errors
                                .insert(large_key.clone(), error);
                            self.stop_video_preview();
                        }
                    }
                }
            }
        } else if self.video_preview.is_some() {
            self.stop_video_preview();
        }
        let preview_id = if is_video {
            self.video_preview_texture
                .as_ref()
                .map(egui::TextureHandle::id)
                .or(preview_id)
        } else {
            preview_id
        };
        let error_text = self
            .wallpaper_preview_errors
            .get(&large_key)
            .or_else(|| self.wallpaper_preview_errors.get(&entry.id))
            .cloned()
            .unwrap_or_else(|| {
                if is_video && self.video_preview.is_some() && preview_id.is_none() {
                    if en {
                        "Loading video preview...".to_owned()
                    } else {
                        "A carregar o preview do vídeo...".to_owned()
                    }
                } else if en {
                    "No preview available".to_owned()
                } else {
                    "Sem pré-visualização disponível".to_owned()
                }
            });
        let audio_badge = wallpaper_audio_badge(&entry, &self.wallpaper_config, en);
        let shader_badge = wallpaper_shader_badge(&entry, &self.wallpaper_config, en);
        let screen = ctx.screen_rect();
        let max_width = (screen.width() * 0.78).clamp(480.0, 1200.0);
        let mut open = true;
        let mut close_requested = false;
        egui::Window::new(if en {
            "Enlarged wallpaper preview"
        } else {
            "Pré-visualização ampliada"
        })
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .default_width(max_width)
        .default_height(max_width * 9.0 / 16.0 + 150.0)
        .show(ctx, |ui| {
            let width = ui.available_width().max(320.0);
            let preview_height = (width * 9.0 / 16.0).clamp(240.0, 620.0);
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(width, preview_height), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(10, 11, 15));
            if let Some(texture_id) = preview_id {
                painter.image(
                    texture_id,
                    rect.shrink(2.0),
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                paint_preview_audio_shader_badges(&painter, rect, &audio_badge, &shader_badge);
            } else {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    truncate_with_ellipsis(&error_text, 64),
                    egui::FontId::proportional(12.0),
                    Color32::from_rgb(150, 156, 170),
                );
            }
            ui.add_space(6.0);
            ui.label(RichText::new(&entry.name).size(14.0).strong());
            ui.label(
                RichText::new(format_entry_summary(&entry, en))
                    .size(10.5)
                    .color(Color32::from_rgb(150, 156, 170)),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&audio_badge)
                        .size(10.5)
                        .color(Color32::from_rgb(185, 194, 210)),
                );
                ui.label(RichText::new("·").color(Color32::from_rgb(110, 118, 132)));
                ui.label(
                    RichText::new(&shader_badge)
                        .size(10.5)
                        .color(Color32::from_rgb(185, 194, 210)),
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(if en { "Close" } else { "Fechar" }).clicked() {
                    close_requested = true;
                }
            });
        });
        if !open || close_requested {
            self.wallpaper_preview_enlarged = false;
            self.stop_video_preview();
        }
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
        UiIcon::Code => {
            line(vec![p(0.36, 0.22), p(0.12, 0.50), p(0.36, 0.78)]);
            line(vec![p(0.64, 0.22), p(0.88, 0.50), p(0.64, 0.78)]);
            line(vec![p(0.57, 0.16), p(0.43, 0.84)]);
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

impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let _keep_tray_alive = &self.tray;
        self.install_tray_handler(ctx);
        if let Some(status) = self.discord_rpc.take_status() {
            if !status.is_empty() {
                self.notice = Some(status);
            }
        }
        self.poll_update_quit_request(ctx);
        if self.hide_on_start {
            self.hide_on_start = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        let dark = self.ui_dark(ctx);
        apply_liquid_style(ctx, self.material.tint, dark);
        self.wallpaper_status = self.wallpaper.poll();
        self.drain_tray_commands(ctx);
        self.wallpaper_status = self.wallpaper.poll();
        self.sync_tray(&self.wallpaper_status);
        if self.wallpaper_status.active() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if should_hide_to_tray(
            close_requested,
            self.quit_requested.load(Ordering::Acquire),
            self.tray_panel,
            self.settings.system_tray,
        ) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.tray_panel = false;
        } else if close_requested {
            self.quit_requested.store(true, Ordering::Release);
        }

        if self.tray_panel {
            self.show_tray_panel(ctx);
            return;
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
                                    Page::Mods => self.show_mods(ui),
                                    Page::Windhawk => self.show_windhawk(ui),
                                    Page::Profiles => self.show_profiles(ui),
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
        self.show_customizations_modal(ctx);
        self.show_wallpaper_sites_modal(ctx);
        self.show_enlarged_wallpaper_preview(ctx);
    }
}

fn install_unicode_fallback_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut installed = false;
    let families: [(&str, &[&str]); 2] = [
        (
            "paperpc-cjk",
            &["msyh.ttc", "msyh.ttf", "simsun.ttc", "malgun.ttf"],
        ),
        ("paperpc-symbols", &["seguisym.ttf"]),
    ];
    for (name, candidates) in families {
        let Some(bytes) = candidates.iter().find_map(|file| {
            std::fs::read(
                std::path::Path::new(
                    &std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_owned()),
                )
                .join("Fonts")
                .join(file),
            )
            .ok()
        }) else {
            continue;
        };
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            if let Some(list) = fonts.families.get_mut(&family) {
                if !list.iter().any(|existing| existing == name) {
                    list.push(name.to_owned());
                }
            }
        }
        installed = true;
    }
    if installed {
        ctx.set_fonts(fonts);
    }
}

pub fn run(store_path: PathBuf, minimized: bool, settings_path: PathBuf) -> Result<(), String> {
    let (icon_rgba, icon_width, icon_height) = official_icon_rgba()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(Vec2::new(1180.0, 760.0))
            .with_min_inner_size(Vec2::new(900.0, 640.0))
            .with_title("PaperPC")
            .with_icon(egui::IconData {
                rgba: icon_rgba.clone(),
                width: icon_width,
                height: icon_height,
            })
            .with_visible(!minimized),
        ..Default::default()
    };

    eframe::run_native(
        "PaperPC",
        options,
        Box::new(move |creation| {
            install_unicode_fallback_fonts(&creation.egui_ctx);
            let icon_image = egui::ColorImage::from_rgba_unmultiplied(
                [icon_width as usize, icon_height as usize],
                &icon_rgba,
            );
            let brand_icon = creation.egui_ctx.load_texture(
                "paperpc-brand-icon",
                icon_image,
                egui::TextureOptions::LINEAR,
            );
            let tray = build_tray(icon_rgba.clone(), icon_width, icon_height)
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
            Ok(Box::new(SettingsApp::new(
                store_path,
                settings_path,
                tray,
                brand_icon,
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

fn folder_label(folder: &std::path::Path) -> String {
    folder
        .file_name()
        .and_then(|value| value.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| folder.display().to_string())
}

fn media_kind_label(kind: &str, en: bool) -> &'static str {
    match (kind, en) {
        ("video", false) => "Vídeo",
        ("video", true) => "Video",
        ("gif", _) => "GIF",
        (_, false) => "Imagem",
        (_, true) => "Image",
    }
}

fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    format!("{}:{:02}", total_secs / 60, total_secs % 60)
}

fn format_entry_summary(entry: &WallpaperEntry, _en: bool) -> String {
    let mut parts = vec![format!("{}x{}", entry.width, entry.height)];
    if let Some(fps) = entry.source_fps {
        parts.push(format!("{fps:.0} FPS"));
    }
    if let Some(codec) = &entry.codec {
        parts.push(codec.clone());
    }
    if let Some(duration) = entry.duration_ms {
        parts.push(format_duration_ms(duration));
    }
    parts.push(format!("{:.1} MB", entry.file_size as f64 / 1_048_576.0));
    parts.push(entry.source_type.clone());
    parts.join(" · ")
}

fn wallpaper_audio_badge(entry: &WallpaperEntry, config: &WallpaperConfig, en: bool) -> String {
    match entry.kind.as_str() {
        "video" => {
            if config.sound {
                if en {
                    format!("Audio: On · {}%", config.volume)
                } else {
                    format!("Áudio: Ligado · {}%", config.volume)
                }
            } else if en {
                "Audio: Off".to_owned()
            } else {
                "Áudio: Desligado".to_owned()
            }
        }
        _ => {
            if en {
                "Audio: none".to_owned()
            } else {
                "Áudio: sem faixa".to_owned()
            }
        }
    }
}

fn wallpaper_shader_badge(entry: &WallpaperEntry, config: &WallpaperConfig, en: bool) -> String {
    let effect = effect_label(&config.effect, en);
    if entry.shader_count > 0 {
        if en {
            format!("Shaders: {effect} · {} in project", entry.shader_count)
        } else {
            format!("Shaders: {effect} · {} no projeto", entry.shader_count)
        }
    } else if en {
        format!("Shaders: {effect}")
    } else {
        format!("Shaders: {effect}")
    }
}

fn paint_preview_audio_shader_badges(
    painter: &egui::Painter,
    rect: egui::Rect,
    audio: &str,
    shader: &str,
) {
    let max_chars = (((rect.width() - 30.0) / 5.6).floor() as usize).clamp(12, 72);
    let font = egui::FontId::proportional(9.5);
    let mut bottom = rect.bottom() - 8.0;
    for text in [shader, audio] {
        let text = truncate_with_ellipsis(text, max_chars);
        let galley = painter.layout_no_wrap(text, font.clone(), Color32::WHITE);
        let height = galley.size().y + 6.0;
        let width = galley.size().x + 14.0;
        let badge_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 8.0, bottom - height),
            Vec2::new(width.min(rect.width() - 16.0), height),
        );
        painter.rect_filled(
            badge_rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(8, 10, 14, 200),
        );
        painter.galley(
            egui::pos2(badge_rect.left() + 7.0, badge_rect.top() + 3.0),
            galley,
            Color32::WHITE,
        );
        bottom = badge_rect.top() - 5.0;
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

fn build_tray(icon_rgba: Vec<u8>, icon_width: u32, icon_height: u32) -> Result<TrayIcon, String> {
    let icon =
        Icon::from_rgba(icon_rgba, icon_width, icon_height).map_err(|error| error.to_string())?;

    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("PaperPC")
        .build()
        .map_err(|error| error.to_string())?;
    Ok(tray)
}

fn official_icon_rgba() -> Result<(Vec<u8>, u32, u32), String> {
    let icon = ico::IconDir::read(Cursor::new(include_bytes!("../../../PaperPC-32x32.ico")))
        .map_err(|error| format!("não foi possível ler o ícone PaperPC: {error}"))?;
    let entry = icon
        .entries()
        .iter()
        .max_by_key(|entry| entry.width() * entry.height())
        .ok_or_else(|| "PaperPC-32x32.ico não contém imagens".to_owned())?;
    let image = entry
        .decode()
        .map_err(|error| format!("não foi possível descodificar o ícone PaperPC: {error}"))?;
    Ok((image.rgba_data().to_vec(), image.width(), image.height()))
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

fn should_hide_to_tray(
    close_requested: bool,
    quit_requested: bool,
    tray_panel_open: bool,
    system_tray: bool,
) -> bool {
    close_requested && !quit_requested && (tray_panel_open || system_tray)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_tray_panel_hides_app_even_when_system_tray_setting_is_off() {
        assert!(should_hide_to_tray(true, false, true, false));
    }

    #[test]
    fn closing_main_window_respects_system_tray_and_explicit_quit() {
        assert!(should_hide_to_tray(true, false, false, true));
        assert!(!should_hide_to_tray(true, false, false, false));
        assert!(!should_hide_to_tray(true, true, true, true));
    }

    #[test]
    fn official_icon_decodes_for_window_and_tray() {
        let (rgba, width, height) = official_icon_rgba().expect("official icon should decode");
        assert_eq!((width, height), (32, 32));
        assert_eq!(rgba.len(), width as usize * height as usize * 4);
    }

    #[test]
    fn minimal_ui_config_does_not_activate_extensions() {
        let config = minimal_config();
        assert!(config.widgets.enabled.is_empty());
        assert!(config.plugins.enabled.is_empty());
    }
}
