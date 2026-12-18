//! Overlay GPU de wallpaper por monitor, com imagem BMP/PNG/JPEG ou vídeo MP4,
//! geometria própria por worker, pausa manual separada da política automática
//! e limpeza de janelas.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use paperpc_config::{
    WallpaperConfig, WallpaperDecode, WallpaperGpu, WallpaperPlacement, WallpaperQuality,
    WALLPAPER_EFFECTS,
};
use paperpc_core::visibility::Presence;
use paperpc_platform_windows::audio::{AudioControl, VideoAudio};
use paperpc_platform_windows::video::Mp4Decoder;
use paperpc_platform_windows::window::{
    collect_visibility_with_pause, monitor_rect_from_handle, monitors, rect_dimensions,
    request_close_window_handle, set_per_monitor_dpi_awareness, FrameStats, Monitor, Rect, Window,
    WALLPAPER_PARENT_LOST,
};
use paperpc_renderer::image::{ImageFit, RgbaImage};
use paperpc_renderer::{decode_bmp, decode_jpeg, decode_png, uv, UvTransform};
use paperpc_renderer_gpu::{effect_index, GpuRenderer, RendererPreferences};

use crate::gif::{decode_gif_file, decode_gif_first_frame, GifImage};
use crate::report_render_stats;

/// Alteração planeada para o monitor de um worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MonitorChange {
    /// O monitor deixou de existir; o worker deve terminar e libertar a janela.
    Released,
    /// O retângulo e a resolução do próprio monitor não mudaram.
    Unchanged,
    /// Mudou apenas a posição/disposição; não é preciso regenerar a textura.
    Moved { rect: Rect },
    /// Mudou a resolução do próprio monitor; a janela tem de ser reajustada.
    Resized {
        rect: Rect,
        previous: (u32, u32),
        current: (u32, u32),
    },
}

/// Compara o retângulo anterior deste worker com a geometria atual do seu
/// monitor. Devolve erro apenas para um retângulo atual inválido.
pub(crate) fn plan_monitor_change(
    previous: Rect,
    current: Option<Rect>,
) -> Result<MonitorChange, String> {
    let Some(rect) = current else {
        return Ok(MonitorChange::Released);
    };
    let current_size =
        rect_dimensions(rect).ok_or_else(|| "dimensões do monitor inválidas".to_owned())?;
    if rect == previous {
        return Ok(MonitorChange::Unchanged);
    }
    let previous_size = rect_dimensions(previous)
        .ok_or_else(|| "dimensões anteriores do monitor inválidas".to_owned())?;
    if previous_size == current_size {
        Ok(MonitorChange::Moved { rect })
    } else {
        Ok(MonitorChange::Resized {
            rect,
            previous: previous_size,
            current: current_size,
        })
    }
}

/// Tamanho dos blocos de redesenho parcial (imagem estática) em píxeis.
const REDRAW_CHUNK_SIZE: u32 = 96;
/// Máximo de blocos progressivos redesenhados por frame.
const REDRAW_CHUNKS_PER_FRAME: usize = 16;

fn enqueue_redraw_chunks(
    queue: &mut std::collections::VecDeque<(u32, u32, u32, u32)>,
    region: Rect,
    monitor: Rect,
) {
    let base_x = (region.left - monitor.left).max(0) as u32;
    let base_y = (region.top - monitor.top).max(0) as u32;
    let width = (region.right - region.left).max(0) as u32;
    let height = (region.bottom - region.top).max(0) as u32;
    let mut y = 0;
    while y < height {
        let h = (height - y).min(REDRAW_CHUNK_SIZE);
        let mut x = 0;
        while x < width {
            let w = (width - x).min(REDRAW_CHUNK_SIZE);
            let tile = (base_x + x, base_y + y, w, h);
            if !queue.contains(&tile) {
                queue.push_back(tile);
            }
            x += REDRAW_CHUNK_SIZE;
        }
        y += REDRAW_CHUNK_SIZE;
    }
}

/// Opções completas de um wallpaper, partilhadas entre Lua e a UI.
#[derive(Debug, Clone)]
pub struct WallpaperOptions {
    pub path: PathBuf,
    pub display: String,
    pub placement: WallpaperPlacement,
    pub fps: u32,
    pub quality: WallpaperQuality,
    pub gpu: WallpaperGpu,
    pub sound: bool,
    pub volume: u8,
    pub effect: String,
    pub decode: WallpaperDecode,
    pub prescale: bool,
    pub hardware_acceleration: bool,
    pub taskbar_transparent: bool,
}

impl Default for WallpaperOptions {
    fn default() -> Self {
        Self::from_config(&WallpaperConfig::default(), true)
    }
}

impl WallpaperOptions {
    pub fn from_config(config: &WallpaperConfig, hardware_acceleration: bool) -> Self {
        let path = config.path.as_ref().map(PathBuf::from).unwrap_or_default();
        Self {
            path,
            display: config.display.clone(),
            placement: config.placement,
            fps: config.fps,
            quality: config.quality,
            gpu: config.gpu,
            sound: config.sound,
            volume: config.volume,
            effect: config.effect.clone(),
            decode: config.decode,
            prescale: config.prescale,
            hardware_acceleration,
            taskbar_transparent: config.taskbar_transparent,
        }
    }

    fn renderer_preferences(&self) -> RendererPreferences {
        RendererPreferences {
            low_power: self.gpu == WallpaperGpu::Integrated,
            high_performance: self.gpu == WallpaperGpu::Dedicated || self.gpu == WallpaperGpu::Auto,
            force_fallback: !self.hardware_acceleration,
            nearest_filter: self.quality == WallpaperQuality::Low,
        }
    }

    fn frame_interval(&self, is_video: bool) -> Duration {
        if !is_video {
            return Duration::from_millis(16);
        }
        if self.fps == 0 {
            Duration::from_millis(1)
        } else {
            Duration::from_secs_f64(1.0 / f64::from(self.fps.max(1)))
        }
    }
}

