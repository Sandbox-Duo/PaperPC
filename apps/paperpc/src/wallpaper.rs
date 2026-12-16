//! Overlay GPU de wallpaper BMP por monitor, com geometria própria de cada
//! worker, pausa manual separada da política automática e limpeza de janelas.

use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use paperpc_platform_windows::window::{
    collect_visibility_with_pause, monitor_rect_from_handle, monitors, rect_dimensions,
    request_close_window_handle, set_per_monitor_dpi_awareness, FrameStats, Monitor, Rect, Window,
};
use paperpc_renderer::image::{ImageFit as RenderImageFit, RgbaImage};
use paperpc_renderer::{decode_bmp, decode_jpeg, decode_png};
use paperpc_renderer_gpu::GpuRenderer;

use crate::{report_render_stats, wallpaper_uv};

/// Alteração planeada para o monitor de um worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MonitorChange {
    /// O monitor deixou de existir; o worker deve terminar e libertar a janela.
    Released,
    /// O retângulo e a resolução do próprio monitor não mudaram.
    Unchanged,
    /// Mudou apenas a posição/disposição; não é preciso regenerar a textura.
    Moved { rect: Rect },
    /// Mudou a resolução do próprio monitor; a textura tem de ser regenerada.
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

fn fit_image(
    image: &RgbaImage,
    width: u32,
    height: u32,
    contain: bool,
) -> Result<RgbaImage, String> {
    let fit = if contain {
        RenderImageFit::Contain
    } else {
        RenderImageFit::Cover
    };
    image.fit_to_resolution(width, height, fit, [0, 0, 0, 255])
}

fn decode_image_file(path: &Path, bytes: &[u8]) -> Result<RgbaImage, String> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "bmp" => decode_bmp(bytes)
            .map_err(|error| format!("Não foi possível decodificar o BMP: {error}")),
        "png" => decode_png(bytes)
            .map_err(|error| format!("Não foi possível decodificar o PNG: {error}")),
        "jpg" | "jpeg" => decode_jpeg(bytes)
            .map_err(|error| format!("Não foi possível decodificar o JPEG: {error}")),
        _ => Err("formato de imagem não suportado: usa BMP, PNG ou JPEG".to_owned()),
    }
}

fn load_inputs(path: &Path) -> Result<(RgbaImage, Vec<Monitor>), String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("Não foi possível ler a imagem: {error}"))?;
    let image = decode_image_file(path, &bytes)?;
    set_per_monitor_dpi_awareness()
        .map_err(|error| format!("Não foi possível ativar coordenadas DPI por monitor: {error}"))?;
    let monitor_list =
        monitors().map_err(|error| format!("Não foi possível enumerar os monitores: {error}"))?;
    if monitor_list.is_empty() {
        return Err("Não foi possível encontrar um monitor".to_owned());
    }
    Ok((image, monitor_list))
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

#[allow(clippy::too_many_arguments)]
fn spawn_monitor_worker(
    index: usize,
    monitor_handle: usize,
    rect: Rect,
    width: u32,
    height: u32,
    image: Arc<RgbaImage>,
    contain: bool,
    duration: Option<Duration>,
    paused: Arc<AtomicBool>,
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
                image,
                contain,
                duration,
                paused,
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
    image: Arc<RgbaImage>,
    contain: bool,
    duration: Option<Duration>,
    paused: Arc<AtomicBool>,
    announce: bool,
    hwnd_slot: Arc<Mutex<Option<usize>>>,
    ready_sender: mpsc::SyncSender<Result<(u32, u32), String>>,
    finished_sender: mpsc::Sender<WorkerOutput>,
) {
    let slot_guard = HwndSlotGuard(Arc::clone(&hwnd_slot));
    let setup = (|| {
        set_per_monitor_dpi_awareness()?;
        let window = Window::new_wallpaper(rect)?;
        let mut renderer = unsafe { GpuRenderer::new(window.handle(), width, height) }?;
        let monitor_image = fit_image(&image, width, height, contain)?;
        let texture_size = (monitor_image.width, monitor_image.height);
        renderer.upload(&monitor_image)?;
        Ok((window, renderer, texture_size))
    })();
    let (window, renderer, texture_size) = match setup {
        Ok(resources) => resources,
        Err(error) => {
            if ready_sender.send(Err(error)).is_err() && announce {
                eprintln!(
                    "Não foi possível comunicar a falha de inicialização do monitor {}.",
                    index + 1
                );
            }
            return;
        }
    };
    *lock_slot(&hwnd_slot) = Some(window.handle() as usize);
    if ready_sender.send(Ok(texture_size)).is_err() {
        if announce {
            eprintln!(
                "Não foi possível comunicar a inicialização do monitor {}.",
                index + 1
            );
        }
        return;
    }

    let state = std::cell::RefCell::new((renderer, texture_size));
    let mut last_rect = rect;
    // A preparação de uma mudança de geometria corre fora do tempo de desenho.
    let mut prepare = || -> Result<bool, String> {
        if !window.take_geometry_change() {
            return Ok(true);
        }
        let current_rect = monitor_rect_from_handle(monitor_handle);
        match plan_monitor_change(last_rect, current_rect)? {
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
            MonitorChange::Moved { rect } => {
                window.fit_to_monitor(rect)?;
                last_rect = rect;
                Ok(true)
            }
            MonitorChange::Resized { rect, current, .. } => {
                window.fit_to_monitor(rect)?;
                last_rect = rect;
                let monitor_image = fit_image(&image, current.0, current.1, contain)?;
                let mut state = state.borrow_mut();
                let (renderer, texture_size) = &mut *state;
                renderer.upload(&monitor_image)?;
                *texture_size = (monitor_image.width, monitor_image.height);
                if announce {
                    println!(
                        "Monitor {}: geometria alterada; janela e textura ajustadas para {}x{}.",
                        index + 1,
                        texture_size.0,
                        texture_size.1
                    );
                }
                Ok(true)
            }
        }
    };
    let facts = {
        let paused = Arc::clone(&paused);
        move |hwnd| collect_visibility_with_pause(hwnd, paused.load(Ordering::Acquire))
    };
    let mut draw = || {
        let (current_width, current_height) = window.client_size();
        if current_width == 0 || current_height == 0 {
            return Ok(());
        }
        let mut state = state.borrow_mut();
        let (renderer, texture_size) = &mut *state;
        renderer.resize(current_width, current_height);
        let transform = wallpaper_uv(*texture_size, (current_width, current_height), contain)?;
        renderer.render(transform)
    };
    let result = window.run_with_renderer_controlled(duration, facts, &mut prepare, &mut draw);
    drop(state);
    drop(window);
    drop(slot_guard);
    if finished_sender
        .send(WorkerOutput { index, result })
        .is_err()
        && announce
    {
        eprintln!(
            "Não foi possível comunicar o fim do wallpaper no monitor {}.",
            index + 1
        );
    }
}

