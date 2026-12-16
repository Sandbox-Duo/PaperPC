mod agents;
mod clipboard;
mod platform;
mod shelf_lan;
mod stats;
mod types;

use clipboard::ClipboardStore;
use shelf_lan::ShelfLanManager;
use stats::StatsMonitor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use types::{
    AgentStatus, AudioState, BackdropFrame, ClipboardEntry, ControlsState, CursorSnapshot,
    GazeSnapshot, IslandHitbox, LanShareState, MediaInfo, ScreenBounds, ShelfFile, SystemStats,
};

#[derive(Clone)]
struct TelemetryCache {
    media: Arc<Mutex<(MediaInfo, Instant)>>,
    audio: Arc<Mutex<AudioState>>,
    stats: Arc<Mutex<SystemStats>>,
    controls: Arc<Mutex<ControlsState>>,
}

impl TelemetryCache {
    fn new() -> Self {
        Self {
            media: Arc::new(Mutex::new((MediaInfo::default(), Instant::now()))),
            audio: Arc::new(Mutex::new(AudioState::default())),
            stats: Arc::new(Mutex::new(SystemStats {
                os_label: platform::os_label(),
                display_server: platform::display_server(),
                ..SystemStats::default()
            })),
            controls: Arc::new(Mutex::new(ControlsState::default())),
        }
    }
}

struct AppState {
    clipboard: ClipboardStore,
    shelf: ShelfLanManager,
    cache: TelemetryCache,
    hitbox: Arc<Mutex<IslandHitbox>>,
    app_dir: PathBuf,
    ignoring_cursor: Arc<Mutex<bool>>,
    pinned_open: Arc<Mutex<bool>>,
    settings_opened_at_ms: Arc<Mutex<u128>>,
}

#[tauri::command]
fn get_media_info(state: State<'_, AppState>, known_artwork_key: Option<String>) -> MediaInfo {
    state
        .cache
        .media
        .lock()
        .map(|g| {
            let mut m = g.0.clone_for_client(known_artwork_key.as_deref());
            if m.is_playing {
                let extra = g.1.elapsed().as_secs_f64();
                if extra > 0.0 && extra < 30.0 {
                    let next = m.position_sec + extra;
                    m.position_sec = if m.duration_sec > 0.0 {
                        next.min(m.duration_sec)
                    } else {
                        next
                    };
                }
            }
            m
        })
        .unwrap_or_default()
}

