use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use paperpc_config::store::ConfigStore;
use paperpc_config::ImageFit;
use paperpc_core::visibility::{decide, PowerState, Presence, VisibilityInput};
use paperpc_core::PRODUCT_NAME;
use paperpc_platform_windows::image::{Fit, StaticImage};
use paperpc_platform_windows::window::{collect_visibility, monitors, Window};
use paperpc_platform_windows::{run_isolated, ProcessLimits};
use paperpc_renderer::decode_bmp;
use paperpc_renderer::frame_loop::RenderLoop;
use paperpc_renderer::surface::Surface;
use paperpc_renderer::uv;
use paperpc_renderer_gpu::GpuRenderer;

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Validate(PathBuf),
    Apply(PathBuf),
    Show,
    Preview(PathBuf),
    RenderBench,
    RenderGpu(PathBuf),
    RenderWallpaper {
        path: PathBuf,
        contain: bool,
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
        Ok(Command::Validate(path)) => {
            let argument = match path.to_str() {
                Some(path) => path,
                None => return invalid_path(),
            };
            run_isolated_worker(&["__validate-worker", argument])
        }
        Ok(Command::Apply(path)) => {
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
        Ok(Command::Show) => show_config(),
        Ok(Command::Preview(path)) => preview_image(&path),
        Ok(Command::RenderBench) => render_bench(),
        Ok(Command::RenderGpu(path)) => render_gpu(&path),
        Ok(Command::RenderWallpaper { path, contain }) => render_wallpaper(&path, contain),
        Ok(Command::ValidateWorker(path)) => validate_and_report(&path),
        Ok(Command::ApplyWorker { file, store }) => apply_and_report(&file, &store),
        Err(argument) => {
            eprintln!("Argumento desconhecido: {argument}");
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

fn validate_and_report(path: &Path) -> ExitCode {
    match paperpc_config::validate_file(path) {
        Ok(config) => {
            println!(
                "Configuração válida: schema_version = {}, theme.mode = {}, image.fit = {}",
                config.schema_version,
                config.theme.mode.as_str(),
                config.image.fit.as_str()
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
                "Configuração aplicada: schema_version = {}, theme.mode = {}, image.fit = {}",
                config.schema_version,
                config.theme.mode.as_str(),
                config.image.fit.as_str()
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
                "Configuração ativa: schema_version = {}, theme.mode = {}, image.fit = {}",
                config.schema_version,
                config.theme.mode.as_str(),
                config.image.fit.as_str()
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
        Ok(stats) => {
            println!("Pré-visualização GPU terminada — {}", stats.summary());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Falha na pré-visualização GPU: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Wallpaper GPU numa janela que cobre o monitor, com o mesmo ciclo e política.
fn render_wallpaper(path: &Path, contain: bool) -> ExitCode {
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
    let rect = match monitors().ok().and_then(|list| list.into_iter().next()) {
        Some(monitor) => monitor.rect,
        None => {
            eprintln!("Não foi possível encontrar um monitor");
            return ExitCode::FAILURE;
        }
    };
    let width = (rect.right - rect.left).max(1) as u32;
    let height = (rect.bottom - rect.top).max(1) as u32;

    let window = match Window::new_wallpaper(rect) {
        Ok(window) => window,
        Err(error) => {
            eprintln!("Não foi possível criar a janela de wallpaper: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut renderer = match unsafe { GpuRenderer::new(window.handle(), width, height) } {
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
        let (current_w, current_h) = window.client_size();
        if current_w == 0 || current_h == 0 {
            return Ok(());
        }
        renderer.resize(current_w, current_h);
        let transform = if contain {
            uv::contain(image.width, image.height, current_w, current_h)
        } else {
            uv::cover(image.width, image.height, current_w, current_h)
        }
        .ok_or_else(|| "transformação UV inválida".to_owned())?;
        renderer.render(transform)
    });

    match result {
        Ok(stats) => {
            println!("Wallpaper GPU terminado — {}", stats.summary());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Falha no wallpaper GPU: {error}");
            ExitCode::FAILURE
        }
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
        None | Some("--help") | Some("-h") => {
            reject_extra(args)?;
            Ok(Command::Help)
        }
        Some("--version") | Some("-V") => {
            reject_extra(args)?;
            Ok(Command::Version)
        }
        Some("config") => {
            let action = args
                .next()
                .ok_or_else(|| "uso: paperpc config <validate|apply|show>".to_owned())?;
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
                        "uso: paperpc render wallpaper <ficheiro.bmp> [--contain]".to_owned()
                    })?;
                    let rest: Vec<String> = args.collect();
                    let contain = match rest.as_slice() {
                        [] => false,
                        [flag] if flag == "--contain" => true,
                        [flag] => return Err(format!("opção desconhecida: {flag}")),
                        [_, extra, ..] => return Err(extra.clone()),
                    };
                    Ok(Command::RenderWallpaper {
                        path: PathBuf::from(path),
                        contain,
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
        "Uso: paperpc [OPÇÃO | config <COMANDO> | image preview <ficheiro.bmp> | render <bench|gpu>]"
    );
    println!();
    println!("Opções:");
    println!("  -h, --help          Mostra esta ajuda");
    println!("  -V, --version       Mostra a versão");
    println!();
    println!("Comandos de configuração:");
    println!("  validate <ficheiro.lua>  Valida sem aplicar");
    println!("  apply <ficheiro.lua>     Valida e guarda como ativa se for válida");
    println!("  show                     Mostra a configuração ativa");
    println!();
    println!("Imagem:");
    println!("  preview <ficheiro.bmp>   Abre uma janela por 2 s com a imagem estática");
    println!();
    println!("Rendering:");
    println!(
        "  bench                   Mostra contadores e tempos do ciclo (ativo/reduzido/pausado)"
    );
    println!("  gpu <ficheiro.bmp>      Pré-visualização GPU com shader WGSL por 3 s");
    println!("  wallpaper <ficheiro.bmp> Janela de wallpaper no monitor por 3 s (--contain)");
    println!();
    println!("PAPERPC_CONFIG_PATH permite escolher o ficheiro de estado ativo.");
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{parse_command, Command};

    fn parse(args: &[&str]) -> Result<Command, String> {
        parse_command(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn defaults_to_help() {
        assert_eq!(parse(&[]), Ok(Command::Help));
    }

    #[test]
    fn accepts_version_flag() {
        assert_eq!(parse(&["--version"]), Ok(Command::Version));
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
            })
        );
        assert_eq!(
            parse(&["render", "wallpaper", "image.bmp", "--contain"]),
            Ok(Command::RenderWallpaper {
                path: PathBuf::from("image.bmp"),
                contain: true,
            })
        );
        assert!(parse(&["render", "wallpaper"]).is_err());
        assert!(parse(&["render", "wallpaper", "a.bmp", "--unknown"]).is_err());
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