/// Executa `paperpc render wallpaper` na CLI até terminar a duração, todos os
/// monitores serem removidos ou ocorrer uma falha (que termina os restantes).
pub fn run_cli(path: &Path, contain: bool, duration: Option<Duration>) -> ExitCode {
    let (image, monitor_list) = match load_inputs(path) {
        Ok(inputs) => inputs,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let image = Arc::new(image);
    let paused = Arc::new(AtomicBool::new(false));
    let (finished_sender, finished_receiver) = mpsc::channel();
    let mut workers = Vec::with_capacity(monitor_list.len());
    for (index, monitor) in monitor_list.iter().enumerate() {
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
            Arc::clone(&image),
            contain,
            duration,
            Arc::clone(&paused),
            true,
            finished_sender.clone(),
        ) {
            Ok((worker, texture_size)) => {
                println!(
                    "Monitor {} pronto: {}x{} em ({}, {}); textura ajustada para {}x{}.",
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
                            // Se terminou normalmente, o relatório fica no
                            // canal e é consumido na iteração seguinte.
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
}

impl WallpaperHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&mut self, path: &Path, contain: bool) -> Result<(), String> {
        if self.session.is_some() {
            return Err("Já existe um wallpaper ativo; para-o antes de iniciar outro.".to_owned());
        }
        let (image, monitor_list) = load_inputs(path)?;
        let image = Arc::new(image);
        let paused = Arc::new(AtomicBool::new(false));
        let (finished_sender, finished_receiver) = mpsc::channel();
        let mut workers = Vec::with_capacity(monitor_list.len());
        for (index, monitor) in monitor_list.iter().enumerate() {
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
                Arc::clone(&image),
                contain,
                None,
                Arc::clone(&paused),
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
        self.last_total = workers.len();
        self.last_error = None;
        self.session = Some(WallpaperSession {
            paused,
            workers,
            finished_receiver,
            finished_count: 0,
        });
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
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

    /// Recolhe workers terminados (por exemplo, monitor removido ou falha) e
    /// liberta o estado quando todos terminaram.
    pub fn poll(&mut self) -> WallpaperStatus {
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
                // Os workers já foram juntados ao consumir os relatórios.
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

        // Redimensionar apenas o monitor QHD não altera o plano dos outros.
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
    fn cover_and_contain_keep_source_aspect_without_distortion() {
        let source = (1600u32, 1200u32); // 4:3
        let source_aspect = source.0 as f64 / source.1 as f64;
        for target in [(1920u32, 1080u32), (2560, 1440), (3840, 2160)] {
            let target_aspect = target.0 as f64 / target.1 as f64;

            // Cover: a janela de origem amostrada tem o aspecto do destino,
            // logo o shader não estica a imagem.
            let cover = wallpaper_uv(source, target, false).unwrap();
            let sampled_width = f64::from(cover.scale[0]) * f64::from(source.0);
            let sampled_height = f64::from(cover.scale[1]) * f64::from(source.1);
            assert!(
                ((sampled_width / sampled_height) - target_aspect).abs() < 1e-4,
                "cover distorceu em {}x{}",
                target.0,
                target.1
            );

            // Contain: a área visível da imagem no ecrã mantém o aspecto da fonte.
            let contain = wallpaper_uv(source, target, true).unwrap();
            let shown_width = f64::from(target.0) / f64::from(contain.scale[0]);
            let shown_height = f64::from(target.1) / f64::from(contain.scale[1]);
            assert!(
                ((shown_width / shown_height) - source_aspect).abs() < 1e-4,
                "contain distorceu em {}x{}",
                target.0,
                target.1
            );
            assert_ne!(cover, contain);
        }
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
