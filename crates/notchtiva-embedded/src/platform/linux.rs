use crate::types::{AudioState, BackdropFrame, ControlsCapabilities, ControlsState, MediaInfo};
use base64::Engine;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

static LINUX_ARTWORK_CACHE: OnceLock<Mutex<(String, String, Option<String>)>> = OnceLock::new();
use tauri::WebviewWindow;
use x11rb::connection::Connection;
use x11rb::protocol::shape;
use x11rb::protocol::xproto::{self, ConnectionExt, Rectangle};
use zbus::blocking::Connection as DbusConnection;
use zbus::zvariant::OwnedValue;

pub fn display_server() -> String {
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|v| v == "wayland")
            .unwrap_or(false)
    {
        "Linux Wayland".to_string()
    } else if std::env::var_os("DISPLAY").is_some() {
        "Linux X11".to_string()
    } else {
        "Linux".to_string()
    }
}

pub fn configure_overlay_window(window: &WebviewWindow) {
    let _ = window.set_always_on_top(true);
    let _ = window.set_skip_taskbar(true);
}

pub fn sync_x11_input_region(window: &WebviewWindow, left: i32, top: i32, width: i32, height: i32) {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return;
    }
    if let Ok(raw_win) = window.gtk_window() {
        let _ = raw_win;
    }
    // Use X11 shape extension when running under X11 to restrict input hit-testing to the island rect.
    if let Ok((conn, screen_num)) = x11rb::connect(None) {
        let root = conn.setup().roots[screen_num].root;
        if let Some(tree) = conn.query_tree(root).ok().and_then(|c| c.reply().ok()) {
            let rect = Rectangle {
                x: left.max(0) as i16,
                y: top.max(0) as i16,
                width: width.max(1) as u16,
                height: height.max(1) as u16,
            };
            let target_pid = std::process::id();
            if let Some(pid_atom) = conn
                .intern_atom(false, b"_NET_WM_PID")
                .ok()
                .and_then(|c| c.reply().ok())
            {
                for &win in &tree.children {
                    if let Some(prop) = conn
                        .get_property(false, win, pid_atom.atom, xproto::AtomEnum::CARDINAL, 0, 1)
                        .ok()
                        .and_then(|c| c.reply().ok())
                    {
                        if prop.value.len() >= 4 {
                            let wpid = u32::from_ne_bytes([
                                prop.value[0],
                                prop.value[1],
                                prop.value[2],
                                prop.value[3],
                            ]);
                            if wpid == target_pid {
                                let _ = shape::rectangles(
                                    &conn,
                                    shape::SO::SET,
                                    shape::SK::INPUT,
                                    xproto::ClipOrdering::UNSORTED,
                                    win,
                                    0,
                                    0,
                                    &[rect],
                                );
                                let _ = conn.flush();
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn get_cursor_screen_pos() -> Option<(f64, f64)> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return None;
    }
    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen_num].root;
    let reply = conn.query_pointer(root).ok()?.reply().ok()?;
    Some((reply.root_x as f64, reply.root_y as f64))
}

fn find_active_mpris_bus(conn: &DbusConnection) -> Option<String> {
    let proxy = zbus::blocking::fdo::DBusProxy::new(conn).ok()?;
    let names = proxy.list_names().ok()?;
    let mut fallback = None;
    for name in names {
        let s = name.as_str();
        if s.starts_with("org.mpris.MediaPlayer2.") {
            if let Ok(p) = zbus::blocking::Proxy::new(
                conn,
                s,
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
            ) {
                if let Ok(status) = p.get_property::<String>("PlaybackStatus") {
                    if status == "Playing" {
                        return Some(s.to_string());
                    }
                }
            }
            if fallback.is_none() {
                fallback = Some(s.to_string());
            }
        }
    }
    fallback
}

pub fn query_media() -> MediaInfo {
    let Ok(conn) = DbusConnection::session() else {
        return MediaInfo::default();
    };
    let Some(bus) = find_active_mpris_bus(&conn) else {
        return MediaInfo::default();
    };
    let Ok(proxy) = zbus::blocking::Proxy::new(
        &conn,
        bus.as_str(),
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2.Player",
    ) else {
        return MediaInfo::default();
    };

    let status = proxy
        .get_property::<String>("PlaybackStatus")
        .unwrap_or_default();
    let is_playing = status == "Playing";
    let pos_us = proxy.get_property::<i64>("Position").unwrap_or(0);
    let metadata: HashMap<String, OwnedValue> = proxy.get_property("Metadata").unwrap_or_default();

    let title = metadata
        .get("xesam:title")
        .and_then(|v| String::try_from(v.clone()).ok())
        .unwrap_or_default();
    let artist = metadata
        .get("xesam:artist")
        .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
        .map(|a| a.join(", "))
        .unwrap_or_default();
    let album = metadata
        .get("xesam:album")
        .and_then(|v| String::try_from(v.clone()).ok())
        .unwrap_or_default();
    let length_us = metadata
        .get("mpris:length")
        .and_then(|v| {
            i64::try_from(v.clone())
                .ok()
                .or_else(|| u64::try_from(v.clone()).ok().map(|u| u as i64))
        })
        .unwrap_or(0);
    let art_url = metadata
        .get("mpris:artUrl")
        .and_then(|v| String::try_from(v.clone()).ok())
        .unwrap_or_default();
    let cache_key = format!("{bus}|{title}|{artist}|{album}|{art_url}");
    let artwork_data_url = if art_url.is_empty() {
        None
    } else {
        let cache =
            LINUX_ARTWORK_CACHE.get_or_init(|| Mutex::new((String::new(), String::new(), None)));
        if let Ok(guard) = cache.lock() {
            if guard.0 == cache_key && guard.1 == art_url {
                guard.2.clone()
            } else {
                drop(guard);
                let fresh = if let Some(local) = art_url.strip_prefix("file://") {
                    fs::read(local).ok().map(|bytes| {
                        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                        format!("data:image/png;base64,{b64}")
                    })
                } else if art_url.starts_with("http://")
                    || art_url.starts_with("https://")
                    || art_url.starts_with("data:")
                {
                    Some(art_url.clone())
                } else {
                    None
                };
                if let Ok(mut wguard) = cache.lock() {
                    *wguard = (cache_key.clone(), art_url.clone(), fresh.clone());
                }
                fresh
            }
        } else {
            None
        }
    };

    let artwork_key = if artwork_data_url.is_some() {
        cache_key
    } else {
        String::new()
    };

    let app_name = bus
        .trim_start_matches("org.mpris.MediaPlayer2.")
        .split('.')
        .next()
        .unwrap_or("Media")
        .to_string();

    let duration_sec = (length_us as f64 / 1_000_000.0).max(0.0);

    MediaInfo {
        has_session: !title.is_empty() || !artist.is_empty(),
        app_name,
        title,
        artist,
        album,
        is_playing,
        can_seek: duration_sec > 0.0,
        position_sec: (pos_us as f64 / 1_000_000.0).max(0.0),
        duration_sec,
        artwork_data_url,
        artwork_key,
        source: "Linux MPRIS2".to_string(),
    }
}

pub fn media_action(action: &str, seek_sec: Option<f64>) -> Result<(), String> {
    let conn = DbusConnection::session().map_err(|e| e.to_string())?;
    let bus = find_active_mpris_bus(&conn).ok_or_else(|| "No MPRIS player found".to_string())?;
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        bus.as_str(),
        "/org/mpris/MediaPlayer2",
        "org/mpris/MediaPlayer2.Player",
    )
    .map_err(|e| e.to_string())?;

    match action {
        "play_pause" => {
            proxy
                .call_method("PlayPause", &())
                .map_err(|e| e.to_string())?;
        }
        "next" => {
            proxy.call_method("Next", &()).map_err(|e| e.to_string())?;
        }
        "previous" => {
            proxy
                .call_method("Previous", &())
                .map_err(|e| e.to_string())?;
        }
        "seek" => {
            let metadata: HashMap<String, OwnedValue> =
                proxy.get_property("Metadata").unwrap_or_default();
            if let Some(track_id) = metadata
                .get("mpris:trackid")
                .and_then(|v| zbus::zvariant::ObjectPath::try_from(v.clone()).ok())
            {
                let target_us = (seek_sec.unwrap_or(0.0).max(0.0) * 1_000_000.0) as i64;
                proxy
                    .call_method("SetPosition", &(track_id, target_us))
                    .map_err(|e| e.to_string())?;
            }
        }
        _ => return Err(format!("Unknown action {action}")),
    }
    Ok(())
}

pub fn get_audio_state() -> AudioState {
    let mut state = AudioState::default();
    if let Ok(out) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            state.master_muted = txt.contains("[MUTED]");
            if let Some(num) = txt
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<f32>().ok())
            {
                state.master_volume = num.clamp(0.0, 1.5);
            }
        }
    } else if let Ok(out) = Command::new("pactl")
        .args(["get-sink-volume", "@DEFAULT_SINK@"])
        .output()
    {
        let txt = String::from_utf8_lossy(&out.stdout);
        if let Some(pct) = txt
            .split('%')
            .next()
            .and_then(|s| s.split_whitespace().last())
            .and_then(|n| n.parse::<f32>().ok())
        {
            state.master_volume = (pct / 100.0).clamp(0.0, 1.0);
        }
        if let Ok(mout) = Command::new("pactl")
            .args(["get-sink-mute", "@DEFAULT_SINK@"])
            .output()
        {
            state.master_muted = String::from_utf8_lossy(&mout.stdout).contains("yes");
        }
    }

    if let Ok(out) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SOURCE@"])
        .output()
    {
        if out.status.success() {
            state.mic_supported = true;
            state.mic_muted = String::from_utf8_lossy(&out.stdout).contains("[MUTED]");
        }
    } else if let Ok(out) = Command::new("pactl")
        .args(["get-source-mute", "@DEFAULT_SOURCE@"])
        .output()
    {
        if out.status.success() {
            state.mic_supported = true;
            state.mic_muted = String::from_utf8_lossy(&out.stdout).contains("yes");
        }
    }

    if let Ok(out) = Command::new("pactl")
        .args(["list", "short", "source-outputs"])
        .output()
    {
        let txt = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = txt.lines().find(|l| !l.trim().is_empty()) {
            state.mic_active = true;
            state.mic_app_name = line.split_whitespace().nth(2).map(|s| s.to_string());
        }
    }
    state
}

