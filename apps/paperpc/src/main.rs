use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use paperpc_config::store::{ConfigStore, ExtensionKind};
use paperpc_config::watch::{fingerprint, Debounce};
use paperpc_config::ImageFit;
use paperpc_core::visibility::{decide, PowerState, Presence, VisibilityInput};
use paperpc_core::widget::{clock_state, Permissions, WidgetState};
use paperpc_core::PRODUCT_NAME;
use paperpc_platform_windows::image::{Fit, StaticImage};
use paperpc_platform_windows::window::{
    collect_visibility, monitors, rect_dimensions, set_per_monitor_dpi_awareness,
    take_geometry_change, FrameStats, Rect, Window,
};
use paperpc_platform_windows::{run_isolated, ProcessLimits};
use paperpc_renderer::decode_bmp;
use paperpc_renderer::frame_loop::RenderLoop;
use paperpc_renderer::image::ImageFit as RenderImageFit;
use paperpc_renderer::surface::Surface;
use paperpc_renderer::uv;
use paperpc_renderer_gpu::GpuRenderer;

mod extension_catalog;
mod plugin;
mod ui;

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Ui,
    Validate(PathBuf),
    Apply(PathBuf),
    Show,
    Watch(PathBuf),
    Doctor(Option<PathBuf>),
    Enable(ExtensionKind, String),
    Disable(ExtensionKind, String),
    Widgets,
    Tree,
    Preview(PathBuf),
    RenderBench,
    RenderGpu(PathBuf),
    RenderWallpaper {
        path: PathBuf,
        contain: bool,
        duration: Option<Duration>,
    },
    /// Comandos internos usados apenas pelo processo isolado; não aparecem em `--help`.
    ValidateWorker(PathBuf),
    ApplyWorker {
        file: PathBuf,
        store: PathBuf,
    },
}

fn main() -> ExitCode {
    match parse_command(std::env::args().skip(1)) {
        Ok(Command::Help) => {
            print_help();
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("{PRODUCT_NAME} {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Command::Ui) => match ui::run(store_path()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Não foi possível iniciar a interface: {error}");
                ExitCode::FAILURE
            }
        },
        Ok(Command::Validate(path)) => {
            let argument = match path.to_str() {
                Some(path) => path,
                None => return invalid_path(),
            };
            run_isolated_worker(&["__validate-worker", argument])
        }
        Ok(Command::Apply(path)) => apply_isolated(&path),
        Ok(Command::Show) => show_config(),
        Ok(Command::Watch(path)) => watch_config(&path),
        Ok(Command::Doctor(source)) => show_diagnosis(source.as_deref()),
        Ok(Command::Enable(kind, id)) => set_extension(kind, &id, true),
        Ok(Command::Disable(kind, id)) => set_extension(kind, &id, false),
        Ok(Command::Widgets) => list_widgets(),
        Ok(Command::Tree) => show_tree(),
        Ok(Command::Preview(path)) => preview_image(&path),
        Ok(Command::RenderBench) => render_bench(),
        Ok(Command::RenderGpu(path)) => render_gpu(&path),
        Ok(Command::RenderWallpaper {
            path,
            contain,
            duration,
        }) => render_wallpaper(&path, contain, duration),
        Ok(Command::ValidateWorker(path)) => validate_and_report(&path),
        Ok(Command::ApplyWorker { file, store }) => apply_and_report(&file, &store),
        Err(argument) => {
            if argument.starts_with("uso:") {
                eprintln!("{argument}");
            } else {
                eprintln!("Argumento desconhecido: {argument}");
            }
            eprintln!("Usa 'paperpc --help' para ver as opções.");
            ExitCode::from(2)
        }
    }
}

fn invalid_path() -> ExitCode {
    eprintln!("O caminho não é UTF-8 válido");
    ExitCode::FAILURE
}

fn store_path() -> PathBuf {
    std::env::var_os("PAPERPC_CONFIG_PATH")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("APPDATA")
                .map(|dir| PathBuf::from(dir).join("PaperPC").join("active.conf"))
        })
        .unwrap_or_else(|| std::env::temp_dir().join("paperpc-active.conf"))
}

