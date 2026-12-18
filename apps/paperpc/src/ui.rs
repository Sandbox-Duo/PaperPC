use std::collections::{BTreeSet, HashMap};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::app_settings::AppSettings;
use crate::customizations;
use crate::discord_rpc::DiscordRpcController;
use crate::extension_catalog::{CatalogEntry, PLUGINS, WIDGETS};
use crate::mod_catalog;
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
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Stroke, Vec2, Visuals};
use paperpc_config::{
    store::{ConfigStore, ExtensionKind},
    ActiveList, Config, ImageConfig, ImageFit, Theme, ThemeMode, WallpaperConfig, WallpaperDecode,
    WallpaperGpu, WallpaperPlacement, WallpaperQuality, WALLPAPER_EFFECTS,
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

/// Paleta centralizada (dark/light) com contraste AA para texto normal.
#[derive(Clone, Copy)]
struct Palette {
    bg_app: Color32,
    bg_panel: Color32,
    bg_card: Color32,
    bg_card_hover: Color32,
    border: Color32,
    border_strong: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    text_muted: Color32,
    accent: Color32,
    accent_hover: Color32,
    accent_soft: Color32,
    warning: Color32,
    danger: Color32,
    success: Color32,
}

impl Palette {
    fn dark() -> Self {
        Self {
            bg_app: Color32::from_rgb(15, 17, 23),
            bg_panel: Color32::from_rgb(22, 26, 35),
            bg_card: Color32::from_rgb(29, 34, 44),
            bg_card_hover: Color32::from_rgb(37, 44, 57),
            border: Color32::from_rgb(43, 51, 66),
            border_strong: Color32::from_rgb(59, 69, 87),
            text_primary: Color32::from_rgb(241, 245, 251),
            text_secondary: Color32::from_rgb(167, 177, 194),
            text_muted: Color32::from_rgb(138, 149, 168),
            accent: Color32::from_rgb(59, 130, 246),
            accent_hover: Color32::from_rgb(96, 165, 250),
            accent_soft: Color32::from_rgb(30, 58, 95),
            warning: Color32::from_rgb(245, 158, 11),
            danger: Color32::from_rgb(239, 68, 68),
            success: Color32::from_rgb(34, 197, 94),
        }
    }

    fn light() -> Self {
        Self {
            bg_app: Color32::from_rgb(244, 246, 251),
            bg_panel: Color32::from_rgb(255, 255, 255),
            bg_card: Color32::from_rgb(255, 255, 255),
            bg_card_hover: Color32::from_rgb(238, 243, 252),
            border: Color32::from_rgb(214, 222, 234),
            border_strong: Color32::from_rgb(183, 195, 214),
            text_primary: Color32::from_rgb(17, 24, 39),
            text_secondary: Color32::from_rgb(75, 85, 99),
            text_muted: Color32::from_rgb(107, 114, 128),
            accent: Color32::from_rgb(37, 99, 235),
            accent_hover: Color32::from_rgb(59, 130, 246),
            accent_soft: Color32::from_rgb(219, 234, 254),
            warning: Color32::from_rgb(180, 83, 9),
            danger: Color32::from_rgb(220, 38, 38),
            success: Color32::from_rgb(21, 128, 61),
        }
    }

    fn from_dark(dark: bool) -> Self {
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    fn from_ui(ui: &egui::Ui) -> Self {
        Self::from_dark(ui.visuals().dark_mode)
    }
}

struct Typography;
impl Typography {
    const DISPLAY: f32 = 23.0;
    const H1: f32 = 19.0;
    const H2: f32 = 15.0;
    const BODY: f32 = 12.5;
    const BODY_SMALL: f32 = 11.5;
    const CAPTION: f32 = 10.5;
    const MICRO: f32 = 10.0;
}

struct Radii;
impl Radii {
    const SM: u8 = 6;
    const MD: u8 = 9;
    const LG: u8 = 12;
}

struct Spacing;
impl Spacing {
    const XS: f32 = 4.0;
    const SM: f32 = 8.0;
    const MD: f32 = 12.0;
    const LG: f32 = 16.0;
    const XL: f32 = 24.0;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShutdownAction {
    Cancel,
    StopSelected,
    StopAndQuit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ShutdownSelection {
    widgets: bool,
    plugins: bool,
    wallpaper: bool,
    mods: bool,
}

impl ShutdownSelection {
    fn all() -> Self {
        Self {
            widgets: true,
            plugins: true,
            wallpaper: true,
            mods: true,
        }
    }

    fn from_checked(values: &[bool]) -> Self {
        Self {
            widgets: values.first().copied().unwrap_or(true),
            plugins: values.get(1).copied().unwrap_or(true),
            wallpaper: values.get(2).copied().unwrap_or(true),
            mods: values.get(3).copied().unwrap_or(true),
        }
    }
}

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
    Profiles,
    Settings,
}

impl Page {
    fn from_setting(value: &str) -> Self {
        match value {
            "wallpapers" => Self::Wallpapers,
            "widgets" => Self::Widgets,
            "plugins" => Self::Plugins,
            "mods" | "windhawk" => Self::Mods,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModDetailTab {
    Details,
    Settings,
    Source,
    Changelog,
}

struct PendingModImage {
    url: String,
    rx: mpsc::Receiver<Result<egui::ColorImage, String>>,
}

struct PendingPreview {
    key: String,
    rx: mpsc::Receiver<Result<egui::ColorImage, String>>,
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
    pending_previews: Vec<PendingPreview>,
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
    profile_export_include_all: bool,
    profile_export_protection: u8,
    profile_export_password: String,
    profile_import_password: String,
    profile_gofile_offer: Option<(PathBuf, u64)>,
    profile_gofile_link: Option<String>,
    profile_delete_confirm: Option<String>,
    profile_import: Option<profiles::PpcArchive>,
    mods_state: paperpc_mods::ModsState,
    mods_notice: Option<String>,
    mods_preview: Option<String>,
    mods_lua_edit: Option<String>,
    mods_lua_edit_id: Option<String>,
    mods_job: Option<mpsc::Receiver<Result<String, String>>>,
    mods_job_label: Option<String>,
    mods_catalog: Vec<mod_catalog::CatalogMod>,
    mods_catalog_fetched_at: u64,
    mods_catalog_loaded: bool,
    mods_catalog_notice: Option<String>,
    mods_catalog_job: Option<mpsc::Receiver<Result<mod_catalog::CatalogLoad, String>>>,
    mods_catalog_search: String,
    mods_catalog_category: Option<String>,
    mods_catalog_process: Option<String>,
    mods_catalog_arch: Option<String>,
    mods_catalog_license: Option<String>,
    mods_catalog_status: mod_catalog::CatalogStatus,
    mods_catalog_page: usize,
    mods_activate_confirm: Option<(u8, String, String)>,
    mods_detail_open: Option<String>,
    mods_detail_tab: ModDetailTab,
    mods_details_cache: HashMap<String, mod_catalog::CatalogModDetail>,
    mods_details_job:
        Option<mpsc::Receiver<Result<(String, mod_catalog::CatalogModDetail), String>>>,
    mods_details_loading: Option<String>,
    mods_detail_error: Option<String>,
    mods_detail_images: HashMap<String, egui::TextureHandle>,
    mods_detail_image_errors: HashMap<String, String>,
    pending_detail_images: Vec<PendingModImage>,
    mods_detail_lightbox: Option<String>,
    mods_detail_confirm: bool,
    mod_creator_id: String,
    mod_creator_name: String,
    mod_creator_description: String,
    mod_creator_author: String,
    mod_creator_include: String,
    mod_creator_source: String,
    mod_creator_notice: Option<String>,
    mod_creator_tab: u8,
    mod_creator_readme: String,
    mod_creator_settings: String,
    mods_settings_edit_id: Option<String>,
    mods_settings_edit: Option<serde_json::Value>,
    settings_saved_until: Option<Instant>,
    mods_catalog_attempted: bool,
    startup_profile_mods: Option<profiles::ProfileMods>,
    startup_step: u8,
    startup_next_at: Option<Instant>,
    notice: Option<String>,
    tray: TrayIcon,
    tray_command: Arc<Mutex<Option<TrayCommand>>>,
    quit_requested: Arc<AtomicBool>,
    shutdown_selection: Option<ShutdownSelection>,
    shutdown_prompt_done: bool,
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
        let catalog_cache = mod_catalog::load_cache(&settings_path);
        let startup_profile_mods = profiles::active_name(&settings_path)
            .and_then(|name| profiles::load(&settings_path, &name).ok())
            .and_then(|data| data.mods);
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
            pending_previews: Vec::new(),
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
            profile_export_include_all: false,
            profile_export_protection: 0,
            profile_export_password: String::new(),
            profile_import_password: String::new(),
            profile_gofile_offer: None,
            profile_gofile_link: None,
            profile_delete_confirm: None,
            profile_import: None,
            mods_state,
            mods_notice: None,
            mods_preview: None,
            mods_lua_edit: None,
            mods_lua_edit_id: None,
            mods_job: None,
            mods_job_label: None,
            mods_catalog: mod_catalog::with_native_themes(
                catalog_cache
                    .as_ref()
                    .map(|cache| cache.mods.clone())
                    .unwrap_or_default(),
            ),
            mods_catalog_fetched_at: catalog_cache
                .as_ref()
                .map(|cache| cache.fetched_at)
                .unwrap_or(0),
            mods_catalog_loaded: catalog_cache.is_some(),
            mods_catalog_notice: None,
            mods_catalog_job: None,
            mods_catalog_search: String::new(),
            mods_catalog_category: None,
            mods_catalog_process: None,
            mods_catalog_arch: None,
            mods_catalog_license: None,
            mods_catalog_status: mod_catalog::CatalogStatus::All,
            mods_catalog_page: 0,
            mods_activate_confirm: None,
            mods_detail_open: None,
            mods_detail_tab: ModDetailTab::Details,
            mods_details_cache: HashMap::new(),
            mods_details_job: None,
            mods_details_loading: None,
            mods_detail_error: None,
            mods_detail_images: HashMap::new(),
            mods_detail_image_errors: HashMap::new(),
            pending_detail_images: Vec::new(),
            mods_detail_lightbox: None,
            mods_detail_confirm: false,
            mod_creator_id: crate::mod_creator::DEFAULT_ID.to_owned(),
            mod_creator_name: crate::mod_creator::DEFAULT_NAME.to_owned(),
            mod_creator_description: crate::mod_creator::DEFAULT_DESCRIPTION.to_owned(),
            mod_creator_author: crate::mod_creator::DEFAULT_AUTHOR.to_owned(),
            mod_creator_include: crate::mod_creator::DEFAULT_INCLUDE.to_owned(),
            mod_creator_source: crate::mod_creator::default_template(),
            mod_creator_notice: None,
            mod_creator_tab: 0,
            mod_creator_readme: crate::mod_creator::extract_readme(
                &crate::mod_creator::default_template(),
            ),
            mod_creator_settings: crate::mod_creator::extract_settings(
                &crate::mod_creator::default_template(),
            ),
            mods_settings_edit_id: None,
            mods_settings_edit: None,
            settings_saved_until: None,
            mods_catalog_attempted: false,
            startup_profile_mods,
            startup_step: 0,
            startup_next_at: None,
            notice: None,
            tray,
            tray_command: Arc::new(Mutex::new(None)),
            quit_requested: Arc::new(AtomicBool::new(false)),
            shutdown_selection: None,
            shutdown_prompt_done: false,
            tray_handler_installed: false,
            tray_panel: false,
        };
        app.reload();
        app.select_active_library_entry();
        app.start_auto_update_check();
        // Arranque agendado: wallpaper -> mods -> widgets -> plugins.
        app.startup_step = 0;
        app.startup_next_at = Some(Instant::now() + Duration::from_millis(150));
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
        _ctx: &egui::Context,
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
        if self
            .pending_previews
            .iter()
            .any(|pending| pending.key == key)
        {
            return None;
        }
        if entry.preview_source().is_none() {
            return None;
        }
        let entry = entry.clone();
        let key_for_thread = key.clone();
        let (tx, rx) = mpsc::channel();
        let _ = thread::Builder::new()
            .name("paperpc-wallpaper-thumb".to_owned())
            .spawn(move || {
                let image = if prefer_render {
                    large_preview_image(&entry, max_width, max_height)
                } else {
                    preview_image(&entry, max_width, max_height)
                };
                let result = image.map(|image| {
                    egui::ColorImage::from_rgba_unmultiplied(
                        [image.width as usize, image.height as usize],
                        &image.pixels,
                    )
                });
                let _ = tx.send(result);
            });
        let _ = key_for_thread;
        self.pending_previews.push(PendingPreview { key, rx });
        None
    }

    fn poll_previews(&mut self, ctx: &egui::Context) {
        if self.pending_previews.is_empty() {
            return;
        }
        let mut pending = Vec::new();
        for item in self.pending_previews.drain(..) {
            match item.rx.try_recv() {
                Ok(Ok(image)) => {
                    let texture = ctx.load_texture(
                        format!("paperpc-wallpaper-{}", item.key),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.wallpaper_textures.insert(item.key, texture);
                }
                Ok(Err(error)) => {
                    self.wallpaper_preview_errors.insert(item.key, error);
                }
                Err(mpsc::TryRecvError::Empty) => pending.push(item),
                Err(mpsc::TryRecvError::Disconnected) => {}
            }
        }
        let still_pending = !pending.is_empty();
        self.pending_previews = pending;
        if still_pending {
            ctx.request_repaint_after(Duration::from_millis(60));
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
        let _ = self.wallpaper.stop();
        let options = WallpaperOptions::from_config(
            &self.wallpaper_config,
            self.settings.hardware_acceleration,
        );
        match self.wallpaper.start_with_options_async(&options) {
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
        if self.wallpaper_status.active() || self.wallpaper.is_starting() {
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
        if let Err(error) = self.wallpaper.start_with_options_async(&options) {
            self.notice = Some(format!("Wallpaper configurado não arrancou: {error}"));
        }
        self.wallpaper_status = self.wallpaper.poll();
    }

    /// Agenda de arranque pela ordem: wallpaper -> mods -> widgets -> plugins.
    fn drive_startup_queue(&mut self, ctx: &egui::Context) {
        let Some(next_at) = self.startup_next_at else {
            return;
        };
        let now = Instant::now();
        if now < next_at {
            ctx.request_repaint_after(next_at - now);
            return;
        }
        if matches!(self.startup_step, 2 | 3) && self.mods_job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        match self.startup_step {
            0 => {
                self.start_configured_wallpaper();
            }
            1 => {
                if let Some(mods) = self.startup_profile_mods.clone() {
                    if let Some(lua) = mods.lua.as_ref() {
                        if let Err(error) = lua.restore(&self.settings_path) {
                            self.notice = Some(format!("Lua do perfil: {error}"));
                        }
                        self.mods_state = paperpc_mods::load(&self.settings_path);
                    }
                    self.start_profile_mods_job(mods);
                }
            }
            2 => {
                if let Some(config) = self.current_config() {
                    if config.widgets.contains(WINDOWS_NO_BAR_HELPER_ID) {
                        self.sync_embedded_host();
                    }
                }
            }
            3 => {
                if let Some(config) = self.current_config() {
                    if config.plugins.contains(NOTCHTIVA_PLUGIN_ID) {
                        self.sync_embedded_host();
                    }
                }
            }
            _ => {
                self.startup_next_at = None;
                return;
            }
        }
        self.startup_step = self.startup_step.saturating_add(1);
        if self.startup_step >= 4 {
            self.startup_next_at = None;
        } else {
            let next = Instant::now() + Duration::from_millis(250);
            self.startup_next_at = Some(next);
            ctx.request_repaint_after(Duration::from_millis(250));
        }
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

    /// Diálogo Win32 nativo mostrado antes de terminar: checkboxes já ativas
    /// para widgets, plugins, wallpaper e mods. Devolve `true` se o utilizador
    /// confirmou a terminação com os componentes assinalados.
    fn confirm_shutdown(&mut self) -> ShutdownAction {
        use paperpc_platform_windows::native_ui::{DialogButton, DialogItem};

        let title = self.tr("PaperPC — terminar", "PaperPC — Quit").to_owned();
        let message = self
            .tr(
                "Ao fechar a PaperPC, quais os componentes que devem terminar?",
                "When closing PaperPC, which components should be stopped?",
            )
            .to_owned();
        let suffix = |active: bool| {
            if active {
                self.tr(" (ativo)", " (active)").to_owned()
            } else {
                self.tr(" (parado)", " (stopped)").to_owned()
            }
        };
        let host_running = self.notchtiva.is_running();
        let wallpaper_active = self.wallpaper_status.active();
        let mods_active =
            self.mods_state.active_mod.is_some() || self.mods_state.active_builtin_theme.is_some();
        let items = [
            DialogItem {
                label: format!(
                    "Widgets (Notchtiva / WindowsNoBarHelper){}",
                    suffix(host_running)
                ),
                checked: true,
            },
            DialogItem {
                label: format!(
                    "{}{}",
                    self.tr("Plugins (host incorporado)", "Plugins (embedded host)"),
                    suffix(host_running)
                ),
                checked: true,
            },
            DialogItem {
                label: format!(
                    "{}{}",
                    self.tr(
                        "Wallpaper (vídeo/imagem/efeitos)",
                        "Wallpaper (video/image/effects)"
                    ),
                    suffix(wallpaper_active)
                ),
                checked: true,
            },
            DialogItem {
                label: format!("Mods (hooks/DLL injection){}", suffix(mods_active)),
                checked: true,
            },
        ];
        let buttons = [
            DialogButton {
                label: self.tr("Cancelar", "Cancel").to_owned(),
                id: 2,
            },
            DialogButton {
                label: self
                    .tr("Terminar componentes", "Stop selected components")
                    .to_owned(),
                id: 1,
            },
            DialogButton {
                label: self.tr("Fechar aplicação", "Close application").to_owned(),
                id: 3,
            },
        ];
        let result =
            paperpc_platform_windows::native_ui::show_dialog(&title, &message, &items, &buttons);
        if result.button == 0 || result.button == 2 {
            self.shutdown_selection = None;
            return ShutdownAction::Cancel;
        }
        let selection = ShutdownSelection::from_checked(&result.checked);
        if result.button == 1 {
            self.apply_shutdown_selection(selection);
            self.shutdown_selection = None;
            return ShutdownAction::StopSelected;
        }
        self.shutdown_selection = Some(selection);
        ShutdownAction::StopAndQuit
    }

    /// Termina agora os componentes assinalados sem fechar a aplicação.
    fn apply_shutdown_selection(&mut self, selection: ShutdownSelection) {
        if selection.widgets || selection.plugins {
            if let Err(error) = self.notchtiva.stop() {
                self.notice = Some(format!("Widgets/Plugins: {error}"));
            }
        }
        if selection.wallpaper {
            if let Err(error) = self.wallpaper.stop() {
                self.notice = Some(format!("Wallpaper: {error}"));
            }
            self.wallpaper_status = self.wallpaper.poll();
        }
        if selection.mods {
            if let Err(error) = paperpc_mods::stop_all(&self.store, &self.settings_path) {
                self.notice = Some(format!("Mods: {error}"));
            }
            self.mods_state = paperpc_mods::load(&self.settings_path);
        }
    }

    /// Consome pedidos de uma segunda instância que não conseguiu abrir a UI.
    fn poll_control_requests(&mut self, ctx: &egui::Context) {
        for request in crate::control_request::take_all(&self.settings_path) {
            match request.action.as_str() {
                "show" => self.set_tray_panel(ctx, false),
                "quit" => {
                    self.shutdown_selection =
                        Some(ShutdownSelection::from_checked(&request.selection));
                    self.shutdown_prompt_done = true;
                    self.quit_requested.store(true, Ordering::Release);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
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
            if let Err(error) = self.notchtiva.start_with_config_async(&config) {
                self.notice = Some(format!("Host WebView2 embutido não arrancou: {error}"));
            }
        } else {
            if self.notchtiva.is_running() || self.notchtiva.is_starting() {
                let _ = self.notchtiva.stop();
            }
        }
        if self.notchtiva.is_running() {
            self.notchtiva.apply_config(&config);
        }
    }

    fn poll_embedded_host(&mut self) {
        let Some(result) = self.notchtiva.poll_pending_start() else {
            return;
        };
        match result {
            Err(error) => {
                self.notice = Some(format!("Host WebView2 embutido não arrancou: {error}"));
            }
            Ok(()) => match self.current_config() {
                Some(config) if extension_requires_host(&config) => {
                    self.notchtiva.apply_config(&config);
                }
                _ => {
                    let _ = self.notchtiva.stop();
                }
            },
        }
    }

    fn start_profile_mods_job(&mut self, mods: profiles::ProfileMods) {
        let settings_path = self.settings_path.clone();
        let store_path = self.store.path().to_path_buf();
        let modifications_enabled = self.settings.modifications_enabled;
        let label = self
            .tr("A aplicar mods do perfil", "Applying profile mods")
            .to_owned();
        self.start_mods_job(label, move || {
            let store = ConfigStore::new(store_path);
            let mut lines = Vec::new();
            lines.push(paperpc_mods::stop_all(&store, &settings_path)?);
            if let Some(id) = &mods.active_builtin_theme {
                let state = paperpc_mods::load(&settings_path);
                if state.active_builtin_theme.as_deref() != Some(id.as_str()) {
                    lines.push(paperpc_mods::activate_builtin_theme(
                        &settings_path,
                        id,
                        modifications_enabled,
                    )?);
                }
            }
            if let Some(id) = &mods.active_mod {
                let state = paperpc_mods::load(&settings_path);
                if state.active_mod.as_deref() != Some(id.as_str()) {
                    lines.push(paperpc_mods::activate(
                        &store,
                        &settings_path,
                        id,
                        modifications_enabled,
                    )?);
                }
            }
            Ok(lines.join("\n"))
        });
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
        let palette = Palette::from_dark(dark);
        let fill = palette.bg_app;
        let card_fill = palette.bg_card;
        let text = palette.text_primary;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    ui.heading(RichText::new("PaperPC").size(23.0).strong().color(text));
                    ui.label(RichText::new(subtitle).color(palette.text_secondary));
                    ui.add_space(13.0);

                    egui::Frame::new()
                        .fill(card_fill)
                        .stroke(Stroke::new(1.0_f32, palette.border_strong))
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
                                .fill(palette.accent),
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
        let palette = Palette::from_ui(ui);
        let row_size = Vec2::new(ui.available_width(), 40.0);
        ui.allocate_ui_with_layout(row_size, Layout::left_to_right(Align::Center), |ui| {
            let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
            ui.painter().rect(
                logo_rect,
                CornerRadius::same(Radii::MD),
                palette.bg_card,
                Stroke::new(1.0_f32, palette.border_strong),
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
                RichText::new("PaperPC")
                    .size(Typography::DISPLAY)
                    .strong()
                    .color(palette.text_primary),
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
                (Page::Profiles, UiIcon::Users, self.tr("Perfis", "Profiles")),
                (
                    Page::Settings,
                    UiIcon::Settings,
                    self.tr("Configuração", "Settings"),
                ),
            ];
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for &(page, icon, label) in tabs.iter().rev() {
                    if nav_tab(ui, palette, icon, label, self.page == page) {
                        self.set_page(page);
                    }
                }
            });
        });
    }

    fn show_app_settings(&mut self, ui: &mut egui::Ui) {
        let en = self.settings.is_english();
        let palette = Palette::from_ui(ui);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if en { "APPLICATION" } else { "APLICAÇÃO" })
                    .size(Typography::MICRO)
                    .strong()
                    .color(palette.accent_hover),
            );
            if self
                .settings_saved_until
                .is_some_and(|until| Instant::now() < until)
            {
                status_badge(ui, if en { "Saved" } else { "Guardado" });
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
        });
        ui.add_space(8.0);
        let mut settings = self.settings.clone();
        let mut request_reset = false;
        let tint = self.material.tint;
        card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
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
        card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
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
                    "Enabling modifications allows PaperPC's own native hooking/DLL injection engine to load Lua/YAML mods into the target processes you choose (Explorer, taskbar, Start menu, etc.). Use at your own risk: it may cause instability or security problems, and PaperPC is not responsible for viruses or damage. It remains disabled by default."
                } else {
                    "Ligar modificações permite ao motor nativo de hooking/DLL injection da própria PaperPC carregar mods Lua/YAML nos processos alvo que escolheres (Explorer, taskbar, menu Iniciar, etc.). É usado por tua conta e risco: pode causar instabilidade ou problemas de segurança, e o PaperPC não se responsabiliza por vírus ou danos. Mantém-se desligado por omissão."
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
                        "Enable modifications (native PaperPC hooking/DLL injection engine)"
                    } else {
                        "Ativar modificações (motor nativo de hooking/DLL injection da PaperPC)"
                    },
                ),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(if settings.modifications_enabled {
                    if en {
                        "Modifications enabled - import and activate Lua/YAML mods on the Mods page; activation injects the native engine into the listed target processes."
                    } else {
                        "Modificações ativadas - importa e ativa mods Lua/YAML na página Mods; cada ativação continua a exigir confirmação explícita."
                    }
                } else if en {
                    "Modifications disabled (project rule: no hooks by default)"
                } else {
                    "Modificações desativadas (regra do projeto: sem hooks por omissão)"
                })
                    .size(11.0)
                    .color(Color32::from_rgb(151, 172, 197)),
            );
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
            self.settings_saved_until = Some(Instant::now() + Duration::from_secs(2));
            ui.ctx().request_repaint_after(Duration::from_secs(2));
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
                    egui::Button::new(
                        RichText::new(self.tr("Adicionar wallpaper", "Add wallpaper")).strong(),
                    )
                    .fill(Color32::from_rgb(224, 106, 43)),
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
            if ui
                .button(self.tr("Adicionar pasta", "Add folder"))
                .clicked()
            {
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
            card_frame(ui.visuals().dark_mode, self.material.tint).show(ui, |ui| {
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

        let dark = ui.visuals().dark_mode;
        let palette = Palette::from_dark(dark);
        let tile_w = 158.0_f32;
        let tile_h = 138.0_f32;
        let gap = 12.0_f32;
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
                    let background = palette.bg_card;
                    let border = if selected || response.hovered() {
                        palette.accent
                    } else {
                        palette.border
                    };
                    painter.rect(
                        rect,
                        CornerRadius::same(Radii::MD),
                        background,
                        Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, border),
                        egui::StrokeKind::Inside,
                    );
                    let thumb_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 6.0, rect.top() + 6.0),
                        egui::pos2(rect.right() - 6.0, rect.top() + 98.0),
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
                            egui::pos2(thumb_rect.right() - 56.0, thumb_rect.top() + 6.0),
                            Vec2::new(50.0, 20.0),
                        );
                        painter.rect_filled(badge_rect, CornerRadius::same(10), palette.accent);
                        painter.text(
                            badge_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            if en { "Active" } else { "Ativo" },
                            egui::FontId::proportional(Typography::MICRO),
                            Color32::WHITE,
                        );
                    }
                    let text_color = palette.text_primary;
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
        card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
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
            ui.label(if en { "Decode" } else { "Descodificação" });
            ui.horizontal(|ui| {
                for decode in [
                    WallpaperDecode::Auto,
                    WallpaperDecode::Sync,
                    WallpaperDecode::SyncZero,
                ] {
                    let hint = match decode {
                        WallpaperDecode::Auto => {
                            if en {
                                "Decodes ahead and keeps frames buffered."
                            } else {
                                "Descodifica com antecedência e mantém frames em buffer."
                            }
                        }
                        WallpaperDecode::Sync => {
                            if en {
                                "Decodes on demand; small delay, saves RAM."
                            } else {
                                "Descodifica a pedido; pequeno atraso, poupa RAM."
                            }
                        }
                        WallpaperDecode::SyncZero => {
                            if en {
                                "Pre-decodes the next frame (one-frame cache, 0 ms extra)."
                            } else {
                                "Pré-descodifica o frame seguinte (cache de 1 frame, 0 ms extra)."
                            }
                        }
                    };
                    ui.selectable_value(&mut wp.decode, decode, decode_label(decode))
                        .on_hover_text(hint);
                }
            });
            ui.add_space(4.0);
            ui.checkbox(
                &mut wp.taskbar_transparent,
                if en {
                    "Transparent taskbar (keep wallpaper visible behind the taskbar)"
                } else {
                    "Barra de tarefas transparente (manter wallpaper visível atrás da barra)"
                },
            );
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
        let status_label = if status.active() {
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
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Wallpapers")
                    .size(Typography::H1)
                    .strong()
                    .color(Palette::from_ui(ui).text_primary),
            );
            status_badge(ui, status_label);
        });
        ui.add_space(12.0);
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
                card_frame(ui.visuals().dark_mode, self.material.tint).show(ui, |ui| {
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
                    card_frame(columns[0].visuals().dark_mode, self.material.tint).show(
                        &mut columns[0],
                        |ui| {
                            ui.label(RichText::new("Seguro por omissão").strong());
                            ui.add_space(5.0);
                            ui.label("A configuração inicial não activa widgets nem plugins.");
                        },
                    );
                    card_frame(columns[1].visuals().dark_mode, self.material.tint).show(
                        &mut columns[1],
                        |ui| {
                            ui.label(RichText::new("Estado separado").strong());
                            ui.add_space(5.0);
                            ui.label("A interface não altera o ficheiro Lua original.");
                        },
                    );
                });
                return;
            }
            ConfigState::Invalid(error) => {
                let error = error.clone();
                card_frame(ui.visuals().dark_mode, self.material.tint).show(ui, |ui| {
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
            card_frame(columns[0].visuals().dark_mode, self.material.tint).show(
                &mut columns[0],
                |ui| {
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
                },
            );
            card_frame(columns[1].visuals().dark_mode, self.material.tint).show(
                &mut columns[1],
                |ui| {
                    ui.label(RichText::new("Ajuste da imagem").size(15.0).strong());
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Enquadramento").color(Color32::from_rgb(163, 181, 203)),
                    );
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
                },
            );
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

    fn start_mods_job(
        &mut self,
        label: String,
        job: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(job());
        });
        self.mods_job = Some(rx);
        self.mods_job_label = Some(label);
        self.mods_notice = None;
    }

    fn poll_mods_job(&mut self) {
        let Some(receiver) = self.mods_job.as_ref() else {
            return;
        };
        match receiver.try_recv() {
            Ok(result) => {
                self.mods_job = None;
                self.mods_job_label = None;
                self.reload();
                if !(self.startup_next_at.is_some() && self.startup_step < 3) {
                    self.sync_embedded_host();
                }
                self.mods_state = paperpc_mods::load(&self.settings_path);
                if let Some(preview) = self.mods_preview.clone() {
                    if !self
                        .mods_state
                        .entries
                        .iter()
                        .any(|entry| entry.id == preview)
                    {
                        self.mods_preview = None;
                    }
                }
                self.mods_notice = Some(match result {
                    Ok(message) => message,
                    Err(error) => error,
                });
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.mods_job = None;
                self.mods_job_label = None;
                self.mods_notice = Some(
                    self.tr(
                        "A operação terminou sem resposta.",
                        "The operation ended without a response.",
                    )
                    .to_owned(),
                );
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    fn show_mods_loading(&self, ui: &mut egui::Ui) {
        let Some(label) = self.mods_job_label.clone() else {
            return;
        };
        ui.add_space(10.0);
        egui::Frame::default()
            .fill(Color32::from_rgba_unmultiplied(38, 70, 112, 120))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(115, 176, 230, 110),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let time = ui.input(|input| input.time) as f32;
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::hover());
                    let painter = ui.painter_at(rect);
                    let center = rect.center();
                    let radius = 9.5;
                    let phase = time * 3.2;
                    for index in 0..8 {
                        let angle = phase + index as f32 * std::f32::consts::TAU / 8.0;
                        let position = center + Vec2::new(angle.cos(), angle.sin()) * radius;
                        let brightness = (index as f32 / 8.0 * 235.0 + 20.0) as u8;
                        painter.circle_filled(
                            position,
                            2.7,
                            Color32::from_rgba_unmultiplied(
                                150 + brightness / 4,
                                205,
                                255,
                                brightness,
                            ),
                        );
                    }
                    let dots = ".".repeat(((time * 2.5) as usize % 4) + 1);
                    ui.label(
                        RichText::new(format!("{label}{dots}"))
                            .size(13.0)
                            .strong()
                            .color(Color32::from_rgb(210, 228, 248)),
                    );
                });
            });
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }

    fn start_catalog_fetch(&mut self) {
        let language = self.settings.language.clone();
        let settings_path = self.settings_path.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let result = mod_catalog::fetch_catalog(&language);
            if let Ok(load) = &result {
                let cache = mod_catalog::CatalogCache {
                    fetched_at: load.fetched_at,
                    mods: load
                        .mods
                        .iter()
                        .filter(|item| !item.native_theme)
                        .cloned()
                        .collect(),
                };
                let _ = mod_catalog::save_cache(&settings_path, &cache);
            }
            let _ = tx.send(result);
        });
        self.mods_catalog_job = Some(rx);
        self.mods_catalog_notice = None;
        self.mods_catalog_attempted = true;
    }

    fn poll_catalog_job(&mut self) {
        let Some(receiver) = self.mods_catalog_job.as_ref() else {
            return;
        };
        match receiver.try_recv() {
            Ok(result) => {
                self.mods_catalog_job = None;
                match result {
                    Ok(load) => {
                        self.mods_catalog = mod_catalog::with_native_themes(load.mods);
                        self.mods_catalog_fetched_at = load.fetched_at;
                        self.mods_catalog_loaded = true;
                        self.mods_catalog_page = 0;
                        self.mods_catalog_notice = Some(match load.external_error {
                            Some(error) if load.external_loaded => format!(
                                "{} ({error})",
                                self.tr(
                                    "Catálogo oficial atualizado; catálogo externo indisponível",
                                    "Official catalog refreshed; external catalog unavailable",
                                )
                            ),
                            Some(error) => format!(
                                "{}: {error}",
                                self.tr(
                                    "Catálogo oficial atualizado, mas o catálogo externo falhou",
                                    "Official catalog refreshed, but the external catalog failed",
                                )
                            ),
                            None => format!(
                                "{} ({} {})",
                                self.tr(
                                    "Catálogo Windhawk atualizado",
                                    "Windhawk catalog refreshed"
                                ),
                                self.mods_catalog.len(),
                                self.tr("mods", "mods")
                            ),
                        });
                    }
                    Err(error) => {
                        self.mods_catalog_notice = Some(format!(
                            "{}: {error}",
                            self.tr("Erro ao carregar o catálogo", "Failed to load the catalog")
                        ));
                    }
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.mods_catalog_job = None;
                self.mods_catalog_notice = Some(
                    self.tr(
                        "O carregamento do catálogo terminou sem resposta.",
                        "Catalog loading ended without a response.",
                    )
                    .to_owned(),
                );
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    fn show_mods_catalog(&mut self, ui: &mut egui::Ui, tint: f32, en: bool, busy: bool) {
        const PAGE_SIZE: usize = 18;
        self.poll_catalog_job();
        if self.mods_catalog_job.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }
        if !self.mods_catalog_loaded
            && !self.mods_catalog_attempted
            && self.mods_catalog_job.is_none()
        {
            self.start_catalog_fetch();
        }
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.tr(
                    "CATÁLOGO DE MODS E TEMAS",
                    "MODS AND THEMES CATALOG",
                ))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
            );
            ui.label(
                RichText::new(format!(
                        "— {} {}",
                        self.mods_catalog.len(),
                        self.tr("mods e temas", "mods and themes")
                    ))
                    .size(10.0)
                    .color(Color32::from_rgb(151, 172, 197)),
            );
            if self.mods_catalog_fetched_at > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        self.tr("atualizado em", "updated on"),
                        mod_catalog::format_date_ms(self.mods_catalog_fetched_at)
                    ))
                    .size(10.0)
                    .color(Color32::from_rgb(151, 172, 197)),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.mods_catalog_job.is_some() {
                    self.tr("A carregar catálogo…", "Loading catalog…")
                } else if self.mods_catalog_loaded {
                    self.tr("Atualizar catálogo", "Refresh catalog")
                } else {
                    self.tr("Carregar catálogo", "Load catalog")
                };
                let mut button = ui.add_enabled(
                    self.mods_catalog_job.is_none(),
                    egui::Button::new(label),
                );
                if self.mods_catalog_job.is_none() {
                    button = button.on_hover_text(self.tr(
                        "Obtém o catálogo de mods.windhawk.net (com fallback para catalog.json) e o catálogo externo de submissões.",
                        "Fetches the mods.windhawk.net catalog (falling back to catalog.json) and the external submissions catalog.",
                    ));
                }
                if button.clicked() {
                    self.start_catalog_fetch();
                }
            });
        });
        ui.add_space(4.0);

        if !self.settings.modifications_enabled {
            ui.add_space(4.0);
            egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(245, 158, 11, 24))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 158, 11, 110)))
            .corner_radius(CornerRadius::same(Radii::SM))
            .inner_margin(Spacing::SM)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr(
                        "Aviso: mods e temas alteram o sistema; ativar exige confirmação explícita e pode pedir administrador (UAC). A tradução .wh.cpp → Lua/YAML pode ser parcial. Importar nunca ativa automaticamente.",
                        "Warning: mods and themes change the system; activating requires explicit confirmation and may require administrator (UAC). The .wh.cpp → Lua/YAML translation may be partial. Importing never activates automatically.",
                    ))
                    .size(Typography::CAPTION)
                    .color(Color32::from_rgb(245, 190, 120)),
                );
            });
        }
        if let Some(notice) = self.mods_catalog_notice.clone() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(notice)
                    .size(10.5)
                    .color(Color32::from_rgb(196, 216, 240)),
            );
        }
        if self.mods_catalog_job.is_some() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{}…",
                    self.tr(
                        "A obter catálogo de mods.windhawk.net",
                        "Fetching catalog from mods.windhawk.net"
                    )
                ))
                .size(11.0)
                .color(Color32::from_rgb(210, 228, 248)),
            );
        }

        // Pesquisa + filtros combináveis.
        ui.add_space(8.0);
        let mut filters_changed = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.tr("Pesquisar:", "Search:"))
                    .size(11.0)
                    .color(Color32::from_rgb(163, 181, 203)),
            );
            let search_hint = self.tr(
                "nome, ID, descrição ou autor…",
                "name, ID, description or author…",
            );
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.mods_catalog_search)
                        .desired_width(320.0)
                        .hint_text(search_hint),
                )
                .changed()
            {
                filters_changed = true;
            }
            let has_filters = !self.mods_catalog_search.trim().is_empty()
                || self.mods_catalog_category.is_some()
                || self.mods_catalog_process.is_some()
                || self.mods_catalog_arch.is_some()
                || self.mods_catalog_license.is_some()
                || self.mods_catalog_status != mod_catalog::CatalogStatus::All;
            if has_filters
                && ui
                    .button(self.tr("Limpar filtros", "Clear filters"))
                    .clicked()
            {
                self.mods_catalog_search.clear();
                self.mods_catalog_category = None;
                self.mods_catalog_process = None;
                self.mods_catalog_arch = None;
                self.mods_catalog_license = None;
                self.mods_catalog_status = mod_catalog::CatalogStatus::All;
                filters_changed = true;
            }
        });
        let processes = mod_catalog::process_options(&self.mods_catalog);
        let architectures = mod_catalog::architecture_options(&self.mods_catalog);
        let licenses = mod_catalog::license_options(&self.mods_catalog);
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("mods-catalog-category")
                .selected_text(
                    self.mods_catalog_category.clone().unwrap_or_else(|| {
                        self.tr("Todas as categorias", "All categories").to_owned()
                    }),
                )
                .width(190.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(
                            self.mods_catalog_category.is_none(),
                            self.tr("Todas as categorias", "All categories"),
                        )
                        .clicked()
                    {
                        self.mods_catalog_category = None;
                        filters_changed = true;
                    }
                    for category in mod_catalog::category_options() {
                        let selected = self.mods_catalog_category.as_deref() == Some(*category);
                        if ui.selectable_label(selected, *category).clicked() {
                            self.mods_catalog_category = Some((*category).to_owned());
                            filters_changed = true;
                        }
                    }
                });
        });
        let advanced_count = [
            self.mods_catalog_process.is_some(),
            self.mods_catalog_arch.is_some(),
            self.mods_catalog_license.is_some(),
            self.mods_catalog_status != mod_catalog::CatalogStatus::All,
        ]
        .into_iter()
        .filter(|active| *active)
        .count();
        egui::CollapsingHeader::new(if advanced_count > 0 {
            format!(
                "{} ({advanced_count})",
                self.tr("Filtros avançados", "Advanced filters")
            )
        } else {
            self.tr("Filtros avançados", "Advanced filters").to_owned()
        })
        .id_salt("mods-advanced-filters")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("mods-catalog-process")
                    .selected_text(
                        self.mods_catalog_process
                            .as_deref()
                            .map(|value| {
                                if value == "*" {
                                    self.tr("Todos os processos (*)", "All processes (*)")
                                        .to_owned()
                                } else {
                                    value.to_owned()
                                }
                            })
                            .unwrap_or_else(|| {
                                self.tr("Todos os processos", "All processes").to_owned()
                            }),
                    )
                    .width(185.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                self.mods_catalog_process.is_none(),
                                self.tr("Todos os processos", "All processes"),
                            )
                            .clicked()
                        {
                            self.mods_catalog_process = None;
                            filters_changed = true;
                        }
                        for process in &processes {
                            let label = if process == "*" {
                                self.tr("Todos os processos (*)", "All processes (*)")
                                    .to_owned()
                            } else {
                                process.clone()
                            };
                            let selected =
                                self.mods_catalog_process.as_deref() == Some(process.as_str());
                            if ui.selectable_label(selected, label).clicked() {
                                self.mods_catalog_process = Some(process.clone());
                                filters_changed = true;
                            }
                        }
                    });
                egui::ComboBox::from_id_salt("mods-catalog-arch")
                    .selected_text(self.mods_catalog_arch.clone().unwrap_or_else(|| {
                        self.tr("Todas as arquiteturas", "All architectures")
                            .to_owned()
                    }))
                    .width(155.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                self.mods_catalog_arch.is_none(),
                                self.tr("Todas as arquiteturas", "All architectures"),
                            )
                            .clicked()
                        {
                            self.mods_catalog_arch = None;
                            filters_changed = true;
                        }
                        for arch in &architectures {
                            let selected = self.mods_catalog_arch.as_deref() == Some(arch.as_str());
                            if ui.selectable_label(selected, arch.as_str()).clicked() {
                                self.mods_catalog_arch = Some(arch.clone());
                                filters_changed = true;
                            }
                        }
                    });
                egui::ComboBox::from_id_salt("mods-catalog-license")
                    .selected_text(
                        self.mods_catalog_license
                            .as_deref()
                            .map(|value| {
                                if value.is_empty() {
                                    self.tr("Sem licença indicada", "No license listed")
                                        .to_owned()
                                } else {
                                    value.to_owned()
                                }
                            })
                            .unwrap_or_else(|| {
                                self.tr("Todas as licenças", "All licenses").to_owned()
                            }),
                    )
                    .width(165.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                self.mods_catalog_license.is_none(),
                                self.tr("Todas as licenças", "All licenses"),
                            )
                            .clicked()
                        {
                            self.mods_catalog_license = None;
                            filters_changed = true;
                        }
                        for license in &licenses {
                            let selected =
                                self.mods_catalog_license.as_deref() == Some(license.as_str());
                            if ui.selectable_label(selected, license.as_str()).clicked() {
                                self.mods_catalog_license = Some(license.clone());
                                filters_changed = true;
                            }
                        }
                        if ui
                            .selectable_label(
                                self.mods_catalog_license.as_deref() == Some(""),
                                self.tr("Sem licença indicada", "No license listed"),
                            )
                            .clicked()
                        {
                            self.mods_catalog_license = Some(String::new());
                            filters_changed = true;
                        }
                    });
                egui::ComboBox::from_id_salt("mods-catalog-status")
                    .selected_text(self.mods_catalog_status.label(en))
                    .width(175.0)
                    .show_ui(ui, |ui| {
                        for status in mod_catalog::CatalogStatus::ALL {
                            if ui
                                .selectable_label(
                                    self.mods_catalog_status == status,
                                    status.label(en),
                                )
                                .clicked()
                            {
                                self.mods_catalog_status = status;
                                filters_changed = true;
                            }
                        }
                    });
            });
        });
        if filters_changed {
            self.mods_catalog_page = 0;
        }

        // Filtra e pagina.
        let installed: HashMap<String, String> = self
            .mods_state
            .entries
            .iter()
            .map(|entry| (entry.id.clone(), entry.version.clone()))
            .collect();
        let active_id = self.mods_state.active_mod.clone();
        let active_theme = self.mods_state.active_builtin_theme.clone();
        let query = mod_catalog::CatalogQuery {
            search: self.mods_catalog_search.clone(),
            category: self.mods_catalog_category.clone(),
            process: self.mods_catalog_process.clone(),
            architecture: self.mods_catalog_arch.clone(),
            license: self.mods_catalog_license.clone(),
            status: self.mods_catalog_status,
        };
        let filtered_indices: Vec<usize> = self
            .mods_catalog
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let native_active =
                    item.native_theme && active_theme.as_deref() == Some(item.id.as_str());
                let installed_version = if item.native_theme {
                    native_active.then_some("nativo")
                } else {
                    installed.get(&item.id).map(String::as_str)
                };
                let active = native_active || active_id.as_deref() == Some(item.id.as_str());
                query.matches(item, installed_version, active)
            })
            .map(|(index, _)| index)
            .collect();
        let total = filtered_indices.len();
        let page_count = total.div_ceil(PAGE_SIZE).max(1);
        if self.mods_catalog_page >= page_count {
            self.mods_catalog_page = page_count - 1;
        }
        let page = self.mods_catalog_page;
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "{} {} {}",
                total,
                self.tr("mods correspondem aos filtros", "mods match the filters"),
                if self.mods_catalog_loaded {
                    format!(
                        "({}/{} {})",
                        page + 1,
                        page_count,
                        self.tr("páginas", "pages")
                    )
                } else {
                    String::new()
                }
            ))
            .size(10.5)
            .color(Color32::from_rgb(151, 172, 197)),
        );
        ui.add_space(6.0);

        if self.mods_catalog.is_empty() && self.mods_catalog_job.is_none() {
            card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr(
                        "Sem catálogo em cache. Clica em 'Carregar catálogo' para pesquisar os mods do Windhawk.",
                        "No cached catalog. Click 'Load catalog' to search Windhawk mods.",
                    ))
                    .size(11.0)
                    .color(Color32::from_rgb(151, 172, 197)),
                );
            });
            return;
        }
        if total == 0 {
            card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr(
                        "Nenhum mod corresponde aos filtros selecionados.",
                        "No mod matches the selected filters.",
                    ))
                    .size(11.0)
                    .color(Color32::from_rgb(151, 172, 197)),
                );
            });
            return;
        }

        let start = page * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(total);
        let page_items: Vec<mod_catalog::CatalogMod> = filtered_indices[start..end]
            .iter()
            .map(|index| self.mods_catalog[*index].clone())
            .collect();
        let mut install_action: Option<mod_catalog::CatalogMod> = None;
        let mut native_action: Option<(bool, String, String)> = None;
        let mut detail_action: Option<mod_catalog::CatalogMod> = None;
        ui.columns(3, |columns| {
            for (index, item) in page_items.iter().enumerate() {
                let column = &mut columns[index % 3];
                let native_active =
                    item.native_theme && active_theme.as_deref() == Some(item.id.as_str());
                let installed_version = if item.native_theme {
                    native_active.then(|| "nativo".to_owned())
                } else {
                    installed.get(&item.id).cloned()
                };
                let active = native_active || active_id.as_deref() == Some(item.id.as_str());
                card_frame(column.visuals().dark_mode, tint).show(column, |ui| {
                    let palette = Palette::from_ui(ui);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("{} ({})", item.name, item.category))
                                .size(Typography::BODY)
                                .strong()
                                .color(palette.text_primary),
                        );
                        if active {
                            status_badge(ui, self.tr("Ativo", "Active"));
                        } else if installed_version.is_some() {
                            status_badge(ui, self.tr("Instalado", "Installed"));
                        }
                        if item.native_theme {
                            ui.label(
                                RichText::new(self.tr("Tema nativo", "Native theme"))
                                    .size(Typography::MICRO)
                                    .color(palette.success),
                            );
                        }
                        if item.external || item.submitted {
                            ui.label(
                                RichText::new(if item.submitted {
                                    self.tr("Submetido", "Submitted")
                                } else {
                                    self.tr("Externo", "External")
                                })
                                .size(Typography::MICRO)
                                .color(Color32::from_rgb(190, 170, 240)),
                            );
                        }
                        if item.is_pre_release() {
                            ui.label(
                                RichText::new(self.tr("Pré-lançamento", "Pre-release"))
                                    .size(Typography::MICRO)
                                    .color(palette.warning),
                            );
                        }
                    });
                    ui.label(
                        RichText::new(format!("{} · v{} · {}", item.id, item.version, item.author))
                            .size(Typography::MICRO)
                            .color(palette.text_secondary),
                    );
                    if let Some(update) = item.update_info(installed_version.as_deref()) {
                        ui.label(
                            RichText::new(format!(
                                "{}: {update}",
                                self.tr("Atualização", "Update")
                            ))
                            .size(Typography::MICRO)
                            .strong()
                            .color(palette.success),
                        );
                    }
                    if !item.nuked.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "{}: {}",
                                self.tr("Removido", "Nuked"),
                                item.nuked
                            ))
                            .size(Typography::MICRO)
                            .color(palette.danger),
                        );
                    }
                    if !item.description.is_empty() {
                        ui.label(
                            RichText::new(truncate_with_ellipsis(&item.description, 130))
                                .size(Typography::BODY_SMALL)
                                .color(palette.text_secondary),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}: {} · {}:",
                                self.tr("utilizadores", "users"),
                                item.users,
                                self.tr("avaliação", "rating"),
                            ))
                            .size(Typography::MICRO)
                            .color(palette.text_muted),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} {}/10",
                                rating_stars_text(item.rating),
                                item.rating
                            ))
                            .size(Typography::MICRO)
                            .color(Color32::from_rgb(250, 204, 21)),
                        );
                    });
                    if !item.native_theme {
                        ui.label(
                            RichText::new(format!(
                                "{}: {} · {}: {}",
                                self.tr("publicado", "published"),
                                mod_catalog::format_date_ms(item.published),
                                self.tr("atualizado", "updated"),
                                mod_catalog::format_date_ms(item.updated),
                            ))
                            .size(Typography::MICRO)
                            .color(palette.text_muted),
                        );
                        if !item.github.is_empty() {
                            ui.label(
                                RichText::new(format!("GitHub: {}", item.github))
                                    .size(Typography::MICRO)
                                    .color(palette.text_muted),
                            );
                        }
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.small_button(self.tr("Detalhes", "Details")).clicked() {
                            detail_action = Some(item.clone());
                        }
                        if item.native_theme {
                            if !busy {
                                let label = if native_active {
                                    self.tr("Desativar", "Deactivate")
                                } else {
                                    self.tr("Ativar", "Activate")
                                };
                                if ui.small_button(label).clicked() {
                                    if native_active {
                                        native_action =
                                            Some((false, item.id.clone(), item.name.clone()));
                                    } else {
                                        self.mods_activate_confirm =
                                            Some((1, item.id.clone(), item.name.clone()));
                                    }
                                }
                            }
                        } else {
                            let can_install = !busy && item.nuked.is_empty();
                            let up_to_date =
                                installed_version.as_deref() == Some(item.version.as_str());
                            let label = if installed_version.is_none() {
                                self.tr("Instalar", "Install")
                            } else if up_to_date {
                                self.tr("Instalado", "Installed")
                            } else {
                                self.tr("Atualizar", "Update")
                            };
                            if ui
                                .add_enabled(can_install && !up_to_date, egui::Button::new(label))
                                .clicked()
                            {
                                install_action = Some(item.clone());
                            }
                        }
                    });
                });
                column.add_space(6.0);
            }
        });

        if let Some(item) = detail_action {
            self.open_mod_detail(&item);
        }
        if let Some(item) = install_action {
            let store_path = self.store.path().to_path_buf();
            let settings_path = self.settings_path.clone();
            let label = format!(
                "{}: {}",
                self.tr("A instalar do catálogo", "Installing from catalog"),
                item.name
            );
            self.start_mods_job(label, move || {
                let store = ConfigStore::new(store_path);
                mod_catalog::install_from_catalog(&store, &settings_path, &item)
            });
        }
        if let Some((activate, id, name)) = native_action {
            let modifications_enabled = self.settings.modifications_enabled;
            let settings_path = self.settings_path.clone();
            if activate {
                self.start_mods_job(
                    format!("{}: {name}", self.tr("A carregar tema", "Loading theme")),
                    move || {
                        paperpc_mods::activate_builtin_theme(
                            &settings_path,
                            &id,
                            modifications_enabled,
                        )
                    },
                );
            } else {
                self.start_mods_job(
                    self.tr("A desativar tema", "Deactivating theme").to_owned(),
                    move || paperpc_mods::deactivate_builtin_theme(&settings_path),
                );
            }
        }

        // Paginação.
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(page > 0, egui::Button::new(self.tr("Anterior", "Previous")))
                .clicked()
            {
                self.mods_catalog_page = page.saturating_sub(1);
            }
            ui.label(
                RichText::new(format!(
                    "{} {} / {}",
                    self.tr("Página", "Page"),
                    page + 1,
                    page_count
                ))
                .size(11.0)
                .color(Color32::from_rgb(163, 181, 203)),
            );
            if ui
                .add_enabled(
                    page + 1 < page_count,
                    egui::Button::new(self.tr("Seguinte", "Next")),
                )
                .clicked()
            {
                self.mods_catalog_page = page + 1;
            }
            if total > 0 {
                ui.label(
                    RichText::new(format!("({total} {})", self.tr("resultados", "results")))
                        .size(10.5)
                        .color(Color32::from_rgb(151, 172, 197)),
                );
            }
        });
    }

    fn show_active_mods(&mut self, ui: &mut egui::Ui, tint: f32, en: bool, busy: bool) {
        ui.add_space(18.0);
        ui.label(
            RichText::new(self.tr("MODS ATIVOS", "ACTIVE MODS"))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(6.0);
        let active_theme = self.mods_state.active_builtin_theme.clone();
        let active_mod = self.mods_state.active_mod.clone();
        let active_mod_name = active_mod.as_deref().and_then(|id| {
            self.mods_state
                .entries
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| entry.name.clone())
        });
        let mut deactivate: Option<(u8, String)> = None;
        card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
            if active_theme.is_none() && active_mod.is_none() {
                ui.label(
                    RichText::new(self.tr("Nenhum mod ou tema ativo.", "No active mod or theme."))
                        .size(11.0)
                        .color(Color32::from_rgb(151, 172, 197)),
                );
                return;
            }
            if let Some(theme_id) = &active_theme {
                ui.horizontal(|ui| {
                    let theme_name = paperpc_mod_engine::TASKBAR_THEMES
                        .iter()
                        .find(|theme| theme.id == theme_id.as_str())
                        .map(|theme| theme.name)
                        .unwrap_or(theme_id.as_str());
                    ui.label(
                        RichText::new(format!(
                            "{}: {} ({theme_id})",
                            self.tr("Tema nativo (barra de tarefas)", "Native theme (taskbar)"),
                            theme_name
                        ))
                        .size(12.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !busy
                            && action_button(ui, UiIcon::Star, self.tr("Desativar", "Deactivate"))
                                .clicked()
                        {
                            deactivate = Some((1, theme_id.clone()));
                        }
                    });
                });
            }
            if let Some(mod_id) = &active_mod {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}: {} ({mod_id})",
                            self.tr("Mod", "Mod"),
                            active_mod_name.as_deref().unwrap_or(mod_id.as_str())
                        ))
                        .size(12.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !busy
                            && action_button(ui, UiIcon::Star, self.tr("Desativar", "Deactivate"))
                                .clicked()
                        {
                            deactivate = Some((2, mod_id.clone()));
                        }
                    });
                });
            }
        });
        if let Some((kind, id)) = deactivate {
            let settings_path = self.settings_path.clone();
            let store_path = self.store.path().to_path_buf();
            if kind == 1 {
                self.start_mods_job(
                    self.tr("A desativar tema", "Deactivating theme").to_owned(),
                    move || paperpc_mods::deactivate_builtin_theme(&settings_path),
                );
            } else {
                self.start_mods_job(
                    self.tr("A desativar mod", "Deactivating mod").to_owned(),
                    move || {
                        let store = ConfigStore::new(store_path);
                        paperpc_mods::deactivate(&store, &settings_path)
                            .map(|message| format!("{message} ({id})"))
                    },
                );
            }
        }
        let _ = en;
    }

    fn open_mod_detail(&mut self, item: &mod_catalog::CatalogMod) {
        self.mods_detail_open = Some(item.id.clone());
        self.mods_detail_tab = ModDetailTab::Details;
        self.mods_detail_confirm = false;
        self.mods_detail_error = None;
        if !self.mods_details_cache.contains_key(&item.id) {
            let fallback = mod_catalog::fallback_detail(item);
            self.mods_details_cache.insert(item.id.clone(), fallback);
            self.start_mod_detail_fetch(item.clone());
        }
    }

    fn start_mod_detail_fetch(&mut self, item: mod_catalog::CatalogMod) {
        let id = item.id.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let result =
                mod_catalog::fetch_mod_detail(&item).map(|detail| (item.id.clone(), detail));
            let _ = tx.send(result);
        });
        self.mods_details_job = Some(rx);
        self.mods_details_loading = Some(id);
        self.mods_detail_error = None;
    }

    fn poll_mod_details(&mut self, ctx: &egui::Context) {
        if let Some(receiver) = self.mods_details_job.as_ref() {
            match receiver.try_recv() {
                Ok(Ok((id, detail))) => {
                    self.mods_details_cache.insert(id, detail);
                    self.mods_details_loading = None;
                    self.mods_details_job = None;
                    self.mods_detail_error = None;
                    ctx.request_repaint();
                }
                Ok(Err(error)) => {
                    self.mods_details_loading = None;
                    self.mods_details_job = None;
                    self.mods_detail_error = Some(error);
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.mods_details_loading = None;
                    self.mods_details_job = None;
                    self.mods_detail_error = Some(
                        self.tr(
                            "O pedido de detalhes terminou sem resposta.",
                            "The details request ended without a response.",
                        )
                        .to_owned(),
                    );
                }
            }
        }
        if !self.pending_detail_images.is_empty() {
            let mut pending = Vec::new();
            for item in self.pending_detail_images.drain(..) {
                match item.rx.try_recv() {
                    Ok(Ok(image)) => {
                        let texture = ctx.load_texture(
                            format!("paperpc-modimg-{}", item.url),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        self.mods_detail_images.insert(item.url, texture);
                    }
                    Ok(Err(error)) => {
                        self.mods_detail_image_errors.insert(item.url, error);
                    }
                    Err(mpsc::TryRecvError::Empty) => pending.push(item),
                    Err(mpsc::TryRecvError::Disconnected) => {}
                }
            }
            let still_pending = !pending.is_empty();
            self.pending_detail_images = pending;
            if still_pending {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }
    }

    fn ensure_mod_detail_image(
        &mut self,
        ctx: &egui::Context,
        url: &str,
    ) -> Option<egui::TextureId> {
        if let Some(texture) = self.mods_detail_images.get(url) {
            return Some(texture.id());
        }
        if self.mods_detail_image_errors.contains_key(url)
            || self
                .pending_detail_images
                .iter()
                .any(|pending| pending.url == url)
        {
            return None;
        }
        let url_owned = url.to_owned();
        let url_for_thread = url_owned.clone();
        let (tx, rx) = mpsc::channel();
        let _ = thread::Builder::new()
            .name("paperpc-mod-image".to_owned())
            .spawn(move || {
                let result = (|| {
                    let bytes = paperpc_platform_windows::net::https_request_bytes(
                        &url_for_thread,
                        20_000,
                    )?;
                    let image = if bytes.starts_with(b"\\x89PNG") {
                        paperpc_renderer::decode_png(&bytes)?
                    } else if bytes.starts_with(&[0xFF, 0xD8]) {
                        paperpc_renderer::decode_jpeg(&bytes)?
                    } else {
                        return Err("formato de imagem não suportado".to_owned());
                    };
                    Ok(egui::ColorImage::from_rgba_unmultiplied(
                        [image.width as usize, image.height as usize],
                        &image.pixels,
                    ))
                })();
                let _ = tx.send(result);
            });
        self.pending_detail_images
            .push(PendingModImage { url: url_owned, rx });
        ctx.request_repaint_after(Duration::from_millis(120));
        None
    }

    fn render_mod_markdown(&mut self, ui: &mut egui::Ui, palette: Palette, text: &str) {
        let mut links: Vec<String> = Vec::new();
        let mut code_block: Vec<String> = Vec::new();
        let mut in_code = false;
        let lines: Vec<&str> = text.lines().collect();
        for raw_line in lines {
            let line = raw_line.trim_end();
            if line.trim_start().starts_with("```") {
                if in_code {
                    let code = code_block.join("\\n");
                    egui::Frame::new()
                        .fill(palette.bg_app)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .corner_radius(CornerRadius::same(Radii::SM))
                        .inner_margin(Spacing::SM)
                        .show(ui, |ui| {
                            egui::ScrollArea::horizontal()
                                .id_salt(("mod-code", code.len()))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(code.as_str())
                                            .monospace()
                                            .size(Typography::BODY_SMALL)
                                            .color(palette.text_primary),
                                    );
                                });
                        });
                    ui.add_space(Spacing::SM);
                    code_block.clear();
                    in_code = false;
                } else {
                    in_code = true;
                }
                continue;
            }
            if in_code {
                code_block.push(line.to_owned());
                continue;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                ui.add_space(Spacing::SM);
                continue;
            }
            if trimmed.starts_with("![") {
                let images = mod_catalog::parse_markdown_images(trimmed);
                if !images.is_empty() {
                    for image in images {
                        let texture = self.ensure_mod_detail_image(ui.ctx(), &image.url);
                        if let Some(texture_id) = texture {
                            let size = self
                                .mods_detail_images
                                .get(&image.url)
                                .map(|texture| texture.size_vec2())
                                .unwrap_or(Vec2::new(480.0, 270.0));
                            let max_width = 560.0_f32;
                            let scale = if size.x > max_width {
                                max_width / size.x
                            } else {
                                1.0
                            };
                            let display = size * scale;
                            let (rect, response) =
                                ui.allocate_exact_size(display, egui::Sense::click());
                            ui.painter().image(
                                texture_id,
                                rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                Color32::WHITE,
                            );
                            if response.clicked() {
                                self.mods_detail_lightbox = Some(image.url.clone());
                            }
                            if let Some(caption) = &image.caption {
                                ui.label(
                                    RichText::new(caption.as_str())
                                        .size(Typography::CAPTION)
                                        .color(palette.text_muted),
                                );
                            }
                        } else {
                            egui::Frame::new()
                                .fill(palette.bg_panel)
                                .corner_radius(CornerRadius::same(Radii::SM))
                                .inner_margin(Spacing::MD)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(
                                            image.caption.as_deref().unwrap_or("Imagem / Image"),
                                        )
                                        .size(Typography::CAPTION)
                                        .color(palette.text_muted),
                                    );
                                    ui.label(
                                        RichText::new(
                                            if self
                                                .mods_detail_image_errors
                                                .contains_key(&image.url)
                                            {
                                                self.tr(
                                                    "Imagem indisponível offline.",
                                                    "Image unavailable offline.",
                                                )
                                            } else {
                                                self.tr("A carregar imagem...", "Loading image...")
                                            },
                                        )
                                        .size(Typography::CAPTION)
                                        .color(palette.text_muted),
                                    );
                                });
                        }
                        ui.add_space(Spacing::SM);
                    }
                    continue;
                }
            }
            if let Some(heading) = trimmed.strip_prefix("### ") {
                ui.label(
                    RichText::new(heading)
                        .size(Typography::H2)
                        .strong()
                        .color(palette.text_primary),
                );
            } else if let Some(heading) = trimmed.strip_prefix("## ") {
                ui.label(
                    RichText::new(heading)
                        .size(Typography::H1)
                        .strong()
                        .color(palette.text_primary),
                );
            } else if let Some(heading) = trimmed.strip_prefix("# ") {
                ui.label(
                    RichText::new(heading)
                        .size(Typography::DISPLAY)
                        .strong()
                        .color(palette.text_primary),
                );
            } else if let Some(quote) = trimmed.strip_prefix("> ") {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("▎").color(palette.accent));
                    render_markdown_inline(ui, palette, quote, &mut links);
                });
            } else if let Some(item) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
            {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("•").color(palette.accent_hover));
                    render_markdown_inline(ui, palette, item, &mut links);
                });
            } else {
                render_markdown_inline(ui, palette, trimmed, &mut links);
            }
        }
        if in_code && !code_block.is_empty() {
            let code = code_block.join("\\n");
            ui.label(RichText::new(code).monospace().size(Typography::BODY_SMALL));
        }
        for url in links {
            if url.starts_with("https://") || url.starts_with("http://") {
                if let Err(error) = paperpc_platform_windows::system::open_url(&url) {
                    self.notice = Some(format!("Abrir link: {error}"));
                }
            }
        }
    }

    fn show_mod_details_window(&mut self, ctx: &egui::Context) {
        self.poll_mod_details(ctx);
        let Some(id) = self.mods_detail_open.clone() else {
            return;
        };
        let Some(detail) = self.mods_details_cache.get(&id).cloned() else {
            self.mods_detail_open = None;
            return;
        };
        let en = self.settings.is_english();
        let palette = Palette::from_dark(self.ui_dark(ctx));
        let loading = self.mods_details_loading.as_deref() == Some(id.as_str());
        let catalog_item = self.mods_catalog.iter().find(|item| item.id == id).cloned();
        let native_active = self
            .mods_state
            .active_builtin_theme
            .as_deref()
            .is_some_and(|theme| theme == id);
        let active_mod = self.mods_state.active_mod.as_deref() == Some(id.as_str());
        let installed = self.mods_state.entries.iter().any(|entry| entry.id == id);
        let mut open = true;
        let mut close_requested = false;
        let mut tab = self.mods_detail_tab;
        let mut copy_link: Option<String> = None;
        let mut retry = false;
        egui::Window::new(format!("{} — {}", detail.id, detail.title))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(Vec2::new(860.0, 680.0))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(
                egui::Frame::new()
                    .fill(palette.bg_panel)
                    .stroke(Stroke::new(1.0_f32, palette.border_strong))
                    .corner_radius(CornerRadius::same(Radii::LG))
                    .inner_margin(Spacing::LG),
            )
            .show(ctx, |ui| {
                ui.set_max_width(840.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(format!("← {}", self.tr("Voltar", "Back")))
                        .clicked()
                    {
                        close_requested = true;
                    }
                    ui.label(
                        RichText::new(detail.title.as_str())
                            .size(Typography::H1)
                            .strong()
                            .color(palette.text_primary),
                    );
                    let slug = format!(" {}", detail.id);
                    egui::Frame::new()
                        .fill(palette.accent_soft)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(slug)
                                    .monospace()
                                    .size(Typography::CAPTION)
                                    .color(palette.accent_hover),
                            );
                        });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let link = detail
                            .homepage_url
                            .clone()
                            .or_else(|| detail.github_url.clone())
                            .unwrap_or_else(|| mod_catalog::mod_source_url(&detail.id, None));
                        if ui.button(self.tr("Copiar link", "Copy link")).clicked() {
                            copy_link = Some(link);
                        }
                    });
                });
                ui.add_space(Spacing::SM);
                let process = if detail.process.is_empty() {
                    "*"
                } else {
                    detail.process.as_str()
                };
                ui.label(
                    RichText::new(format!(
                        "v{}  ·  {}  ·  {}  ·  {}  ·  {}  ·  {}",
                        detail.version,
                        detail.author,
                        process,
                        detail.architecture,
                        detail.license,
                        if detail.translation_partial {
                            self.tr("tradução parcial", "partial translation")
                        } else {
                            self.tr("tradução completa / nativo", "complete translation / native")
                        }
                    ))
                    .size(Typography::CAPTION)
                    .color(palette.text_secondary),
                );
                ui.label(
                    RichText::new(detail.summary.as_str())
                        .size(Typography::BODY)
                        .color(palette.text_primary),
                );
                ui.add_space(Spacing::SM);
                ui.horizontal_wrapped(|ui| {
                    if catalog_item
                        .as_ref()
                        .is_some_and(|item| item.native_theme)
                    {
                        let label = if native_active {
                            self.tr("Desativar tema", "Deactivate theme")
                        } else {
                            self.tr("Ativar tema", "Activate theme")
                        };
                        if ui
                            .add_enabled(
                                self.mods_job.is_none(),
                                egui::Button::new(RichText::new(label).strong())
                                    .fill(palette.accent),
                            )
                            .clicked()
                        {
                            self.mods_detail_confirm = true;
                        }
                    } else if active_mod {
                        ui.label(
                            RichText::new(self.tr("Mod ativo", "Active mod"))
                                .strong()
                                .color(palette.success),
                        );
                    } else if installed {
                        if ui
                            .add_enabled(
                                self.mods_job.is_none(),
                                egui::Button::new(
                                    RichText::new(self.tr("Ativar mod", "Activate mod")).strong(),
                                )
                                .fill(palette.accent),
                            )
                            .clicked()
                        {
                            self.mods_detail_confirm = true;
                        }
                    } else if ui
                        .add_enabled(
                            self.mods_job.is_none(),
                            egui::Button::new(
                                RichText::new(self.tr(
                                    "Instalar / Importar para PaperPC",
                                    "Install / Import into PaperPC",
                                ))
                                .strong(),
                            )
                            .fill(palette.accent),
                        )
                        .clicked()
                    {
                        self.mods_detail_confirm = true;
                    }
                    if loading {
                        ui.spinner();
                        ui.label(
                            RichText::new(
                                self.tr("A obter dados da API...", "Fetching API details..."),
                            )
                            .size(Typography::CAPTION)
                            .color(palette.text_muted),
                        );
                    }
                });
                if self.mods_detail_confirm {
                    ui.add_space(Spacing::SM);
                    egui::Frame::new()
                        .fill(palette.bg_card)
                        .stroke(Stroke::new(1.0_f32, palette.warning))
                        .corner_radius(CornerRadius::same(Radii::SM))
                        .inner_margin(Spacing::SM)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(self.tr(
                                    "Confirmação: mods alteram o sistema e a tradução .wh.cpp para Lua/YAML pode ser parcial. Importar não ativa automaticamente; ativar injeta o motor nativo e pode pedir administrador (UAC).",
                                    "Confirmation: mods change the system and the .wh.cpp to Lua/YAML translation may be partial. Importing does not activate; activating injects the native engine and may require administrator (UAC).",
                                ))
                                .size(Typography::CAPTION)
                                .color(palette.warning),
                            );
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(self.tr("Confirmar", "Confirm"))
                                                .strong(),
                                        )
                                        .fill(palette.accent),
                                    )
                                    .clicked()
                                {
                                    self.mods_detail_confirm = false;
                                    if let Some(item) = catalog_item.clone() {
                                        let action = if item.native_theme {
                                            if native_active { 0 } else { 2 }
                                        } else if installed {
                                            1
                                        } else {
                                            3
                                        };
                                        self.start_mod_detail_action(item, action);
                                    }
                                }
                                if ui.button(self.tr("Cancelar", "Cancel")).clicked() {
                                    self.mods_detail_confirm = false;
                                }
                            });
                        });
                }
                ui.add_space(Spacing::SM);
                ui.horizontal(|ui| {
                    for (candidate, label_pt, label_en) in [
                        (ModDetailTab::Details, "Detalhes", "Details"),
                        (ModDetailTab::Settings, "Definições", "Settings"),
                        (ModDetailTab::Source, "Código Fonte", "Source"),
                        (ModDetailTab::Changelog, "Changelog", "Changelog"),
                    ] {
                        let selected = tab == candidate;
                        let resp = ui.selectable_label(
                            selected,
                            RichText::new(if en { label_en } else { label_pt })
                                .strong()
                                .color(if selected {
                                    palette.accent_hover
                                } else {
                                    palette.text_secondary
                                }),
                        );
                        if selected {
                            let line = egui::Rect::from_min_size(
                                egui::pos2(resp.rect.left(), resp.rect.bottom()),
                                Vec2::new(resp.rect.width(), 2.0),
                            );
                            ui.painter().rect_filled(line, CornerRadius::same(1), palette.accent);
                        }
                        if resp.clicked() {
                            tab = candidate;
                        }
                    }
                });
                ui.separator();
                if let Some(error) = self.mods_detail_error.clone() {
                    ui.add_space(Spacing::XS);
                    egui::Frame::new()
                        .fill(palette.bg_card)
                        .stroke(Stroke::new(1.0_f32, palette.warning))
                        .corner_radius(CornerRadius::same(Radii::SM))
                        .inner_margin(Spacing::SM)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}: {error} — {}",
                                    self.tr("Sem ligação à API", "No API connection"),
                                    self.tr("a mostrar dados locais", "showing local data")
                                ))
                                .size(Typography::CAPTION)
                                .color(palette.warning),
                            );
                            if ui.button(self.tr("Tentar novamente", "Retry")).clicked() {
                                retry = true;
                            }
                        });
                }
                egui::ScrollArea::vertical()
                    .id_salt("paperpc-mod-details-scroll")
                    .max_height(430.0)
                    .show(ui, |ui| match tab {
                        ModDetailTab::Details => {
                            if loading && !detail.fetched_from_api {
                                ui.label(
                                    RichText::new(self.tr(
                                        "A carregar descrição completa da API...",
                                        "Loading full description from the API...",
                                    ))
                                    .size(Typography::BODY_SMALL)
                                    .color(palette.text_muted),
                                );
                                ui.add_space(Spacing::SM);
                            }
                            let readme = detail.readme_markdown.clone();
                            self.render_mod_markdown(ui, palette, &readme);
                        }
                        ModDetailTab::Settings => {
                            if let Some(schema) = &detail.settings_markdown_or_schema {
                                ui.label(
                                    RichText::new(self.tr(
                                        "Definições declaradas no mod (esquema original):",
                                        "Mod declared settings (original schema):",
                                    ))
                                    .size(Typography::CAPTION)
                                    .color(palette.text_muted),
                                );
                                egui::Frame::new()
                                    .fill(palette.bg_app)
                                    .corner_radius(CornerRadius::same(Radii::SM))
                                    .inner_margin(Spacing::SM)
                                    .show(ui, |ui| {
                                        egui::ScrollArea::both()
                                            .id_salt("paperpc-mod-settings-schema")
                                            .max_height(360.0)
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(schema.as_str())
                                                        .monospace()
                                                        .size(Typography::BODY_SMALL)
                                                        .color(palette.text_primary),
                                                );
                                            });
                                    });
                            } else {
                                ui.label(
                                    RichText::new(self.tr(
                                        "Este mod não declara definições ou os dados ainda não foram carregados.",
                                        "This mod declares no settings or the data has not loaded yet.",
                                    ))
                                    .size(Typography::BODY_SMALL)
                                    .color(palette.text_muted),
                                );
                            }
                        }
                        ModDetailTab::Source => {
                            if let Some(code) = &detail.source_code {
                                if ui.button(self.tr("Copiar código", "Copy code")).clicked() {
                                    ui.ctx().copy_text(code.clone());
                                }
                                ui.add_space(Spacing::XS);
                                egui::Frame::new()
                                    .fill(palette.bg_app)
                                    .corner_radius(CornerRadius::same(Radii::SM))
                                    .inner_margin(Spacing::SM)
                                    .show(ui, |ui| {
                                        egui::ScrollArea::both()
                                            .id_salt("paperpc-mod-source-scroll")
                                            .max_height(380.0)
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(code.as_str())
                                                        .monospace()
                                                        .size(Typography::BODY_SMALL)
                                                        .color(palette.text_primary),
                                                );
                                            });
                                    });
                            } else if let Some(url) = &detail.source_url {
                                ui.label(
                                    RichText::new(url.as_str())
                                        .monospace()
                                        .size(Typography::BODY_SMALL)
                                        .color(palette.text_secondary),
                                );
                                if ui.button(self.tr("Abrir código-fonte", "Open source")).clicked() {
                                    let _ = paperpc_platform_windows::system::open_url(url);
                                }
                            } else {
                                ui.label(
                                    RichText::new(self.tr(
                                        "Sem código-fonte disponível para este tema nativo.",
                                        "No source code available for this native theme.",
                                    ))
                                    .size(Typography::BODY_SMALL)
                                    .color(palette.text_muted),
                                );
                            }
                        }
                        ModDetailTab::Changelog => {
                            if let Some(changelog) = detail.changelog_markdown.clone() {
                                self.render_mod_markdown(ui, palette, &changelog);
                            } else {
                                ui.label(
                                    RichText::new(self.tr(
                                        "Sem changelog disponível.",
                                        "No changelog available.",
                                    ))
                                    .size(Typography::BODY_SMALL)
                                    .color(palette.text_muted),
                                );
                            }
                        }
                    });
                ui.add_space(Spacing::SM);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if detail.translation_partial {
                            self.tr(
                                "Aviso: tradução .wh.cpp → Lua/YAML parcial; lógica C++ arbitrária não é executada.",
                                "Warning: partial .wh.cpp → Lua/YAML translation; arbitrary C++ logic is not executed.",
                            )
                        } else {
                            self.tr(
                                "Tema nativo/tradução completa; ativar requer confirmação e pode pedir UAC.",
                                "Native theme/complete translation; activation requires confirmation and may ask for UAC.",
                            )
                        })
                        .size(Typography::CAPTION)
                        .color(palette.warning),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(self.tr("Fechar", "Close")).clicked() {
                            close_requested = true;
                        }
                    });
                });
            });
        self.mods_detail_tab = tab;
        if let Some(link) = copy_link {
            ctx.copy_text(link);
            self.notice = Some(self.tr("Link copiado.", "Link copied.").to_owned());
        }
        if retry {
            if let Some(item) = catalog_item {
                self.start_mod_detail_fetch(item);
            }
        }
        if !open || close_requested {
            self.mods_detail_open = None;
        }
        self.show_mod_detail_lightbox(ctx, palette);
    }

    fn start_mod_detail_action(&mut self, item: mod_catalog::CatalogMod, action: u8) {
        match action {
            0 => {
                let settings_path = self.settings_path.clone();
                self.start_mods_job(
                    format!("{}: {}", self.tr("Tema", "Theme"), item.name),
                    move || paperpc_mods::deactivate_builtin_theme(&settings_path),
                );
            }
            1 => {
                let settings_path = self.settings_path.clone();
                let store_path = self.store.path().to_path_buf();
                let modifications_enabled = self.settings.modifications_enabled;
                let id = item.id.clone();
                self.start_mods_job(
                    format!("{}: {}", self.tr("Mod", "Mod"), item.name),
                    move || {
                        let store = ConfigStore::new(store_path);
                        paperpc_mods::activate(&store, &settings_path, &id, modifications_enabled)
                    },
                );
            }
            2 => {
                let settings_path = self.settings_path.clone();
                let modifications_enabled = self.settings.modifications_enabled;
                let id = item.id.clone();
                self.start_mods_job(
                    format!("{}: {}", self.tr("Tema", "Theme"), item.name),
                    move || {
                        paperpc_mods::activate_builtin_theme(
                            &settings_path,
                            &id,
                            modifications_enabled,
                        )
                    },
                );
            }
            _ => {
                let settings_path = self.settings_path.clone();
                let store_path = self.store.path().to_path_buf();
                let name = item.name.clone();
                self.start_mods_job(
                    format!("{}: {name}", self.tr("A instalar", "Installing")),
                    move || {
                        let store = ConfigStore::new(store_path);
                        mod_catalog::install_from_catalog(&store, &settings_path, &item)
                    },
                );
            }
        }
    }

    fn show_mod_detail_lightbox(&mut self, ctx: &egui::Context, palette: Palette) {
        let Some(url) = self.mods_detail_lightbox.clone() else {
            return;
        };
        let mut open = true;
        egui::Window::new(self.tr("Imagem ampliada", "Enlarged image"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(Vec2::new(820.0, 600.0))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(
                egui::Frame::new()
                    .fill(palette.bg_panel)
                    .stroke(Stroke::new(1.0_f32, palette.border_strong))
                    .corner_radius(CornerRadius::same(Radii::LG))
                    .inner_margin(Spacing::MD),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::both()
                    .id_salt("paperpc-mod-lightbox")
                    .show(ui, |ui| {
                        if let Some(texture) = self.mods_detail_images.get(&url) {
                            let size = texture.size_vec2();
                            let max_width = 760.0_f32;
                            let scale = if size.x > max_width {
                                max_width / size.x
                            } else {
                                1.0
                            };
                            let (rect, _) =
                                ui.allocate_exact_size(size * scale, egui::Sense::hover());
                            ui.painter().image(
                                texture.id(),
                                rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                Color32::WHITE,
                            );
                        } else if self.mods_detail_image_errors.contains_key(&url) {
                            ui.label(
                                RichText::new(self.tr(
                                    "Não foi possível carregar a imagem (offline).",
                                    "Could not load the image (offline).",
                                ))
                                .color(palette.text_muted),
                            );
                        } else {
                            ui.spinner();
                            ui.label(
                                RichText::new(self.tr("A carregar imagem...", "Loading image..."))
                                    .color(palette.text_muted),
                            );
                        }
                    });
            });
        if !open {
            self.mods_detail_lightbox = None;
        }
    }

    fn show_mods_activate_confirm(&mut self, ctx: &egui::Context) {
        let Some((kind, id, name)) = self.mods_activate_confirm.clone() else {
            return;
        };
        let palette = Palette::from_dark(self.ui_dark(ctx));
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new(self.tr("Confirmar ativação", "Confirm activation"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(480.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.bg_panel)
                    .stroke(Stroke::new(1.0_f32, palette.border_strong))
                    .corner_radius(CornerRadius::same(Radii::LG))
                    .inner_margin(Spacing::LG),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{}: {name}",
                        if kind == 1 {
                            self.tr("Tema nativo", "Native theme")
                        } else {
                            self.tr("Mod", "Mod")
                        }
                    ))
                    .size(Typography::H2)
                    .strong()
                    .color(palette.text_primary),
                );
                ui.add_space(Spacing::SM);
                ui.label(
                    RichText::new(self.tr(
                        "Ativar um mod/tema aplica alterações ao sistema (taskbar/processos alvo) e pode pedir administrador (UAC). A tradução .wh.cpp para Lua/YAML pode ser parcial. Confirmas a ativação?",
                        "Activating a mod/theme applies system changes (taskbar/target processes) and may require administrator (UAC). The .wh.cpp to Lua/YAML translation may be partial. Do you confirm activation?",
                    ))
                    .size(Typography::BODY_SMALL)
                    .color(palette.warning),
                );
                ui.add_space(Spacing::MD);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(self.tr("Confirmar ativação", "Confirm activation"))
                                    .strong(),
                            )
                            .fill(palette.accent),
                        )
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button(self.tr("Cancelar", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.mods_activate_confirm = None;
            return;
        }
        if !confirm {
            return;
        }
        self.mods_activate_confirm = None;
        let settings_path = self.settings_path.clone();
        let store_path = self.store.path().to_path_buf();
        let modifications_enabled = self.settings.modifications_enabled;
        if kind == 1 {
            self.start_mods_job(
                format!("{}: {name}", self.tr("A carregar tema", "Loading theme")),
                move || {
                    paperpc_mods::activate_builtin_theme(&settings_path, &id, modifications_enabled)
                },
            );
        } else {
            self.start_mods_job(
                format!("{}: {name}", self.tr("A ativar mod", "Activating mod")),
                move || {
                    let store = ConfigStore::new(store_path);
                    paperpc_mods::activate(&store, &settings_path, &id, modifications_enabled)
                        .map(|message| format!("{message} ({id})"))
                },
            );
        }
    }

    #[allow(dead_code)]
    fn show_mod_creator(&mut self, ui: &mut egui::Ui, tint: f32, en: bool, busy: bool) {
        ui.add_space(18.0);
        card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
            let palette = Palette::from_ui(ui);
            section_title(
                ui,
                UiIcon::Code,
                self.tr("Criar mod PaperPC", "Create PaperPC mod"),
            );
            ui.label(
                RichText::new(self.tr(
                    "Interface adaptada do windhawk-vscode: editor de código, definições YAML e README separados; aceita PaperPC_* e Wh_*.",
                    "Interface adapted from windhawk-vscode: separate code, YAML settings and README editors; accepts both PaperPC_* and Wh_*.",
                ))
                .size(Typography::CAPTION)
                .color(palette.text_muted),
            );
            ui.add_space(Spacing::SM);
            ui.horizontal(|ui| {
                for (tab, pt, en_label) in [
                    (0u8, "Metadados", "Metadata"),
                    (1u8, "Código", "Code"),
                    (2u8, "Definições", "Settings"),
                    (3u8, "README", "README"),
                ] {
                    let selected = self.mod_creator_tab == tab;
                    let resp = ui.selectable_label(
                        selected,
                        RichText::new(if en { en_label } else { pt })
                            .strong()
                            .color(if selected {
                                palette.accent_hover
                            } else {
                                palette.text_secondary
                            }),
                    );
                    if selected {
                        let line = egui::Rect::from_min_size(
                            egui::pos2(resp.rect.left(), resp.rect.bottom()),
                            Vec2::new(resp.rect.width(), 2.0),
                        );
                        ui.painter().rect_filled(line, CornerRadius::same(1), palette.accent);
                    }
                    if resp.clicked() && self.mod_creator_tab != tab {
                        self.mod_creator_tab = tab;
                        if tab == 2 || tab == 3 {
                            self.mod_creator_readme =
                                crate::mod_creator::extract_readme(&self.mod_creator_source);
                            self.mod_creator_settings =
                                crate::mod_creator::extract_settings(&self.mod_creator_source);
                        }
                    }
                }
            });
            ui.add_space(Spacing::SM);
            match self.mod_creator_tab {
                0 => {
                    egui::Grid::new("paperpc-mod-creator-meta")
                        .num_columns(2)
                        .spacing([Spacing::SM, Spacing::XS])
                        .show(ui, |ui| {
                            for (label_pt, label_en, value) in [
                                ("ID", "ID", &mut self.mod_creator_id),
                                ("Nome", "Name", &mut self.mod_creator_name),
                                ("Descrição", "Description", &mut self.mod_creator_description),
                                ("Autor", "Author", &mut self.mod_creator_author),
                                (
                                    "Processo alvo (include)",
                                    "Target process (include)",
                                    &mut self.mod_creator_include,
                                ),
                            ] {
                                ui.label(
                                    RichText::new(if en { label_en } else { label_pt })
                                        .size(Typography::BODY_SMALL),
                                );
                                ui.add(egui::TextEdit::singleline(value).desired_width(380.0));
                                ui.end_row();
                            }
                        });
                    ui.add_space(Spacing::SM);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(self.tr(
                                "Aplicar metadados ao template",
                                "Apply metadata to template",
                            ))
                            .clicked()
                        {
                            self.mod_creator_source = crate::mod_creator::render_template(
                                &self.mod_creator_id,
                                &self.mod_creator_name,
                                &self.mod_creator_description,
                                &self.mod_creator_author,
                                &self.mod_creator_include,
                            );
                            self.mod_creator_readme =
                                crate::mod_creator::extract_readme(&self.mod_creator_source);
                            self.mod_creator_settings =
                                crate::mod_creator::extract_settings(&self.mod_creator_source);
                            self.mod_creator_notice = Some(
                                self.tr(
                                    "Template atualizado com os metadados.",
                                    "Template updated with metadata.",
                                )
                                .to_owned(),
                            );
                        }
                        if ui.button(self.tr("Repor template", "Reset template")).clicked() {
                            self.mod_creator_source = crate::mod_creator::default_template();
                            self.mod_creator_readme =
                                crate::mod_creator::extract_readme(&self.mod_creator_source);
                            self.mod_creator_settings =
                                crate::mod_creator::extract_settings(&self.mod_creator_source);
                            self.mod_creator_notice = Some(
                                self.tr("Template original reposto.", "Original template restored.")
                                    .to_owned(),
                            );
                        }
                    });
                }
                1 => {
                    ui.label(
                        RichText::new(self.tr(
                            "Código-fonte (.wh.cpp; Lua/YAML é gerado pelo tradutor):",
                            "Source code (.wh.cpp; Lua/YAML is generated by the translator):",
                        ))
                        .size(Typography::CAPTION)
                        .color(palette.text_muted),
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("paperpc-mod-creator-editor")
                        .max_height(320.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.mod_creator_source)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(16),
                            );
                        });
                }
                2 => {
                    ui.label(
                        RichText::new(self.tr(
                            "Definições (YAML entre ==PaperPCModSettings==):",
                            "Settings (YAML inside ==PaperPCModSettings==):",
                        ))
                        .size(Typography::CAPTION)
                        .color(palette.text_muted),
                    );
                    let changed = egui::ScrollArea::vertical()
                        .id_salt("paperpc-mod-creator-settings")
                        .max_height(320.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.mod_creator_settings)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(16),
                            )
                            .changed()
                        })
                        .inner;
                    if changed {
                        self.mod_creator_source = crate::mod_creator::replace_settings(
                            &self.mod_creator_source,
                            &self.mod_creator_settings,
                        );
                    }
                }
                _ => {
                    ui.label(
                        RichText::new(self.tr(
                            "README (Markdown entre ==PaperPCModReadme==):",
                            "README (Markdown inside ==PaperPCModReadme==):",
                        ))
                        .size(Typography::CAPTION)
                        .color(palette.text_muted),
                    );
                    let changed = egui::ScrollArea::vertical()
                        .id_salt("paperpc-mod-creator-readme")
                        .max_height(320.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.mod_creator_readme)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(16),
                            )
                            .changed()
                        })
                        .inner;
                    if changed {
                        self.mod_creator_source = crate::mod_creator::replace_readme(
                            &self.mod_creator_source,
                            &self.mod_creator_readme,
                        );
                    }
                }
            }
            ui.add_space(Spacing::SM);
            ui.horizontal_wrapped(|ui| {
                if ui.button(self.tr("Copiar código", "Copy code")).clicked() {
                    ui.ctx().copy_text(self.mod_creator_source.clone());
                }
                if ui.button(self.tr("Validar", "Validate")).clicked() {
                    match paperpc_mod_engine::translate_windhawk_source(&self.mod_creator_source) {
                        Ok(translated) => {
                            self.mod_creator_notice = Some(format!(
                                "{}: {} · {} {} · {}: {}",
                                self.tr("Válido", "Valid"),
                                translated.name,
                                translated.hooks.len(),
                                self.tr("hook(s)", "hook(s)"),
                                self.tr("tradução", "translation"),
                                if translated.complete {
                                    self.tr("completa", "complete")
                                } else {
                                    self.tr("parcial", "partial")
                                }
                            ));
                        }
                        Err(error) => {
                            self.mod_creator_notice =
                                Some(format!("{}: {error}", self.tr("Inválido", "Invalid")));
                        }
                    }
                }
                if ui
                    .button(self.tr("Guardar .cpp", "Save .cpp"))
                    .clicked()
                {
                    let id: String = self
                        .mod_creator_id
                        .chars()
                        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
                        .collect();
                    let id = if id.is_empty() {
                        "paperpc-mod".to_owned()
                    } else {
                        id
                    };
                    let directory = self
                        .settings_path
                        .parent()
                        .map(|parent| parent.join("mod-sources"))
                        .unwrap_or_else(|| std::path::PathBuf::from("mod-sources"));
                    let path = directory.join(format!("{id}.wh.cpp"));
                    let result = std::fs::create_dir_all(&directory)
                        .and_then(|()| std::fs::write(&path, self.mod_creator_source.as_bytes()));
                    self.mod_creator_notice = Some(match result {
                        Ok(()) => format!(
                            "{}: {}",
                            self.tr("Fonte guardada em", "Source saved to"),
                            path.display()
                        ),
                        Err(error) => format!(
                            "{}: {error}",
                            self.tr("Não foi possível guardar", "Could not save")
                        ),
                    });
                }
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(
                            RichText::new(self.tr(
                                "Importar mod para PaperPC",
                                "Import mod into PaperPC",
                            ))
                            .strong(),
                        )
                        .fill(palette.accent),
                    )
                    .clicked()
                {
                    let temporary = std::env::temp_dir().join(format!(
                        "paperpc-creator-{}.wh.cpp",
                        std::process::id()
                    ));
                    let result = std::fs::write(&temporary, self.mod_creator_source.as_bytes())
                        .map_err(|error| format!("não foi possível escrever o temporário: {error}"))
                        .and_then(|()| paperpc_mods::import_file(&self.settings_path, &temporary));
                    let _ = std::fs::remove_file(&temporary);
                    self.mods_state = paperpc_mods::load(&self.settings_path);
                    self.mods_preview = None;
                    self.mod_creator_notice = Some(match result {
                        Ok(entry) => format!(
                            "{}: {} ({}; {}). {}",
                            self.tr("Importado", "Imported"),
                            entry.name,
                            entry.id,
                            entry.summary,
                            self.tr(
                                "Não foi ativado automaticamente.",
                                "Not activated automatically."
                            )
                        ),
                        Err(error) => format!("{}: {error}", self.tr("Rejeitado", "Rejected")),
                    });
                    self.mods_notice = self.mod_creator_notice.clone();
                }
            });
            if let Some(notice) = self.mod_creator_notice.clone() {
                ui.add_space(Spacing::XS);
                ui.label(
                    RichText::new(notice)
                        .size(Typography::CAPTION)
                        .color(palette.text_secondary),
                );
            }
        });
    }

    fn show_mods(&mut self, ui: &mut egui::Ui) {
        self.poll_mods_job();
        let busy = self.mods_job.is_some();
        let en = self.settings.is_english();
        ui.label(
            RichText::new(if en { "Mods" } else { "Mods" })
                .size(Typography::H1)
                .strong()
                .color(Palette::from_ui(ui).text_primary),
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
        if busy {
            self.show_mods_loading(ui);
        }

        // 2. Catálogo Windhawk + temas nativos unificados.
        self.show_mods_catalog(ui, tint, en, busy);
        self.show_active_mods(ui, tint, en, busy);

        // 3. Mods importados.
        let entries = self.mods_state.entries.clone();
        let active_mod = self.mods_state.active_mod.clone();
        let modifications_enabled = self.settings.modifications_enabled;
        ui.add_space(18.0);
        ui.label(
            RichText::new(self.tr("MODS IMPORTADOS", "IMPORTED MODS"))
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(139, 165, 195)),
        );
        ui.add_space(8.0);
        if entries.is_empty() {
            card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
                ui.label(
                    RichText::new(self.tr(
                        "Ainda não há mods importados. Usa a secção Importar no fim da página para adicionar um manifesto PaperPC (.json) ou um mod Windhawk (.wh.cpp) traduzido para Lua/YAML.",
                        "No mods imported yet. Use the Import section at the bottom of the page to add a PaperPC manifest (.json) or a Windhawk mod (.wh.cpp) translated to Lua/YAML.",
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
        }

        let mut mod_action: Option<(u8, String, String)> = None;
        let mut lua_action: Option<(u8, String)> = None;
        let mut settings_action: Option<(u8, String)> = None;
        for entry in &entries {
            let active = active_mod.as_deref() == Some(entry.id.as_str());
            let previewing = self.mods_preview.as_deref() == Some(entry.id.as_str());
            let editing_lua = self.mods_lua_edit_id.as_deref() == Some(entry.id.as_str());
            let editing_settings = self.mods_settings_edit_id.as_deref() == Some(entry.id.as_str());
            card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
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
                    ui.label(
                        RichText::new(entry.kind.label(en))
                            .size(11.0)
                            .color(Color32::from_rgb(163, 181, 203)),
                    );
                    if entry.kind == paperpc_mods::ModKind::Hook {
                        let translation = match entry.translation.as_deref() {
                            Some("complete") => {
                                self.tr("tradução completa", "complete translation")
                            }
                            _ => self.tr("tradução parcial", "partial translation"),
                        };
                        ui.label(RichText::new(translation).size(11.0).color(
                            if entry.translation.as_deref() == Some("complete") {
                                Color32::from_rgb(150, 210, 170)
                            } else {
                                Color32::from_rgb(240, 190, 120)
                            },
                        ));
                    }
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
                if !entry.targets.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            self.tr("Processos alvo", "Target processes"),
                            entry.targets.join(", ")
                        ))
                        .size(11.0)
                        .color(Color32::from_rgb(163, 181, 203)),
                    );
                }
                for warning in &entry.warnings {
                    ui.label(
                        RichText::new(format!("⚠ {warning}"))
                            .size(11.0)
                            .color(Color32::from_rgb(240, 190, 120)),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if !busy {
                        if active {
                            if action_button(ui, UiIcon::Star, self.tr("Desativar", "Deactivate"))
                                .clicked()
                            {
                                mod_action = Some((1, entry.id.clone(), entry.name.clone()));
                            }
                        } else if action_button(ui, UiIcon::Star, self.tr("Ativar", "Activate"))
                            .clicked()
                        {
                            self.mods_activate_confirm =
                                Some((2, entry.id.clone(), entry.name.clone()));
                        }
                        if action_button(ui, UiIcon::Trash, self.tr("Remover", "Remove")).clicked()
                        {
                            mod_action = Some((2, entry.id.clone(), entry.name.clone()));
                        }
                    }
                    if entry.kind == paperpc_mods::ModKind::Hook {
                        let edit_label = if editing_lua {
                            self.tr("Fechar editor Lua", "Close Lua editor")
                        } else {
                            self.tr("Editar Lua", "Edit Lua")
                        };
                        if action_button(ui, UiIcon::Settings, self.tr("Configurar", "Configure")).clicked() {
                            settings_action = Some((0, entry.id.clone()));
                        }
                        if action_button(ui, UiIcon::Code, edit_label).clicked() {
                            lua_action = Some((0, entry.id.clone()));
                        }
                        let view_label = if previewing {
                            self.tr("Ocultar Lua/YAML", "Hide Lua/YAML")
                        } else {
                            self.tr("Ver Lua/YAML", "View Lua/YAML")
                        };
                        if action_button(ui, UiIcon::Search, view_label).clicked() {
                            self.mods_preview = if previewing {
                                None
                            } else {
                                Some(entry.id.clone())
                            };
                        }
                    }
                });
                if editing_settings && entry.kind == paperpc_mods::ModKind::Hook {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(self.tr(
                            "Definições do mod (aplicadas ao ativar; guarda e reativa para aplicar):",
                            "Mod settings (applied on activation; save and re-activate to apply):",
                        ))
                        .size(Typography::CAPTION)
                        .color(Palette::from_ui(ui).text_secondary),
                    );
                    if let Some(value) = self.mods_settings_edit.as_mut() {
                        let schema = entry.settings_schema.as_ref();
                        egui::ScrollArea::vertical()
                            .id_salt(format!("mod-settings-{}", entry.id))
                            .max_height(260.0)
                            .show(ui, |ui| {
                                render_mod_settings_editor(ui, value, schema, en);
                            });
                    }
                    ui.horizontal(|ui| {
                        if action_button(ui, UiIcon::Star, self.tr("Guardar definições", "Save settings")).clicked() {
                            settings_action = Some((1, entry.id.clone()));
                        }
                        if action_button(ui, UiIcon::Trash, self.tr("Cancelar", "Cancel")).clicked() {
                            settings_action = Some((2, entry.id.clone()));
                        }
                    });
                }
                if editing_lua && entry.kind == paperpc_mods::ModKind::Hook {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(self.tr(
                            "config.lua: altera definições e regista hooks adicionais; é carregado pelo motor ao ativar o mod.",
                            "config.lua: change settings and register extra hooks; loaded by the engine when the mod is activated.",
                        ))
                        .size(10.5)
                        .color(Color32::from_rgb(151, 172, 197)),
                    );
                    if let Some(source) = self.mods_lua_edit.as_mut() {
                        egui::ScrollArea::vertical()
                            .id_salt(format!("mod-config-lua-{}", entry.id))
                            .max_height(220.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(source)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(10),
                                );
                            });
                    }
                    ui.horizontal(|ui| {
                        if action_button(
                            ui,
                            UiIcon::Star,
                            self.tr("Guardar config.lua", "Save config.lua"),
                        )
                        .clicked()
                        {
                            lua_action = Some((1, entry.id.clone()));
                        }
                        if action_button(
                            ui,
                            UiIcon::Trash,
                            self.tr("Cancelar edição", "Cancel edit"),
                        )
                        .clicked()
                        {
                            lua_action = Some((2, entry.id.clone()));
                        }
                    });
                } else if previewing && entry.kind == paperpc_mods::ModKind::Hook {
                    match paperpc_mods::read_script(entry) {
                        Ok(script) => {
                            let mut preview = script;
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .id_salt(format!("mod-lua-preview-{}", entry.id))
                                .max_height(160.0)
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

        if let Some((action, id)) = settings_action {
            match action {
                0 => {
                    if let Some(entry) = self.mods_state.entries.iter().find(|e| e.id == id) {
                        let value = if entry.settings.is_object() {
                            entry.settings.clone()
                        } else {
                            serde_json::json!({})
                        };
                        self.mods_settings_edit = Some(value);
                        self.mods_settings_edit_id = Some(id);
                        self.mods_lua_edit_id = None;
                        self.mods_preview = None;
                    }
                }
                1 => {
                    let value = self
                        .mods_settings_edit
                        .clone()
                        .unwrap_or_else(|| serde_json::json!({}));
                    match paperpc_mods::save_settings(&self.settings_path, &id, value) {
                        Ok(()) => {
                            self.mods_state = paperpc_mods::load(&self.settings_path);
                            self.mods_settings_edit_id = None;
                            self.mods_settings_edit = None;
                            self.mods_notice = Some(
                                self.tr(
                                    "Definições guardadas. Reativa o mod para aplicar.",
                                    "Settings saved. Re-activate the mod to apply.",
                                )
                                .to_owned(),
                            );
                        }
                        Err(error) => {
                            self.mods_notice = Some(format!("Definições: {error}"));
                        }
                    }
                }
                _ => {
                    self.mods_settings_edit_id = None;
                    self.mods_settings_edit = None;
                }
            }
        }

        if let Some((action, id)) = lua_action {
            match action {
                0 => {
                    if let Some(entry) = self.mods_state.entries.iter().find(|e| e.id == id) {
                        self.mods_lua_edit = Some(paperpc_mods::read_or_template_config_lua(entry));
                        self.mods_lua_edit_id = Some(id);
                        self.mods_preview = None;
                    }
                }
                1 => {
                    let source = self.mods_lua_edit.clone().unwrap_or_default();
                    match paperpc_mods::save_config_lua(&self.settings_path, &id, &source) {
                        Ok(path) => {
                            self.mods_state = paperpc_mods::load(&self.settings_path);
                            self.mods_lua_edit_id = None;
                            self.mods_lua_edit = None;
                            self.mods_notice = Some(format!(
                                "{}: {}",
                                self.tr("config.lua guardado", "config.lua saved"),
                                path.display()
                            ));
                        }
                        Err(error) => {
                            self.mods_notice = Some(format!(
                                "{}: {error}",
                                self.tr("config.lua inválido", "invalid config.lua")
                            ));
                        }
                    }
                }
                _ => {
                    self.mods_lua_edit_id = None;
                    self.mods_lua_edit = None;
                }
            }
        }

        if let Some((action, id, name)) = mod_action {
            let settings_path = self.settings_path.clone();
            let store_path = self.store.path().to_path_buf();
            match action {
                0 => {
                    let label = format!("{}: {name}", self.tr("A ativar mod", "Activating mod"));
                    self.start_mods_job(label, move || {
                        let store = ConfigStore::new(store_path);
                        paperpc_mods::activate(&store, &settings_path, &id, modifications_enabled)
                            .map(|message| format!("{message} ({id})"))
                    });
                }
                1 => {
                    let label =
                        format!("{}: {name}", self.tr("A desativar mod", "Deactivating mod"));
                    self.start_mods_job(label, move || {
                        let store = ConfigStore::new(store_path);
                        paperpc_mods::deactivate(&store, &settings_path)
                            .map(|message| format!("{message} ({id})"))
                    });
                }
                _ => {
                    let label = format!("{}: {name}", self.tr("A remover mod", "Removing mod"));
                    self.start_mods_job(label, move || {
                        let store = ConfigStore::new(store_path);
                        paperpc_mods::remove(&store, &settings_path, &id)
                            .map(|()| format!("{}: {id}", "mod removido"))
                    });
                }
            }
        }

        // 4. Importar (no fim da pagina, abaixo dos mods existentes).
        ui.add_space(18.0);
        card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
            section_title(ui, UiIcon::Mods, self.tr("Importar mods", "Import mods"));
            ui.label(
                RichText::new(self.tr(
                    "Importa um mod declarativo PaperPC (.json) ou um mod Windhawk (.wh.cpp), traduzido para um pacote nativo mod.yaml + mod.lua. Importar nunca ativa nada automaticamente.",
                    "Import a PaperPC declarative mod (.json) or a Windhawk mod (.wh.cpp), translated into a native mod.yaml + mod.lua package. Importing never activates anything automatically.",
                ))
                .size(11.0)
                .color(Color32::from_rgb(151, 172, 197)),
            );
            ui.add_space(8.0);
            if action_button(
                ui,
                UiIcon::Search,
                self.tr("Importar ficheiro", "Import file"),
            )
            .clicked()
            {
                if let Some(path) = paperpc_platform_windows::system::pick_mod_file_dialog(
                    self.tr("Escolher mod PaperPC ou Windhawk", "Choose a PaperPC or Windhawk mod"),
                ) {
                    match paperpc_mods::import_file(&self.settings_path, &path) {
                        Ok(entry) => {
                            self.mods_state = paperpc_mods::load(&self.settings_path);
                            self.mods_preview = None;
                            self.mods_notice = Some(format!(
                                "{}: {} ({}) - {}",
                                self.tr("Importado", "Imported"),
                                entry.name,
                                entry.kind.label(en),
                                entry.summary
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

        ui.add_space(18.0);
        card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
            section_title(
                ui,
                UiIcon::Info,
                self.tr("Motor nativo de mods", "Native mod engine"),
            );
            ui.label(
                RichText::new(self.tr(
                    "A PaperPC inclui o seu próprio motor: injeta a DLL paperpc_hook_host.dll nos processos alvo (x64) com pedido de elevação (UAC) e aplica hooks com MinHook a partir de scripts Lua/YAML ou dos temas nativos da barra de tarefas. Mods declarativos (.json) só alteram opções permitidas da configuração. O tradutor .wh.cpp -> Lua/YAML converte metadados, definições e guardas booleanas simples; lógica C++ arbitrária é assinalada como tradução parcial.",
                    "PaperPC ships its own engine: it injects paperpc_hook_host.dll into the target (x64) processes with an elevation (UAC) prompt and applies MinHook hooks from Lua/YAML scripts or the native taskbar themes. Declarative mods (.json) only change allow-listed configuration options. The .wh.cpp -> Lua/YAML translator converts metadata, settings and simple boolean guards; arbitrary C++ logic is flagged as a partial translation.",
                ))
                .size(11.0)
                .color(Color32::from_rgb(163, 181, 203)),
            );
        });
    }

    fn show_profiles(&mut self, ui: &mut egui::Ui) {
        let en = self.settings.is_english();
        ui.label(
            RichText::new(if en { "Profiles" } else { "Perfis" })
                .size(Typography::H1)
                .strong()
                .color(Palette::from_ui(ui).text_primary),
        );
        self.show_profiles_section(ui);
    }

    fn show_profiles_section(&mut self, ui: &mut egui::Ui) {
        let english = self.settings.is_english();
        let tr = |pt: &'static str, en: &'static str| if english { en } else { pt };
        let palette = Palette::from_ui(ui);
        ui.add_space(12.0);
        card_frame(ui.visuals().dark_mode, self.material.tint).show(ui, |ui| {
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
                    egui::Frame::new()
                        .fill(if summary.active { palette.accent_soft } else { palette.bg_card })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if summary.active { palette.accent } else { palette.border },
                        ))
                        .corner_radius(CornerRadius::same(Radii::SM))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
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
                            if action_button(ui, UiIcon::Star, tr("Desativar", "Deactivate"))
                                .clicked()
                            {
                                self.deactivate_profile();
                            }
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
            ui.add_space(6.0);
            ui.checkbox(
                &mut self.profile_export_include_all,
                tr(
                    "Incluir tudo dentro do arquivo (mods, personalizações e wallpapers — fica pesado)",
                    "Include everything inside the archive (mods, customizations and wallpapers — gets heavy)",
                ),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr("Proteção:", "Protection:")).size(Typography::BODY_SMALL));
                for (value, pt, en) in [
                    (0u8, "Sem proteção", "No protection"),
                    (1u8, "Ofuscação", "Obfuscation"),
                    (2u8, "Criptografia", "Encryption"),
                ] {
                    let selected = self.profile_export_protection == value;
                    if ui
                        .selectable_label(
                            selected,
                            RichText::new(tr(pt, en))
                                .strong()
                                .color(if selected { palette.accent_hover } else { palette.text_secondary }),
                        )
                        .clicked()
                    {
                        self.profile_export_protection = value;
                    }
                }
            });
            if self.profile_export_protection != 0 {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if self.profile_export_protection == 2 {
                            tr("Password (obrigatória):", "Password (required):")
                        } else {
                            tr("Password (opcional):", "Password (optional):")
                        })
                        .size(Typography::BODY_SMALL),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile_export_password)
                            .password(true)
                            .desired_width(240.0)
                            .hint_text(tr("password do arquivo .ppc", ".ppc archive password")),
                    );
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.profile_export_path)
                        .desired_width(f32::INFINITY),
                );
                if ui.button(tr("Escolher...", "Choose...")).clicked() {
                    if let Some(path) = paperpc_platform_windows::system::pick_file_dialog(tr(
                        "Escolher destino do .ppc",
                        "Choose .ppc destination",
                    )) {
                        self.profile_export_path = path.to_string_lossy().into_owned();
                    }
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new(tr("Exportar", "Export")).strong())
                            .fill(palette.accent),
                    )
                    .clicked()
                {
                    self.export_profile_ppc();
                }
            });
            if let Some((path, size)) = self.profile_gofile_offer.clone() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "{} ({:.1} MB). {}",
                        tr("O arquivo .ppc é muito pesado", "The .ppc archive is very heavy"),
                        size as f64 / (1024.0 * 1024.0),
                        tr(
                            "Queres enviá-lo para o Gofile (API pública, o ficheiro é apagado após 24h)?",
                            "Do you want to upload it to Gofile (public API, file is deleted after 24h)?"
                        )
                    ))
                    .size(11.0)
                    .color(Color32::from_rgb(240, 190, 120)),
                );
                ui.horizontal(|ui| {
                    if action_button(ui, UiIcon::Star, tr("Enviar para Gofile", "Upload to Gofile")).clicked() {
                        let result = profiles::upload_to_gofile(&path);
                        self.profile_gofile_offer = None;
                        match result {
                            Ok(link) => {
                                self.profile_gofile_link = Some(link.clone());
                                self.notice = Some(format!("{}: {link} (24h)", tr("Link Gofile", "Gofile link")));
                            }
                            Err(error) => self.notice = Some(format!("Gofile: {error}")),
                        }
                    }
                    if ui.button(tr("Não", "No")).clicked() {
                        self.profile_gofile_offer = None;
                    }
                });
            }
            if let Some(link) = self.profile_gofile_link.clone() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Link Gofile:", "Gofile link:")).size(11.0));
                    ui.label(RichText::new(link.as_str()).monospace().size(11.0).color(Color32::from_rgb(190, 218, 255)));
                    if action_button(ui, UiIcon::Code, tr("Copiar", "Copy")).clicked() {
                        ui.ctx().copy_text(link);
                    }
                });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(10.0);

            // Importar .ppc.
            ui.label(RichText::new(tr("Importar .ppc", "Import .ppc")).strong());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Password (se protegido):", "Password (if protected):")).size(11.0));
                ui.add(
                    egui::TextEdit::singleline(&mut self.profile_import_password)
                        .password(true)
                        .desired_width(240.0)
                        .hint_text(tr("vazia se não tiver", "empty if none")),
                );
            });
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
            mods: Some(profiles::ProfileMods {
                active_builtin_theme: self.mods_state.active_builtin_theme.clone(),
                active_mod: self.mods_state.active_mod.clone(),
                lua: Some(profiles::ProfileLua::capture(&self.settings_path)),
            }),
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
        if let Some(lua) = data.mods.as_ref().and_then(|mods| mods.lua.as_ref()) {
            if let Err(error) = lua.restore(&self.settings_path) {
                self.notice = Some(format!("Lua do perfil: {error}"));
                return;
            }
            self.mods_state = paperpc_mods::load(&self.settings_path);
        }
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
        if let Some(mods) = data.mods {
            self.apply_profile_mods(&mods, false);
        }
        // Reaplica já o wallpaper do perfil (parar o atual e arrancar o novo).
        let _ = self.wallpaper.stop();
        self.wallpaper_status = self.wallpaper.poll();
        self.start_configured_wallpaper();
        self.sync_embedded_host();
        self.notice = Some(format!(
            "{} '{name}'.",
            self.tr("Perfil ativado", "Profile activated")
        ));
    }

    fn deactivate_profile(&mut self) {
        if let Err(error) = profiles::clear_active(&self.settings_path) {
            self.notice = Some(error);
            return;
        }
        self.startup_profile_mods = None;
        self.startup_next_at = None;
        let _ = paperpc_mods::stop_all(&self.store, &self.settings_path);
        self.mods_state = paperpc_mods::load(&self.settings_path);
        let _ = self.wallpaper.stop();
        self.wallpaper_status = self.wallpaper.poll();
        self.notice = Some(
            self.tr(
                "Perfil desativado (mods e wallpaper parados).",
                "Profile deactivated (mods and wallpaper stopped).",
            )
            .to_owned(),
        );
    }

    /// Aplica o estado de mods guardado no perfil (tema nativo da taskbar e
    /// mod importado ativo), desligando/ligando o que for necessário.
    fn apply_profile_mods(&mut self, mods: &profiles::ProfileMods, force: bool) {
        if force {
            let _ = paperpc_mods::stop_all(&self.store, &self.settings_path);
            self.mods_state = paperpc_mods::load(&self.settings_path);
        }
        let current_theme = self.mods_state.active_builtin_theme.clone();
        if current_theme != mods.active_builtin_theme {
            let result = match &mods.active_builtin_theme {
                Some(id) => paperpc_mods::activate_builtin_theme(
                    &self.settings_path,
                    id,
                    self.settings.modifications_enabled,
                ),
                None => paperpc_mods::deactivate_builtin_theme(&self.settings_path),
            };
            if let Err(error) = result {
                self.mods_notice = Some(format!("Tema do perfil: {error}"));
            }
        }
        let current_mod = self.mods_state.active_mod.clone();
        if current_mod != mods.active_mod {
            let result = match &mods.active_mod {
                Some(id) => paperpc_mods::activate(
                    &self.store,
                    &self.settings_path,
                    id,
                    self.settings.modifications_enabled,
                ),
                None => paperpc_mods::deactivate(&self.store, &self.settings_path),
            };
            if let Err(error) = result {
                self.mods_notice = Some(format!("Mod do perfil: {error}"));
            }
        }
        self.reload();
        self.mods_state = paperpc_mods::load(&self.settings_path);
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
        let protection = match self.profile_export_protection {
            1 => profiles::ExportProtection::Obfuscate,
            2 => profiles::ExportProtection::Encrypt,
            _ => profiles::ExportProtection::None,
        };
        let options = profiles::ExportOptions {
            protection,
            password: self.profile_export_password.clone(),
            include_all_files: self.profile_export_include_all,
        };
        let mods = profiles::ProfileMods {
            active_builtin_theme: self.mods_state.active_builtin_theme.clone(),
            active_mod: self.mods_state.active_mod.clone(),
            lua: Some(profiles::ProfileLua::capture(&self.settings_path)),
        };
        let config = self.current_config();
        match profiles::export_ppc_with_options(
            &path,
            &selection,
            config.as_ref(),
            &self.settings,
            Some(&self.wallpaper_library),
            Some(&mods),
            Some(&self.settings_path),
            &options,
        ) {
            Ok(includes) => {
                let text = if includes.is_empty() {
                    self.tr("nada", "nothing").to_owned()
                } else {
                    includes.join(", ")
                };
                let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                self.profile_gofile_link = None;
                if size >= profiles::GOFILE_HEAVY_THRESHOLD_BYTES {
                    self.profile_gofile_offer = Some((path, size));
                } else {
                    self.profile_gofile_offer = None;
                }
                self.notice = Some(format!(
                    "{} ({text}) — {:.1} MB",
                    self.tr("Exportação concluída", "Export complete"),
                    size as f64 / (1024.0 * 1024.0)
                ));
            }
            Err(error) => self.notice = Some(error),
        }
    }

    fn import_profile_ppc(&mut self) {
        let path = PathBuf::from(self.profile_import_path.trim());
        match profiles::read_ppc_with_password(&path, &self.profile_import_password) {
            Ok(archive) => self.profile_import = Some(archive),
            Err(error) => self.notice = Some(error),
        }
    }

    fn apply_profile_import(&mut self) {
        let Some(archive) = self.profile_import.take() else {
            return;
        };
        let summary = archive.summary();
        if let Some(config) = archive.config.clone() {
            self.apply_config(config, "");
        }
        if let Some(settings) = archive.settings.clone() {
            let before = self.settings.clone();
            self.settings = settings;
            self.persist_settings(&before);
        }
        let mut library = archive.wallpaper_library.clone();
        match profiles::restore_embedded_files(
            &self.settings_path,
            &archive.embedded_files,
            library.as_mut(),
        ) {
            Ok(0) => {}
            Ok(count) => {
                self.mods_state = paperpc_mods::load(&self.settings_path);
                self.notice = Some(format!(
                    "{} {} {}",
                    count,
                    self.tr("ficheiro(s) restaurado(s);", "file(s) restored;"),
                    self.tr("mods recarregados.", "mods reloaded.")
                ));
            }
            Err(error) => {
                self.notice = Some(format!("Ficheiros embutidos: {error}"));
            }
        }
        if let Some(library) = library {
            self.wallpaper_library = library;
            self.save_wallpaper_library();
        }
        if let Some(mods) = archive.mods.clone() {
            if let Some(lua) = mods.lua.as_ref() {
                if let Err(error) = lua.restore(&self.settings_path) {
                    self.notice = Some(format!("Lua do perfil: {error}"));
                }
                self.mods_state = paperpc_mods::load(&self.settings_path);
            }
            self.apply_profile_mods(&mods, true);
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
        card_frame(ui.visuals().dark_mode, 0.0).show(ui, |ui| {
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
        card_frame(ui.visuals().dark_mode, 0.0).show(ui, |ui| {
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
        self.show_home_dashboard(ui);
        ui.add_space(18.0);
        self.show_mods_sections(ui, CatalogScope::All);
    }

    fn show_home_dashboard(&mut self, ui: &mut egui::Ui) {
        let en = self.settings.is_english();
        let palette = Palette::from_ui(ui);
        let tint = self.material.tint;
        let active_profile = profiles::active_name(&self.settings_path);
        let active_theme = self.mods_state.active_builtin_theme.clone();
        let active_mod = self.mods_state.active_mod.clone();
        let wallpaper_active = self.wallpaper_status.active();
        let wallpaper_paused = self.wallpaper_status.paused;
        let wallpaper_name = self
            .wallpaper_config
            .path
            .as_deref()
            .and_then(|path| std::path::Path::new(path).file_name())
            .and_then(|name| name.to_str())
            .unwrap_or(if wallpaper_active { "Wallpaper" } else { "-" })
            .to_owned();
        let host_running = self.notchtiva.is_running();
        let host_starting = self.notchtiva.is_starting();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if en { "Current status" } else { "Estado atual" })
                    .size(Typography::H1)
                    .strong()
                    .color(palette.text_primary),
            );
        });
        ui.add_space(8.0);
        let mut set_page: Option<Page> = None;
        let mut toggle_pause = false;
        let mut stop_wallpaper = false;
        card_frame(ui.visuals().dark_mode, tint).show(ui, |ui| {
            ui.columns(4, |columns| {
                columns[0].label(
                    RichText::new(self.tr("Wallpaper", "Wallpaper"))
                        .size(Typography::CAPTION)
                        .strong()
                        .color(palette.accent_hover),
                );
                columns[0].add_space(3.0);
                columns[0].label(
                    RichText::new(if wallpaper_active {
                        if wallpaper_paused {
                            format!("{} ({})", wallpaper_name, self.tr("pausado", "paused"))
                        } else {
                            format!("{} ({})", wallpaper_name, self.tr("ativo", "active"))
                        }
                    } else {
                        self.tr("Sem wallpaper ativo", "No active wallpaper")
                            .to_owned()
                    })
                    .size(Typography::BODY)
                    .color(palette.text_primary),
                );
                columns[0].add_space(6.0);
                columns[0].horizontal(|ui| {
                    if ui
                        .add_enabled(
                            wallpaper_active,
                            egui::Button::new(if wallpaper_paused {
                                self.tr("Retomar", "Resume")
                            } else {
                                self.tr("Pausar", "Pause")
                            }),
                        )
                        .clicked()
                    {
                        toggle_pause = true;
                    }
                    if ui
                        .add_enabled(
                            wallpaper_active,
                            egui::Button::new(self.tr("Parar", "Stop")),
                        )
                        .clicked()
                    {
                        stop_wallpaper = true;
                    }
                });
                columns[1].label(
                    RichText::new("WebView2 / Host")
                        .size(Typography::CAPTION)
                        .strong()
                        .color(palette.accent_hover),
                );
                columns[1].add_space(3.0);
                columns[1].label(
                    RichText::new(if host_running {
                        self.tr("Em execução", "Running")
                    } else if host_starting {
                        self.tr("A iniciar...", "Starting...")
                    } else {
                        self.tr("Parado", "Stopped")
                    })
                    .size(Typography::BODY)
                    .color(if host_running {
                        palette.success
                    } else {
                        palette.text_secondary
                    }),
                );
                columns[1].add_space(6.0);
                if columns[1]
                    .button(self.tr("Widgets e Plugins", "Widgets & Plugins"))
                    .clicked()
                {
                    set_page = Some(Page::Widgets);
                }
                columns[2].label(
                    RichText::new(self.tr("Mods ativos", "Active mods"))
                        .size(Typography::CAPTION)
                        .strong()
                        .color(palette.accent_hover),
                );
                columns[2].add_space(3.0);
                let mods_value = match (&active_theme, &active_mod) {
                    (None, None) => self.tr("Nenhum", "None").to_owned(),
                    (Some(theme), None) => format!("{}: {theme}", self.tr("Tema", "Theme")),
                    (None, Some(id)) => format!("{}: {id}", self.tr("Mod", "Mod")),
                    (Some(theme), Some(id)) => format!("{theme} + {id}"),
                };
                columns[2].label(
                    RichText::new(mods_value)
                        .size(Typography::BODY)
                        .color(palette.text_primary),
                );
                columns[2].add_space(6.0);
                if columns[2]
                    .button(self.tr("Abrir Mods", "Open Mods"))
                    .clicked()
                {
                    set_page = Some(Page::Mods);
                }
                columns[3].label(
                    RichText::new(self.tr("Perfil ativo", "Active profile"))
                        .size(Typography::CAPTION)
                        .strong()
                        .color(palette.accent_hover),
                );
                columns[3].add_space(3.0);
                columns[3].label(
                    RichText::new(active_profile.clone().unwrap_or_else(|| {
                        self.tr("Nenhum perfil ativo", "No active profile")
                            .to_owned()
                    }))
                    .size(Typography::BODY)
                    .color(palette.text_primary),
                );
                columns[3].add_space(6.0);
                if columns[3]
                    .button(self.tr("Gerir perfis", "Manage profiles"))
                    .clicked()
                {
                    set_page = Some(Page::Profiles);
                }
            });
        });
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(self.tr("Ações rápidas:", "Quick actions:"))
                    .size(Typography::CAPTION)
                    .color(palette.text_muted),
            );
            if ui
                .add(
                    egui::Button::new(RichText::new(self.tr("Wallpapers", "Wallpapers")).strong())
                        .fill(palette.accent),
                )
                .clicked()
            {
                set_page = Some(Page::Wallpapers);
            }
            for (page, label_pt, label_en) in [
                (Page::Mods, "Catálogo de Mods", "Mods catalog"),
                (Page::Profiles, "Perfis", "Profiles"),
                (Page::Settings, "Configuração", "Settings"),
            ] {
                if ui.button(if en { label_en } else { label_pt }).clicked() {
                    set_page = Some(page);
                }
            }
        });
        if toggle_pause {
            self.wallpaper.toggle_pause();
            self.wallpaper_status = self.wallpaper.poll();
        }
        if stop_wallpaper {
            let _ = self.wallpaper.stop();
            self.wallpaper_status = self.wallpaper.poll();
        }
        if let Some(page) = set_page {
            self.set_page(page);
        }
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
                        card_frame(ui.visuals().dark_mode, 0.0).show(ui, |ui| {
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
                card_frame(ui.visuals().dark_mode, 0.0).show(ui, |ui| {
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

fn schema_entry<'a>(
    schema: Option<&'a serde_json::Value>,
    key: &str,
) -> Option<&'a serde_json::Value> {
    match schema? {
        serde_json::Value::Array(items) => items.iter().find(|item| item.get(key).is_some()),
        serde_json::Value::Object(map) => map.get(key),
        _ => None,
    }
}

fn schema_options(entry: Option<&serde_json::Value>) -> Vec<(String, String)> {
    let Some(options) = entry.and_then(|entry| entry.get("$options")) else {
        return Vec::new();
    };
    match options {
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                let map = item.as_object()?;
                let (key, value) = map.iter().find(|(key, _)| !key.starts_with('$'))?;
                Some((key.clone(), value.as_str().unwrap_or(key).to_owned()))
            })
            .collect(),
        serde_json::Value::Object(map) => map
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap_or(key).to_owned()))
            .collect(),
        _ => Vec::new(),
    }
}

