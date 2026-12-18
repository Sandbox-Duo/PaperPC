use crate::types::{AudioState, BackdropFrame, ControlsCapabilities, ControlsState, MediaInfo};
use base64::Engine;
use std::collections::HashMap;
use std::io::Cursor;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use sysinfo::{Pid, System};
use tauri::WebviewWindow;
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT,
    RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmEnableBlurBehindWindow, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE, DWM_BB_BLURREGION,
    DWM_BB_ENABLE, DWM_BLURBEHIND,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, CreateRectRgn, DeleteDC, DeleteObject, GetDC,
    GetDIBits, GetMonitorInfoW, GetPixel, MonitorFromPoint, MonitorFromWindow, ReleaseDC,
    SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HALFTONE, HDC, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, SRCCOPY,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, waveOutGetNumDevs, waveOutGetVolume, waveOutSetVolume,
    AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    MMDeviceEnumerator,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED,
    ES_SYSTEM_REQUIRED, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcess, SetEvent, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SHEmptyRecycleBinW, SHFileOperationW, SetWindowSubclass,
    ShellExecuteW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsIconic,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE,
    HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_NCACTIVATE,
    WM_NCCALCSIZE, WM_NCDESTROY, WM_NCPAINT, WS_BORDER, WS_CAPTION, WS_CLIPSIBLINGS, WS_DLGFRAME,
    WS_EX_APPWINDOW, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
    WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

struct GdiBackdropCache {
    mem_dc: usize,
    bmp: usize,
    width: i32,
    height: i32,
    raw_buf: Vec<u8>,
    last_hash: u64,
}

static GLASS_EXCLUDE_ACTIVE: AtomicBool = AtomicBool::new(false);
static WDA_EXCLUDE_SUPPORTED: AtomicBool = AtomicBool::new(false);
static ARTWORK_CACHE: OnceLock<Mutex<(String, Option<String>)>> = OnceLock::new();
static AUDIO_PROC_SYS: OnceLock<Mutex<(System, HashMap<u32, String>)>> = OnceLock::new();
static BACKDROP_CACHE: OnceLock<Mutex<GdiBackdropCache>> = OnceLock::new();
static FOREGROUND_SNAPSHOT: OnceLock<Mutex<(isize, i32, i32, i32, i32, bool)>> = OnceLock::new();
static SMTC_SESSION_DIRTY: AtomicBool = AtomicBool::new(true);
static SMTC_PROPS_DIRTY: AtomicBool = AtomicBool::new(true);
static SMTC_STATE_DIRTY: AtomicBool = AtomicBool::new(true);
static SMTC_LAST_IS_PLAYING: AtomicBool = AtomicBool::new(false);

struct SmtcTracker {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    mgr_current_token: Option<EventRegistrationToken>,
    mgr_sessions_token: Option<EventRegistrationToken>,
    session: Option<GlobalSystemMediaTransportControlsSession>,
    session_ptr: usize,
    session_aumid: String,
    props_token: Option<EventRegistrationToken>,
    play_token: Option<EventRegistrationToken>,
    time_token: Option<EventRegistrationToken>,
    cached: MediaInfo,
    last_session_check: Instant,
    last_props_at: Instant,
}

impl Default for SmtcTracker {
    fn default() -> Self {
        let past = Instant::now() - Duration::from_secs(60);
        Self {
            manager: None,
            mgr_current_token: None,
            mgr_sessions_token: None,
            session: None,
            session_ptr: 0,
            session_aumid: String::new(),
            props_token: None,
            play_token: None,
            time_token: None,
            cached: MediaInfo::default(),
            last_session_check: past,
            last_props_at: past,
        }
    }
}

static SMTC_TRACKER: OnceLock<Mutex<SmtcTracker>> = OnceLock::new();

pub fn take_smtc_dirty() -> bool {
    SMTC_SESSION_DIRTY.load(Ordering::Acquire)
        || SMTC_PROPS_DIRTY.load(Ordering::Acquire)
        || SMTC_STATE_DIRTY.load(Ordering::Acquire)
}

pub fn is_media_playing() -> bool {
    SMTC_LAST_IS_PLAYING.load(Ordering::Relaxed)
}

fn mark_smtc_all_dirty() {
    SMTC_SESSION_DIRTY.store(true, Ordering::Release);
    SMTC_PROPS_DIRTY.store(true, Ordering::Release);
    SMTC_STATE_DIRTY.store(true, Ordering::Release);
}

fn detach_session(tracker: &mut SmtcTracker) {
    if let Some(sess) = tracker.session.take() {
        if let Some(t) = tracker.props_token.take() {
            let _ = sess.RemoveMediaPropertiesChanged(t);
        }
        if let Some(t) = tracker.play_token.take() {
            let _ = sess.RemovePlaybackInfoChanged(t);
        }
        if let Some(t) = tracker.time_token.take() {
            let _ = sess.RemoveTimelinePropertiesChanged(t);
        }
    } else {
        tracker.props_token = None;
        tracker.play_token = None;
        tracker.time_token = None;
    }
    tracker.session_ptr = 0;
    tracker.session_aumid.clear();
}

fn reset_manager(tracker: &mut SmtcTracker) {
    detach_session(tracker);
    if let Some(mgr) = tracker.manager.take() {
        if let Some(t) = tracker.mgr_current_token.take() {
            let _ = mgr.RemoveCurrentSessionChanged(t);
        }
        if let Some(t) = tracker.mgr_sessions_token.take() {
            let _ = mgr.RemoveSessionsChanged(t);
        }
    } else {
        tracker.mgr_current_token = None;
        tracker.mgr_sessions_token = None;
    }
}

pub fn init_background_mta() {
    ensure_com();
}

/// Acquires the per-user single-instance wake event.
/// Returns `Some(raw_handle)` if this process is the primary instance, or `None` if an existing
/// instance was signaled to wake up and expand.
pub fn acquire_single_instance_or_wake() -> Option<usize> {
    unsafe {
        let Ok(handle) = CreateEventW(None, false, false, w!("Local\\NotchtivaWakeIslandEvent"))
        else {
            return Some(0);
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = SetEvent(handle);
            let _ = CloseHandle(handle);
            return None;
        }
        Some(handle.0 as usize)
    }
}

pub fn release_single_instance_handle(raw_handle: usize) {
    if raw_handle != 0 {
        let handle = HANDLE(raw_handle as *mut std::ffi::c_void);
        unsafe {
            let _ = CloseHandle(handle);
        }
    }
}