fn extension_lower(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

fn read_magic(path: &Path) -> [u8; 16] {
    use std::io::Read;
    let mut magic = [0u8; 16];
    if let Ok(mut file) = std::fs::File::open(path) {
        let _ = file.read(&mut magic);
    }
    magic
}

fn magic_is_gif(magic: &[u8; 16]) -> bool {
    &magic[0..6] == b"GIF87a" || &magic[0..6] == b"GIF89a"
}

fn magic_is_png(magic: &[u8; 16]) -> bool {
    &magic[0..8] == b"\x89PNG\r\n\x1a\n"
}

fn magic_is_jpeg(magic: &[u8; 16]) -> bool {
    magic[0] == 0xFF && magic[1] == 0xD8 && magic[2] == 0xFF
}

fn magic_is_bmp(magic: &[u8; 16]) -> bool {
    &magic[0..2] == b"BM"
}

pub fn is_video_path(path: &Path) -> bool {
    let extension = extension_lower(path);
    if matches!(
        extension.as_str(),
        "mp4" | "m4v" | "mov" | "wmv" | "avi" | "mkv" | "webm" | "mpg" | "mpeg" | "ts" | "m2ts"
    ) {
        return true;
    }
    // Alguns contentores MP4/MOV chegam sem extensão reconhecida; a assinatura
    // `ftyp` no offset 4 ou o cabeçalho EBML identificam-nos sem confundir
    // imagens/GIF.
    let magic = read_magic(path);
    if magic_is_gif(&magic) || magic_is_png(&magic) || magic_is_jpeg(&magic) || magic_is_bmp(&magic)
    {
        return false;
    }
    &magic[4..8] == b"ftyp" || &magic[0..4] == b"\x1a\x45\xdf\xa3"
}

/// Identifica o formato pelo conteúdo (assinatura) antes da extensão. Isto é
/// necessário para pacotes Wallpaper Engine que extraem PNGs que na verdade
/// são GIFs animados ou ficheiros com extensão trocada.
pub fn sniff_media_kind(path: &Path) -> Option<&'static str> {
    let magic = read_magic(path);
    if magic_is_gif(&magic)
        || (!magic_is_png(&magic)
            && !magic_is_jpeg(&magic)
            && !magic_is_bmp(&magic)
            && extension_lower(path) == "gif")
    {
        return Some("gif");
    }
    if magic_is_png(&magic) || magic_is_jpeg(&magic) || magic_is_bmp(&magic) {
        return Some("image");
    }
    let extension = extension_lower(path);
    if matches!(extension.as_str(), "bmp" | "png" | "jpg" | "jpeg") {
        return Some("image");
    }
    if is_video_path(path) {
        return Some("video");
    }
    None
}

pub fn is_gif_path(path: &Path) -> bool {
    sniff_media_kind(path) == Some("gif")
}

pub fn is_image_path(path: &Path) -> bool {
    sniff_media_kind(path) == Some("image")
}

pub fn is_supported_media(path: &Path) -> bool {
    sniff_media_kind(path).is_some()
}

pub(crate) fn decode_image_file(path: &Path, bytes: &[u8]) -> Result<RgbaImage, String> {
    let magic = read_magic(path);
    if magic_is_gif(&magic)
        || (bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a"))
    {
        return decode_gif_first_frame(bytes)?
            .frames
            .into_iter()
            .next()
            .map(|frame| frame.image)
            .ok_or_else(|| "GIF sem frames".to_owned());
    }
    if magic_is_png(&magic) || bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return decode_png(bytes)
            .map_err(|error| format!("Não foi possível decodificar o PNG: {error}"));
    }
    if magic_is_jpeg(&magic) || (bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8) {
        return decode_jpeg(bytes)
            .map_err(|error| format!("Não foi possível decodificar o JPEG: {error}"));
    }
    if magic_is_bmp(&magic) || bytes.starts_with(b"BM") {
        return decode_bmp(bytes)
            .map_err(|error| format!("Não foi possível decodificar o BMP: {error}"));
    }
    let extension = extension_lower(path);
    match extension.as_str() {
        "bmp" => decode_bmp(bytes)
            .map_err(|error| format!("Não foi possível decodificar o BMP: {error}")),
        "png" => decode_png(bytes)
            .map_err(|error| format!("Não foi possível decodificar o PNG: {error}")),
        "jpg" | "jpeg" => decode_jpeg(bytes)
            .map_err(|error| format!("Não foi possível decodificar o JPEG: {error}")),
        "gif" => decode_gif_first_frame(bytes)?
            .frames
            .into_iter()
            .next()
            .map(|frame| frame.image)
            .ok_or_else(|| "GIF sem frames".to_owned()),
        _ => Err("formato de imagem não suportado: usa BMP, PNG, JPEG, GIF ou vídeo".to_owned()),
    }
}

fn load_source(path: &Path) -> Result<RgbaImage, String> {
    if !path.is_file() {
        return Err(format!(
            "ficheiro de wallpaper inexistente: {}",
            path.display()
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|error| format!("Não foi possível ler o wallpaper: {error}"))?;
    decode_image_file(path, &bytes)
}

fn load_monitors() -> Result<Vec<Monitor>, String> {
    set_per_monitor_dpi_awareness()
        .map_err(|error| format!("Não foi possível ativar coordenadas DPI por monitor: {error}"))?;
    let monitor_list =
        monitors().map_err(|error| format!("Não foi possível enumerar os monitores: {error}"))?;
    if monitor_list.is_empty() {
        return Err("Não foi possível encontrar um monitor".to_owned());
    }
    Ok(monitor_list)
}

fn select_monitors<'a>(
    monitor_list: &'a [Monitor],
    display: &str,
) -> Result<Vec<&'a Monitor>, String> {
    if display == "all" {
        return Ok(monitor_list.iter().collect());
    }
    let index = display
        .parse::<usize>()
        .map_err(|_| format!("wallpaper.display inválido: '{display}'"))?;
    if index == 0 || index > monitor_list.len() {
        return Err(format!(
            "monitor {index} não existe (detetados {} ecrã(s))",
            monitor_list.len()
        ));
    }
    Ok(vec![&monitor_list[index - 1]])
}

fn union_rect(monitors: &[&Monitor]) -> Option<Rect> {
    let mut iter = monitors.iter();
    let first = iter.next()?.rect;
    let mut union = first;
    for monitor in iter {
        union.left = union.left.min(monitor.rect.left);
        union.top = union.top.min(monitor.rect.top);
        union.right = union.right.max(monitor.rect.right);
        union.bottom = union.bottom.max(monitor.rect.bottom);
    }
    Some(union)
}