fn render_mod_settings_editor(
    ui: &mut egui::Ui,
    value: &mut serde_json::Value,
    schema: Option<&serde_json::Value>,
    en: bool,
) {
    let serde_json::Value::Object(map) = value else {
        ui.label(
            RichText::new(if en {
                "This mod has no editable key/value settings."
            } else {
                "Este mod não tem definições chave/valor editáveis."
            })
            .size(Typography::CAPTION),
        );
        return;
    };
    for (key, child) in map.iter_mut() {
        let entry = schema_entry(schema, key);
        let label = entry
            .and_then(|entry| entry.get("$name"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(key.as_str())
            .to_owned();
        let description = entry
            .and_then(|entry| entry.get("$description"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let child_schema = entry.and_then(|entry| entry.get(key));
        match child {
            serde_json::Value::Bool(flag) => {
                let resp = ui.checkbox(flag, label);
                if let Some(description) = description {
                    resp.on_hover_text(description);
                }
            }
            serde_json::Value::Number(number) => {
                ui.horizontal(|ui| {
                    ui.label(label);
                    if let Some(mut int) = number.as_i64() {
                        if ui.add(egui::DragValue::new(&mut int)).changed() {
                            *number = serde_json::Number::from(int);
                        }
                    } else if let Some(mut float) = number.as_f64() {
                        if ui
                            .add(egui::DragValue::new(&mut float).speed(0.1))
                            .changed()
                        {
                            *number = serde_json::Number::from_f64(float)
                                .unwrap_or_else(|| serde_json::Number::from(0));
                        }
                    }
                });
            }
            serde_json::Value::String(text) => {
                let options = schema_options(entry);
                ui.horizontal(|ui| {
                    ui.label(label);
                    if !options.is_empty() {
                        let selected_label = options
                            .iter()
                            .find(|(value, _)| value == text)
                            .map(|(_, label)| label.clone())
                            .unwrap_or_else(|| text.clone());
                        egui::ComboBox::from_id_salt(format!("mod-setting-{key}"))
                            .selected_text(selected_label)
                            .show_ui(ui, |ui| {
                                for (value, label) in &options {
                                    ui.selectable_value(text, value.clone(), label);
                                }
                            });
                    } else {
                        ui.add(egui::TextEdit::singleline(text).desired_width(260.0));
                    }
                });
            }
            serde_json::Value::Array(items) if items.iter().all(|item| item.is_string()) => {
                ui.label(label);
                let mut text = items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut text)
                            .desired_rows(3)
                            .hint_text(if en {
                                "One value per line"
                            } else {
                                "Um valor por linha"
                            }),
                    )
                    .changed()
                {
                    *items = if text.trim().is_empty() {
                        Vec::new()
                    } else {
                        text.lines().map(|line| serde_json::json!(line)).collect()
                    };
                }
            }
            serde_json::Value::Object(nested) => {
                ui.label(RichText::new(label).strong());
                if let Some(description) = description {
                    ui.label(
                        RichText::new(description)
                            .size(Typography::MICRO)
                            .color(Color32::from_rgb(151, 172, 197)),
                    );
                }
                ui.indent(format!("mod-setting-nested-{key}"), |ui| {
                    let mut temp = serde_json::Value::Object(std::mem::take(nested));
                    render_mod_settings_editor(ui, &mut temp, child_schema, en);
                    if let serde_json::Value::Object(updated) = temp {
                        *nested = updated;
                    }
                });
            }
            other => {
                ui.label(format!(
                    "{}: {}",
                    label,
                    serde_json::to_string_pretty(other).unwrap_or_default()
                ));
                ui.label(
                    RichText::new(if en {
                        "Edit complex value via Lua."
                    } else {
                        "Edita o valor complexo via Lua."
                    })
                    .size(Typography::MICRO),
                );
            }
        }
    }
}

fn render_markdown_inline(
    ui: &mut egui::Ui,
    palette: Palette,
    text: &str,
    links: &mut Vec<String>,
) {
    ui.horizontal_wrapped(|ui| {
        let mut rest = text;
        while !rest.is_empty() {
            let bold = rest.find("**");
            let code = rest.find('`');
            let link = rest.find('[');
            let next = [bold, code, link].into_iter().flatten().min();
            match next {
                Some(index) if index > 0 => {
                    ui.label(
                        RichText::new(&rest[..index])
                            .size(Typography::BODY_SMALL)
                            .color(palette.text_primary),
                    );
                    rest = &rest[index..];
                }
                Some(_) if rest.starts_with("**") => {
                    if let Some(end) = rest[2..].find("**") {
                        ui.label(
                            RichText::new(&rest[2..2 + end])
                                .size(Typography::BODY_SMALL)
                                .strong()
                                .color(palette.text_primary),
                        );
                        rest = &rest[2 + end + 2..];
                    } else {
                        ui.label(RichText::new(rest).size(Typography::BODY_SMALL));
                        break;
                    }
                }
                Some(_) if rest.starts_with('`') => {
                    if let Some(end) = rest[1..].find('`') {
                        ui.label(
                            RichText::new(&rest[1..1 + end])
                                .monospace()
                                .size(Typography::CAPTION)
                                .background_color(palette.bg_app)
                                .color(palette.accent_hover),
                        );
                        rest = &rest[1 + end + 1..];
                    } else {
                        ui.label(RichText::new(rest).size(Typography::BODY_SMALL));
                        break;
                    }
                }
                Some(_) if rest.starts_with('[') => {
                    if let Some(mid) = rest.find("](") {
                        if let Some(end) = rest[mid + 2..].find(')') {
                            let label = &rest[1..mid];
                            let url = &rest[mid + 2..mid + 2 + end];
                            if ui
                                .hyperlink_to(
                                    RichText::new(label)
                                        .size(Typography::BODY_SMALL)
                                        .color(palette.accent_hover),
                                    url,
                                )
                                .clicked()
                            {
                                links.push(url.to_owned());
                            }
                            rest = &rest[mid + 2 + end + 1..];
                        } else {
                            ui.label(RichText::new(rest).size(Typography::BODY_SMALL));
                            break;
                        }
                    } else {
                        ui.label(RichText::new(rest).size(Typography::BODY_SMALL));
                        break;
                    }
                }
                _ => {
                    ui.label(
                        RichText::new(rest)
                            .size(Typography::BODY_SMALL)
                            .color(palette.text_primary),
                    );
                    break;
                }
            }
        }
    });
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

fn nav_tab(ui: &mut egui::Ui, palette: Palette, icon: UiIcon, label: &str, selected: bool) -> bool {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(Typography::BODY),
        palette.text_primary,
    );
    let width = (galley.size().x + 46.0).max(96.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 36.0), egui::Sense::click());
    let bg = if selected {
        palette.accent_soft
    } else if response.hovered() {
        palette.bg_card_hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(Radii::MD), bg);
    if selected {
        let line = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 10.0, rect.bottom() - 2.0),
            Vec2::new(rect.width() - 20.0, 2.0),
        );
        ui.painter()
            .rect_filled(line, CornerRadius::same(1), palette.accent);
    }
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 20.0, rect.center().y),
        Vec2::splat(14.0),
    );
    paint_ui_icon(
        ui.painter(),
        icon_rect,
        icon,
        if selected {
            palette.accent_hover
        } else {
            palette.text_secondary
        },
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0),
        galley,
        if selected {
            palette.text_primary
        } else {
            palette.text_primary
        },
    );
    response.on_hover_text(label).clicked()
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
    let palette = Palette::from_ui(ui);
    let bg = if selected {
        palette.accent_soft
    } else if hovered {
        palette.bg_card_hover
    } else {
        Color32::TRANSPARENT
    };
    let border = if selected {
        palette.accent
    } else if hovered {
        palette.border_strong
    } else {
        Color32::TRANSPARENT
    };
    let icon_color = if selected {
        palette.accent_hover
    } else {
        palette.text_secondary
    };
    let text_color = if selected {
        palette.text_primary
    } else {
        palette.text_primary
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(Radii::MD),
        bg,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    if selected {
        let underline = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 10.0, rect.bottom() - 2.0),
            Vec2::new((rect.width() - 20.0).max(8.0), 2.0),
        );
        ui.painter()
            .rect_filled(underline, CornerRadius::same(1), palette.accent);
    }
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