pub fn raise_window_topmost(window: &WebviewWindow) {
    let Ok(raw_hwnd) = window.hwnd() else {
        return;
    };
    let hwnd_val = raw_hwnd.0 as usize;
    let _ = window.run_on_main_thread(move || {
        let hwnd = HWND(hwnd_val as *mut std::ffi::c_void);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    });
}

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Notchtiva";

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let sub = HSTRING::from(RUN_SUBKEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, &sub, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let val_name = HSTRING::from(RUN_VALUE);
        let mut cb_data: u32 = 0;
        let exists = RegQueryValueExW(hkey, &val_name, None, None, None, Some(&mut cb_data))
            .is_ok()
            && cb_data > 2;
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    unsafe {
        let mut hkey = HKEY::default();
        let sub = HSTRING::from(RUN_SUBKEY);
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &sub,
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("Failed to open Windows Run key: {e}"))?;

        let val_name = HSTRING::from(RUN_VALUE);
        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\"", exe.display());
            let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            let res = RegSetValueExW(hkey, &val_name, 0, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);
            res.ok()
                .map_err(|e| format!("Failed to register Startup entry: {e}"))?;
            Ok(true)
        } else {
            let _ = RegDeleteValueW(hkey, &val_name);
            let _ = RegCloseKey(hkey);
            Ok(false)
        }
    }
}

pub fn set_glass_exclude_capture(window: &WebviewWindow, exclude: bool) -> bool {
    let was = GLASS_EXCLUDE_ACTIVE.load(Ordering::Relaxed);
    if was == exclude {
        return if exclude {
            WDA_EXCLUDE_SUPPORTED.load(Ordering::Relaxed)
        } else {
            true
        };
    }
    let Ok(raw_hwnd) = window.hwnd() else {
        return false;
    };
    let hwnd_val = raw_hwnd.0 as usize;
    let (tx, rx) = std::sync::mpsc::channel();
    let dispatch = window.run_on_main_thread(move || {
        let hwnd = HWND(hwnd_val as *mut std::ffi::c_void);
        let affinity = if exclude {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        let ok = unsafe { SetWindowDisplayAffinity(hwnd, affinity).is_ok() };
        let _ = tx.send(ok);
    });
    let ok = if dispatch.is_ok() {
        rx.recv_timeout(std::time::Duration::from_millis(200))
            .unwrap_or(false)
    } else {
        false
    };
    if exclude {
        WDA_EXCLUDE_SUPPORTED.store(ok, Ordering::Relaxed);
        GLASS_EXCLUDE_ACTIVE.store(ok, Ordering::Relaxed);
        ok
    } else {
        GLASS_EXCLUDE_ACTIVE.store(false, Ordering::Relaxed);
        ok
    }
}

pub fn is_glass_exclude_active() -> bool {
    GLASS_EXCLUDE_ACTIVE.load(Ordering::Relaxed) && WDA_EXCLUDE_SUPPORTED.load(Ordering::Relaxed)
}

pub fn foreground_scene_changed() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        let hwnd_key = fg.0 as isize;
        let mut rect = RECT::default();
        if !fg.is_invalid() {
            let _ = GetWindowRect(fg, &mut rect);
        }
        let iconic = !fg.is_invalid() && IsIconic(fg).as_bool();
        let snap = (
            hwnd_key,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            iconic,
        );
        let lock = FOREGROUND_SNAPSHOT.get_or_init(|| Mutex::new((0, 0, 0, 0, 0, false)));
        if let Ok(mut guard) = lock.lock() {
            if *guard != snap {
                *guard = snap;
                return true;
            }
        }
        false
    }
}

