use crate::types::{AudioState, BackdropFrame, ControlsState, MediaInfo};
use tauri::WebviewWindow;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
mod linux;

pub fn os_label() -> String {
    #[cfg(target_os = "windows")]
    {
        "Windows 11/10".to_string()
    }
    #[cfg(target_os = "linux")]
    {
        "Linux".to_string()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        std::env::consts::OS.to_string()
    }
}

pub fn display_server() -> String {
    #[cfg(target_os = "windows")]
    {
        "Win32 / DWM".to_string()
    }
    #[cfg(target_os = "linux")]
    {
        linux::display_server()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        "Native".to_string()
    }
}

pub fn prepare_overlay_exstyle(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows::prepare_overlay_exstyle(window);

    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

pub fn prepare_tool_exstyle(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows::prepare_tool_exstyle(window);

    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

pub fn configure_overlay_window(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows::configure_overlay_window(window);

    #[cfg(target_os = "linux")]
    linux::configure_overlay_window(window);
}

pub fn configure_tool_window(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows::configure_tool_window(window);

    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

pub fn set_overlay_click_through(window: &WebviewWindow, click_through: bool) {
    #[cfg(target_os = "windows")]
    windows::set_overlay_click_through(window, click_through);

    #[cfg(not(target_os = "windows"))]
    let _ = window.set_ignore_cursor_events(click_through);
}

pub fn sync_linux_input_region(
    window: &WebviewWindow,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
) {
    #[cfg(target_os = "linux")]
    linux::sync_x11_input_region(window, left, top, width, height);

    #[cfg(not(target_os = "linux"))]
    let _ = (window, left, top, width, height);
}

pub fn get_cursor_screen_pos() -> Option<(f64, f64)> {
    #[cfg(target_os = "windows")]
    {
        windows::get_cursor_screen_pos()
    }
    #[cfg(target_os = "linux")]
    {
        linux::get_cursor_screen_pos()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

pub fn query_media() -> MediaInfo {
    #[cfg(target_os = "windows")]
    {
        windows::query_media()
    }
    #[cfg(target_os = "linux")]
    {
        linux::query_media()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        MediaInfo::default()
    }
}

pub fn take_smtc_dirty() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::take_smtc_dirty()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn is_media_playing() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::is_media_playing()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn media_action(action: &str, seek_sec: Option<f64>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::media_action(action, seek_sec)
    }
    #[cfg(target_os = "linux")]
    {
        linux::media_action(action, seek_sec)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (action, seek_sec);
        Err("Media integration is unsupported on this OS".into())
    }
}

pub fn get_audio_state() -> AudioState {
    #[cfg(target_os = "windows")]
    {
        windows::get_audio_state()
    }
    #[cfg(target_os = "linux")]
    {
        linux::get_audio_state()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        AudioState::default()
    }
}

pub fn set_master_volume(level: f32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::set_master_volume(level)
    }
    #[cfg(target_os = "linux")]
    {
        linux::set_master_volume(level)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = level;
        Err("Unsupported OS".into())
    }
}

pub fn toggle_master_mute() -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        windows::toggle_master_mute()
    }
    #[cfg(target_os = "linux")]
    {
        linux::toggle_master_mute()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Unsupported OS".into())
    }
}

pub fn toggle_mic_mute() -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        windows::toggle_mic_mute()
    }
    #[cfg(target_os = "linux")]
    {
        linux::toggle_mic_mute()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Unsupported OS".into())
    }
}

pub fn get_controls_state() -> ControlsState {
    #[cfg(target_os = "windows")]
    {
        windows::get_controls_state()
    }
    #[cfg(target_os = "linux")]
    {
        linux::get_controls_state()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        ControlsState::default()
    }
}

pub fn set_brightness(percent: u8) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::set_brightness(percent)
    }
    #[cfg(target_os = "linux")]
    {
        linux::set_brightness(percent)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = percent;
        Err("Brightness control unavailable".into())
    }
}

pub fn toggle_radio(kind: &str) -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    {
        linux::toggle_radio(kind)
    }
    #[cfg(target_os = "windows")]
    {
        windows::open_quick_settings_or_radio(kind)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = kind;
        Err("Unsupported OS".into())
    }
}