fn widget_options_summary(config: &paperpc_config::Config) -> String {
    config
        .widget_options
        .iter()
        .flat_map(|(widget, settings)| {
            settings
                .iter()
                .map(move |(key, value)| format!("{widget}.{key}={value}"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn validate_and_report(path: &Path) -> ExitCode {
    match paperpc_config::validate_file(path) {
        Ok(config) => {
            println!(
                "Configuração válida: schema_version = {}, theme.mode = {}, image.fit = {}, widgets = [{}], widget_options = [{}], plugins = [{}]",
                config.schema_version,
                config.theme.mode.as_str(),
                config.image.fit.as_str(),
                config.widgets.enabled.join(", "),
                widget_options_summary(&config),
                config.plugins.enabled.join(", ")
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Configuração inválida: {error}");
            ExitCode::FAILURE
        }
    }
}

fn apply_and_report(file: &Path, store: &Path) -> ExitCode {
    match ConfigStore::new(store).apply_lua_file(file) {
        Ok(config) => {
            println!(
                "Configuração aplicada: schema_version = {}, theme.mode = {}, image.fit = {}, widgets = [{}], widget_options = [{}], plugins = [{}]",
                config.schema_version,
                config.theme.mode.as_str(),
                config.image.fit.as_str(),
                config.widgets.enabled.join(", "),
                widget_options_summary(&config),
                config.plugins.enabled.join(", ")
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Configuração não aplicada: {error}");
            ExitCode::FAILURE
        }
    }
}

fn show_config() -> ExitCode {
    match ConfigStore::new(store_path()).current() {
        Ok(Some(config)) => {
            println!(
                "Configuração ativa: schema_version = {}, theme.mode = {}, image.fit = {}, widgets = [{}], widget_options = [{}], plugins = [{}]",
                config.schema_version,
                config.theme.mode.as_str(),
                config.image.fit.as_str(),
                config.widgets.enabled.join(", "),
                widget_options_summary(&config),
                config.plugins.enabled.join(", ")
            );
            ExitCode::SUCCESS
        }
        Ok(None) => {
            println!("Sem configuração ativa.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Estado ativo inválido: {error}");
            ExitCode::FAILURE
        }
    }
}

fn extension_kind(value: &str) -> Option<ExtensionKind> {
    match value {
        "widget" | "widgets" => Some(ExtensionKind::Widget),
        "plugin" | "plugins" => Some(ExtensionKind::Plugin),
        _ => None,
    }
}

fn set_extension(kind: ExtensionKind, id: &str, enabled: bool) -> ExitCode {
    let store = ConfigStore::new(store_path());
    let result = if enabled {
        store.enable(kind, id)
    } else {
        store.disable(kind, id)
    };
    match result {
        Ok(config) => {
            let list = match kind {
                ExtensionKind::Widget => &config.widgets,
                ExtensionKind::Plugin => &config.plugins,
            };
            let action = if enabled { "ativado" } else { "desativado" };
            println!(
                "{} '{id}' {action}. Ativos: [{}]",
                kind.label(),
                list.enabled.join(", ")
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "Não foi possível atualizar o {} '{id}': {error}",
                kind.label()
            );
            ExitCode::FAILURE
        }
    }
}

fn list_widgets() -> ExitCode {
    let config = match ConfigStore::new(store_path()).current() {
        Ok(Some(config)) => config,
        Ok(None) => {
            println!("Sem configuração ativa.");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("Estado ativo inválido: {error}");
            return ExitCode::FAILURE;
        }
    };

    if config.widgets.enabled.is_empty() {
        println!("Nenhum widget ativo.");
        return ExitCode::SUCCESS;
    }

    // O Clock é o único widget cuja implementação declarativa existe.
    // Qualquer outro id surge apenas por estar no estado ativo, sem ser
    // assumido um widget/plugin inexistente: é reportado sem estado ativo.
    let granted = Permissions::none();
    for id in &config.widgets.enabled {
        if id == "clock" {
            match clock_state(&config.widgets.enabled, &granted) {
                Ok(WidgetState::Active) => println!("widget {id} (ativo)"),
                Ok(WidgetState::Inactive) => println!("widget {id} (inativo)"),
                Ok(WidgetState::Failed(reason)) => {
                    println!("widget {id} (falhado: {reason})")
                }
                Err(error) => println!("widget {id} (erro: {error})"),
            }
        } else {
            println!("widget {id} (sem estado; sem implementação)");
        }
    }
    ExitCode::SUCCESS
}

fn show_tree() -> ExitCode {
    match ConfigStore::new(store_path()).current() {
        Ok(Some(config)) => {
            println!("Configuração ativa");
            println!("  schema_version = {}", config.schema_version);
            println!("  theme.mode = {}", config.theme.mode.as_str());
            println!("  image.fit = {}", config.image.fit.as_str());
            println!("  widgets:");
            if config.widgets.enabled.is_empty() {
                println!("    (nenhum)");
            }
            for widget in &config.widgets.enabled {
                println!("    - {widget}");
            }
            println!("  widget_options:");
            if config.widget_options.is_empty() {
                println!("    (nenhuma)");
            }
            for (widget, settings) in &config.widget_options {
                println!("    - {widget}");
                for (key, value) in settings {
                    println!("      {key} = {value}");
                }
            }
            println!("  plugins:");
            if config.plugins.enabled.is_empty() {
                println!("    (nenhum)");
            }
            for plugin in &config.plugins.enabled {
                println!("    - {plugin}");
            }
            ExitCode::SUCCESS
        }
        Ok(None) => {
            println!("Sem configuração ativa.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Estado ativo inválido: {error}");
            ExitCode::FAILURE
        }
    }
}

fn show_diagnosis(source: Option<&Path>) -> ExitCode {
    let diagnosis = paperpc_config::diagnose::diagnose(&store_path(), source);
    print!("{diagnosis}");
    if diagnosis.is_healthy() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn apply_isolated(path: &Path) -> ExitCode {
    let argument = match path.to_str() {
        Some(path) => path,
        None => return invalid_path(),
    };
    let store = store_path();
    let store_argument = match store.to_str() {
        Some(store) => store,
        None => return invalid_path(),
    };
    run_isolated_worker(&["__apply-worker", argument, store_argument])
}

fn watch_config(path: &Path) -> ExitCode {
    let seconds = std::env::var("PAPERPC_WATCH_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(30);
    let deadline = Instant::now() + Duration::from_secs(seconds);

    let initial = match fingerprint(path) {
        Ok(initial) => initial,
        Err(error) => {
            eprintln!("Não foi possível observar a configuração: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("A observar '{}' durante {} s.", path.display(), seconds);
    let _ = apply_isolated(path);

    let mut baseline = Some(initial);
    let mut debounce = Debounce::new();
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(200));
        let current = match fingerprint(path) {
            Ok(current) => current,
            Err(_) => continue,
        };
        if let Some(stable) = debounce.observe(current, 2) {
            if baseline.as_ref() != Some(&stable) {
                println!("Alteração detetada; a validar e aplicar.");
                let _ = apply_isolated(path);
                // Mesmo uma versão inválida é registada: não repetimos o erro
                // enquanto o ficheiro não voltar a mudar.
                baseline = Some(stable);
            }
        }
    }

    println!("Observação terminada.");
    ExitCode::SUCCESS
}

fn active_fit() -> Fit {
    match ConfigStore::new(store_path()).current() {
        Ok(Some(config)) => match config.image.fit {
            ImageFit::Cover => Fit::Cover,
            ImageFit::Contain => Fit::Contain,
        },
        Ok(None) | Err(_) => Fit::Cover,
    }
}

fn preview_image(path: &Path) -> ExitCode {
    let image = match StaticImage::load(path) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("Não foi possível carregar a imagem: {error}");
            return ExitCode::FAILURE;
        }
    };
    let window = match Window::new(640, 360, "PaperPC — pré-visualização", true) {
        Ok(window) => window,
        Err(error) => {
            eprintln!("Não foi possível criar a janela: {error}");
            return ExitCode::FAILURE;
        }
    };

    match window.run_with_fit(&image, std::time::Duration::from_secs(2), active_fit()) {
        Ok(()) => {
            println!("Pré-visualização terminada.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Falha na pré-visualização: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Exercita o ciclo com os três estados, sem janela nem configuração.
/// É uma medida do ciclo de rendering, não do custo do backend gráfico.
fn render_bench() -> ExitCode {
    let surface = match Surface::new(640, 360) {
        Some(surface) => surface,
        None => return ExitCode::FAILURE,
    };
    let mut cycle = RenderLoop::new(surface);
    let inputs = [
        VisibilityInput {
            presence: Presence::Visible,
            power: PowerState::Normal,
            user_paused: false,
        },
        VisibilityInput {
            presence: Presence::Visible,
            power: PowerState::LowPower,
            user_paused: false,
        },
        VisibilityInput {
            presence: Presence::Visible,
            power: PowerState::LowPower,
            user_paused: false,
        },
        VisibilityInput {
            presence: Presence::Hidden,
            power: PowerState::Normal,
            user_paused: false,
        },
    ];

    let tick_interval = Duration::from_millis(50);
    let ticks = 32u32;
    let start = Instant::now();
    for index in 0..ticks {
        let state = decide(inputs[(index % 4) as usize]);
        let now = start + tick_interval * (index + 1);
        let _ = cycle.tick(state, now, || Ok(()));
    }

    let stats = cycle.into_stats(tick_interval * ticks);
    println!("Ciclo de rendering — {ticks} ticks com ativo/reduzido (limitado)/pausado");
    println!("{}", stats.summary());
    ExitCode::SUCCESS
}

/// Pré-visualização GPU com o shader WGSL e o ciclo de visibilidade.
fn render_gpu(path: &Path) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("Não foi possível ler a imagem: {error}");
            return ExitCode::FAILURE;
        }
    };
    let image = match decode_bmp(&bytes) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("Não foi possível decodificar o BMP: {error}");
            return ExitCode::FAILURE;
        }
    };
    let window = match Window::new(
        image.width as i32,
        image.height as i32,
        "PaperPC — GPU",
        true,
    ) {
        Ok(window) => window,
        Err(error) => {
            eprintln!("Não foi possível criar a janela: {error}");
            return ExitCode::FAILURE;
        }
    };
    // O renderer é declarado depois da janela e é destruído antes dela.
    let mut renderer = match unsafe { GpuRenderer::new(window.handle(), image.width, image.height) }
    {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("Não foi possível iniciar a GPU: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = renderer.upload(&image) {
        eprintln!("Não foi possível carregar a textura: {error}");
        return ExitCode::FAILURE;
    }

    let result = window.run_with_renderer(Duration::from_secs(3), collect_visibility, || {
        let (width, height) = window.client_size();
        if width == 0 || height == 0 {
            return Ok(());
        }
        renderer.resize(width, height);
        let transform = uv::cover(image.width, image.height, width, height)
            .ok_or_else(|| "transformação UV inválida".to_owned())?;
        renderer.render(transform)
    });

    match result {
        Ok(stats) => report_render_stats("Pré-visualização GPU terminada", stats),
        Err(error) => {
            eprintln!("Falha na pré-visualização GPU: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Planeia a transformação UV e a dimensão da textura para um monitor.
///
/// A imagem é ajustada à resolução exacta do monitor (Cover corta, Contain
/// mostra a imagem inteira com barras). A transformação UV aplicada ao
/// shader tem de corresponder ao mesmo modo; caso contrário o `Contain`
/// mostraria a imagem cortada como `Cover`.
fn wallpaper_uv(
    texture_size: (u32, u32),
    target: (u32, u32),
    contain: bool,
) -> Result<paperpc_renderer::UvTransform, String> {
    let transform = if contain {
        uv::contain(texture_size.0, texture_size.1, target.0, target.1)
    } else {
        uv::cover(texture_size.0, texture_size.1, target.0, target.1)
    };
    transform.ok_or_else(|| "transformação UV inválida".to_owned())
}

/// Wallpaper GPU persistente em cada monitor, com a política de visibilidade partilhada.
fn render_wallpaper(path: &Path, contain: bool, duration: Option<Duration>) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("Não foi possível ler a imagem: {error}");
            return ExitCode::FAILURE;
        }
    };
    let image = match decode_bmp(&bytes) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("Não foi possível decodificar o BMP: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = set_per_monitor_dpi_awareness() {
        eprintln!("Não foi possível ativar coordenadas DPI por monitor: {error}");
        return ExitCode::FAILURE;
    }
    let monitor_list = match monitors() {
        Ok(list) => list,
        Err(error) => {
            eprintln!("Não foi possível enumerar os monitores: {error}");
            return ExitCode::FAILURE;
        }
    };
    if monitor_list.is_empty() {
        eprintln!("Não foi possível encontrar um monitor");
        return ExitCode::FAILURE;
    }

    let image = Arc::new(image);
    let (finished_sender, finished_receiver) = mpsc::channel();
    let mut workers = Vec::with_capacity(monitor_list.len());
    for (index, monitor) in monitor_list.into_iter().enumerate() {
        let rect = monitor.rect;
        let Some((width, height)) = rect_dimensions(rect) else {
            eprintln!("Dimensões inválidas para o monitor {}.", index + 1);
            return ExitCode::FAILURE;
        };
        let (ready_sender, ready_receiver) = mpsc::sync_channel(0);
        let worker_image = Arc::clone(&image);
        let worker_finished_sender = finished_sender.clone();
        let worker = match thread::Builder::new()
            .name(format!("paperpc-wallpaper-{}", index + 1))
            .spawn(move || {
                run_wallpaper_monitor(
                    index,
                    rect,
                    width,
                    height,
                    worker_image,
                    contain,
                    duration,
                    ready_sender,
                    worker_finished_sender,
                )
            }) {
            Ok(worker) => worker,
            Err(error) => {
                eprintln!("Não foi possível iniciar o monitor {}: {error}", index + 1);
                return ExitCode::FAILURE;
            }
        };
        workers.push(Some(worker));
        match ready_receiver.recv() {
            Ok(Ok((texture_width, texture_height))) => println!(
                "Monitor {} pronto: {}x{} em ({}, {}); textura ajustada para {}x{}.",
                index + 1,
                width,
                height,
                rect.left,
                rect.top,
                texture_width,
                texture_height
            ),
            Ok(Err(error)) => {
                eprintln!("Não foi possível iniciar o monitor {}: {error}", index + 1);
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!(
                    "O processo do monitor {} terminou durante a inicialização: {error}",
                    index + 1
                );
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

    let mut remaining_workers = workers.len();
    let mut exit_code = ExitCode::SUCCESS;
    loop {
        match finished_receiver.recv_timeout(Duration::from_millis(100)) {
            Ok((index, result)) => {
                let label = format!("Wallpaper GPU terminado no monitor {}", index + 1);
                let worker_exit_code = match result {
                    Ok(stats) => report_render_stats(&label, stats),
                    Err(error) => {
                        eprintln!("Falha no wallpaper GPU do monitor {}: {error}", index + 1);
                        ExitCode::FAILURE
                    }
                };
                if worker_exit_code == ExitCode::FAILURE {
                    exit_code = ExitCode::FAILURE;
                }
                remaining_workers -= 1;
                if duration.is_none() || remaining_workers == 0 {
                    return exit_code;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                eprintln!("Todos os processos de wallpaper terminaram sem relatório.");
                return ExitCode::FAILURE;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                for (index, worker) in workers.iter_mut().enumerate() {
                    if worker.as_ref().is_some_and(thread::JoinHandle::is_finished) {
                        if let Some(worker) = worker.take() {
                            if worker.join().is_err() {
                                eprintln!(
                                    "O processo de wallpaper do monitor {} terminou inesperadamente.",
                                    index + 1
                                );
                                return ExitCode::FAILURE;
                            }
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_wallpaper_monitor(
    index: usize,
    rect: Rect,
    width: u32,
    height: u32,
    image: Arc<paperpc_renderer::image::RgbaImage>,
    contain: bool,
    duration: Option<Duration>,
    ready_sender: mpsc::SyncSender<Result<(u32, u32), String>>,
    finished_sender: mpsc::Sender<(usize, Result<FrameStats, String>)>,
) {
    let setup = (|| {
        set_per_monitor_dpi_awareness()?;
        let window = Window::new_wallpaper(rect)?;
        let mut renderer = unsafe { GpuRenderer::new(window.handle(), width, height) }?;
        let fit = if contain {
            RenderImageFit::Contain
        } else {
            RenderImageFit::Cover
        };
        let monitor_image = image.fit_to_resolution(width, height, fit, [0, 0, 0, 255])?;
        let texture_size = (monitor_image.width, monitor_image.height);
        renderer.upload(&monitor_image)?;
        Ok((window, renderer, texture_size))
    })();
    let (window, mut renderer, texture_size) = match setup {
        Ok(resources) => resources,
        Err(error) => {
            if ready_sender.send(Err(error)).is_err() {
                eprintln!(
                    "Não foi possível comunicar a falha de inicialização do monitor {}.",
                    index + 1
                );
            }
            return;
        }
    };
    if ready_sender.send(Ok(texture_size)).is_err() {
        eprintln!(
            "Não foi possível comunicar a inicialização do monitor {}.",
            index + 1
        );
        return;
    }

    let fit = if contain {
        RenderImageFit::Contain
    } else {
        RenderImageFit::Cover
    };
    let mut texture_size = texture_size;
    let mut draw = || {
        if take_geometry_change() {
            if let Some(rect) = window.current_monitor_rect() {
                window.fit_to_monitor(rect)?;
                if let Some((width, height)) = rect_dimensions(rect) {
                    // Só regenera a textura quando a resolução do monitor
                    // realmente muda; WM_SIZE sem mudança de monitor é ignorado.
                    if (width, height) != texture_size {
                        // (re)gera a textura exactamente à resolução activa
                        // com o mesmo Cover/Contain usado no arranque.
                        let monitor_image =
                            image.fit_to_resolution(width, height, fit, [0, 0, 0, 255])?;
                        renderer.upload(&monitor_image)?;
                        texture_size = (monitor_image.width, monitor_image.height);
                        println!(
                            "Monitor {}: geometria alterada; janela e textura ajustadas para {}x{}.",
                            index + 1,
                            texture_size.0,
                            texture_size.1
                        );
                    }
                }
            }
        }
        let (current_width, current_height) = window.client_size();
        if current_width == 0 || current_height == 0 {
            return Ok(());
        }
        renderer.resize(current_width, current_height);
        let transform = wallpaper_uv(texture_size, (current_width, current_height), contain)?;
        renderer.render(transform)
    };
    let result = match duration {
        Some(duration) => window.run_with_renderer(duration, collect_visibility, &mut draw),
        None => window.run_with_renderer_forever(collect_visibility, &mut draw),
    };
    if finished_sender.send((index, result)).is_err() {
        eprintln!(
            "Não foi possível comunicar o fim do wallpaper no monitor {}.",
            index + 1
        );
    }
}

fn report_render_stats(label: &str, stats: FrameStats) -> ExitCode {
    if stats.failed_draws > 0 {
        match stats.last_error.as_deref() {
            Some(error) => eprintln!("{label}: {error}"),
            None => eprintln!(
                "{label}: {} falhas de desenho sem detalhe.",
                stats.failed_draws
            ),
        }
        eprintln!("{}", stats.summary());
        ExitCode::FAILURE
    } else {
        println!("{label} — {}", stats.summary());
        ExitCode::SUCCESS
    }
}

fn run_isolated_worker(args: &[&str]) -> ExitCode {
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => {
            eprintln!("Não foi possível localizar o executável: {error}");
            return ExitCode::FAILURE;
        }
    };

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let output_path =
        std::env::temp_dir().join(format!("paperpc-worker-{}-{stamp}.txt", std::process::id()));

    let result = run_isolated(&program, args, &output_path, ProcessLimits::default());
    let _ = std::fs::remove_file(&output_path);

    match result {
        Ok(run) => {
            print!("{}", run.output);
            if run.exit_code == Some(0) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("Não foi possível executar de forma isolada: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_command(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let command = args.next();

    match command.as_deref() {
        None => Ok(Command::Ui),
        Some("--help") | Some("-h") => {
            reject_extra(args)?;
            Ok(Command::Help)
        }
        Some("--version") | Some("-V") => {
            reject_extra(args)?;
            Ok(Command::Version)
        }
        Some("ui") => {
            reject_extra(args)?;
            Ok(Command::Ui)
        }
        Some("config") => {
            let action = args.next().ok_or_else(|| {
                "uso: paperpc config <validate|apply|show|watch|doctor|tree|enable|disable>"
                    .to_owned()
            })?;
            match action.as_str() {
                "validate" => {
                    let path = args
                        .next()
                        .ok_or_else(|| "uso: paperpc config validate <ficheiro.lua>".to_owned())?;
                    reject_extra(args)?;
                    Ok(Command::Validate(PathBuf::from(path)))
                }
                "apply" => {
                    let path = args
                        .next()
                        .ok_or_else(|| "uso: paperpc config apply <ficheiro.lua>".to_owned())?;
                    reject_extra(args)?;
                    Ok(Command::Apply(PathBuf::from(path)))
                }
                "show" => {
                    reject_extra(args)?;
                    Ok(Command::Show)
                }
                "watch" => {
                    let path = args
                        .next()
                        .ok_or_else(|| "uso: paperpc config watch <ficheiro.lua>".to_owned())?;
                    reject_extra(args)?;
                    Ok(Command::Watch(PathBuf::from(path)))
                }
                "doctor" => {
                    let source = args.next().map(PathBuf::from);
                    reject_extra(args)?;
                    Ok(Command::Doctor(source))
                }
                "tree" => {
                    reject_extra(args)?;
                    Ok(Command::Tree)
                }
                "widgets" => {
                    reject_extra(args)?;
                    Ok(Command::Widgets)
                }
                "enable" | "disable" => {
                    let usage =
                        format!("uso: paperpc config {action} <widget|plugin> <identificador>");
                    let kind = args.next().ok_or_else(|| usage.clone())?;
                    let kind = extension_kind(&kind).ok_or_else(|| usage.clone())?;
                    let id = args.next().ok_or_else(|| usage.clone())?;
                    reject_extra(args)?;
                    if action == "enable" {
                        Ok(Command::Enable(kind, id))
                    } else {
                        Ok(Command::Disable(kind, id))
                    }
                }
                other => Err(format!("ação desconhecida em 'config': {other}")),
            }
        }
        Some("image") => {
            let action = args
                .next()
                .ok_or_else(|| "uso: paperpc image preview <ficheiro.bmp>".to_owned())?;
            if action != "preview" {
                return Err(format!("ação desconhecida em 'image': {action}"));
            }
            let path = args
                .next()
                .ok_or_else(|| "uso: paperpc image preview <ficheiro.bmp>".to_owned())?;
            reject_extra(args)?;
            Ok(Command::Preview(PathBuf::from(path)))
        }
        Some("render") => {
            let action = args
                .next()
                .ok_or_else(|| "uso: paperpc render <bench|gpu <ficheiro.bmp>>".to_owned())?;
            match action.as_str() {
                "bench" => {
                    reject_extra(args)?;
                    Ok(Command::RenderBench)
                }
                "gpu" => {
                    let path = args
                        .next()
                        .ok_or_else(|| "uso: paperpc render gpu <ficheiro.bmp>".to_owned())?;
                    reject_extra(args)?;
                    Ok(Command::RenderGpu(PathBuf::from(path)))
                }
                "wallpaper" => {
                    let path = args.next().ok_or_else(|| {
                        "uso: paperpc render wallpaper <ficheiro.bmp> [--contain] [--duration <segundos>]".to_owned()
                    })?;
                    let (contain, duration) = parse_wallpaper_options(args)?;
                    Ok(Command::RenderWallpaper {
                        path: PathBuf::from(path),
                        contain,
                        duration,
                    })
                }
                other => Err(format!("ação desconhecida em 'render': {other}")),
            }
        }
        Some("__validate-worker") => {
            let path = args
                .next()
                .ok_or_else(|| "uso interno: __validate-worker <ficheiro.lua>".to_owned())?;
            reject_extra(args)?;
            Ok(Command::ValidateWorker(PathBuf::from(path)))
        }
        Some("__apply-worker") => {
            let file = args
                .next()
                .ok_or_else(|| "uso interno: __apply-worker <ficheiro.lua> <estado>".to_owned())?;
            let store = args
                .next()
                .ok_or_else(|| "uso interno: __apply-worker <ficheiro.lua> <estado>".to_owned())?;
            reject_extra(args)?;
            Ok(Command::ApplyWorker {
                file: PathBuf::from(file),
                store: PathBuf::from(store),
            })
        }
        Some(argument) => {
            reject_extra(args)?;
            Err(argument.to_owned())
        }
    }
}

fn parse_wallpaper_options(
    mut args: impl Iterator<Item = String>,
) -> Result<(bool, Option<Duration>), String> {
    let mut contain = false;
    let mut duration = None;
    while let Some(option) = args.next() {
        match option.as_str() {
            "--contain" if !contain => contain = true,
            "--contain" => return Err("opção --contain repetida".to_owned()),
            "--duration" if duration.is_none() => {
                let seconds = args
                    .next()
                    .ok_or_else(|| "uso: --duration <segundos entre 1 e 86400>".to_owned())?
                    .parse::<u64>()
                    .map_err(|_| "a duração tem de ser um número inteiro de segundos".to_owned())?;
                if !(1..=86_400).contains(&seconds) {
                    return Err("a duração tem de estar entre 1 e 86400 segundos".to_owned());
                }
                duration = Some(Duration::from_secs(seconds));
            }
            "--duration" => return Err("opção --duration repetida".to_owned()),
            _ => return Err(format!("opção desconhecida: {option}")),
        }
    }
    Ok((contain, duration))
}

fn reject_extra(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    match args.next() {
        Some(extra) => Err(extra),
        None => Ok(()),
    }
}

fn print_help() {
    println!("{PRODUCT_NAME} — personalização segura do Windows");
    println!();
    println!(
        "Uso: paperpc [OPÇÃO | ui | config <COMANDO> | image preview <ficheiro.bmp> | render <bench|gpu|wallpaper>]"
    );
    println!("Sem argumentos, abre a interface gráfica.");
    println!();
    println!("Opções:");
    println!("  -h, --help          Mostra esta ajuda");
    println!("  -V, --version       Mostra a versão");
    println!("  ui                  Abre as definições; fechar esconde para a bandeja");
    println!();
    println!("Comandos de configuração:");
    println!("  validate <ficheiro.lua>  Valida sem aplicar");
    println!("  apply <ficheiro.lua>     Valida e guarda como ativa se for válida");
    println!("  show                     Mostra a configuração ativa");
    println!("  watch <ficheiro.lua>     Observa alterações e reaplica configurações válidas");
    println!("  doctor [ficheiro.lua]    Diagnostica o estado ativo e, opcionalmente, uma fonte");
    println!("  tree                     Mostra a configuração ativa em árvore");
    println!("  widgets                  Lista apenas os widgets explicitamente ativos");
    println!("  enable <widget|plugin> <id>   Ativa um widget ou plugin no estado ativo");
    println!("  disable <widget|plugin> <id>  Desativa um widget ou plugin no estado ativo");
    println!();
    println!("Imagem:");
    println!("  preview <ficheiro.bmp>   Abre uma janela por 2 s com a imagem estática");
    println!();
    println!("Rendering:");
    println!(
        "  bench                   Mostra contadores e tempos do ciclo (ativo/reduzido/pausado)"
    );
    println!("  gpu <ficheiro.bmp>      Pré-visualização GPU com shader WGSL por 3 s");
    println!(
        "  wallpaper <ficheiro.bmp> Overlay GPU persistente em todos os monitores (--contain, --duration <s>)"
    );
    println!();
    println!("PAPERPC_CONFIG_PATH permite escolher o ficheiro de estado ativo.");
    println!("PAPERPC_WATCH_SECONDS define a duração de `config watch` (por omissão: 30).");
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::time::Duration;

    use paperpc_config::store::ExtensionKind;
    use paperpc_platform_windows::window::FrameStats;

    use super::{parse_command, report_render_stats, wallpaper_uv, Command};

    fn parse(args: &[&str]) -> Result<Command, String> {
        parse_command(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn wallpaper_uv_contain_shows_full_image_with_bars() {
        // Textura 200x100 (2:1) num monitor 100x100 (1:1): contain deve encolher
        // e adicionar barras, não cortar como cover.
        let contain = wallpaper_uv((200, 100), (100, 100), true).unwrap();
        let cover = wallpaper_uv((200, 100), (100, 100), false).unwrap();
        assert!((contain.scale[0] - 1.0).abs() < 1e-5);
        assert!((contain.scale[1] - 2.0).abs() < 1e-5);
        assert!((contain.offset[1] + 0.5).abs() < 1e-5);
        assert!((cover.scale[0] - 0.5).abs() < 1e-5);
        assert!((cover.scale[1] - 1.0).abs() < 1e-5);
        assert!((cover.offset[0] - 0.25).abs() < 1e-5);
        assert_ne!(contain, cover);
    }

    #[test]
    fn wallpaper_uv_rejects_empty_target() {
        assert!(wallpaper_uv((100, 100), (0, 100), true).is_err());
        assert!(wallpaper_uv((0, 100), (100, 100), false).is_err());
    }

    #[test]
    fn defaults_to_ui() {
        assert_eq!(parse(&[]), Ok(Command::Ui));
        assert_eq!(parse(&["--help"]), Ok(Command::Help));
    }

    #[test]
    fn accepts_version_flag() {
        assert_eq!(parse(&["--version"]), Ok(Command::Version));
    }

    #[test]
    fn parses_ui_command_without_extra_arguments() {
        assert_eq!(parse(&["ui"]), Ok(Command::Ui));
        assert_eq!(parse(&["ui", "extra"]), Err("extra".to_owned()));
    }

    #[test]
    fn rejects_unknown_and_extra_arguments() {
        assert_eq!(parse(&["--unknown"]), Err("--unknown".to_owned()));
        assert_eq!(parse(&["--help", "extra"]), Err("extra".to_owned()));
    }

    #[test]
    fn parses_config_validate() {
        assert_eq!(
            parse(&["config", "validate", "config.lua"]),
            Ok(Command::Validate(PathBuf::from("config.lua")))
        );
        assert!(parse(&["config"]).is_err());
        assert!(parse(&["config", "check", "config.lua"]).is_err());
        assert!(parse(&["config", "validate"]).is_err());
        assert_eq!(
            parse(&["config", "validate", "a.lua", "b.lua"]),
            Err("b.lua".to_owned())
        );
    }

    #[test]
    fn parses_config_apply_and_show() {
        assert_eq!(
            parse(&["config", "apply", "config.lua"]),
            Ok(Command::Apply(PathBuf::from("config.lua")))
        );
        assert_eq!(parse(&["config", "show"]), Ok(Command::Show));
        assert!(parse(&["config", "apply"]).is_err());
        assert!(parse(&["config", "show", "extra"]).is_err());
    }

    #[test]
    fn parses_config_watch() {
        assert_eq!(
            parse(&["config", "watch", "config.lua"]),
            Ok(Command::Watch(PathBuf::from("config.lua")))
        );
        assert!(parse(&["config", "watch"]).is_err());
        assert!(parse(&["config", "watch", "a.lua", "b.lua"]).is_err());
    }

    #[test]
    fn parses_config_doctor_with_optional_source() {
        assert_eq!(parse(&["config", "doctor"]), Ok(Command::Doctor(None)));
        assert_eq!(
            parse(&["config", "doctor", "config.lua"]),
            Ok(Command::Doctor(Some(PathBuf::from("config.lua"))))
        );
        assert!(parse(&["config", "doctor", "a.lua", "b.lua"]).is_err());
    }

    #[test]
    fn parses_config_enable_disable_and_tree() {
        assert_eq!(
            parse(&["config", "enable", "widget", "clock"]),
            Ok(Command::Enable(ExtensionKind::Widget, "clock".to_owned()))
        );
        assert_eq!(
            parse(&["config", "disable", "plugins", "theme-engine"]),
            Ok(Command::Disable(
                ExtensionKind::Plugin,
                "theme-engine".to_owned()
            ))
        );
        assert_eq!(parse(&["config", "tree"]), Ok(Command::Tree));
        assert_eq!(parse(&["config", "widgets"]), Ok(Command::Widgets));
        assert!(parse(&["config", "widgets", "extra"]).is_err());
        assert!(parse(&["config", "enable"]).is_err());
        assert!(parse(&["config", "enable", "widget"]).is_err());
        assert!(parse(&["config", "enable", "other", "clock"]).is_err());
        assert!(parse(&["config", "enable", "widget", "clock", "extra"]).is_err());
        assert!(parse(&["config", "tree", "extra"]).is_err());
    }

    #[test]
    fn parses_image_preview() {
        assert_eq!(
            parse(&["image", "preview", "image.bmp"]),
            Ok(Command::Preview(PathBuf::from("image.bmp")))
        );
        assert!(parse(&["image"]).is_err());
        assert!(parse(&["image", "show", "image.bmp"]).is_err());
        assert!(parse(&["image", "preview"]).is_err());
    }

    #[test]
    fn parses_render_bench() {
        assert_eq!(parse(&["render", "bench"]), Ok(Command::RenderBench));
        assert!(parse(&["render"]).is_err());
        assert!(parse(&["render", "show"]).is_err());
        assert!(parse(&["render", "bench", "extra"]).is_err());
        assert_eq!(
            parse(&["render", "gpu", "image.bmp"]),
            Ok(Command::RenderGpu(PathBuf::from("image.bmp")))
        );
        assert!(parse(&["render", "gpu"]).is_err());
        assert!(parse(&["render", "gpu", "a.bmp", "b.bmp"]).is_err());
        assert_eq!(
            parse(&["render", "wallpaper", "image.bmp"]),
            Ok(Command::RenderWallpaper {
                path: PathBuf::from("image.bmp"),
                contain: false,
                duration: None,
            })
        );
        assert_eq!(
            parse(&["render", "wallpaper", "image.bmp", "--contain"]),
            Ok(Command::RenderWallpaper {
                path: PathBuf::from("image.bmp"),
                contain: true,
                duration: None,
            })
        );
        assert_eq!(
            parse(&[
                "render",
                "wallpaper",
                "image.bmp",
                "--duration",
                "30",
                "--contain"
            ]),
            Ok(Command::RenderWallpaper {
                path: PathBuf::from("image.bmp"),
                contain: true,
                duration: Some(Duration::from_secs(30)),
            })
        );
        assert!(parse(&["render", "wallpaper"]).is_err());
        assert!(parse(&["render", "wallpaper", "a.bmp", "--unknown"]).is_err());
        assert!(parse(&["render", "wallpaper", "a.bmp", "--duration"]).is_err());
        assert!(parse(&["render", "wallpaper", "a.bmp", "--duration", "0"]).is_err());
        assert!(parse(&["render", "wallpaper", "a.bmp", "--duration", "86401"]).is_err());
        assert!(parse(&["render", "wallpaper", "a.bmp", "--contain", "--contain"]).is_err());
    }

    #[test]
    fn render_report_returns_failure_when_a_draw_failed() {
        let mut stats = FrameStats::default();
        stats.record_failed("dispositivo GPU perdido");

        assert_eq!(report_render_stats("Teste", stats), ExitCode::FAILURE);
    }

    #[test]
    fn parses_hidden_worker_commands() {
        assert_eq!(
            parse(&["__validate-worker", "config.lua"]),
            Ok(Command::ValidateWorker(PathBuf::from("config.lua")))
        );
        assert!(parse(&["__validate-worker"]).is_err());
        assert_eq!(
            parse(&["__apply-worker", "config.lua", "state.conf"]),
            Ok(Command::ApplyWorker {
                file: PathBuf::from("config.lua"),
                store: PathBuf::from("state.conf"),
            })
        );
        assert!(parse(&["__apply-worker", "config.lua"]).is_err());
    }
}