fn capture_backdrop_raw(
    window: &WebviewWindow,
    rel_x: i32,
    rel_y: i32,
    width: i32,
    height: i32,
    force: bool,
) -> Option<(u32, u32, f32, bool, Vec<u8>)> {
    if !is_glass_exclude_active() {
        return None;
    }
    let Ok(win_pos) = window.outer_position() else {
        return None;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let src_x = win_pos.x + ((rel_x as f64) * scale).round() as i32;
    let src_y = win_pos.y + ((rel_y as f64) * scale).round() as i32;
    let src_w = ((width as f64) * scale).round().max(16.0) as i32;
    let src_h = ((height as f64) * scale).round().max(16.0) as i32;

    // Capture proportional half-resolution texture (274px wide; ~36px tall when collapsed, 152px when expanded).
    let dst_w: i32 = 274;
    let dst_h: i32 = (((height.max(16) as f64) / (width.max(16) as f64)) * (dst_w as f64))
        .round()
        .clamp(32.0, 152.0) as i32;
    let byte_len = (dst_w * dst_h * 4) as usize;

    let cache_lock = BACKDROP_CACHE.get_or_init(|| {
        Mutex::new(GdiBackdropCache {
            mem_dc: 0,
            bmp: 0,
            width: 0,
            height: 0,
            raw_buf: Vec::new(),
            last_hash: 0,
        })
    });
    let Ok(mut cache) = cache_lock.lock() else {
        return None;
    };

    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return None;
        }
        if cache.mem_dc == 0 || cache.bmp == 0 || cache.width != dst_w || cache.height != dst_h {
            if cache.bmp != 0 {
                let _ = DeleteObject(HGDIOBJ(cache.bmp as *mut std::ffi::c_void));
                cache.bmp = 0;
            }
            if cache.mem_dc != 0 {
                let _ = DeleteDC(HDC(cache.mem_dc as *mut std::ffi::c_void));
                cache.mem_dc = 0;
            }
            let new_dc = CreateCompatibleDC(screen_dc);
            if new_dc.is_invalid() {
                ReleaseDC(None, screen_dc);
                return None;
            }
            let new_bmp = CreateCompatibleBitmap(screen_dc, dst_w, dst_h);
            if new_bmp.is_invalid() {
                let _ = DeleteDC(new_dc);
                ReleaseDC(None, screen_dc);
                return None;
            }
            let _ = SelectObject(new_dc, new_bmp);
            let _ = SetStretchBltMode(new_dc, HALFTONE);
            cache.mem_dc = new_dc.0 as usize;
            cache.bmp = new_bmp.0 as usize;
            cache.width = dst_w;
            cache.height = dst_h;
            cache.last_hash = 0;
            cache.raw_buf.resize(byte_len, 0);
        }

        let mem_dc = HDC(cache.mem_dc as *mut std::ffi::c_void);
        let bmp = windows::Win32::Graphics::Gdi::HBITMAP(cache.bmp as *mut std::ffi::c_void);
        let blt_ok = StretchBlt(
            mem_dc, 0, 0, dst_w, dst_h, screen_dc, src_x, src_y, src_w, src_h, SRCCOPY,
        )
        .as_bool();
        ReleaseDC(None, screen_dc);

        if !blt_ok {
            return None;
        }

        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = dst_w;
        bi.bmiHeader.biHeight = -dst_h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;

        let lines = GetDIBits(
            mem_dc,
            bmp,
            0,
            dst_h as u32,
            Some(cache.raw_buf.as_mut_ptr() as *mut std::ffi::c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        if lines <= 0 {
            return None;
        }

        // Fast 4-pixel-stride fingerprint + luma check before converting the entire buffer.
        let mut hash: u64 = 0xcbf29ce484222325;
        let mut luma_sum: f64 = 0.0;
        let mut samples: usize = 0;
        for px in cache.raw_buf.chunks_exact(16) {
            let b = px[0];
            let g = px[1];
            let r = px[2];
            luma_sum += (0.2126 * (r as f64) + 0.7152 * (g as f64) + 0.0722 * (b as f64)) / 255.0;
            samples += 1;
            hash ^= ((r as u64) << 16) | ((g as u64) << 8) | (b as u64);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        if hash == 0 {
            hash = 1;
        }
        let avg_luma = (luma_sum / samples.max(1) as f64) as f32;
        if !force && hash == cache.last_hash {
            return Some((dst_w as u32, dst_h as u32, avg_luma, false, Vec::new()));
        }
        cache.last_hash = hash;

        // Convert BGRA -> RGBA in place in raw_buf (re-overwritten on next GetDIBits call) to avoid extra clones.
        for px in cache.raw_buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        Some((
            dst_w as u32,
            dst_h as u32,
            avg_luma,
            true,
            cache.raw_buf.clone(),
        ))
    }
}

/// Binary IPC payload: 16-byte header [flags: u32, width: u32, height: u32, avg_luma: f32] + RGBA bytes.
pub fn capture_backdrop_behind_bin(
    window: &WebviewWindow,
    rel_x: i32,
    rel_y: i32,
    width: i32,
    height: i32,
    force: bool,
) -> Vec<u8> {
    match capture_backdrop_raw(window, rel_x, rel_y, width, height, force) {
        Some((w, h, avg_luma, changed, mut rgba)) => {
            let flags: u32 = 1 | if changed { 2 } else { 0 };
            let mut out = Vec::with_capacity(16 + rgba.len());
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&(if changed { w } else { 0 }).to_le_bytes());
            out.extend_from_slice(&(if changed { h } else { 0 }).to_le_bytes());
            out.extend_from_slice(&avg_luma.to_le_bytes());
            if changed {
                out.append(&mut rgba);
            }
            out
        }
        None => vec![0u8; 16],
    }
}

pub fn capture_backdrop_behind(
    window: &WebviewWindow,
    rel_x: i32,
    rel_y: i32,
    width: i32,
    height: i32,
) -> BackdropFrame {
    match capture_backdrop_raw(window, rel_x, rel_y, width, height, true) {
        Some((w, h, avg_luma, _, rgba)) => BackdropFrame {
            supported: true,
            width: w,
            height: h,
            avg_luma,
            rgba_base64: base64::engine::general_purpose::STANDARD.encode(&rgba),
            hash: 1,
        },
        None => BackdropFrame::default(),
    }
}

thread_local! {
    static COM_INITIALIZED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn ensure_com() {
    COM_INITIALIZED.with(|initialized| {
        if !initialized.get() {
            let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if result.is_ok() {
                initialized.set(true);
            }
        }
    });
}

const FRAMELESS_SUBCLASS_ID: usize = 0x4154_4F4C;

unsafe extern "system" fn frameless_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    _dw_ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => return LRESULT(0),
        WM_NCPAINT => return LRESULT(0),
        // Pass lParam = -1 per Win32 docs so tao updates WindowEvent::Focused without DefWindowProcW painting classic caption chrome.
        WM_NCACTIVATE => return DefSubclassProc(hwnd, msg, wparam, LPARAM(-1)),
        WM_NCDESTROY => {
            let _ =
                RemoveWindowSubclass(hwnd, Some(frameless_subclass_proc), FRAMELESS_SUBCLASS_ID);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

unsafe fn set_dwm_i32(hwnd: HWND, attr: i32, val: i32) {
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWINDOWATTRIBUTE(attr),
        (&val as *const i32).cast(),
        std::mem::size_of::<i32>() as u32,
    );
}

fn apply_transparent_popup_chrome(window: &WebviewWindow, no_activate: bool, apply_pos: bool) {
    if let Ok(raw_hwnd) = window.hwnd() {
        let hwnd = HWND(raw_hwnd.0 as *mut std::ffi::c_void);
        unsafe {
            let _ = SetWindowSubclass(
                hwnd,
                Some(frameless_subclass_proc),
                FRAMELESS_SUBCLASS_ID,
                0,
            );

            // Strip WS_CAPTION / app-frame bits so Windows and third-party shells treat this strictly as a borderless tool popup.
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let strip_style = (WS_CAPTION.0
                | WS_THICKFRAME.0
                | WS_MINIMIZEBOX.0
                | WS_MAXIMIZEBOX.0
                | WS_SYSMENU.0
                | WS_BORDER.0
                | WS_DLGFRAME.0) as isize;
            let next_style = (style & !strip_style) | (WS_POPUP.0 | WS_CLIPSIBLINGS.0) as isize;
            SetWindowLongPtrW(hwnd, GWL_STYLE, next_style);

            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let strip_ex = (WS_EX_APPWINDOW.0
                | WS_EX_WINDOWEDGE.0
                | WS_EX_CLIENTEDGE.0
                | WS_EX_DLGMODALFRAME.0) as isize;
            let add_ex =
                (WS_EX_TOOLWINDOW.0 | if no_activate { WS_EX_NOACTIVATE.0 } else { 0 }) as isize;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex & !strip_ex) | add_ex);

            set_dwm_i32(hwnd, 11, 1); // DWMWA_DISALLOW_PEEK
            set_dwm_i32(hwnd, 12, 1); // DWMWA_EXCLUDED_FROM_PEEK

            // Re-assert tao's empty-region DwmEnableBlurBehindWindow(TRUE) so alpha transparency stays intact after frame change.
            let region = CreateRectRgn(0, 0, -1, -1);
            let bb = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: BOOL(1),
                hRgnBlur: region,
                fTransitionOnMaximized: BOOL(0),
            };
            let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
            if !region.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(region.0));
            }

            if apply_pos {
                if no_activate {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
            }
        }
    }
}

