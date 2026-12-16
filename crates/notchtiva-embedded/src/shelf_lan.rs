use crate::platform;
use crate::stats::StatsMonitor;
use crate::types::{LanShareState, ShelfFile};
use qrcode::render::svg;
use qrcode::QrCode;
use std::fs;
use std::io::Read;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use tiny_http::{Header, Method, Response, Server, StatusCode};

#[derive(Clone)]
pub struct ShelfLanManager {
    files: Arc<Mutex<Vec<ShelfFile>>>,
    inbox_dir: PathBuf,
    state: Arc<Mutex<LanShareState>>,
    stop_flag: Arc<AtomicBool>,
    stats: StatsMonitor,
}

impl ShelfLanManager {
    pub fn new(app_dir: PathBuf, stats: StatsMonitor) -> Self {
        let inbox_dir = app_dir.join("shelf_inbox");
        let _ = fs::create_dir_all(&inbox_dir);
        Self {
            files: Arc::new(Mutex::new(Vec::new())),
            inbox_dir,
            state: Arc::new(Mutex::new(LanShareState::default())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            stats,
        }
    }

    pub fn list_files(&self) -> Vec<ShelfFile> {
        self.files.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn add_paths(&self, paths: Vec<String>) -> Vec<ShelfFile> {
        if let Ok(mut guard) = self.files.lock() {
            for raw in paths {
                let p = PathBuf::from(raw.trim());
                if !p.exists() || !p.is_file() {
                    continue;
                }
                let canonical = p.to_string_lossy().to_string();
                if guard.iter().any(|f| f.path == canonical) {
                    continue;
                }
                let meta = fs::metadata(&p).ok();
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "file".to_string());
                let size_bytes = meta.map(|m| m.len()).unwrap_or(0);
                let mime = guess_mime(&name).to_string();
                let id = format!("sf_{}_{}", now_ms(), guard.len());
                guard.insert(
                    0,
                    ShelfFile {
                        id,
                        name,
                        path: canonical,
                        size_bytes,
                        mime,
                        added_at_ms: now_ms(),
                    },
                );
            }
            return guard.clone();
        }
        vec![]
    }

    pub fn remove_file(&self, id: &str) -> Vec<ShelfFile> {
        if let Ok(mut guard) = self.files.lock() {
            guard.retain(|f| f.id != id);
            return guard.clone();
        }
        vec![]
    }

    pub fn clear_files(&self) -> Vec<ShelfFile> {
        if let Ok(mut guard) = self.files.lock() {
            guard.clear();
            return vec![];
        }
        vec![]
    }

    pub fn lan_state(&self) -> LanShareState {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn approve_pending_device(&self) -> LanShareState {
        if let Ok(mut guard) = self.state.lock() {
            if let Some(pending) = guard.pending_device.take() {
                guard.paired_device = Some(pending);
            }
            return guard.clone();
        }
        LanShareState::default()
    }

    pub fn disconnect_device(&self) -> LanShareState {
        if let Ok(mut guard) = self.state.lock() {
            guard.paired_device = None;
            guard.pending_device = None;
            return guard.clone();
        }
        LanShareState::default()
    }

    pub fn stop_server(&self) -> LanShareState {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.state.lock() {
            *guard = LanShareState::default();
            return guard.clone();
        }
        LanShareState::default()
    }

    pub fn start_server(&self) -> LanShareState {
        if self.lan_state().running {
            return self.lan_state();
        }

        let Some(lan_ip) = detect_lan_ip() else {
            let err_state = LanShareState {
                error: Some(
                    "Connect to a local Wi-Fi or LAN network to share with your phone.".into(),
                ),
                ..Default::default()
            };
            if let Ok(mut g) = self.state.lock() {
                *g = err_state.clone();
            }
            return err_state;
        };

        let server = match Server::http("0.0.0.0:0") {
            Ok(s) => s,
            Err(e) => {
                let err_state = LanShareState {
                    error: Some(format!("Could not bind local server: {e}")),
                    ..Default::default()
                };
                if let Ok(mut g) = self.state.lock() {
                    *g = err_state.clone();
                }
                return err_state;
            }
        };

        let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
        let token = generate_token();
        let shelf_url = format!("http://{lan_ip}:{port}/s/{token}");
        let deck_url = format!("http://{lan_ip}:{port}/d/{token}");
        let shelf_qr = render_qr_svg(&shelf_url);
        let deck_qr = render_qr_svg(&deck_url);

        self.stop_flag.store(false, Ordering::Relaxed);
        let next_state = LanShareState {
            running: true,
            shelf_url: Some(shelf_url),
            deck_url: Some(deck_url),
            token: token.clone(),
            shelf_qr_svg: shelf_qr,
            deck_qr_svg: deck_qr,
            paired_device: None,
            pending_device: None,
            error: None,
        };
        if let Ok(mut g) = self.state.lock() {
            *g = next_state.clone();
        }

        let files_ref = self.files.clone();
        let state_ref = self.state.clone();
        let stop_ref = self.stop_flag.clone();
        let inbox_dir = self.inbox_dir.clone();
        let stats = self.stats.clone();

        thread::spawn(move || {
            while !stop_ref.load(Ordering::Relaxed) {
                match server.recv_timeout(std::time::Duration::from_millis(250)) {
                    Ok(Some(req)) => {
                        handle_http_request(
                            req, &token, &files_ref, &state_ref, &inbox_dir, &stats,
                        );
                    }
                    Ok(None) => continue,
                    Err(_) => break,
                }
            }
        });

        next_state
    }
}

fn handle_http_request(
    mut req: tiny_http::Request,
    token: &str,
    files: &Arc<Mutex<Vec<ShelfFile>>>,
    state: &Arc<Mutex<LanShareState>>,
    inbox_dir: &Path,
    stats: &StatsMonitor,
) {
    let url = req.url().to_string();
    let method = req.method().clone();
    let shelf_prefix = format!("/s/{token}");
    let deck_prefix = format!("/d/{token}");

    if method == Method::Get && url == shelf_prefix {
        let list = files.lock().map(|g| g.clone()).unwrap_or_default();
        let html = render_shelf_page(token, &list);
        let resp = Response::from_string(html).with_header(html_header());
        let _ = req.respond(resp);
        return;
    }

    if method == Method::Get && url.starts_with(&format!("{shelf_prefix}/file/")) {
        let id = url.trim_start_matches(&format!("{shelf_prefix}/file/"));
        let target = files
            .lock()
            .ok()
            .and_then(|g| g.iter().find(|f| f.id == id).cloned());
        if let Some(file) = target {
            if let Ok(fp) = fs::File::open(&file.path) {
                let disp = format!("attachment; filename=\"{}\"", file.name.replace('"', "_"));
                let mut resp = Response::from_file(fp);
                if let Ok(h1) = Header::from_bytes("Content-Type", file.mime.as_bytes()) {
                    resp.add_header(h1);
                }
                if let Ok(h2) = Header::from_bytes("Content-Disposition", disp.as_bytes()) {
                    resp.add_header(h2);
                }
                let _ = req.respond(resp);
                return;
            }
        }
        let _ =
            req.respond(Response::from_string("File not found").with_status_code(StatusCode(404)));
        return;
    }

    if method == Method::Post && url.starts_with(&format!("{shelf_prefix}/upload")) {
        let raw_name = url
            .split("name=")
            .nth(1)
            .map(percent_decode)
            .unwrap_or_else(|| format!("phone_upload_{}.bin", now_ms()));
        let safe_name: String = raw_name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
            .collect();
        let safe_name = if safe_name.is_empty() {
            format!("phone_upload_{}.bin", now_ms())
        } else {
            safe_name
        };
        let mut buf = Vec::new();
        if req
            .as_reader()
            .take(25 * 1024 * 1024)
            .read_to_end(&mut buf)
            .is_ok()
            && !buf.is_empty()
        {
            let dest = inbox_dir.join(&safe_name);
            if fs::write(&dest, &buf).is_ok() {
                if let Ok(mut g) = files.lock() {
                    g.insert(
                        0,
                        ShelfFile {
                            id: format!("sf_up_{}", now_ms()),
                            name: safe_name.clone(),
                            path: dest.to_string_lossy().to_string(),
                            size_bytes: buf.len() as u64,
                            mime: guess_mime(&safe_name).to_string(),
                            added_at_ms: now_ms(),
                        },
                    );
                }
                let _ = req.respond(Response::from_string("Uploaded"));
                return;
            }
        }
        let _ =
            req.respond(Response::from_string("Upload failed").with_status_code(StatusCode(400)));
        return;
    }

    if method == Method::Get && url == deck_prefix {
        let peer = req
            .remote_addr()
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|| "Phone".to_string());
        if let Ok(mut g) = state.lock() {
            if g.paired_device.is_none() && g.pending_device.is_none() {
                g.pending_device = Some(peer);
            }
        }
        let html = render_deck_page(token);
        let _ = req.respond(Response::from_string(html).with_header(html_header()));
        return;
    }

    if method == Method::Get && url == format!("{deck_prefix}/status") {
        let st = state.lock().map(|g| g.clone()).unwrap_or_default();
        let media = platform::query_media();
        let audio = platform::get_audio_state();
        let sys = stats.snapshot();
        let payload = serde_json::json!({
            "paired": st.paired_device.is_some(),
            "pending": st.pending_device.is_some(),
            "media": {
                "title": media.title,
                "artist": media.artist,
                "isPlaying": media.is_playing
            },
            "audio": {
                "volume": audio.master_volume,
                "muted": audio.master_muted,
                "micMuted": audio.mic_muted
            },
            "sys": {
                "cpu": sys.cpu_percent,
                "ramPercent": sys.ram_percent,
                "ramUsedGb": sys.ram_used_gb,
                "ramTotalGb": sys.ram_total_gb
            }
        });
        let resp = Response::from_string(payload.to_string()).with_header(json_header());
        let _ = req.respond(resp);
        return;
    }

    if method == Method::Post && url.starts_with(&format!("{deck_prefix}/cmd/")) {
        let paired = state
            .lock()
            .map(|g| g.paired_device.is_some())
            .unwrap_or(false);
        if !paired {
            let _ = req.respond(
                Response::from_string("Allow this phone in Notchtiva on your PC first.")
                    .with_status_code(StatusCode(403)),
            );
            return;
        }
        let cmd = url.trim_start_matches(&format!("{deck_prefix}/cmd/"));
        let res = match cmd {
            "play_pause" => platform::media_action("play_pause", None),
            "next" => platform::media_action("next", None),
            "previous" => platform::media_action("previous", None),
            "vol_up" => {
                let v = platform::get_audio_state().master_volume;
                platform::set_master_volume((v + 0.08).min(1.0))
            }
            "vol_down" => {
                let v = platform::get_audio_state().master_volume;
                platform::set_master_volume((v - 0.08).max(0.0))
            }
            "mic_toggle" => platform::toggle_mic_mute().map(|_| ()),
            "mute_toggle" => platform::toggle_master_mute().map(|_| ()),
            _ => Err("Unknown Deck command".into()),
        };
        match res {
            Ok(_) => {
                let _ = req.respond(Response::from_string("OK"));
            }
            Err(e) => {
                let _ = req.respond(Response::from_string(e).with_status_code(StatusCode(400)));
            }
        }
        return;
    }

    let _ = req.respond(
        Response::from_string("Invalid or expired Notchtiva token")
            .with_status_code(StatusCode(404)),
    );
}

fn render_shelf_page(token: &str, files: &[ShelfFile]) -> String {
    let items_html = if files.is_empty() {
        "<p class=\"empty\">No files on the PC shelf yet. Upload one below or drop files onto Notchtiva on your desktop.</p>".to_string()
    } else {
        files
            .iter()
            .map(|f| {
                let size_label = format_size(f.size_bytes);
                format!(
                    "<a class=\"item\" href=\"/s/{token}/file/{id}\"><span class=\"name\">{name}</span><span class=\"meta\">{size_label}</span></a>",
                    id = escape_html(&f.id),
                    name = escape_html(&f.name),
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Notchtiva File Shelf</title>
<style>
  :root {{ --bg:#0B0B0D; --card:#17171B; --ink:#EFEDE8; --muted:#B8B5AD; --accent:#F2A93B; --line:rgba(239,237,232,0.14); }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; padding:20px 16px 36px; background:var(--bg); color:var(--ink); font:15px/1.45 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif; }}
  main {{ max-width:520px; margin:0 auto; display:flex; flex-direction:column; gap:18px; }}
  header {{ display:flex; justify-content:space-between; align-items:baseline; border-bottom:1px solid var(--line); padding-bottom:12px; }}
  h1 {{ margin:0; font-size:20px; font-weight:600; letter-spacing:-0.02em; }}
  .tag {{ font-size:12px; color:var(--accent); font-weight:600; }}
  .list {{ display:flex; flex-direction:column; gap:10px; }}
  .item {{ display:flex; justify-content:space-between; align-items:center; gap:12px; min-height:48px; padding:12px 14px; border-radius:14px; background:var(--card); border:1px solid var(--line); color:var(--ink); text-decoration:none; }}
  .item:active {{ border-color:var(--accent); }}
  .name {{ overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-weight:500; }}
  .meta {{ color:var(--muted); font-size:13px; flex-shrink:0; font-variant-numeric:tabular-nums; }}
  .empty {{ margin:0; padding:16px; border-radius:14px; background:var(--card); color:var(--muted); border:1px dashed var(--line); }}
  .upload {{ display:flex; flex-direction:column; gap:10px; padding:16px; border-radius:16px; background:var(--card); border:1px solid var(--line); }}
  label {{ font-weight:600; font-size:14px; }}
  input[type=file] {{ width:100%; min-height:44px; color:var(--muted); }}
  button {{ min-height:46px; border:0; border-radius:12px; background:var(--ink); color:#0B0B0D; font-weight:600; font-size:15px; cursor:pointer; }}
  button:disabled {{ opacity:0.5; }}
  .status {{ margin:0; font-size:13px; color:var(--muted); min-height:18px; }}
</style>
</head>
<body>
<main>
  <header><h1>Notchtiva Shelf</h1><span class="tag">Local Wi-Fi</span></header>
  <section class="list" aria-label="Files from PC">{items_html}</section>
  <section class="upload">
    <label for="f">Send a file to your PC shelf</label>
    <input id="f" type="file" multiple>
    <button id="sendBtn" type="button">Send to PC</button>
    <p class="status" id="st"></p>
  </section>
</main>
<script>
const btn = document.getElementById('sendBtn'), inp = document.getElementById('f'), st = document.getElementById('st');
btn.addEventListener('click', async () => {{
  if (!inp.files || !inp.files.length) {{ st.textContent = 'Pick at least one file first.'; return; }}
  btn.disabled = true; st.textContent = 'Sending...';
  try {{
    for (const file of inp.files) {{
      const res = await fetch('/s/{token}/upload?name=' + encodeURIComponent(file.name), {{ method: 'POST', body: file }});
      if (!res.ok) throw new Error('Upload rejected');
    }}
    st.textContent = 'Sent to your PC shelf.'; inp.value = '';
  }} catch (e) {{ st.textContent = 'Upload failed. Keep this page on the same Wi-Fi.'; }}
  btn.disabled = false;
}});
</script>
</body>
</html>"#
    )
}

fn render_deck_page(token: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Notchtiva PC Deck</title>
<style>
  :root {{ --bg:#0B0B0D; --card:#17171B; --ink:#EFEDE8; --muted:#B8B5AD; --accent:#F2A93B; --line:rgba(239,237,232,0.14); }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; padding:20px 16px 36px; background:var(--bg); color:var(--ink); font:15px/1.45 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif; }}
  main {{ max-width:480px; margin:0 auto; display:flex; flex-direction:column; gap:16px; }}
  header {{ display:flex; justify-content:space-between; align-items:center; border-bottom:1px solid var(--line); padding-bottom:10px; }}
  h1 {{ margin:0; font-size:20px; }}
  .pill {{ font-size:12px; padding:4px 10px; border-radius:999px; background:var(--card); border:1px solid var(--line); color:var(--accent); }}
  .card {{ padding:16px; border-radius:16px; background:var(--card); border:1px solid var(--line); display:flex; flex-direction:column; gap:10px; }}
  .track {{ font-weight:600; font-size:16px; }}
  .artist {{ color:var(--muted); font-size:13px; }}
  .row {{ display:grid; grid-template-columns:repeat(3,1fr); gap:10px; }}
  .row2 {{ display:grid; grid-template-columns:repeat(2,1fr); gap:10px; }}
  button {{ min-height:48px; border:1px solid var(--line); border-radius:12px; background:#232329; color:var(--ink); font-weight:600; font-size:14px; cursor:pointer; }}
  button.primary {{ background:var(--ink); color:#0B0B0D; border-color:transparent; }}
  button:active {{ transform:scale(0.98); }}
  .stats {{ font-family:ui-monospace,monospace; font-size:13px; color:var(--muted); display:flex; justify-content:space-between; }}
  .notice {{ padding:14px; border-radius:12px; background:rgba(242,169,59,0.12); border:1px solid rgba(242,169,59,0.35); color:var(--ink); font-size:14px; }}
</style>
</head>
<body>
<main>
  <header><h1>Notchtiva Deck</h1><span id="pairState" class="pill">Checking...</span></header>
  <div id="gate" class="notice" hidden>Tap <strong>Allow Phone</strong> inside Notchtiva on your PC to unlock controls.</div>
  <section class="card">
    <div id="title" class="track">No media playing</div>
    <div id="artist" class="artist">Waiting for PC session</div>
    <div class="row">
      <button type="button" onclick="send('previous')">Prev</button>
      <button type="button" class="primary" onclick="send('play_pause')">Play / Pause</button>
      <button type="button" onclick="send('next')">Next</button>
    </div>
  </section>
  <section class="card">
    <div class="row2">
      <button type="button" onclick="send('vol_down')">Vol -</button>
      <button type="button" onclick="send('vol_up')">Vol +</button>
      <button type="button" onclick="send('mute_toggle')">Mute Audio</button>
      <button type="button" onclick="send('mic_toggle')">Mute Mic</button>
    </div>
  </section>
  <section class="card stats">
    <span id="cpu">CPU --%</span>
    <span id="ram">RAM --</span>
  </section>
</main>
<script>
const base = '/d/{token}';
async function send(cmd) {{ await fetch(base + '/cmd/' + cmd, {{ method: 'POST' }}); refresh(); }}
async function refresh() {{
  try {{
    const d = await (await fetch(base + '/status')).json();
    document.getElementById('pairState').textContent = d.paired ? 'Paired' : 'Waiting approval';
    document.getElementById('gate').hidden = !!d.paired;
    document.getElementById('title').textContent = d.media.title || 'Nothing playing';
    document.getElementById('artist').textContent = d.media.artist || 'Ready on Wi-Fi';
    document.getElementById('cpu').textContent = 'CPU ' + Math.round(d.sys.cpu) + '%';
    document.getElementById('ram').textContent = 'RAM ' + d.sys.ramUsedGb.toFixed(1) + ' / ' + d.sys.ramTotalGb.toFixed(1) + ' GB';
  }} catch {{}}
}}
refresh(); setInterval(refresh, 2000);
</script>
</body>
</html>"#
    )
}

fn render_qr_svg(content: &str) -> Option<String> {
    let code = QrCode::new(content.as_bytes()).ok()?;
    Some(
        code.render::<svg::Color>()
            .min_dimensions(132, 132)
            .dark_color(svg::Color("#0B0B0D"))
            .light_color(svg::Color("#EFEDE8"))
            .build(),
    )
}

fn detect_lan_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let addr = socket.local_addr().ok()?;
    let ip = addr.ip();
    if ip.is_loopback() {
        None
    } else {
        Some(ip.to_string())
    }
}

fn generate_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id() as u128;
    format!(
        "{:016x}{:06x}",
        nanos ^ (pid << 17),
        (pid * 2654435761) & 0xFFFFFF
    )
}

fn html_header() -> Header {
    Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap()
}

fn json_header() -> Header {
    Header::from_bytes("Content-Type", "application/json; charset=utf-8").unwrap()
}

fn guess_mime(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".pdf") {
        "application/pdf"
    } else if lower.ends_with(".mp4") {
        "video/mp4"
    } else if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".zip") {
        "application/zip"
    } else if lower.ends_with(".txt") || lower.ends_with(".md") || lower.ends_with(".json") {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    }
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn percent_decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val as char);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