fn rating_stars_text(rating: u32) -> String {
    let filled = ((rating.min(10) as f32) / 2.0).round() as usize;
    let filled = filled.min(5);
    format!("{}{}", "★".repeat(filled), "☆".repeat(5 - filled))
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

fn card_frame(dark: bool, _tint: f32) -> egui::Frame {
    let palette = Palette::from_dark(dark);
    egui::Frame::new()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(Radii::LG))
        .inner_margin(Spacing::LG)
}

fn liquid_card(dark: bool, _tint: f32) -> egui::Frame {
    card_frame(dark, _tint)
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
        self.poll_control_requests(ctx);
        self.poll_mods_job();
        self.poll_embedded_host();
        self.poll_previews(ctx);
        self.drive_startup_queue(ctx);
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
        if self.wallpaper.is_starting() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if !close_requested {
            self.shutdown_prompt_done = false;
        }
        if should_hide_to_tray(
            close_requested,
            self.quit_requested.load(Ordering::Acquire),
            self.tray_panel,
            self.settings.system_tray,
        ) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.tray_panel = false;
        } else if close_requested && !self.shutdown_prompt_done {
            self.shutdown_prompt_done = true;
            match self.confirm_shutdown() {
                ShutdownAction::StopAndQuit => {
                    self.quit_requested.store(true, Ordering::Release);
                }
                ShutdownAction::StopSelected => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.quit_requested.store(false, Ordering::Release);
                }
                ShutdownAction::Cancel => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.quit_requested.store(false, Ordering::Release);
                }
            }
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
        if !self.tray_panel {
            let dark = self.ui_dark(ctx);
            let palette = Palette::from_dark(dark);
            let label = self.tr("Criar um mod", "Create a mod");
            let mut open_creator = false;
            egui::Area::new(egui::Id::new("paperpc-create-mod-button"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -18.0])
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(palette.bg_panel)
                        .stroke(Stroke::new(1.0_f32, palette.border_strong))
                        .corner_radius(CornerRadius::same(Radii::LG))
                        .inner_margin(6.0)
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 3],
                            blur: 10,
                            spread: 0,
                            color: Color32::from_black_alpha(90),
                        })
                        .show(ui, |ui| {
                            let button = egui::Button::new(
                                RichText::new(label)
                                    .size(Typography::BODY)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(palette.accent)
                            .corner_radius(CornerRadius::same(Radii::MD));
                            let response = ui.add(button).on_hover_text(self.tr(
                                "Abre o PaperPC Mod Creator (extensão VS Code incluída no pacote)",
                                "Opens PaperPC Mod Creator (VS Code extension included in the package)",
                            ));
                            if response.clicked() {
                                open_creator = true;
                            }
                        });
                });
            if open_creator {
                match crate::mod_creator::launch_mod_creator() {
                    Ok(message) => self.notice = Some(message),
                    Err(error) => self.notice = Some(format!("PaperPC Mod Creator: {error}")),
                }
            }
        }
        self.show_details_modal(ctx);
        self.show_mod_details_window(ctx);
        self.show_mods_activate_confirm(ctx);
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
        let selection = self
            .shutdown_selection
            .unwrap_or_else(ShutdownSelection::all);
        if selection.widgets || selection.plugins {
            if let Err(error) = self.notchtiva.stop() {
                eprintln!("Não foi possível terminar widgets/plugins ao sair: {error}");
            }
        }
        if selection.wallpaper {
            if let Err(error) = self.wallpaper.stop() {
                eprintln!("Não foi possível terminar o wallpaper ao sair: {error}");
            }
        }
        if selection.mods {
            if let Err(error) = paperpc_mods::stop_all(&self.store, &self.settings_path) {
                eprintln!("Não foi possível terminar os mods ao sair: {error}");
            }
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
    if rect.width() < 20.0 || rect.height() < 20.0 {
        return;
    }
    let scrim = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - 40.0),
        rect.right_bottom(),
    );
    painter.rect_filled(
        scrim,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 8,
            se: 8,
        },
        Color32::from_rgba_unmultiplied(0, 0, 0, 150),
    );
    let max_chars = (((rect.width() - 30.0) / 6.0).floor() as usize).clamp(10, 64);
    let mut x = rect.left() + 8.0;
    for (index, text) in [shader, audio].iter().enumerate() {
        let text = truncate_with_ellipsis(text, max_chars);
        let galley = painter.layout_no_wrap(
            text,
            egui::FontId::proportional(Typography::CAPTION),
            Color32::WHITE,
        );
        let size = Vec2::new(
            (galley.size().x + 14.0).min((rect.right() - 8.0 - x).max(20.0)),
            22.0,
        );
        if x + size.x > rect.right() - 6.0 {
            break;
        }
        let pill = egui::Rect::from_min_size(egui::pos2(x, rect.bottom() - 28.0), size);
        let fill = if index == 0 {
            Color32::from_rgba_unmultiplied(59, 130, 246, 230)
        } else {
            Color32::from_rgba_unmultiplied(224, 106, 43, 230)
        };
        painter.rect_filled(pill, CornerRadius::same(10), fill);
        painter.galley(pill.center() - galley.size() / 2.0, galley, Color32::WHITE);
        x += size.x + 6.0;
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
    let icon = ico::IconDir::read(Cursor::new(include_bytes!(
        "../../../Assets/PaperPC-32x32.ico"
    )))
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
    let palette = Palette::from_dark(dark);
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.window_fill = palette.bg_panel;
    visuals.panel_fill = palette.bg_panel;
    visuals.override_text_color = Some(palette.text_primary);
    visuals.widgets.noninteractive.bg_fill = palette.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.inactive.bg_fill = if dark {
        palette.bg_card
    } else {
        palette.bg_panel
    };
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.border_strong);
    visuals.widgets.hovered.bg_fill = palette.bg_card_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.accent_hover);
    visuals.widgets.active.bg_fill = palette.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.selection.bg_fill = palette.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(Radii::SM);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(Radii::SM);
    visuals.widgets.active.corner_radius = CornerRadius::same(Radii::SM);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(Radii::SM);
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

fn decode_label(decode: WallpaperDecode) -> &'static str {
    match decode {
        WallpaperDecode::Auto => "auto",
        WallpaperDecode::Sync => "sync",
        WallpaperDecode::SyncZero => "sync 0ms",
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
    fn shutdown_selection_maps_checked_boxes_by_order() {
        let selection = ShutdownSelection::from_checked(&[true, false, true, false]);
        assert!(selection.widgets);
        assert!(!selection.plugins);
        assert!(selection.wallpaper);
        assert!(!selection.mods);
        assert_eq!(
            ShutdownSelection::all(),
            ShutdownSelection::from_checked(&[true; 4])
        );
    }

    #[test]
    fn minimal_ui_config_does_not_activate_extensions() {
        let config = minimal_config();
        assert!(config.widgets.enabled.is_empty());
        assert!(config.plugins.enabled.is_empty());
    }
}