pub fn set_window_cloaked(window: &WebviewWindow, cloaked: bool) {
    if let Ok(raw_hwnd) = window.hwnd() {
        let hwnd = HWND(raw_hwnd.0 as *mut std::ffi::c_void);
        unsafe {
            set_dwm_i32(hwnd, 13, if cloaked { 1 } else { 0 }); // DWMWA_CLOAK
        }
    }
}

pub fn prepare_overlay_exstyle(window: &WebviewWindow) {
    set_window_cloaked(window, true);
    apply_transparent_popup_chrome(window, true, false);
}

pub fn prepare_tool_exstyle(window: &WebviewWindow) {
    set_window_cloaked(window, true);
    apply_transparent_popup_chrome(window, false, false);
}

pub fn configure_overlay_window(window: &WebviewWindow) {
    apply_transparent_popup_chrome(window, true, true);
    set_window_cloaked(window, false);
}

pub fn configure_tool_window(window: &WebviewWindow) {
    apply_transparent_popup_chrome(window, false, true);
    set_window_cloaked(window, false);
}

pub fn configure_nobar_window(window: &WebviewWindow) {
    apply_transparent_popup_chrome(window, false, false);
    set_window_cloaked(window, false);
}

/// Hide a window directly. `configure_overlay_window` shows the HWND with raw
/// ShowWindow while Tauri still believes the window is hidden, so Tauri's own
/// `hide()` can be a no-op until a later `show()` updates its cached state.
pub fn force_hide_window(window: &WebviewWindow) {
    if let Ok(raw_hwnd) = window.hwnd() {
        let hwnd = HWND(raw_hwnd.0 as *mut std::ffi::c_void);
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Toggle click-through directly on GWL_EXSTYLE without calling tao::set_ignore_cursor_events,
/// because tao's apply_diff overwrites GWL_STYLE/GWL_EXSTYLE and strips WS_EX_TOOLWINDOW & re-adds WS_CAPTION.
pub fn set_overlay_click_through(window: &WebviewWindow, click_through: bool) {
    if let Ok(raw_hwnd) = window.hwnd() {
        let hwnd = HWND(raw_hwnd.0 as *mut std::ffi::c_void);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let strip = (WS_EX_APPWINDOW.0 | WS_EX_WINDOWEDGE.0) as isize;
            let keep = WS_EX_TOOLWINDOW.0 as isize;
            let hit_bits = (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize;
            // Click-through while the cursor is outside the island. When the
            // pointer enters the interactive surface, drop WS_EX_NOACTIVATE so
            // a click can activate the WebView2 and keyboard input reaches
            // text fields (otherwise typing is silently discarded).
            let next = if click_through {
                (ex & !strip) | keep | hit_bits | WS_EX_NOACTIVATE.0 as isize
            } else {
                ((ex & !strip) | keep) & !hit_bits & !(WS_EX_NOACTIVATE.0 as isize)
            };
            if next != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            }
        }
    }
}

pub fn get_cursor_screen_pos() -> Option<(f64, f64)> {
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            Some((pt.x as f64, pt.y as f64))
        } else {
            None
        }
    }
}