pub fn set_master_volume(level: f32) -> Result<(), String> {
    let pct = format!("{}%", (level.clamp(0.0, 1.0) * 100.0).round() as u32);
    if Command::new("wpctl")
        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &pct])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return Ok(());
    }
    Command::new("pactl")
        .args(["set-sink-volume", "@DEFAULT_SINK@", &pct])
        .status()
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn toggle_master_mute() -> Result<bool, String> {
    let _ = Command::new("wpctl")
        .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
        .status();
    Ok(get_audio_state().master_muted)
}

pub fn toggle_mic_mute() -> Result<bool, String> {
    let ok = Command::new("wpctl")
        .args(["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        Command::new("pactl")
            .args(["set-source-mute", "@DEFAULT_SOURCE@", "toggle"])
            .status()
            .map_err(|e| e.to_string())?;
    }
    Ok(get_audio_state().mic_muted)
}

pub fn get_controls_state() -> ControlsState {
    let audio = get_audio_state();
    let brightness = read_linux_brightness();
    let wifi_enabled = Command::new("nmcli")
        .args(["radio", "wifi"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "enabled");
    let bluetooth_enabled = Command::new("rfkill")
        .args(["list", "bluetooth"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| !String::from_utf8_lossy(&o.stdout).contains("Soft blocked: yes"));

    let keep_awake = is_keep_awake_active();
    ControlsState {
        volume: audio.master_volume,
        muted: audio.master_muted,
        brightness,
        wifi_enabled,
        bluetooth_enabled,
        keep_awake,
        power_mode: if keep_awake {
            "Awake Locked".to_string()
        } else {
            "Balanced".to_string()
        },
        capabilities: ControlsCapabilities {
            brightness: brightness.is_some(),
            wifi: wifi_enabled.is_some(),
            bluetooth: bluetooth_enabled.is_some(),
            color_picker: false,
            snip: true,
            keep_awake: false,
        },
    }
}

static KEEP_AWAKE_LINUX: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn is_keep_awake_active() -> bool {
    KEEP_AWAKE_LINUX.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_keep_awake(enabled: bool) -> Result<bool, String> {
    KEEP_AWAKE_LINUX.store(enabled, std::sync::atomic::Ordering::Relaxed);
    Ok(enabled)
}

fn read_linux_brightness() -> Option<u8> {
    let entries = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        let cur = fs::read_to_string(p.join("brightness"))
            .ok()?
            .trim()
            .parse::<f32>()
            .ok()?;
        let max = fs::read_to_string(p.join("max_brightness"))
            .ok()?
            .trim()
            .parse::<f32>()
            .ok()?;
        if max > 0.0 {
            return Some(((cur / max) * 100.0).round().clamp(0.0, 100.0) as u8);
        }
    }
    None
}

pub fn set_brightness(percent: u8) -> Result<(), String> {
    let arg = format!("{}%", percent.min(100));
    if Command::new("brightnessctl")
        .args(["set", &arg])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return Ok(());
    }
    Err("Install brightnessctl for Linux backlight control".into())
}

pub fn toggle_radio(kind: &str) -> Result<bool, String> {
    match kind {
        "wifi" => {
            let cur = Command::new("nmcli")
                .args(["radio", "wifi"])
                .output()
                .map_err(|e| e.to_string())?;
            let next = if String::from_utf8_lossy(&cur.stdout).trim() == "enabled" {
                "off"
            } else {
                "on"
            };
            Command::new("nmcli")
                .args(["radio", "wifi", next])
                .status()
                .map_err(|e| e.to_string())?;
            Ok(next == "on")
        }
        "bluetooth" => {
            let cur = Command::new("rfkill")
                .args(["list", "bluetooth"])
                .output()
                .map_err(|e| e.to_string())?;
            let blocked = String::from_utf8_lossy(&cur.stdout).contains("Soft blocked: yes");
            let cmd = if blocked { "unblock" } else { "block" };
            Command::new("rfkill")
                .args([cmd, "bluetooth"])
                .status()
                .map_err(|e| e.to_string())?;
            Ok(blocked)
        }
        _ => Err("Unsupported toggle on Linux".into()),
    }
}

pub fn battery_status() -> (Option<u8>, Option<bool>) {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return (None, None);
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if entry.file_name().to_string_lossy().starts_with("BAT") {
            let cap = fs::read_to_string(p.join("capacity"))
                .ok()
                .and_then(|s| s.trim().parse::<u8>().ok());
            let chg = fs::read_to_string(p.join("status"))
                .ok()
                .map(|s| s.trim() == "Charging");
            return (cap, chg);
        }
    }
    (None, None)
}

pub fn trigger_capture(mode: &str) -> Result<String, String> {
    let out_path = format!(
        "/tmp/notchtiva-shot-{}.png",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    );
    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if is_wayland {
        if mode == "snip" {
            let geom = Command::new("slurp")
                .output()
                .map_err(|_| "Install grim and slurp for Wayland region snips".to_string())?;
            let g = String::from_utf8_lossy(&geom.stdout).trim().to_string();
            Command::new("grim")
                .args(["-g", &g, &out_path])
                .status()
                .map_err(|e| e.to_string())?;
            return Ok(format!("Saved {out_path}"));
        }
        Command::new("grim")
            .arg(&out_path)
            .status()
            .map_err(|_| "Install grim for Wayland screenshots".to_string())?;
        return Ok(format!("Saved {out_path}"));
    }
    for bin in [
        "gnome-screenshot",
        "xfce4-screenshooter",
        "spectacle",
        "scrot",
    ] {
        if Path::new(&format!("/usr/bin/{bin}")).exists() {
            Command::new(bin).spawn().map_err(|e| e.to_string())?;
            return Ok(format!("Opened {bin}"));
        }
    }
    Err("No screenshot utility found (grim/slurp, spectacle, gnome-screenshot, or scrot)".into())
}

pub fn pick_color_at_cursor() -> Result<String, String> {
    if let Ok(out) = Command::new("hyprpicker").args(["-a", "-n"]).output() {
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
        }
    }
    Err("Install hyprpicker or use your desktop color picker".into())
}

pub fn launch_target(target: &str) -> Result<(), String> {
    if target.starts_with("http://") || target.starts_with("https://") {
        Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }

    pub fn reveal_path(path: &std::path::Path) -> Result<(), String> {
        let directory = path.parent().unwrap_or(path);
        Command::new("xdg-open")
            .arg(directory)
            .spawn()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
    Command::new("sh")
        .args(["-c", target])
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_glass_exclude_capture(_window: &WebviewWindow, _exclude: bool) -> bool {
    false
}

pub fn capture_backdrop_behind(
    _window: &WebviewWindow,
    _rel_x: i32,
    _rel_y: i32,
    _width: i32,
    _height: i32,
) -> BackdropFrame {
    BackdropFrame::default()
}