#[tauri::command]
async fn control_media(
    state: State<'_, AppState>,
    action: String,
    seek_sec: Option<f64>,
) -> Result<(), String> {
    let media_cache = state.cache.media.clone();
    tauri::async_runtime::spawn_blocking(move || {
        platform::init_background_mta();
        let res = platform::media_action(&action, seek_sec);
        if res.is_ok() {
            let fresh = platform::query_media();
            if let Ok(mut g) = media_cache.lock() {
                *g = (fresh, Instant::now());
            }
        }
        res
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_audio_state(state: State<'_, AppState>) -> AudioState {
    state
        .cache
        .audio
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[tauri::command]
async fn set_master_volume(state: State<'_, AppState>, level: f32) -> Result<(), String> {
    let audio_cache = state.cache.audio.clone();
    let ctrl_cache = state.cache.controls.clone();
    tauri::async_runtime::spawn_blocking(move || {
        platform::init_background_mta();
        platform::set_master_volume(level)?;
        let fresh_audio = platform::get_audio_state();
        if let Ok(mut g) = audio_cache.lock() {
            *g = fresh_audio.clone();
        }
        if let Ok(mut c) = ctrl_cache.lock() {
            c.volume = fresh_audio.master_volume;
            c.muted = fresh_audio.master_muted;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn toggle_master_mute(state: State<'_, AppState>) -> Result<bool, String> {
    let audio_cache = state.cache.audio.clone();
    let ctrl_cache = state.cache.controls.clone();
    tauri::async_runtime::spawn_blocking(move || {
        platform::init_background_mta();
        let muted = platform::toggle_master_mute()?;
        if let Ok(mut g) = audio_cache.lock() {
            g.master_muted = muted;
        }
        if let Ok(mut c) = ctrl_cache.lock() {
            c.muted = muted;
        }
        Ok(muted)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn toggle_mic_mute(state: State<'_, AppState>) -> Result<bool, String> {
    let audio_cache = state.cache.audio.clone();
    tauri::async_runtime::spawn_blocking(move || {
        platform::init_background_mta();
        let muted = platform::toggle_mic_mute()?;
        if let Ok(mut g) = audio_cache.lock() {
            g.mic_muted = muted;
        }
        Ok(muted)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_controls_state(state: State<'_, AppState>) -> ControlsState {
    state
        .cache
        .controls
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[tauri::command]
async fn set_brightness(state: State<'_, AppState>, percent: u8) -> Result<(), String> {
    let ctrl_cache = state.cache.controls.clone();
    tauri::async_runtime::spawn_blocking(move || {
        platform::set_brightness(percent)?;
        if let Ok(mut c) = ctrl_cache.lock() {
            c.brightness = Some(percent);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn toggle_radio(kind: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || platform::toggle_radio(&kind))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_keep_awake(state: State<'_, AppState>, enabled: bool) -> Result<bool, String> {
    let ctrl_cache = state.cache.controls.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let active = platform::set_keep_awake(enabled)?;
        if let Ok(mut c) = ctrl_cache.lock() {
            c.keep_awake = active;
            c.power_mode = if active {
                "Awake Locked".to_string()
            } else {
                "Balanced".to_string()
            };
        }
        Ok(active)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_system_stats(state: State<'_, AppState>) -> SystemStats {
    state
        .cache
        .stats
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn get_clipboard_history(state: State<'_, AppState>) -> Vec<ClipboardEntry> {
    state.clipboard.list()
}

#[tauri::command]
fn toggle_clipboard_pin(state: State<'_, AppState>, id: String) -> Vec<ClipboardEntry> {
    state.clipboard.toggle_pin(&id)
}

#[tauri::command]
fn remove_clipboard_item(state: State<'_, AppState>, id: String) -> Vec<ClipboardEntry> {
    state.clipboard.remove(&id)
}

#[tauri::command]
fn clear_clipboard_unpinned(state: State<'_, AppState>) -> Vec<ClipboardEntry> {
    state.clipboard.clear_unpinned()
}

#[tauri::command]
async fn copy_clipboard_item(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let cb = state.clipboard.clone();
    tauri::async_runtime::spawn_blocking(move || cb.copy_back(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_shelf_files(state: State<'_, AppState>) -> Vec<ShelfFile> {
    state.shelf.list_files()
}

#[tauri::command]
async fn add_shelf_files(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Result<Vec<ShelfFile>, String> {
    let shelf = state.shelf.clone();
    tauri::async_runtime::spawn_blocking(move || shelf.add_paths(paths))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_shelf_file(state: State<'_, AppState>, id: String) -> Vec<ShelfFile> {
    state.shelf.remove_file(&id)
}

#[tauri::command]
fn clear_shelf_files(state: State<'_, AppState>) -> Vec<ShelfFile> {
    state.shelf.clear_files()
}

#[tauri::command]
async fn start_lan_share(state: State<'_, AppState>) -> Result<LanShareState, String> {
    let shelf = state.shelf.clone();
    tauri::async_runtime::spawn_blocking(move || shelf.start_server())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn stop_lan_share(state: State<'_, AppState>) -> Result<LanShareState, String> {
    let shelf = state.shelf.clone();
    tauri::async_runtime::spawn_blocking(move || shelf.stop_server())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_lan_share_state(state: State<'_, AppState>) -> LanShareState {
    state.shelf.lan_state()
}

#[tauri::command]
fn approve_deck_device(state: State<'_, AppState>) -> LanShareState {
    state.shelf.approve_pending_device()
}

#[tauri::command]
fn disconnect_deck_device(state: State<'_, AppState>) -> LanShareState {
    state.shelf.disconnect_device()
}

#[tauri::command]
async fn get_agents_status(state: State<'_, AppState>) -> Result<Vec<AgentStatus>, String> {
    let app_dir = state.app_dir.clone();
    tauri::async_runtime::spawn_blocking(move || agents::scan_agents(&app_dir))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn trigger_capture(mode: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || platform::trigger_capture(&mode))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pick_color_at_cursor() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(platform::pick_color_at_cursor)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn launch_target(target: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || platform::launch_target(&target))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn set_island_hitbox(app: AppHandle, state: State<'_, AppState>, hitbox: IslandHitbox) {
    if let Ok(mut g) = state.hitbox.lock() {
        *g = hitbox.clone();
    }
    if let Some(win) = app.get_webview_window("main") {
        let scale = win.scale_factor().unwrap_or(1.0);
        platform::sync_linux_input_region(
            &win,
            (hitbox.left * scale).round() as i32,
            (hitbox.top * scale).round() as i32,
            (hitbox.width * scale).round() as i32,
            (hitbox.height * scale).round() as i32,
        );
    }
}

#[tauri::command]
fn set_pinned_open(state: State<'_, AppState>, pinned: bool) {
    if let Ok(mut g) = state.pinned_open.lock() {
        *g = pinned;
    }
}

#[tauri::command]
fn set_ignore_cursor(app: AppHandle, state: State<'_, AppState>, ignore: bool) {
    if let Some(win) = app.get_webview_window("main") {
        platform::set_overlay_click_through(&win, ignore);
        if let Ok(mut g) = state.ignoring_cursor.lock() {
            *g = ignore;
        }
    }
}

#[tauri::command]
fn align_overlay_window(app: AppHandle, alignment: String) -> Result<(), String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window unavailable".to_string())?;
    position_on_primary_monitor(&win, &alignment, 0, 56.0);
    Ok(())
}

#[tauri::command]
fn set_overlay_placement(
    app: AppHandle,
    alignment: String,
    vertical_offset_px: i32,
    active_bottom_px: f64,
) -> Result<i32, String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window unavailable".to_string())?;
    let applied =
        position_on_primary_monitor(&win, &alignment, vertical_offset_px, active_bottom_px);
    Ok(applied)
}

#[tauri::command]
fn get_screen_bounds(app: AppHandle) -> ScreenBounds {
    let Some(win) = app.get_webview_window("main") else {
        return ScreenBounds {
            width: 1920,
            height: 1080,
            max_vertical_offset: 980,
        };
    };
    let Ok(Some(mon)) = win.primary_monitor() else {
        return ScreenBounds {
            width: 1920,
            height: 1080,
            max_vertical_offset: 980,
        };
    };
    let scale = mon.scale_factor().max(0.5);
    let logical_w = (mon.size().width as f64 / scale).round() as i32;
    let logical_h = (mon.size().height as f64 / scale).round() as i32;
    let max_vertical_offset = (logical_h - 60).max(0);
    ScreenBounds {
        width: logical_w,
        height: logical_h,
        max_vertical_offset,
    }
}

const WEBVIEW2_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter,CalculateNativeWinOcclusion,HeavyAdIntervention,InterestFeedContentSuggestions --js-flags=--optimize-for-size --disable-background-networking --disable-component-update --disable-domain-reliability";

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn show_or_create_settings_window(
    app: &AppHandle,
    opened_at: &Arc<Mutex<u128>>,
) -> Result<(), String> {
    if let Ok(mut g) = opened_at.lock() {
        *g = now_ms();
    }
    if let Some(win) = app.get_webview_window("settings") {
        let win_main = win.clone();
        let _ = win.run_on_main_thread(move || {
            let _ = win_main.center();
            platform::prepare_tool_exstyle(&win_main);
            let _ = win_main.show();
            platform::configure_tool_window(&win_main);
            let _ = win_main.set_focus();
        });
        return Ok(());
    }
    let win = tauri::WebviewWindowBuilder::new(
        app,
        "settings",
        tauri::WebviewUrl::App("index.html?view=settings".into()),
    )
    .title("Notchtiva Settings")
    .inner_size(552.0, 412.0)
    .transparent(true)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .shadow(false)
    .additional_browser_args(WEBVIEW2_BROWSER_ARGS)
    .center()
    .focused(true)
    .visible(false)
    .build()
    .map_err(|e| e.to_string())?;
    let win_main = win.clone();
    let _ = win.run_on_main_thread(move || {
        platform::prepare_tool_exstyle(&win_main);
        let _ = win_main.show();
        platform::configure_tool_window(&win_main);
        let _ = win_main.set_focus();
    });
    Ok(())
}

#[tauri::command]
async fn open_settings_window(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let opened = state.settings_opened_at_ms.clone();
    tauri::async_runtime::spawn_blocking(move || show_or_create_settings_window(&app, &opened))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn close_settings_window(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.close();
    }
    Ok(())
}

#[tauri::command]
async fn open_web_window(app: AppHandle, url: String, title: Option<String>) -> Result<(), String> {
    let parsed = tauri::Url::parse(url.trim()).map_err(|e| format!("Invalid URL: {e}"))?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("Only http:// or https:// URLs are supported".to_string());
    }
    let win_title = title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| parsed.host_str().unwrap_or("Notchtiva Web").to_string());

    if let Some(existing) = app.get_webview_window("web_drawer") {
        let _ = existing.navigate(parsed);
        let _ = existing.set_title(&win_title);
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let win =
        tauri::WebviewWindowBuilder::new(&app, "web_drawer", tauri::WebviewUrl::External(parsed))
            .title(&win_title)
            .inner_size(480.0, 640.0)
            .min_inner_size(340.0, 420.0)
            .decorations(true)
            .resizable(true)
            .always_on_top(true)
            .center()
            .build()
            .map_err(|e| e.to_string())?;
    let _ = win.set_focus();
    Ok(())
}

#[tauri::command]
async fn set_glass_mode(app: AppHandle, enabled: bool) -> bool {
    let Some(win) = app.get_webview_window("main") else {
        return false;
    };
    tauri::async_runtime::spawn_blocking(move || platform::set_glass_exclude_capture(&win, enabled))
        .await
        .unwrap_or(false)
}

#[tauri::command]
fn get_autostart() -> bool {
    platform::is_autostart_enabled()
}

#[tauri::command]
async fn set_autostart(enabled: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || platform::set_autostart_enabled(enabled))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn capture_backdrop_behind(
    app: AppHandle,
    rel_x: i32,
    rel_y: i32,
    width: i32,
    height: i32,
) -> BackdropFrame {
    let Some(win) = app.get_webview_window("main") else {
        return BackdropFrame::default();
    };
    tauri::async_runtime::spawn_blocking(move || {
        platform::capture_backdrop_behind(&win, rel_x, rel_y, width, height)
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn capture_backdrop_behind_bin(
    app: AppHandle,
    rel_x: i32,
    rel_y: i32,
    width: i32,
    height: i32,
    force: bool,
) -> tauri::ipc::Response {
    let Some(win) = app.get_webview_window("main") else {
        return tauri::ipc::Response::new(vec![0u8; 16]);
    };
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        platform::capture_backdrop_behind_bin(&win, rel_x, rel_y, width, height, force)
    })
    .await
    .unwrap_or_else(|_| vec![0u8; 16]);
    tauri::ipc::Response::new(bytes)
}

#[tauri::command]
fn load_user_config(state: State<'_, AppState>) -> Option<String> {
    let path = state.app_dir.join("config.json");
    std::fs::read_to_string(path).ok()
}

#[tauri::command]
fn save_user_config(state: State<'_, AppState>, json: String) -> Result<(), String> {
    let path = state.app_dir.join("config.json");
    std::fs::write(path, json).map_err(|e| e.to_string())
}

fn position_on_primary_monitor(
    win: &WebviewWindow,
    alignment: &str,
    vertical_offset_px: i32,
    active_bottom_px: f64,
) -> i32 {
    let Ok(Some(mon)) = win.primary_monitor() else {
        return 0;
    };
    let mon_pos = mon.position();
    let mon_size = mon.size();
    let scale = mon.scale_factor().max(0.5);
    let win_size = win
        .outer_size()
        .unwrap_or(tauri::PhysicalSize::new(560, 420));
    let margin = (16.0 * scale).round() as i32;

    let x = match alignment {
        "left" => mon_pos.x + margin,
        "right" => mon_pos.x + (mon_size.width as i32) - (win_size.width as i32) - margin,
        _ => mon_pos.x + ((mon_size.width as i32) - (win_size.width as i32)) / 2,
    };

    // Hard-clamp both top (>= monitor top) and bottom (never leaves monitor edge).
    let reserve_phys = ((active_bottom_px.max(56.0) + 6.0) * scale).round() as i32;
    let min_y = mon_pos.y;
    let max_y = (mon_pos.y + (mon_size.height as i32) - reserve_phys).max(min_y);
    let desired_y = mon_pos.y + ((vertical_offset_px.max(0) as f64) * scale).round() as i32;
    let clamped_y = desired_y.clamp(min_y, max_y);

    let _ = win.set_position(PhysicalPosition::new(x, clamped_y));
    ((clamped_y - mon_pos.y) as f64 / scale).round() as i32
}

fn start_background_loops(
    app: AppHandle,
    state_clipboard: ClipboardStore,
    stats_monitor: StatsMonitor,
    cache: TelemetryCache,
    hitbox: Arc<Mutex<IslandHitbox>>,
    ignoring_cursor: Arc<Mutex<bool>>,
    pinned_open: Arc<Mutex<bool>>,
    stop: Arc<AtomicBool>,
) {
    // Dedicated MTA background worker: runs event-assisted SMTC, WASAPI Core Audio, and system telemetry off the UI thread.
    let trim_hitbox = hitbox.clone();
    let media_app = app.clone();
    let stop_media = stop.clone();
    thread::spawn(move || {
        platform::init_background_mta();
        let mut last_media = Instant::now() - Duration::from_secs(10);
        let mut last_audio = Instant::now() - Duration::from_secs(10);
        let mut last_stats = Instant::now() - Duration::from_secs(10);
        let mut last_controls = Instant::now() - Duration::from_secs(30);
        let mut last_trim = Instant::now();
        let mut last_media_sig = (false, false, String::new(), String::new(), String::new());

        loop {
            if stop_media.load(Ordering::Acquire) {
                break;
            }
            let media_due = platform::take_smtc_dirty()
                || last_media.elapsed()
                    >= if last_media_sig.1 {
                        Duration::from_millis(900)
                    } else {
                        Duration::from_millis(2000)
                    };
            if media_due {
                last_media = Instant::now();
                let m = platform::query_media();
                let next_sig = (
                    m.has_session,
                    m.is_playing,
                    m.title.clone(),
                    m.artist.clone(),
                    m.artwork_key.clone(),
                );
                if let Ok(mut g) = cache.media.lock() {
                    *g = (m, Instant::now());
                }
                if next_sig != last_media_sig {
                    last_media_sig = next_sig;
                    let _ = media_app.emit("notchtiva://media-changed", ());
                }
            }

            if last_audio.elapsed() >= Duration::from_millis(1800) {
                last_audio = Instant::now();
                let a = platform::get_audio_state();
                if let Ok(mut g) = cache.audio.lock() {
                    *g = a.clone();
                }
                if let Ok(mut c) = cache.controls.lock() {
                    c.volume = a.master_volume;
                    c.muted = a.master_muted;
                }
            }

            if last_stats.elapsed() >= Duration::from_millis(3000) {
                last_stats = Instant::now();
                let s = stats_monitor.snapshot();
                if let Ok(mut g) = cache.stats.lock() {
                    *g = s;
                }
            }

            if last_controls.elapsed() >= Duration::from_secs(20) {
                last_controls = Instant::now();
                let c = platform::get_controls_state();
                if let Ok(mut g) = cache.controls.lock() {
                    *g = c;
                }
            }

            // Periodically trim cold standby pages only when completely idle (collapsed and not playing) so playback never hitches.
            if last_trim.elapsed() >= Duration::from_secs(180) {
                last_trim = Instant::now();
                let is_collapsed = trim_hitbox.lock().map(|h| !h.expanded).unwrap_or(true);
                if is_collapsed && !last_media_sig.1 && !platform::is_media_playing() {
                    platform::trim_working_set_tree();
                }
            }

            thread::sleep(Duration::from_millis(250));
        }
    });

    // Adaptive, edge-triggered cursor hit-test loop (plus collapsed mascot gaze tracking).
    let app_cursor = app.clone();
    let stop_cursor = stop.clone();
    thread::spawn(move || {
        let mut prev_inside = false;
        let mut prev_gaze_x = f64::NAN;
        let mut prev_gaze_y = f64::NAN;
        loop {
            if stop_cursor.load(Ordering::Acquire) {
                break;
            }
            let Some(win) = app_cursor.get_webview_window("main") else {
                thread::sleep(Duration::from_millis(120));
                continue;
            };
            if !win.is_visible().unwrap_or(true) {
                thread::sleep(Duration::from_millis(120));
                continue;
            }
            let Some((cx, cy)) = platform::get_cursor_screen_pos() else {
                thread::sleep(Duration::from_millis(100));
                continue;
            };
            let Ok(win_pos) = win.outer_position() else {
                thread::sleep(Duration::from_millis(100));
                continue;
            };
            let scale = win.scale_factor().unwrap_or(1.0);
            let rel_x = (cx - win_pos.x as f64) / scale;
            let rel_y = (cy - win_pos.y as f64) / scale;
            let hb = hitbox.lock().map(|g| g.clone()).unwrap_or(IslandHitbox {
                left: 209.0,
                top: 10.0,
                width: 142.0,
                height: 36.0,
                expanded: false,
            });
            let pad = if hb.expanded { 16.0 } else { 10.0 };
            let inside = rel_x >= hb.left - pad
                && rel_x <= hb.left + hb.width + pad
                && rel_y >= (hb.top - 12.0).max(-2.0)
                && rel_y <= hb.top + hb.height + pad;

            let _ = &pinned_open;
            let want_ignore = !inside;
            let prev_ignore = ignoring_cursor.lock().map(|g| *g).unwrap_or(false);
            if want_ignore != prev_ignore {
                platform::set_overlay_click_through(&win, want_ignore);
                if let Ok(mut g) = ignoring_cursor.lock() {
                    *g = want_ignore;
                }
            }
            if inside != prev_inside {
                prev_inside = inside;
                let _ = app_cursor.emit(
                    "notchtiva://cursor",
                    CursorSnapshot {
                        inside,
                        rel_x,
                        rel_y,
                    },
                );
            }

            if !hb.expanded
                && (prev_gaze_x.is_nan()
                    || (rel_x - prev_gaze_x).abs() > 5.0
                    || (rel_y - prev_gaze_y).abs() > 5.0)
            {
                prev_gaze_x = rel_x;
                prev_gaze_y = rel_y;
                let pill_cx = hb.left + hb.width * 0.5;
                let pill_cy = hb.top + hb.height * 0.5;
                let dx = ((rel_x - pill_cx) / 360.0).clamp(-1.0, 1.0);
                let dy = ((rel_y - pill_cy) / 300.0).clamp(-1.0, 1.0);
                let _ = app_cursor.emit("notchtiva://cursor-gaze", GazeSnapshot { dx, dy });
            }

            if platform::is_glass_exclude_active() && platform::foreground_scene_changed() {
                let _ = app_cursor.emit("notchtiva://backdrop-dirty", ());
            }

            let sleep_ms = if (rel_y >= -20.0 && rel_y < 360.0) || inside || hb.expanded {
                40
            } else {
                105
            };
            thread::sleep(Duration::from_millis(sleep_ms));
        }
    });

    // Clipboard monitor thread runs cleanly off the UI thread.
    let app_clip = app;
    let stop_clip = stop;
    thread::spawn(move || loop {
        if stop_clip.load(Ordering::Acquire) {
            break;
        }
        thread::sleep(Duration::from_millis(900));
        if state_clipboard.poll_once() {
            let _ = app_clip.emit("notchtiva://clipboard-updated", state_clipboard.list());
        }
    });
}

fn build_embedded_app(
    stop: Arc<AtomicBool>,
    ready_tx: mpsc::SyncSender<Result<tauri::AppHandle, String>>,
) -> tauri::Result<tauri::App> {
    tauri::Builder::default()
        .any_thread()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(move |app| {
            let app_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("notchtiva"));
            let _ = std::fs::create_dir_all(&app_dir);

            let crash_log_path = app_dir.join("crash.log");
            std::panic::set_hook(Box::new(move |info| {
                let _ = std::fs::write(&crash_log_path, format!("Notchtiva panic: {info}\n"));
            }));

            let clipboard = ClipboardStore::new(app_dir.clone());
            let stats = StatsMonitor::new();
            let cache = TelemetryCache::new();
            // Seed master volume/mute immediately before WebView mounts so sliders never flash 0%.
            platform::init_background_mta();
            let initial_audio = platform::get_audio_state();
            if let Ok(mut g) = cache.audio.lock() {
                *g = initial_audio.clone();
            }
            if let Ok(mut c) = cache.controls.lock() {
                c.volume = initial_audio.master_volume;
                c.muted = initial_audio.master_muted;
            }
            let shelf = ShelfLanManager::new(app_dir.clone(), stats.clone());
            let hitbox = Arc::new(Mutex::new(IslandHitbox {
                left: 209.0,
                top: 10.0,
                width: 142.0,
                height: 36.0,
                expanded: false,
            }));
            let ignoring_cursor = Arc::new(Mutex::new(false));
            let pinned_open = Arc::new(Mutex::new(false));
            let settings_opened_at_ms = Arc::new(Mutex::new(0u128));

            app.manage(AppState {
                clipboard: clipboard.clone(),
                shelf,
                cache: cache.clone(),
                hitbox: hitbox.clone(),
                app_dir,
                ignoring_cursor: ignoring_cursor.clone(),
                pinned_open: pinned_open.clone(),
                settings_opened_at_ms: settings_opened_at_ms.clone(),
            });

            if let Some(win) = app.get_webview_window("main") {
                position_on_primary_monitor(&win, "center", 0, 56.0);
                platform::prepare_overlay_exstyle(&win);
                let _ = win.show();
                platform::configure_overlay_window(&win);
                platform::set_overlay_click_through(&win, false);
                if let Ok(mut g) = ignoring_cursor.lock() {
                    *g = false;
                }
            }

            let show_item =
                MenuItem::with_id(app, "toggle", "Toggle Notchtiva", true, None::<&str>)?;
            let settings_item =
                MenuItem::with_id(app, "settings", "Open Settings", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit Notchtiva", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &settings_item, &quit_item])?;

            if let Some(icon) = app.default_window_icon().cloned() {
                let _ = TrayIconBuilder::new()
                    .icon(icon)
                    .menu(&menu)
                    .tooltip("Notchtiva")
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            let app = tray.app_handle();
                            if let Some(win) = app.get_webview_window("main") {
                                platform::set_overlay_click_through(&win, false);
                                platform::raise_overlay_topmost(&win);
                            }
                            let _ = app.emit("notchtiva://hotkey", "toggle_island");
                        }
                    })
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "toggle" => {
                            if let Some(win) = app.get_webview_window("main") {
                                platform::set_overlay_click_through(&win, false);
                                platform::raise_overlay_topmost(&win);
                            }
                            let _ = app.emit("notchtiva://hotkey", "toggle_island");
                        }
                        "settings" => {
                            let app_clone = app.clone();
                            let opened = app.state::<AppState>().settings_opened_at_ms.clone();
                            std::thread::spawn(move || {
                                let _ = show_or_create_settings_window(&app_clone, &opened);
                            });
                        }
                        "quit" => {
                            app.exit(0);
                        }
                        _ => {}
                    })
                    .build(app);
            }

            // Dispatch COM/WinRT actions off the hotkey callback to prevent STA deadlocks.
            let handle = app.handle().clone();
            let _ = app.global_shortcut().on_shortcuts(
                [
                    "CmdOrCtrl+Alt+N",
                    "CmdOrCtrl+Alt+M",
                    "CmdOrCtrl+Alt+P",
                    "CmdOrCtrl+Alt+H",
                ],
                move |_app, shortcut, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let key_str = shortcut.into_string().to_uppercase();
                    if key_str.ends_with('M') {
                        let h = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            platform::init_background_mta();
                            if let Ok(muted) = platform::toggle_mic_mute() {
                                let _ = h.emit("notchtiva://mic-toggled", muted);
                            }
                        });
                    } else if key_str.ends_with('P') {
                        let h = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            platform::init_background_mta();
                            let _ = platform::media_action("play_pause", None);
                            let _ = h.emit("notchtiva://hotkey", "play_pause");
                        });
                    } else if key_str.ends_with('H') {
                        let _ = handle.emit("notchtiva://hotkey", "toggle_hide");
                    } else if key_str.ends_with('N') {
                        let _ = handle.emit("notchtiva://hotkey", "toggle_island");
                    }
                },
            );

            start_background_loops(
                app.handle().clone(),
                clipboard,
                stats,
                cache,
                hitbox,
                ignoring_cursor,
                pinned_open,
                stop.clone(),
            );
            // Release cold WebView2/React startup pages shortly after mount without disturbing initial render.
            thread::spawn(|| {
                thread::sleep(Duration::from_secs(4));
                platform::trim_working_set_tree();
            });
            let _ = ready_tx.send(Ok(app.handle().clone()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_media_info,
            control_media,
            get_audio_state,
            set_master_volume,
            toggle_master_mute,
            toggle_mic_mute,
            get_controls_state,
            set_brightness,
            toggle_radio,
            set_keep_awake,
            open_web_window,
            get_system_stats,
            get_clipboard_history,
            toggle_clipboard_pin,
            remove_clipboard_item,
            clear_clipboard_unpinned,
            copy_clipboard_item,
            get_shelf_files,
            add_shelf_files,
            remove_shelf_file,
            clear_shelf_files,
            start_lan_share,
            stop_lan_share,
            get_lan_share_state,
            approve_deck_device,
            disconnect_deck_device,
            get_agents_status,
            trigger_capture,
            pick_color_at_cursor,
            launch_target,
            set_island_hitbox,
            set_pinned_open,
            set_ignore_cursor,
            align_overlay_window,
            set_overlay_placement,
            get_screen_bounds,
            open_settings_window,
            close_settings_window,
            set_glass_mode,
            get_autostart,
            set_autostart,
            capture_backdrop_behind,
            capture_backdrop_behind_bin,
            load_user_config,
            save_user_config,
        ])
        .on_window_event(|window, event| {
            if window.label() == "settings" {
                match event {
                    WindowEvent::Focused(false) => {
                        let state = window.state::<AppState>();
                        let opened_at = state.settings_opened_at_ms.lock().map(|g| *g).unwrap_or(0);
                        if now_ms().saturating_sub(opened_at) > 420 {
                            let _ = window.close();
                        }
                    }
                    WindowEvent::Destroyed => {
                        thread::spawn(|| {
                            thread::sleep(Duration::from_millis(900));
                            platform::trim_working_set_tree();
                        });
                    }
                    _ => {}
                }
            }
        })
        .build(tauri::generate_context!())
}

/// A Notchtiva instance embedded in the PaperPC process on its own Tauri
/// thread/event loop. The PaperPC process (and its tray/egui loop) is not
/// replaced by the embedded application.
pub struct EmbeddedNotchtiva {
    handle: tauri::AppHandle,
    join: Option<thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    single_instance: usize,
}

impl EmbeddedNotchtiva {
    pub fn is_running(&self) -> bool {
        self.join.as_ref().is_some_and(|join| !join.is_finished())
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let running = self.join.as_ref().is_some_and(|join| !join.is_finished());
        if running {
            let _ = self.handle.exit(0);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        if self.single_instance != 0 {
            platform::release_single_instance_handle(self.single_instance);
            self.single_instance = 0;
        }
    }
}

impl Drop for EmbeddedNotchtiva {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts the embedded Notchtiva UI in this process. WebView2 still uses its
/// own browser child processes, but there is no separate notchtiva.exe.
#[cfg(test)]
mod embedded_config_tests {
    #[test]
    fn embedded_config_uses_bundled_frontend_in_debug_builds() {
        let config = include_str!("../tauri.conf.json");
        assert!(
            !config.contains("\"devUrl\""),
            "sem devUrl para o build debug carregar dist/ embutido"
        );
        assert!(config.contains("\"frontendDist\": \"dist\""));
    }
}

pub fn start_embedded() -> Result<EmbeddedNotchtiva, String> {
    let Some(single_instance) = platform::acquire_single_instance_or_wake() else {
        return Err(
            "já existe uma instância Notchtiva em execução (standalone ou outro PaperPC)"
                .to_owned(),
        );
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    let join = thread::Builder::new()
        .name("notchtiva-embedded".to_owned())
        .spawn(move || match build_embedded_app(stop_thread, ready_tx) {
            Ok(app) => {
                let _ = app.run_return(|_app_handle, _event| {});
                // Cleanup happens in run_return's Exit event path; background loops
                // observe the stop flag and leave the event loop cleanup to Tauri.
            }
            Err(error) => {
                // ready_tx is still alive only if build failed before setup.
                // The receiver reports a generic error if setup never sent a ready handle.
                let _ = error;
            }
        })
        .map_err(|error| {
            platform::release_single_instance_handle(single_instance);
            format!("não foi possível iniciar o fio do Notchtiva embutido: {error}")
        })?;

    match ready_rx.recv_timeout(Duration::from_secs(15)) {
        Ok(Ok(handle)) => Ok(EmbeddedNotchtiva {
            handle,
            join: Some(join),
            stop,
            single_instance,
        }),
        Ok(Err(error)) => {
            platform::release_single_instance_handle(single_instance);
            let _ = join.join();
            Err(error)
        }
        Err(error) => {
            platform::release_single_instance_handle(single_instance);
            let _ = join.join();
            Err(format!("Notchtiva embutido não ficou pronto: {error}"))
        }
    }
}