pub fn query_media() -> MediaInfo {
    ensure_com();
    let lock = SMTC_TRACKER.get_or_init(|| Mutex::new(SmtcTracker::default()));
    let Ok(mut tracker) = lock.lock() else {
        return MediaInfo::default();
    };

    if tracker.manager.is_none() {
        let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
            SMTC_LAST_IS_PLAYING.store(false, Ordering::Relaxed);
            return MediaInfo::default();
        };
        let Ok(manager) = op.get() else {
            SMTC_LAST_IS_PLAYING.store(false, Ordering::Relaxed);
            return MediaInfo::default();
        };
        tracker.mgr_current_token = manager
            .CurrentSessionChanged(&TypedEventHandler::new(|_, _| {
                mark_smtc_all_dirty();
                Ok(())
            }))
            .ok();
        tracker.mgr_sessions_token = manager
            .SessionsChanged(&TypedEventHandler::new(|_, _| {
                mark_smtc_all_dirty();
                Ok(())
            }))
            .ok();
        tracker.manager = Some(manager);
        SMTC_SESSION_DIRTY.store(true, Ordering::Release);
    }

    let check_session = SMTC_SESSION_DIRTY.swap(false, Ordering::AcqRel)
        || tracker.session.is_none()
        || tracker.last_session_check.elapsed() >= Duration::from_secs(4);

    if check_session {
        tracker.last_session_check = Instant::now();
        let mgr_ref = tracker.manager.as_ref().unwrap();
        match mgr_ref.GetCurrentSession() {
            Ok(cur) => {
                let ptr = cur.as_raw() as usize;
                let aumid = cur
                    .SourceAppUserModelId()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                if tracker.session_ptr != ptr || tracker.session_aumid != aumid {
                    detach_session(&mut tracker);
                    tracker.props_token = cur
                        .MediaPropertiesChanged(&TypedEventHandler::new(|_, _| {
                            SMTC_PROPS_DIRTY.store(true, Ordering::Release);
                            Ok(())
                        }))
                        .ok();
                    tracker.play_token = cur
                        .PlaybackInfoChanged(&TypedEventHandler::new(|_, _| {
                            SMTC_STATE_DIRTY.store(true, Ordering::Release);
                            Ok(())
                        }))
                        .ok();
                    tracker.time_token = cur
                        .TimelinePropertiesChanged(&TypedEventHandler::new(|_, _| {
                            SMTC_STATE_DIRTY.store(true, Ordering::Release);
                            Ok(())
                        }))
                        .ok();
                    tracker.session_ptr = ptr;
                    tracker.session_aumid = aumid.clone();
                    tracker.session = Some(cur);
                    tracker.cached = MediaInfo {
                        app_name: friendly_app_name(&aumid),
                        source: "Windows SMTC".to_string(),
                        ..MediaInfo::default()
                    };
                    SMTC_PROPS_DIRTY.store(true, Ordering::Release);
                    SMTC_STATE_DIRTY.store(true, Ordering::Release);
                }
            }
            Err(e) => {
                let code = e.code().0 as u32;
                if code != 0 && code >= 0x8007_0600 {
                    reset_manager(&mut tracker);
                } else {
                    detach_session(&mut tracker);
                }
                tracker.cached = MediaInfo::default();
                SMTC_LAST_IS_PLAYING.store(false, Ordering::Relaxed);
                return MediaInfo::default();
            }
        }
    }

    let Some(session) = tracker.session.clone() else {
        SMTC_LAST_IS_PLAYING.store(false, Ordering::Relaxed);
        return MediaInfo::default();
    };

    // Only call cross-process TryGetMediaPropertiesAsync when SMTC notifies a metadata change (or rare 20s safety sweep).
    let need_props = SMTC_PROPS_DIRTY.swap(false, Ordering::AcqRel)
        || tracker.last_props_at.elapsed() >= Duration::from_secs(20);

    if need_props {
        tracker.last_props_at = Instant::now();
        if let Ok(prop_op) = session.TryGetMediaPropertiesAsync() {
            if let Ok(props) = prop_op.get() {
                let title = props
                    .Title()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                let artist = props
                    .Artist()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                let album = props
                    .AlbumTitle()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                let cache_key = format!("{}|{title}|{artist}|{album}", tracker.session_aumid);
                let cache = ARTWORK_CACHE.get_or_init(|| Mutex::new((String::new(), None)));
                let thumb = if let Ok(guard) = cache.lock() {
                    if guard.0 == cache_key {
                        guard.1.clone()
                    } else {
                        drop(guard);
                        let fresh = read_thumbnail_data_url(&props);
                        if let Ok(mut wguard) = cache.lock() {
                            *wguard = (cache_key.clone(), fresh.clone());
                        }
                        fresh
                    }
                } else {
                    None
                };

                tracker.cached.has_session = !title.is_empty() || !artist.is_empty();
                tracker.cached.app_name = friendly_app_name(&tracker.session_aumid);
                tracker.cached.title = title;
                tracker.cached.artist = artist;
                tracker.cached.album = album;
                tracker.cached.artwork_key = if thumb.is_some() {
                    cache_key
                } else {
                    String::new()
                };
                tracker.cached.artwork_data_url = thumb;
                tracker.cached.source = "Windows SMTC".to_string();
            }
        }
    }

    SMTC_STATE_DIRTY.store(false, Ordering::Release);
    let playback_info = session.GetPlaybackInfo().ok();
    let is_playing = playback_info
        .as_ref()
        .and_then(|info| info.PlaybackStatus().ok())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);
    let can_seek = playback_info
        .as_ref()
        .and_then(|info| info.Controls().ok())
        .and_then(|ctrl| ctrl.IsPlaybackPositionEnabled().ok())
        .unwrap_or(false);

    let (position_sec, duration_sec) = session
        .GetTimelineProperties()
        .map(|tl| {
            let mut pos = tl
                .Position()
                .map(|d| d.Duration as f64 / 10_000_000.0)
                .unwrap_or(0.0);
            let end = tl
                .EndTime()
                .map(|d| d.Duration as f64 / 10_000_000.0)
                .unwrap_or(0.0);
            if is_playing {
                if let Ok(last_dt) = tl.LastUpdatedTime() {
                    const WINDOWS_TO_UNIX_EPOCH_100NS: i64 = 116_444_736_000_000_000;
                    if let Ok(dur) =
                        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    {
                        let now_win_100ns =
                            (dur.as_nanos() / 100) as i64 + WINDOWS_TO_UNIX_EPOCH_100NS;
                        let last_100ns = last_dt.UniversalTime;
                        if last_100ns > 0 && now_win_100ns >= last_100ns {
                            let elapsed = (now_win_100ns - last_100ns) as f64 / 10_000_000.0;
                            if elapsed >= 0.0 && elapsed < 10_800.0 {
                                pos += elapsed;
                            }
                        }
                    }
                }
            }
            let clamped = if end > 0.0 { pos.min(end) } else { pos };
            (clamped.max(0.0), end.max(0.0))
        })
        .unwrap_or((0.0, 0.0));

    tracker.cached.is_playing = is_playing;
    tracker.cached.can_seek = can_seek;
    tracker.cached.position_sec = position_sec;
    tracker.cached.duration_sec = duration_sec;
    SMTC_LAST_IS_PLAYING.store(is_playing, Ordering::Relaxed);
    tracker.cached.clone()
}

fn sniff_image_mime(buf: &[u8], fallback: &str) -> String {
    if buf.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "image/png".to_string();
    }
    if buf.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg".to_string();
    }
    if buf.starts_with(b"GIF8") {
        return "image/gif".to_string();
    }
    if buf.len() >= 12 && &buf[0..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        return "image/webp".to_string();
    }
    if buf.starts_with(b"BM") {
        return "image/bmp".to_string();
    }
    if fallback.starts_with("image/") {
        fallback.to_string()
    } else {
        "image/png".to_string()
    }
}