/// Calcula a transformação UV para os modos Fill/Fit/Stretch/Center/Span.
pub fn placement_uv(
    source: (u32, u32),
    target: (u32, u32),
    placement: WallpaperPlacement,
    monitor_rect: Rect,
    union_rect: Option<Rect>,
) -> Result<UvTransform, String> {
    let (sw, sh) = source;
    let (tw, th) = target;
    if sw == 0 || sh == 0 || tw == 0 || th == 0 {
        return Err("dimensões inválidas para o wallpaper".to_owned());
    }
    match placement {
        WallpaperPlacement::Fill => {
            uv::cover(sw, sh, tw, th).ok_or_else(|| "transformação UV fill inválida".to_owned())
        }
        WallpaperPlacement::Fit => {
            uv::contain(sw, sh, tw, th).ok_or_else(|| "transformação UV fit inválida".to_owned())
        }
        WallpaperPlacement::Stretch => Ok(UvTransform {
            scale: [1.0, 1.0],
            offset: [0.0, 0.0],
        }),
        WallpaperPlacement::Center => {
            let scale_x = tw as f64 / sw as f64;
            let scale_y = th as f64 / sh as f64;
            Ok(UvTransform {
                scale: [scale_x as f32, scale_y as f32],
                offset: [(0.5 - scale_x * 0.5) as f32, (0.5 - scale_y * 0.5) as f32],
            })
        }
        WallpaperPlacement::Span => {
            let union = union_rect.unwrap_or(monitor_rect);
            let Some((uw, uh)) = rect_dimensions(union) else {
                return Err("dimensões da união de monitores inválidas".to_owned());
            };
            let base = uv::cover(sw, sh, uw, uh)
                .ok_or_else(|| "transformação UV span inválida".to_owned())?;
            let rel_x = (monitor_rect.left - union.left) as f64 / f64::from(uw);
            let rel_y = (monitor_rect.top - union.top) as f64 / f64::from(uh);
            let rel_w = (monitor_rect.right - monitor_rect.left) as f64 / f64::from(uw);
            let rel_h = (monitor_rect.bottom - monitor_rect.top) as f64 / f64::from(uh);
            Ok(UvTransform {
                scale: [
                    (base.scale[0] * rel_w as f32) as f32,
                    (base.scale[1] * rel_h as f32) as f32,
                ],
                offset: [
                    (base.offset[0] + base.scale[0] * rel_x as f32) as f32,
                    (base.offset[1] + base.scale[1] * rel_y as f32) as f32,
                ],
            })
        }
    }
}

struct WorkerOutput {
    index: usize,
    result: Result<FrameStats, String>,
}

struct SpawnedWorker {
    index: usize,
    join: Option<JoinHandle<()>>,
    hwnd: Arc<Mutex<Option<usize>>>,
}

struct HwndSlotGuard(Arc<Mutex<Option<usize>>>);

impl Drop for HwndSlotGuard {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = None;
    }
}

fn lock_slot(slot: &Mutex<Option<usize>>) -> std::sync::MutexGuard<'_, Option<usize>> {
    slot.lock().unwrap_or_else(|error| error.into_inner())
}

enum MediaSource {
    Image(Arc<RgbaImage>),
    Video {
        decoder: Mp4Decoder,
        dimensions: (u32, u32),
        next: Option<RgbaImage>,
    },
    Gif {
        gif: GifImage,
        index: usize,
        next_change: Instant,
    },
}

impl MediaSource {
    fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Image(image) => (image.width, image.height),
            Self::Video { dimensions, .. } => *dimensions,
            Self::Gif { gif, .. } => (gif.width, gif.height),
        }
    }
}

/// Devolve a resolução-alvo para pré-redimensionamento quando o prescale está
/// ativo, o placement é Fill e a fonte é maior do que o monitor. Noutros casos
/// devolve `None` (mantém a resolução nativa e o mapeamento UV existente).
fn prescale_target(
    options: &WallpaperOptions,
    source: (u32, u32),
    target: (u32, u32),
) -> Option<(u32, u32)> {
    if !options.prescale || options.placement != WallpaperPlacement::Fill {
        return None;
    }
    let (source_w, source_h) = source;
    let (target_w, target_h) = target;
    if target_w == 0 || target_h == 0 || (source_w <= target_w && source_h <= target_h) {
        return None;
    }
    Some((target_w, target_h))
}

#[allow(clippy::too_many_arguments)]
fn spawn_monitor_worker(
    index: usize,
    monitor_handle: usize,
    rect: Rect,
    width: u32,
    height: u32,
    options: Arc<WallpaperOptions>,
    union: Option<Rect>,
    duration: Option<Duration>,
    paused: Arc<AtomicBool>,
    audio_control: Arc<AudioControl>,
    announce: bool,
    finished_sender: mpsc::Sender<WorkerOutput>,
) -> Result<(SpawnedWorker, (u32, u32)), String> {
    let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
    let hwnd = Arc::new(Mutex::new(None));
    let worker_hwnd = Arc::clone(&hwnd);
    let join = thread::Builder::new()
        .name(format!("paperpc-wallpaper-{}", index + 1))
        .spawn(move || {
            run_wallpaper_monitor(
                index,
                monitor_handle,
                rect,
                width,
                height,
                options,
                union,
                duration,
                paused,
                audio_control,
                announce,
                worker_hwnd,
                ready_sender,
                finished_sender,
            )
        })
        .map_err(|error| format!("Não foi possível iniciar o monitor {}: {error}", index + 1))?;

    let mut worker = SpawnedWorker {
        index,
        join: Some(join),
        hwnd,
    };
    match ready_receiver.recv() {
        Ok(Ok(texture_size)) => Ok((worker, texture_size)),
        Ok(Err(error)) => {
            if let Some(join) = worker.join.take() {
                let _ = join.join();
            }
            Err(error)
        }
        Err(error) => {
            if let Some(join) = worker.join.take() {
                let _ = join.join();
            }
            Err(format!(
                "O processo do monitor {} terminou durante a inicialização: {error}",
                index + 1
            ))
        }
    }
}