pub fn set_keep_awake(enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        windows::set_keep_awake(enabled)
    }
    #[cfg(target_os = "linux")]
    {
        linux::set_keep_awake(enabled)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = enabled;
        Err("Unsupported OS".into())
    }
}

pub fn battery_status() -> (Option<u8>, Option<bool>) {
    #[cfg(target_os = "windows")]
    {
        windows::battery_status()
    }
    #[cfg(target_os = "linux")]
    {
        linux::battery_status()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        (None, None)
    }
}

pub fn trigger_capture(mode: &str) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        windows::trigger_capture(mode)
    }
    #[cfg(target_os = "linux")]
    {
        linux::trigger_capture(mode)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = mode;
        Err("Capture unsupported on this OS".into())
    }
}

pub fn pick_color_at_cursor() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        windows::pick_color_at_cursor()
    }
    #[cfg(target_os = "linux")]
    {
        linux::pick_color_at_cursor()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Color picker unsupported on this OS".into())
    }
}

pub fn configure_nobar_window(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows::configure_nobar_window(window);
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

pub fn force_hide_window(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows::force_hide_window(window);
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

pub fn launch_target(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::launch_target(target)
    }
    #[cfg(target_os = "linux")]
    {
        linux::launch_target(target)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = target;
        Err("Launch unsupported".into())
    }
}

pub fn reveal_path(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::reveal_path(path)
    }
    #[cfg(target_os = "linux")]
    {
        linux::reveal_path(path)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = path;
        Err("Abrir localização não é suportado neste sistema.".into())
    }
}

pub fn trash_paths(paths: &[String]) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::trash_paths(paths)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = paths;
        Err("Lixeira só suportada no Windows".into())
    }
}

pub fn empty_recycle_bin() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::empty_recycle_bin()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Lixeira só suportada no Windows".into())
    }
}

pub fn open_last_screenshot() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        windows::open_last_screenshot()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Capturas só suportadas no Windows".into())
    }
}

pub fn foreground_is_fullscreen() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::foreground_is_fullscreen()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn init_background_mta() {
    #[cfg(target_os = "windows")]
    windows::init_background_mta();
}

pub fn acquire_single_instance_or_wake() -> Option<usize> {
    #[cfg(target_os = "windows")]
    {
        windows::acquire_single_instance_or_wake()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Some(0)
    }
}

pub fn release_single_instance_handle(raw_handle: usize) {
    #[cfg(target_os = "windows")]
    {
        windows::release_single_instance_handle(raw_handle);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = raw_handle;
    }
}

pub fn raise_window_topmost(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows::raise_window_topmost(window);
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

pub fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::is_autostart_enabled()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        windows::set_autostart_enabled(enabled)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enabled;
        Err("Autostart management is currently supported on Windows".into())
    }
}

pub fn set_glass_exclude_capture(window: &WebviewWindow, exclude: bool) -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::set_glass_exclude_capture(window, exclude)
    }
    #[cfg(target_os = "linux")]
    {
        linux::set_glass_exclude_capture(window, exclude)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (window, exclude);
        false
    }
}

pub fn capture_backdrop_behind(
    window: &WebviewWindow,
    rel_x: i32,
    rel_y: i32,
    width: i32,
    height: i32,
) -> BackdropFrame {
    #[cfg(target_os = "windows")]
    {
        windows::capture_backdrop_behind(window, rel_x, rel_y, width, height)
    }
    #[cfg(target_os = "linux")]
    {
        linux::capture_backdrop_behind(window, rel_x, rel_y, width, height)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (window, rel_x, rel_y, width, height);
        BackdropFrame::default()
    }
}

pub fn capture_backdrop_behind_bin(
    window: &WebviewWindow,
    rel_x: i32,
    rel_y: i32,
    width: i32,
    height: i32,
    force: bool,
) -> Vec<u8> {
    #[cfg(target_os = "windows")]
    {
        windows::capture_backdrop_behind_bin(window, rel_x, rel_y, width, height, force)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, rel_x, rel_y, width, height, force);
        vec![0u8; 16]
    }
}

pub fn foreground_scene_changed() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::foreground_scene_changed()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn is_glass_exclude_active() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::is_glass_exclude_active()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn trim_working_set_tree() {
    #[cfg(target_os = "windows")]
    windows::trim_working_set_tree();
}