fn downscale_thumbnail_if_large(buf: &[u8]) -> Option<Vec<u8>> {
    if buf.len() <= 24_000 {
        return None;
    }
    let img = image::load_from_memory(buf).ok()?;
    let (w, h) = (img.width(), img.height());
    let resized = if w > 160 || h > 160 {
        img.resize(160, 160, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut out = Cursor::new(Vec::with_capacity(16_384));
    resized.write_to(&mut out, image::ImageFormat::Png).ok()?;
    let png_bytes = out.into_inner();
    if png_bytes.len() < buf.len() {
        Some(png_bytes)
    } else {
        None
    }
}

fn read_thumbnail_data_url(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<String> {
    let thumb_ref = props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()? as usize;
    if size == 0 || size > 2_000_000 {
        return None;
    }
    let content_type = stream
        .ContentType()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()? as usize;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded];
    reader.ReadBytes(&mut buf).ok()?;
    if let Some(small_png) = downscale_thumbnail_if_large(&buf) {
        let encoded = base64::engine::general_purpose::STANDARD.encode(&small_png);
        return Some(format!("data:image/png;base64,{encoded}"));
    }
    let mime = sniff_image_mime(&buf, &content_type);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&buf);
    Some(format!("data:{mime};base64,{encoded}"))
}

fn friendly_app_name(aumid: &str) -> String {
    let clean = aumid.split('!').next().unwrap_or(aumid);
    let lower = clean.to_lowercase();
    if lower.contains("spotify") {
        "Spotify".into()
    } else if lower.contains("chrome") {
        "Chrome".into()
    } else if lower.contains("msedge") || lower.contains("edge") {
        "Edge".into()
    } else if lower.contains("firefox") {
        "Firefox".into()
    } else if lower.contains("applemusic") {
        "Apple Music".into()
    } else if lower.contains("vlc") {
        "VLC".into()
    } else {
        clean.trim_end_matches(".exe").to_string()
    }
}

pub fn media_action(action: &str, seek_sec: Option<f64>) -> Result<(), String> {
    ensure_com();
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .map_err(|e| e.to_string())?
        .get()
        .map_err(|e| e.to_string())?;
    let session = manager
        .GetCurrentSession()
        .map_err(|_| "No active media session".to_string())?;

    match action {
        "play_pause" => {
            session
                .TryTogglePlayPauseAsync()
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
        }
        "next" => {
            session
                .TrySkipNextAsync()
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
        }
        "previous" => {
            session
                .TrySkipPreviousAsync()
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
        }
        "seek" => {
            let can_seek = session
                .GetPlaybackInfo()
                .ok()
                .and_then(|info| info.Controls().ok())
                .and_then(|ctrl| ctrl.IsPlaybackPositionEnabled().ok())
                .unwrap_or(false);
            if !can_seek {
                return Err("Seek is disabled by current player".to_string());
            }
            let sec = seek_sec.unwrap_or(0.0).max(0.0);
            let ticks = (sec * 10_000_000.0) as i64;
            let accepted = session
                .TryChangePlaybackPositionAsync(ticks)
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
            if !accepted {
                return Err("Player rejected playback seek".to_string());
            }
        }
        _ => return Err(format!("Unknown media action: {action}")),
    }
    Ok(())
}

/// Consulta o estado de um serviço Win32 sem depender de WASAPI/COM.
unsafe fn service_running(name: &str) -> bool {
    let Ok(manager) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else {
        return false;
    };
    let service_name = HSTRING::from(name);
    // A fatia devolvida por as_wide() é temporária; tem de viver até à chamada.
    let service_wide = service_name.as_wide();
    let name_ptr = PCWSTR(service_wide.as_ptr());
    let Ok(service) = OpenServiceW(manager, name_ptr, SERVICE_QUERY_STATUS) else {
        let _ = CloseServiceHandle(manager);
        return false;
    };
    let mut status = SERVICE_STATUS::default();
    let running = QueryServiceStatus(service, &mut status).is_ok()
        && status.dwCurrentState == SERVICE_RUNNING;
    let _ = CloseServiceHandle(service);
    let _ = CloseServiceHandle(manager);
    running
}

/// Estado dos serviços de áudio do Windows (Audiosrv / AudioEndpointBuilder).
pub fn audio_service_status() -> (bool, Option<String>) {
    unsafe {
        for name in ["Audiosrv", "AudioEndpointBuilder"] {
            if service_running(name) {
                return (true, Some(name.to_owned()));
            }
        }
    }
    (false, None)
}

unsafe fn endpoint_volume(
    flow: windows::Win32::Media::Audio::EDataFlow,
) -> Result<IAudioEndpointVolume, String> {
    ensure_com();
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
    let device = enumerator
        .GetDefaultAudioEndpoint(flow, eConsole)
        .map_err(|e| e.to_string())?;
    device
        .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
        .map_err(|e| e.to_string())
}

/// Fallback sem COM/WASAPI: waveOut legado para volume/mudo master e
/// presença de dispositivos de som.
fn wave_out_fallback(state: &mut AudioState) -> bool {
    unsafe {
        let devices = waveOutGetNumDevs();
        if devices == 0 {
            return false;
        }
        let mut raw: u32 = 0;
        if waveOutGetVolume(None, &mut raw) == 0 {
            let left = (raw & 0xFFFF) as f32 / 65535.0;
            let right = ((raw >> 16) & 0xFFFF) as f32 / 65535.0;
            state.master_volume = ((left + right) * 0.5).clamp(0.0, 1.0);
            state.master_muted = raw == 0;
        }
        state.mic_supported = true;
    }
    true
}

pub fn get_audio_state() -> AudioState {
    ensure_com();
    let mut state = AudioState::default();
    let (service_running, service_name) = audio_service_status();
    state.audio_service_running = service_running;
    state.audio_service_name = service_name;
    if service_running {
        state.mic_supported = true;
    }
    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            wave_out_fallback(&mut state);
            return state;
        };
        let mut render_ok = false;
        if let Ok(render_dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
            if let Ok(render) = render_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                state.master_volume = render.GetMasterVolumeLevelScalar().unwrap_or(0.5);
                state.master_muted = render.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                render_ok = true;
            }
        }
        if !render_ok {
            wave_out_fallback(&mut state);
        }
        if let Ok(capture_dev) = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) {
            if let Ok(capture) = capture_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                state.mic_supported = true;
                state.mic_muted = capture.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            }
            if let Ok(mgr) = capture_dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                if let Ok(sessions) = mgr.GetSessionEnumerator() {
                    let count = sessions.GetCount().unwrap_or(0);
                    let sys_lock =
                        AUDIO_PROC_SYS.get_or_init(|| Mutex::new((System::new(), HashMap::new())));
                    for i in 0..count {
                        if let Ok(ctrl) = sessions.GetSession(i) {
                            if let Ok(st) = ctrl.GetState() {
                                if st == AudioSessionStateActive {
                                    if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                                        let pid = ctrl2.GetProcessId().unwrap_or(0);
                                        if pid > 4 {
                                            let name = if let Ok(mut guard) = sys_lock.lock() {
                                                let (ref mut sys, ref mut pid_cache) = *guard;
                                                if let Some(cached_name) = pid_cache.get(&pid) {
                                                    cached_name.clone()
                                                } else {
                                                    if pid_cache.len() > 64 {
                                                        pid_cache.clear();
                                                    }
                                                    sys.refresh_processes(
                                                        sysinfo::ProcessesToUpdate::Some(&[
                                                            Pid::from_u32(pid),
                                                        ]),
                                                        true,
                                                    );
                                                    let resolved = sys
                                                        .process(Pid::from_u32(pid))
                                                        .map(|p| {
                                                            p.name().to_string_lossy().to_string()
                                                        })
                                                        .unwrap_or_else(|| format!("PID {pid}"));
                                                    pid_cache.insert(pid, resolved.clone());
                                                    resolved
                                                }
                                            } else {
                                                format!("PID {pid}")
                                            };
                                            let lower = name.to_lowercase();
                                            // Skip background Windows host processes so call timer triggers only for real apps.
                                            if !lower.contains("svchost")
                                                && !lower.contains("audiodg")
                                            {
                                                state.mic_active = true;
                                                state.mic_app_name = Some(name);
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    state
}

pub fn set_master_volume(level: f32) -> Result<(), String> {
    let level = level.clamp(0.0, 1.0);
    unsafe {
        match endpoint_volume(eRender) {
            Ok(render) => render
                .SetMasterVolumeLevelScalar(level, std::ptr::null())
                .map_err(|e| e.to_string()),
            Err(com_error) => {
                let value = (level * 65535.0) as u32;
                if waveOutSetVolume(None, value | (value << 16)) == 0 {
                    Ok(())
                } else {
                    Err(com_error)
                }
            }
        }
    }
}

pub fn toggle_master_mute() -> Result<bool, String> {
    unsafe {
        let render = endpoint_volume(eRender)?;
        let current = render.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let next = !current;
        render
            .SetMute(BOOL::from(next), std::ptr::null())
            .map_err(|e| e.to_string())?;
        Ok(next)
    }
}

pub fn toggle_mic_mute() -> Result<bool, String> {
    unsafe {
        let capture = endpoint_volume(eCapture)?;
        let current = capture.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let next = !current;
        capture
            .SetMute(BOOL::from(next), std::ptr::null())
            .map_err(|e| e.to_string())?;
        Ok(next)
    }
}

pub fn get_controls_state() -> ControlsState {
    let audio = get_audio_state();
    let brightness = get_brightness();
    ControlsState {
        volume: audio.master_volume,
        muted: audio.master_muted,
        brightness,
        wifi_enabled: None,
        bluetooth_enabled: None,
        keep_awake: is_keep_awake_active(),
        power_mode: if is_keep_awake_active() {
            "Awake Locked".to_string()
        } else {
            "Balanced".to_string()
        },
        capabilities: ControlsCapabilities {
            brightness: brightness.is_some(),
            wifi: false,
            bluetooth: false,
            color_picker: true,
            snip: true,
            keep_awake: true,
        },
    }
}

static KEEP_AWAKE_ACTIVE: AtomicBool = AtomicBool::new(false);
static KEEP_AWAKE_TX: OnceLock<std::sync::mpsc::Sender<bool>> = OnceLock::new();

pub fn is_keep_awake_active() -> bool {
    KEEP_AWAKE_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_keep_awake(enabled: bool) -> Result<bool, String> {
    let tx = KEEP_AWAKE_TX.get_or_init(|| {
        let (sender, rx) = std::sync::mpsc::channel::<bool>();
        // SetThreadExecutionState applies per thread, so keep one dedicated power-state thread alive.
        let _ = std::thread::Builder::new()
            .name("notchtiva-keep-awake".into())
            .spawn(move || unsafe {
                while let Ok(next) = rx.recv() {
                    let flags = if next {
                        ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED
                    } else {
                        ES_CONTINUOUS
                    };
                    let prev = SetThreadExecutionState(flags);
                    KEEP_AWAKE_ACTIVE.store(next && prev.0 != 0, Ordering::Relaxed);
                }
            });
        sender
    });
    tx.send(enabled).map_err(|e| e.to_string())?;
    KEEP_AWAKE_ACTIVE.store(enabled, Ordering::Relaxed);
    Ok(enabled)
}

const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498;
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x0023_049C;
const GENERIC_RW: u32 = 0xC000_0000; // GENERIC_READ | GENERIC_WRITE

fn lcd_get_brightness() -> Option<u8> {
    unsafe {
        let Ok(handle) = CreateFileW(
            w!("\\\\.\\LCD"),
            GENERIC_RW,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return None;
        };
        let mut buf = [0u8; 4];
        let mut ret = 0u32;
        let ok = DeviceIoControl(
            handle,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            None,
            0,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            buf.len() as u32,
            Some(&mut ret),
            None,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && ret >= 3 {
            // DISPLAY_BRIGHTNESS: [policy (1=AC, 2=DC), ac_level, dc_level]
            let level = if buf[0] == 1 { buf[1] } else { buf[2] };
            Some(level.min(100))
        } else {
            None
        }
    }
}

fn lcd_set_brightness(percent: u8) -> Result<(), String> {
    unsafe {
        let handle = CreateFileW(
            w!("\\\\.\\LCD"),
            GENERIC_RW,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .map_err(|e| e.to_string())?;
        let val = percent.min(100);
        // Policy 3 applies to both AC and DC power states.
        let mut in_buf = [3u8, val, val];
        let mut ret = 0u32;
        let res = DeviceIoControl(
            handle,
            IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
            Some(in_buf.as_mut_ptr() as *const std::ffi::c_void),
            in_buf.len() as u32,
            None,
            0,
            Some(&mut ret),
            None,
        );
        let _ = CloseHandle(handle);
        res.map_err(|e| format!("LCD IOCTL rejected brightness change: {e}"))
    }
}

fn get_brightness() -> Option<u8> {
    if let Some(level) = lcd_get_brightness() {
        return Some(level);
    }
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
            return None;
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut monitors).is_err() {
            return None;
        }
        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 100u32;
        let ok = GetMonitorBrightness(
            monitors[0].hPhysicalMonitor,
            &mut min_b,
            &mut cur_b,
            &mut max_b,
        ) != 0;
        let _ = DestroyPhysicalMonitors(&monitors);
        if ok && max_b > min_b {
            Some((((cur_b - min_b) * 100) / (max_b - min_b)).min(100) as u8)
        } else {
            None
        }
    }
}

pub fn set_brightness(percent: u8) -> Result<(), String> {
    if lcd_set_brightness(percent).is_ok() {
        return Ok(());
    }
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0u32;
        GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).map_err(|e| e.to_string())?;
        if count == 0 {
            return Err("No physical monitor DDC/CI interface exposed".into());
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(hmon, &mut monitors).map_err(|e| e.to_string())?;
        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 100u32;
        let read_ok = GetMonitorBrightness(
            monitors[0].hPhysicalMonitor,
            &mut min_b,
            &mut cur_b,
            &mut max_b,
        ) != 0;
        let result = if read_ok && max_b > min_b {
            let target = min_b + ((percent.min(100) as u32) * (max_b - min_b)) / 100;
            if SetMonitorBrightness(monitors[0].hPhysicalMonitor, target) != 0 {
                Ok(())
            } else {
                Err("Monitor rejected brightness change".into())
            }
        } else {
            Err("Brightness control unsupported on this panel (use laptop Fn keys or Windows Settings)".into())
        };
        let _ = DestroyPhysicalMonitors(&monitors);
        result
    }
}

pub fn open_quick_settings_or_radio(kind: &str) -> Result<bool, String> {
    let uri = match kind {
        "wifi" => "ms-settings:network-wifi",
        "bluetooth" => "ms-settings:bluetooth",
        "night_light" => "ms-settings:nightlight",
        "power" => "ms-settings:powersleep",
        _ => "ms-settings:display",
    };
    launch_target(uri)?;
    Ok(true)
}

pub fn battery_status() -> (Option<u8>, Option<bool>) {
    let mut sps = SYSTEM_POWER_STATUS::default();
    unsafe {
        if GetSystemPowerStatus(&mut sps).is_ok() && sps.BatteryLifePercent <= 100 {
            return (Some(sps.BatteryLifePercent), Some(sps.ACLineStatus == 1));
        }
    }
    (None, None)
}

pub fn trigger_capture(mode: &str) -> Result<String, String> {
    match mode {
        "snip" | "screenshot" => {
            launch_target("ms-screenclip:")?;
            Ok("Opened Windows Snipping overlay".into())
        }
        "record" => {
            Command::new("explorer.exe")
                .arg("ms-gamebar:")
                .spawn()
                .map_err(|e| e.to_string())?;
            Ok("Opened Game Bar recorder".into())
        }
        _ => Err(format!("Unknown capture mode: {mode}")),
    }
}

pub fn pick_color_at_cursor() -> Result<String, String> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).map_err(|e| e.to_string())?;
        let hdc = GetDC(None);
        if hdc.is_invalid() {
            return Err("Failed to acquire screen DC".into());
        }
        let color = GetPixel(hdc, pt.x, pt.y);
        ReleaseDC(None, hdc);
        let raw = color.0;
        let r = raw & 0xFF;
        let g = (raw >> 8) & 0xFF;
        let b = (raw >> 16) & 0xFF;
        let hex = format!("#{r:02X}{g:02X}{b:02X}");
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(hex.clone());
        }
        Ok(hex)
    }
}

pub fn trash_paths(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut from: Vec<u16> = Vec::new();
    for path in paths {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            continue;
        }
        from.extend(trimmed.encode_utf16());
        from.push(0);
    }
    if from.is_empty() {
        return Ok(());
    }
    from.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: ((FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_SILENT.0)
            & u16::MAX as u32) as u16,
        fAnyOperationsAborted: BOOL(0),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    let result = unsafe { SHFileOperationW(&mut operation) };
    if result != 0 {
        return Err(format!(
            "não foi possível mover para a lixeira (código {result})"
        ));
    }
    if operation.fAnyOperationsAborted.as_bool() {
        return Err("operação para a lixeira cancelada".to_owned());
    }
    Ok(())
}

pub fn empty_recycle_bin() -> Result<(), String> {
    unsafe {
        SHEmptyRecycleBinW(
            HWND::default(),
            PCWSTR::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
        .map_err(|error| format!("não foi possível esvaziar a lixeira: {error}"))
    }
}

pub fn open_last_screenshot() -> Result<String, String> {
    let mut roots = Vec::new();
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let profile = std::path::PathBuf::from(profile);
        roots.push(profile.join("Pictures").join("Screenshots"));
        roots.push(
            profile
                .join("OneDrive")
                .join("Pictures")
                .join("Screenshots"),
        );
        roots.push(profile.join("Videos").join("Captures"));
    }
    let mut newest: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let extension = path
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if !matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "bmp") {
                continue;
            }
            let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) else {
                continue;
            };
            if newest.as_ref().is_none_or(|(time, _)| modified > *time) {
                newest = Some((modified, path));
            }
        }
    }
    let Some((_, newest)) = newest else {
        return Err("nenhuma captura de ecrã encontrada".to_owned());
    };
    let target = newest.to_string_lossy().into_owned();
    launch_target(&target)?;
    Ok(target)
}

