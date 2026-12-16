use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use paperpc_config::store::ConfigStore;
use paperpc_config::watch::{fingerprint, Debounce};
use paperpc_config::ImageFit;
use paperpc_core::PRODUCT_NAME;
use paperpc_platform_windows::image::{Fit, StaticImage};
use paperpc_platform_windows::window::Window;
use paperpc_platform_windows::{run_isolated, ProcessLimits};

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Validate(PathBuf),
    Apply(PathBuf),
    Show,
    Watch(PathBuf),
    Doctor(Option<PathBuf>),
    Preview(PathBuf),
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
        Ok(Command::Apply(path)) => apply_isolated(&path),
        Ok(Command::Show) => show_config(),
        Ok(Command::Watch(path)) => watch_config(&path),
        Ok(Command::Doctor(source)) => show_diagnosis(source.as_deref()),
        Ok(Command::Preview(path)) => preview_image(&path),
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
            let action = args.next().ok_or_else(|| {
                "uso: paperpc config <validate|apply|show|watch|doctor>".to_owned()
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
    println!("Uso: paperpc [OPÇÃO | config <COMANDO> | image preview <ficheiro.bmp>]");
    println!();
    println!("Opções:");
    println!("  -h, --help          Mostra esta ajuda");
    println!("  -V, --version       Mostra a versão");
    println!();
    println!("Comandos de configuração:");
    println!("  validate <ficheiro.lua>  Valida sem aplicar");
    println!("  apply <ficheiro.lua>     Valida e guarda como ativa se for válida");
    println!("  show                     Mostra a configuração ativa");
    println!("  watch <ficheiro.lua>     Observa alterações e reaplica configurações válidas");
    println!("  doctor [ficheiro.lua]    Diagnostica o estado ativo e, opcionalmente, uma fonte");
    println!();
    println!("Imagem:");
    println!("  preview <ficheiro.bmp>   Abre uma janela por 2 s com a imagem estática");
    println!();
    println!("PAPERPC_CONFIG_PATH permite escolher o ficheiro de estado ativo.");
    println!("PAPERPC_WATCH_SECONDS define a duração de `config watch` (por omissão: 30).");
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