fn shutdown_workers(workers: &mut [SpawnedWorker]) -> Result<(), String> {
    let mut first_error = None;
    for worker in workers.iter() {
        if worker.join.as_ref().is_some_and(|join| !join.is_finished()) {
            if let Some(handle) = *lock_slot(&worker.hwnd) {
                if let Err(error) = request_close_window_handle(handle) {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
    }
    for worker in workers.iter_mut() {
        if let Some(join) = worker.join.take() {
            if join.join().is_err() && first_error.is_none() {
                first_error = Some(format!(
                    "O processo de wallpaper do monitor {} terminou inesperadamente.",
                    worker.index + 1
                ));
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_wallpaper_monitor(
    index: usize,
    monitor_handle: usize,
    rect: Rect,
    width: u32,
    height: u32,
    options: Arc<WallpaperOptions>,
    union: Option<Rect>,
    duration: Option<Duration>,
    paused: Arc<AtomicBool>,
    audio_control: Arc<AudioControl>,
    announce: bool,
    hwnd_slot: Arc<Mutex<Option<usize>>>,
    ready_sender: mpsc::SyncSender<Result<(u32, u32), String>>,
    finished_sender: mpsc::Sender<WorkerOutput>,
) {
    let slot_guard = HwndSlotGuard(Arc::clone(&hwnd_slot));
    let started = Instant::now();
    let is_video = is_video_path(&options.path);
    let is_static_image = !is_video && !is_gif_path(&options.path);
    let frame_interval = if is_static_image {
        Duration::from_millis(33)
    } else {
        options.frame_interval(is_video)
    };
    let mut audio: Option<VideoAudio> = None;
    let mut audio_started = false;
    let mut current_rect = rect;
    let mut first_attempt = true;

    let final_result = loop {
        let setup = (|| {
            set_per_monitor_dpi_awareness()?;
            let window = Window::new_wallpaper(current_rect)?;
            let mut renderer = unsafe {
                GpuRenderer::new_with_preferences(
                    window.handle(),
                    width,
                    height,
                    options.renderer_preferences(),
                )
            }?;
            let effect = if WALLPAPER_EFFECTS.contains(&options.effect.as_str()) {
                effect_index(&options.effect)
            } else {
                0
            };
            renderer.set_effect(effect);
            let source = if is_video_path(&options.path) {
                let mut decoder = Mp4Decoder::open(&options.path)?;
                let mut frame = decoder.next_frame()?;
                let next = if options.decode == WallpaperDecode::SyncZero {
                    decoder.next_frame().ok()
                } else {
                    None
                };
                if let Some((target_w, target_h)) =
                    prescale_target(&options, (frame.width, frame.height), (width, height))
                {
                    frame = frame.fit_to_resolution(
                        target_w,
                        target_h,
                        ImageFit::Cover,
                        [0, 0, 0, 255],
                    )?;
                }
                let dimensions = (frame.width, frame.height);
                renderer.upload(&frame)?;
                MediaSource::Video {
                    decoder,
                    dimensions,
                    next,
                }
            } else if is_gif_path(&options.path) {
                let gif = decode_gif_file(&options.path)?;
                let delay = gif
                    .frames
                    .first()
                    .map(|frame| frame.delay_ms)
                    .unwrap_or(100);
                renderer.upload(&gif.frames[0].image)?;
                MediaSource::Gif {
                    gif,
                    index: 0,
                    next_change: Instant::now() + Duration::from_millis(u64::from(delay)),
                }
            } else {
                let image = Arc::new(load_source(&options.path)?);
                renderer.upload(&image)?;
                MediaSource::Image(image)
            };
            let texture_size = source.dimensions();
            Ok((window, renderer, source, texture_size))
        })();
        let (window, renderer, source, texture_size) = match setup {
            Ok(resources) => resources,
            Err(error) => {
                if first_attempt {
                    let _ = ready_sender.send(Err(error));
                    return;
                }
                break Err(error);
            }
        };
        if !audio_started {
            audio_started = true;
            audio = match VideoAudio::start(
                &options.path,
                options.volume,
                is_video && options.sound,
                Arc::clone(&audio_control),
            ) {
                Ok(audio) => audio,
                Err(error) => {
                    if first_attempt {
                        let _ = ready_sender.send(Err(error));
                        return;
                    }
                    break Err(error);
                }
            };
        }
        *lock_slot(&hwnd_slot) = Some(window.handle() as usize);
        if first_attempt {
            if ready_sender.send(Ok(texture_size)).is_err() {
                return;
            }
            first_attempt = false;
        }

        let iteration_duration =
            duration.map(|duration| duration.saturating_sub(started.elapsed()));
        let result = {
            let state = std::cell::RefCell::new((renderer, source));
            let current_rect_cell = std::cell::Cell::new(current_rect);
            let image_dirty = std::cell::Cell::new(true);
            let last_image_size = std::cell::Cell::new((0u32, 0u32));
            let last_image_draw = std::cell::Cell::new(None::<Instant>);
            let options_for_facts = Arc::clone(&options);
            let last_cover_check = std::cell::Cell::new(
                Instant::now()
                    .checked_sub(Duration::from_millis(200))
                    .unwrap_or_else(Instant::now),
            );
            let last_visible = std::cell::RefCell::new(vec![current_rect]);
            let dirty_chunks =
                std::cell::RefCell::new(std::collections::VecDeque::<(u32, u32, u32, u32)>::new());
            let full_redraw = std::cell::Cell::new(true);
            let mut was_paused = true;
            let mut prepare = |audio: &mut Option<VideoAudio>| -> Result<bool, String> {
                let user_paused = paused.load(Ordering::Acquire);
                let input = collect_visibility_with_pause(window.handle(), user_paused);
                let coverage_empty = last_visible.borrow().is_empty();
                let effective_paused = user_paused
                    || matches!(input.presence, Presence::Hidden | Presence::Fullscreen)
                    || coverage_empty;
                if !effective_paused && was_paused {
                    image_dirty.set(true);
                }
                was_paused = effective_paused;
                if let Some(audio) = audio.as_mut() {
                    audio.apply_state(effective_paused);
                }
                if !window.take_geometry_change() {
                    return Ok(true);
                }
                let current = monitor_rect_from_handle(monitor_handle);
                match plan_monitor_change(current_rect_cell.get(), current)? {
                    MonitorChange::Released => {
                        if announce {
                            println!(
                                "Monitor {} removido; worker terminado e janela libertada.",
                                index + 1
                            );
                        }
                        Ok(false)
                    }
                    MonitorChange::Unchanged => Ok(true),
                    MonitorChange::Moved { rect } | MonitorChange::Resized { rect, .. } => {
                        window.fit_to_monitor(rect)?;
                        current_rect_cell.set(rect);
                        *last_visible.borrow_mut() = vec![rect];
                        dirty_chunks.borrow_mut().clear();
                        full_redraw.set(true);
                        last_cover_check.set(
                            Instant::now()
                                .checked_sub(Duration::from_millis(200))
                                .unwrap_or_else(Instant::now),
                        );
                        image_dirty.set(true);
                        Ok(true)
                    }
                }
            };
            let facts = |hwnd| {
                let mut input = collect_visibility_with_pause(hwnd, paused.load(Ordering::Acquire));
                if input.presence != Presence::Hidden {
                    if last_cover_check.get().elapsed() >= Duration::from_millis(100) {
                        let monitor = current_rect_cell.get();
                        let covers = paperpc_platform_windows::coverage::covering_rects(
                            monitor,
                            &[hwnd],
                            options_for_facts.taskbar_transparent,
                        );
                        let visible =
                            paperpc_platform_windows::coverage::visible_regions(monitor, &covers);
                        let changed = {
                            let previous = last_visible.borrow();
                            *previous != visible
                        };
                        if changed {
                            let previous = last_visible.borrow().clone();
                            let mut newly = visible.clone();
                            for old_rect in &previous {
                                newly =
                                    paperpc_platform_windows::coverage::subtract(&newly, *old_rect);
                            }
                            if !newly.is_empty() {
                                let mut queue = dirty_chunks.borrow_mut();
                                for region in newly {
                                    enqueue_redraw_chunks(&mut queue, region, monitor);
                                }
                                full_redraw.set(false);
                                image_dirty.set(true);
                            }
                            *last_visible.borrow_mut() = visible;
                        }
                        last_cover_check.set(Instant::now());
                    }
                    let empty = last_visible.borrow().is_empty();
                    input.presence = if empty {
                        Presence::Fullscreen
                    } else {
                        Presence::Visible
                    };
                }
                input
            };
            let mut draw = || {
                let (current_width, current_height) = window.client_size();
                if current_width == 0 || current_height == 0 {
                    return Ok(());
                }
                let mut state = state.borrow_mut();
                let (renderer, source) = &mut *state;
                let static_image = matches!(source, MediaSource::Image(_));
                if static_image {
                    let now = Instant::now();
                    let size_changed = last_image_size.get() != (current_width, current_height);
                    let periodic = last_image_draw.get().map_or(true, |last| {
                        now.duration_since(last) >= Duration::from_millis(500)
                    });
                    if !image_dirty.get() && !size_changed && !periodic {
                        return Ok(());
                    }
                }
                match source {
                    MediaSource::Video {
                        decoder,
                        dimensions,
                        next,
                    } => {
                        let mut frame = match next.take() {
                            Some(frame) => frame,
                            None => decoder.next_frame()?,
                        };
                        if options.decode == WallpaperDecode::SyncZero {
                            *next = decoder.next_frame().ok();
                        }
                        if let Some((target_w, target_h)) = prescale_target(
                            &options,
                            (frame.width, frame.height),
                            (current_width, current_height),
                        ) {
                            frame = frame.fit_to_resolution(
                                target_w,
                                target_h,
                                ImageFit::Cover,
                                [0, 0, 0, 255],
                            )?;
                        }
                        *dimensions = (frame.width, frame.height);
                        renderer.upload(&frame)?;
                    }
                    MediaSource::Gif {
                        gif,
                        index,
                        next_change,
                    } => {
                        if gif.frames.len() > 1 && Instant::now() >= *next_change {
                            *index = (*index + 1) % gif.frames.len();
                            renderer.upload(&gif.frames[*index].image)?;
                            let delay = u64::from(gif.frames[*index].delay_ms.max(20));
                            *next_change = Instant::now() + Duration::from_millis(delay);
                        }
                    }
                    MediaSource::Image(_) => {}
                }
                let source_dimensions = source.dimensions();
                renderer.resize(current_width, current_height);
                let transform = placement_uv(
                    source_dimensions,
                    (current_width, current_height),
                    options.placement,
                    current_rect_cell.get(),
                    union,
                )?;
                let monitor = current_rect_cell.get();
                let visible_regions: Vec<(u32, u32, u32, u32)> = last_visible
                    .borrow()
                    .iter()
                    .filter_map(|region| {
                        let x = (region.left - monitor.left).max(0) as u32;
                        let y = (region.top - monitor.top).max(0) as u32;
                        let width = (region.right - region.left).max(0) as u32;
                        let height = (region.bottom - region.top).max(0) as u32;
                        (width > 0 && height > 0).then_some((x, y, width, height))
                    })
                    .collect();
                let has_pending_chunks = !dirty_chunks.borrow().is_empty();
                let regions: Vec<(u32, u32, u32, u32)> =
                    if static_image && !full_redraw.get() && has_pending_chunks {
                        let mut queue = dirty_chunks.borrow_mut();
                        let take = REDRAW_CHUNKS_PER_FRAME.min(queue.len());
                        let mut batch = Vec::with_capacity(take);
                        for _ in 0..take {
                            if let Some(tile) = queue.pop_front() {
                                batch.push(tile);
                            }
                        }
                        batch
                    } else {
                        if static_image {
                            dirty_chunks.borrow_mut().clear();
                            full_redraw.set(false);
                        }
                        visible_regions
                    };
                let result = if regions.is_empty() {
                    Ok(())
                } else {
                    renderer.render_regions(transform, started.elapsed().as_secs_f32(), &regions)
                };
                if static_image && result.is_ok() {
                    if dirty_chunks.borrow().is_empty() {
                        image_dirty.set(false);
                        last_image_size.set((current_width, current_height));
                        last_image_draw.set(Some(Instant::now()));
                    }
                }
                result
            };
            let result = window.run_with_renderer_controlled_timed(
                iteration_duration,
                frame_interval,
                facts,
                || prepare(&mut audio),
                &mut draw,
            );
            current_rect = current_rect_cell.get();
            result
        };
        drop(window);
        match result {
            Ok(stats) => break Ok(stats),
            Err(error) if error == WALLPAPER_PARENT_LOST => {
                if announce {
                    println!(
                        "Monitor {}: parent do wallpaper perdido; a recriar janela.",
                        index + 1
                    );
                }
                continue;
            }
            Err(error) => break Err(error),
        }
    };
    drop(slot_guard);
    let _ = finished_sender.send(WorkerOutput {
        index,
        result: final_result,
    });
}

/// Executa `paperpc render wallpaper` na CLI até terminar a duração, todos os
/// monitores serem removidos ou ocorrer uma falha (que termina os restantes).
pub fn run_cli(path: &Path, contain: bool, duration: Option<Duration>) -> ExitCode {
    let mut config = WallpaperConfig::default();
    config.path = Some(path.to_string_lossy().into_owned());
    if contain {
        config.placement = WallpaperPlacement::Fit;
    }
    let mut options = WallpaperOptions::from_config(&config, true);
    options.display = "all".to_owned();
    let monitor_list = match load_monitors() {
        Ok(list) => list,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let selected: Vec<&Monitor> = monitor_list.iter().collect();
    let union = union_rect(&selected);
    let options = Arc::new(options);
    let paused = Arc::new(AtomicBool::new(false));
    let (finished_sender, finished_receiver) = mpsc::channel();
    let mut workers = Vec::with_capacity(selected.len());
    for (index, monitor) in selected.iter().enumerate() {
        let rect = monitor.rect;
        let Some((width, height)) = rect_dimensions(rect) else {
            eprintln!("Dimensões inválidas para o monitor {}.", index + 1);
            let _ = shutdown_workers(&mut workers);
            return ExitCode::FAILURE;
        };
        match spawn_monitor_worker(
            index,
            monitor.handle as usize,
            rect,
            width,
            height,
            Arc::clone(&options),
            union,
            duration,
            Arc::clone(&paused),
            Arc::new(AudioControl::new(options.volume, false)),
            true,
            finished_sender.clone(),
        ) {
            Ok((worker, texture_size)) => {
                println!(
                    "Monitor {} pronto: {}x{} em ({}, {}); textura {}x{}.",
                    index + 1,
                    width,
                    height,
                    rect.left,
                    rect.top,
                    texture_size.0,
                    texture_size.1
                );
                workers.push(worker);
            }
            Err(error) => {
                eprintln!("Não foi possível iniciar o monitor {}: {error}", index + 1);
                let _ = shutdown_workers(&mut workers);
                return ExitCode::FAILURE;
            }
        }
    }
    drop(finished_sender);

    match duration {
        Some(duration) => println!(
            "Wallpaper ativo em {} monitor(es) durante {} s.",
            workers.len(),
            duration.as_secs()
        ),
        None => println!(
            "Wallpaper ativo em {} monitor(es). Prima Ctrl+C para terminar.",
            workers.len()
        ),
    }

    let mut remaining = workers.len();
    let mut exit_code = ExitCode::SUCCESS;
    loop {
        match finished_receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(output) => {
                let worker = &mut workers[output.index];
                if let Some(join) = worker.join.take() {
                    if join.join().is_err() {
                        eprintln!(
                            "O processo de wallpaper do monitor {} terminou inesperadamente.",
                            output.index + 1
                        );
                        exit_code = ExitCode::FAILURE;
                    }
                }
                let label = format!("Wallpaper GPU terminado no monitor {}", output.index + 1);
                let worker_exit_code = match output.result {
                    Ok(stats) => report_render_stats(&label, stats),
                    Err(error) => {
                        eprintln!(
                            "Falha no wallpaper GPU do monitor {}: {error}",
                            output.index + 1
                        );
                        ExitCode::FAILURE
                    }
                };
                if worker_exit_code == ExitCode::FAILURE {
                    exit_code = ExitCode::FAILURE;
                }
                remaining -= 1;
                if exit_code == ExitCode::FAILURE && remaining > 0 {
                    let _ = shutdown_workers(&mut workers);
                    return exit_code;
                }
                if remaining == 0 {
                    return exit_code;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                eprintln!("Todos os processos de wallpaper terminaram sem relatório.");
                let _ = shutdown_workers(&mut workers);
                return ExitCode::FAILURE;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let mut panicked = false;
                for (index, worker) in workers.iter_mut().enumerate() {
                    if worker.join.as_ref().is_some_and(JoinHandle::is_finished) {
                        if let Some(join) = worker.join.take() {
                            if join.join().is_err() {
                                eprintln!(
                                    "O processo de wallpaper do monitor {} terminou inesperadamente.",
                                    index + 1
                                );
                                panicked = true;
                            }
                        }
                    }
                }
                if panicked {
                    let _ = shutdown_workers(&mut workers);
                    return ExitCode::FAILURE;
                }
            }
        }
    }
}

/// Estado observável do host de wallpaper da UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperStatus {
    pub total: usize,
    pub running: usize,
    pub paused: bool,
    pub error: Option<String>,
}

impl WallpaperStatus {
    pub fn active(&self) -> bool {
        self.running > 0
    }
}

struct WallpaperSession {
    paused: Arc<AtomicBool>,
    audio_control: Arc<AudioControl>,
    workers: Vec<SpawnedWorker>,
    finished_receiver: mpsc::Receiver<WorkerOutput>,
    finished_count: usize,
}

/// Host em processo usado pela UI e pela bandeja. Não arranca por omissão:
/// só `start` cria janelas e workers, `stop` termina e junta todos.
#[derive(Default)]
pub struct WallpaperHost {
    session: Option<WallpaperSession>,
    last_total: usize,
    last_error: Option<String>,
    pending_start: Option<mpsc::Receiver<Result<WallpaperSession, String>>>,
    pending_cancel: Option<Arc<AtomicBool>>,
}

impl WallpaperHost {
    pub fn new() -> Self {
        Self::default()
    }

    fn validate_options(options: &WallpaperOptions) -> Result<(), String> {
        if options.path.as_os_str().is_empty() {
            return Err("Escolhe um ficheiro BMP, PNG, JPEG ou MP4.".to_owned());
        }
        if !options.path.is_file() {
            return Err(format!(
                "Ficheiro de wallpaper inexistente: {}",
                options.path.display()
            ));
        }
        if !is_supported_media(&options.path) {
            return Err(
                "Formato não suportado: usa imagem (BMP/PNG/JPEG), GIF ou vídeo (MP4/M4V/MOV/WMV/AVI/MKV/WebM/MPG/MPEG/TS/M2TS)."
                    .to_owned(),
            );
        }
        if !WALLPAPER_EFFECTS.contains(&options.effect.as_str()) {
            return Err(format!("Efeito desconhecido: {}", options.effect));
        }
        Ok(())
    }

    fn build_session(options: &WallpaperOptions) -> Result<WallpaperSession, String> {
        let monitor_list = load_monitors()?;
        let selected = select_monitors(&monitor_list, &options.display)?;
        let union = union_rect(&selected);
        let options = Arc::new(options.clone());
        let paused = Arc::new(AtomicBool::new(false));
        let audio_control = Arc::new(AudioControl::new(options.volume, false));
        let (finished_sender, finished_receiver) = mpsc::channel();
        let mut workers = Vec::with_capacity(selected.len());
        for (index, monitor) in selected.iter().enumerate() {
            let rect = monitor.rect;
            let Some((width, height)) = rect_dimensions(rect) else {
                let _ = shutdown_workers(&mut workers);
                return Err(format!("Dimensões inválidas para o monitor {}.", index + 1));
            };
            match spawn_monitor_worker(
                index,
                monitor.handle as usize,
                rect,
                width,
                height,
                Arc::clone(&options),
                union,
                None,
                Arc::clone(&paused),
                Arc::clone(&audio_control),
                false,
                finished_sender.clone(),
            ) {
                Ok((worker, _)) => workers.push(worker),
                Err(error) => {
                    let _ = shutdown_workers(&mut workers);
                    return Err(error);
                }
            }
        }
        drop(finished_sender);
        if workers.is_empty() {
            return Err("Nenhum monitor disponível para o wallpaper.".to_owned());
        }
        Ok(WallpaperSession {
            paused,
            audio_control,
            workers,
            finished_receiver,
            finished_count: 0,
        })
    }

    pub fn start_with_options(&mut self, options: &WallpaperOptions) -> Result<(), String> {
        if self.session.is_some() || self.pending_start.is_some() {
            return Err("Já existe um wallpaper ativo; para-o antes de iniciar outro.".to_owned());
        }
        Self::validate_options(options)?;
        let session = Self::build_session(options)?;
        self.last_total = session.workers.len();
        self.last_error = None;
        self.session = Some(session);
        Ok(())
    }

    /// Arranca o wallpaper num fio separado para não bloquear a UI durante a
    /// inicialização da GPU/descodificação; o resultado é recolhido em `poll`.
    pub fn start_with_options_async(&mut self, options: &WallpaperOptions) -> Result<(), String> {
        if self.session.is_some() || self.pending_start.is_some() {
            return Err("Já existe um wallpaper ativo; para-o antes de iniciar outro.".to_owned());
        }
        Self::validate_options(options)?;
        let options = options.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_for_thread = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("paperpc-wallpaper-start".to_owned())
            .spawn(move || {
                let result = Self::build_session(&options);
                let result = match result {
                    Ok(mut session) if cancel_for_thread.load(Ordering::Acquire) => {
                        let _ = shutdown_workers(&mut session.workers);
                        Err("arranque do wallpaper cancelado".to_owned())
                    }
                    other => other,
                };
                let _ = tx.send(result);
            })
            .map_err(|error| {
                format!("não foi possível iniciar o arranque do wallpaper: {error}")
            })?;
        self.pending_cancel = Some(cancel);
        self.pending_start = Some(rx);
        self.last_error = None;
        Ok(())
    }

    pub fn is_starting(&self) -> bool {
        self.pending_start.is_some()
    }

    pub fn stop(&mut self) -> Result<(), String> {
        if let Some(cancel) = self.pending_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        if let Some(receiver) = self.pending_start.take() {
            // O arranque pode ainda estar a criar a sessão; um fio de limpeza
            // espera pelo resultado e fecha os workers se eles chegarem.
            let _ = thread::Builder::new()
                .name("paperpc-wallpaper-cancel".to_owned())
                .spawn(move || {
                    if let Ok(Ok(mut session)) = receiver.recv() {
                        let _ = shutdown_workers(&mut session.workers);
                    }
                });
        }
        let Some(mut session) = self.session.take() else {
            return Ok(());
        };
        self.last_total = session.workers.len();
        shutdown_workers(&mut session.workers)
    }

    pub fn set_paused(&mut self, paused: bool) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        session.paused.store(paused, Ordering::Release);
        true
    }

    pub fn toggle_pause(&mut self) -> bool {
        let next = self
            .session
            .as_ref()
            .is_some_and(|session| !session.paused.load(Ordering::Acquire));
        if self.set_paused(next) {
            next
        } else {
            false
        }
    }

    /// Mudo global em tempo real, disponível para a bandeja mesmo com a janela
    /// principal em segundo plano. Não altera `wallpaper.sound`/volume guardados.
    pub fn toggle_mute(&self) -> Option<bool> {
        self.session
            .as_ref()
            .map(|session| session.audio_control.toggle_muted())
    }

    pub fn is_muted(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.audio_control.is_muted())
    }

    pub fn set_volume(&self, volume: u8) {
        if let Some(session) = &self.session {
            session.audio_control.set_volume(volume);
        }
    }

    /// Recolhe workers terminados (por exemplo, monitor removido ou falha) e
    /// liberta o estado quando todos terminaram.
    pub fn poll(&mut self) -> WallpaperStatus {
        let mut pending_result = None;
        if let Some(receiver) = self.pending_start.as_ref() {
            match receiver.try_recv() {
                Ok(result) => pending_result = Some(result),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_start = None;
                    self.pending_cancel = None;
                    self.last_error =
                        Some("o arranque do wallpaper terminou sem resposta".to_owned());
                }
            }
        }
        if let Some(result) = pending_result {
            let cancel = self
                .pending_cancel
                .take()
                .is_some_and(|flag| flag.load(Ordering::Acquire));
            self.pending_start = None;
            match result {
                Ok(mut session) if !cancel && self.session.is_none() => {
                    self.last_total = session.workers.len();
                    self.last_error = None;
                    self.session = Some(session);
                }
                Ok(mut session) => {
                    let _ = shutdown_workers(&mut session.workers);
                    self.last_total = 0;
                    if cancel {
                        self.last_error = None;
                    }
                }
                Err(error) if !cancel => {
                    self.last_error = Some(error);
                }
                Err(_) => {}
            }
        }
        if let Some(mut session) = self.session.take() {
            loop {
                match session.finished_receiver.try_recv() {
                    Ok(output) => {
                        let worker = &mut session.workers[output.index];
                        if let Some(join) = worker.join.take() {
                            if join.join().is_err() && self.last_error.is_none() {
                                self.last_error = Some(format!(
                                    "O processo de wallpaper do monitor {} terminou inesperadamente.",
                                    output.index + 1
                                ));
                            }
                        }
                        match output.result {
                            Ok(stats) if stats.failed_draws > 0 || stats.last_error.is_some() => {
                                if self.last_error.is_none() {
                                    let detail = stats
                                        .last_error
                                        .unwrap_or_else(|| "falha de desenho".to_owned());
                                    self.last_error =
                                        Some(format!("Monitor {}: {detail}", output.index + 1));
                                }
                            }
                            Ok(_) => {}
                            Err(error) => {
                                if self.last_error.is_none() {
                                    self.last_error =
                                        Some(format!("Monitor {}: {error}", output.index + 1));
                                }
                            }
                        }
                        session.finished_count += 1;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => break,
                }
            }
            if session.finished_count >= session.workers.len() {
                self.session = None;
            } else {
                self.session = Some(session);
            }
        }

        if let Some(session) = &self.session {
            WallpaperStatus {
                total: session.workers.len(),
                running: session.workers.len() - session.finished_count,
                paused: session.paused.load(Ordering::Acquire),
                error: self.last_error.clone(),
            }
        } else {
            WallpaperStatus {
                total: self.last_total,
                running: 0,
                paused: false,
                error: self.last_error.clone(),
            }
        }
    }
}

impl Drop for WallpaperHost {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("Não foi possível terminar o wallpaper: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prescale_only_when_fill_and_source_is_larger() {
        let mut options = WallpaperOptions::default();
        options.prescale = true;
        options.placement = WallpaperPlacement::Fill;
        // 4K -> 1080p deve redimensionar.
        assert_eq!(
            prescale_target(&options, (3840, 2160), (1920, 1080)),
            Some((1920, 1080))
        );
        // Fonte mais pequena que o alvo: não faz upscale.
        assert_eq!(prescale_target(&options, (1280, 720), (1920, 1080)), None);
        // Placement diferente de Fill: desligado.
        options.placement = WallpaperPlacement::Fit;
        assert_eq!(prescale_target(&options, (3840, 2160), (1920, 1080)), None);
        options.placement = WallpaperPlacement::Stretch;
        assert_eq!(prescale_target(&options, (3840, 2160), (1920, 1080)), None);
        // Prescale desligado.
        options.placement = WallpaperPlacement::Fill;
        options.prescale = false;
        assert_eq!(prescale_target(&options, (3840, 2160), (1920, 1080)), None);
    }

    fn rect(left: i32, top: i32, width: i32, height: i32) -> Rect {
        Rect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    #[test]
    fn common_resolutions_with_negative_origins_are_measured_physically() {
        for (width, height) in [(1920, 1080), (2560, 1440), (3840, 2160)] {
            let monitor = rect(-width / 2, -height, width, height);
            assert_eq!(
                rect_dimensions(monitor),
                Some((width as u32, height as u32))
            );
        }
    }

    #[test]
    fn different_sized_monitors_keep_independent_geometry() {
        let full_hd = rect(0, 0, 1920, 1080);
        let qhd = rect(-2560, -200, 2560, 1440);
        let uhd = rect(1920, 0, 3840, 2160);
        assert_eq!(rect_dimensions(full_hd), Some((1920, 1080)));
        assert_eq!(rect_dimensions(qhd), Some((2560, 1440)));
        assert_eq!(rect_dimensions(uhd), Some((3840, 2160)));

        let resized_qhd = rect(-1920, 0, 1920, 1080);
        assert_eq!(
            plan_monitor_change(qhd, Some(resized_qhd)),
            Ok(MonitorChange::Resized {
                rect: resized_qhd,
                previous: (2560, 1440),
                current: (1920, 1080),
            })
        );
        assert_eq!(
            plan_monitor_change(full_hd, Some(full_hd)),
            Ok(MonitorChange::Unchanged)
        );
        assert_eq!(
            plan_monitor_change(uhd, Some(uhd)),
            Ok(MonitorChange::Unchanged)
        );
    }

    #[test]
    fn moving_without_resolution_change_does_not_require_texture_reload() {
        let before = rect(0, 0, 1920, 1080);
        let after = rect(-1920, 0, 1920, 1080);
        assert_eq!(
            plan_monitor_change(before, Some(after)),
            Ok(MonitorChange::Moved { rect: after })
        );
    }

    #[test]
    fn removed_monitor_releases_its_worker() {
        let before = rect(-1920, 0, 1920, 1080);
        assert_eq!(
            plan_monitor_change(before, None),
            Ok(MonitorChange::Released)
        );
    }

    #[test]
    fn placement_modes_keep_expected_geometry() {
        let source = (1600u32, 1200u32);
        let target = (1920u32, 1080u32);
        let monitor = rect(0, 0, 1920, 1080);
        let fill = placement_uv(source, target, WallpaperPlacement::Fill, monitor, None).unwrap();
        let fit = placement_uv(source, target, WallpaperPlacement::Fit, monitor, None).unwrap();
        let stretch =
            placement_uv(source, target, WallpaperPlacement::Stretch, monitor, None).unwrap();
        let center =
            placement_uv(source, target, WallpaperPlacement::Center, monitor, None).unwrap();
        assert_eq!(stretch.scale, [1.0, 1.0]);
        assert_eq!(stretch.offset, [0.0, 0.0]);
        assert_ne!(fill, fit);
        assert!((center.scale[0] - 1920.0 / 1600.0).abs() < 1e-4);
    }

    #[test]
    fn span_uses_union_of_monitors() {
        let left = rect(0, 0, 1920, 1080);
        let right = rect(1920, 0, 1920, 1080);
        let union = rect(0, 0, 3840, 1080);
        let left_uv = placement_uv(
            (3840, 1080),
            (1920, 1080),
            WallpaperPlacement::Span,
            left,
            Some(union),
        )
        .unwrap();
        let right_uv = placement_uv(
            (3840, 1080),
            (1920, 1080),
            WallpaperPlacement::Span,
            right,
            Some(union),
        )
        .unwrap();
        assert!((left_uv.scale[0] - 0.5).abs() < 1e-4);
        assert!((right_uv.scale[0] - 0.5).abs() < 1e-4);
        assert!((left_uv.offset[0] - 0.0).abs() < 1e-4);
        assert!((right_uv.offset[0] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn wallpaper_sources_do_not_change_video_mode() {
        let forbidden = [
            concat!("ChangeDisplay", "Settings"),
            concat!("SetDisplay", "Config"),
        ];
        let sources = [
            include_str!("wallpaper.rs"),
            include_str!("main.rs"),
            include_str!("../../../crates/paperpc-platform-windows/src/window.rs"),
        ];
        for source in sources {
            for name in forbidden {
                assert!(
                    !source.contains(name),
                    "encontrada chamada proibida: {name}"
                );
            }
        }
    }
}