pub fn foreground_is_fullscreen() -> bool {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.0.is_null() {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(foreground, &mut rect).is_err() {
            return false;
        }
        let style = GetWindowLongPtrW(foreground, GWL_STYLE) as u32;
        let borderless = style & (WS_CAPTION.0 | WS_THICKFRAME.0) == 0;
        if !borderless {
            return false;
        }
        let monitor = MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST);
        if monitor.0.is_null() {
            return false;
        }
        let mut info = MONITORINFO::default();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        let mon = info.rcMonitor;
        let monitor_area = i64::from(mon.right - mon.left) * i64::from(mon.bottom - mon.top);
        if monitor_area <= 0 {
            return false;
        }
        let left = rect.left.max(mon.left);
        let top = rect.top.max(mon.top);
        let right = rect.right.min(mon.right);
        let bottom = rect.bottom.min(mon.bottom);
        let overlap = i64::from((right - left).max(0)) * i64::from((bottom - top).max(0));
        overlap * 100 >= monitor_area * 95
    }
}

pub fn launch_target(target: &str) -> Result<(), String> {
    let wide = HSTRING::from(target);
    unsafe {
        let res = ShellExecuteW(None, None, &wide, None, None, SW_SHOWNORMAL);
        if (res.0 as isize) <= 32 {
            return Err(format!("Could not launch {target}"));
        }
    }
    Ok(())
}

pub fn reveal_path(path: &std::path::Path) -> Result<(), String> {
    let executable = windows::core::HSTRING::from("explorer.exe");
    let parameters = windows::core::HSTRING::from(format!("/select,\"{}\"", path.display()));
    unsafe {
        let result = ShellExecuteW(None, None, &executable, &parameters, None, SW_SHOWNORMAL);
        if (result.0 as isize) <= 32 {
            return Err(format!(
                "Não foi possível abrir a localização de {}.",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Ask Windows to move cold startup/cached pages from Notchtiva and its own WebView2 child tree to standby.
pub fn trim_working_set_tree() {
    let self_pid = std::process::id();
    unsafe {
        let _ = EmptyWorkingSet(GetCurrentProcess());
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(96);
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                pairs.push((entry.th32ProcessID, entry.th32ParentProcessID));
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        let mut descendants = vec![self_pid];
        let mut idx = 0;
        while idx < descendants.len() {
            let parent = descendants[idx];
            idx += 1;
            for &(pid, ppid) in &pairs {
                if ppid == parent && !descendants.contains(&pid) {
                    descendants.push(pid);
                }
            }
        }

        for &pid in descendants.iter().skip(1) {
            if let Ok(proc_handle) = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            ) {
                let _ = EmptyWorkingSet(proc_handle);
                let _ = CloseHandle(proc_handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_media_and_audio_polls_stay_fast() {
        init_background_mta();
        let _ = query_media();
        let _ = get_audio_state();
        let t0 = Instant::now();
        for _ in 0..40 {
            let _ = query_media();
        }
        let media_elapsed = t0.elapsed();
        let t1 = Instant::now();
        for _ in 0..20 {
            let _ = get_audio_state();
        }
        let audio_elapsed = t1.elapsed();
        println!("40x query_media={media_elapsed:?}, 20x get_audio_state={audio_elapsed:?}");
        assert!(media_elapsed < Duration::from_secs(2));
        assert!(audio_elapsed < Duration::from_secs(2));
    }
}
