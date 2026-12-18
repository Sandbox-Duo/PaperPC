#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use paperpc_config::store::{ConfigStore, ExtensionKind};
use paperpc_config::watch::{fingerprint, Debounce};
use paperpc_config::ImageFit;
use paperpc_core::visibility::{decide, PowerState, Presence, VisibilityInput};
use paperpc_core::widget::{clock_state, Permissions, WidgetState};
use paperpc_core::PRODUCT_NAME;
use paperpc_platform_windows::image::{Fit, StaticImage};
use paperpc_platform_windows::window::{collect_visibility, FrameStats, Window};
use paperpc_platform_windows::{run_isolated, ProcessLimits};
use paperpc_renderer::decode_bmp;
use paperpc_renderer::frame_loop::RenderLoop;
use paperpc_renderer::surface::Surface;
use paperpc_renderer::uv;
use paperpc_renderer_gpu::GpuRenderer;

mod app_settings;
#[allow(dead_code)]
mod benchmark;
mod control_request;
mod customizations;
mod discord_rpc;
mod extension_catalog;
mod gif;
mod library;
mod mod_catalog;
mod mod_creator;
mod paperpc_mods;
mod plugin;
mod profiles;
mod repkg;
mod ui;
mod wallpaper;
mod wallpaper_library;

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Ui {
        minimized: bool,
    },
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
    ConvertWallpaper {
        input: PathBuf,
        output: Option<PathBuf>,
        force: bool,
    },
    /// Comandos internos usados apenas pelo processo isolado; não aparecem em `--help`.
    ValidateWorker(PathBuf),
    ApplyWorker {
        file: PathBuf,
        store: PathBuf,
    },
    /// Helper elevado (UAC) para injetar a DLL do motor num processo alvo.
    ElevatedInject {
        pid: u32,
        dll: PathBuf,
        config: PathBuf,
        timeout_ms: u32,
    },
    ElevatedShutdown {
        pid: u32,
        dll: PathBuf,
        timeout_ms: u32,
    },
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(all(windows, not(debug_assertions)))]
    if !args.is_empty() {
        let _ = paperpc_platform_windows::system::attach_parent_console();
    }
    match parse_command(args.into_iter()) {
        Ok(Command::Help) => {
            print_help();
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("{PRODUCT_NAME} {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Command::Ui { minimized }) => {
            let mut instance_guard =
                match paperpc_platform_windows::single_instance::acquire_ui_instance() {
                    Ok(Some(instance)) => instance,
                    Ok(None) => {
                        // Já existe uma instância em segundo plano. Pedimos-lhe que
                        // mostre a interface; se nem a janela nem o pedido
                        // funcionarem, abrimos o painel Win32 de emergência.
                        let settings = app_settings::default_settings_path();
                        let activated =
                            paperpc_platform_windows::single_instance::activate_existing_ui();
                        let requested = control_request::write_show(&settings);
                        if activated || requested.is_ok() {
                            return ExitCode::SUCCESS;
                        }
                        let error = requested.unwrap_err();
                        eprintln!(
                        "Não foi possível pedir a interface à instância em segundo plano: {error}"
                    );
                        return match background_fallback(&error, &settings) {
                            FallbackChoice::Retry | FallbackChoice::Quit => ExitCode::SUCCESS,
                            FallbackChoice::Cancel => ExitCode::FAILURE,
                        };
                    }
                    Err(error) => {
                        eprintln!("Não foi possível garantir uma única interface: {error}");
                        return ExitCode::FAILURE;
                    }
                };
            let store = store_path();
            let settings = app_settings::default_settings_path();
            // Antes de abrir a interface: se houver um perfil ativo que usa mods,
            // reinicia elevado (UAC) para garantir que o agendamento de arranque
            // consegue terminar wallpaper/mods/widgets/plugins.
            if !paperpc_platform_windows::system::is_elevated() {
                let profile_uses_mods = profiles::active_name(&settings)
                    .and_then(|name| profiles::load(&settings, &name).ok())
                    .is_some_and(|data| profiles::uses_mods(&data));
                if profile_uses_mods {
                    drop(instance_guard);
                    match paperpc_platform_windows::system::relaunch_elevated() {
                        Ok(()) => return ExitCode::SUCCESS,
                        Err(error) => {
                            eprintln!("Elevação para o perfil ativo falhou: {error}");
                            instance_guard =
                                match paperpc_platform_windows::single_instance::acquire_ui_instance(
                                ) {
                                    Ok(Some(instance)) => instance,
                                    Ok(None) => return ExitCode::SUCCESS,
                                    Err(error) => {
                                        eprintln!("Não foi possível garantir uma única interface: {error}");
                                        return ExitCode::FAILURE;
                                    }
                                };
                        }
                    }
                }
            }
            loop {
                match ui::run(store.clone(), minimized, settings.clone()) {
                    Ok(()) => return ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("Não foi possível iniciar a interface: {error}");
                        match fallback_control(&error, &store, &settings) {
                            FallbackChoice::Retry => continue,
                            FallbackChoice::Quit => return ExitCode::SUCCESS,
                            FallbackChoice::Cancel => return ExitCode::FAILURE,
                        }
                    }
                }
            }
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
        Ok(Command::ConvertWallpaper {
            input,
            output,
            force,
        }) => convert_wallpaper(&input, output.as_deref(), force),
        Ok(Command::ValidateWorker(path)) => validate_and_report(&path),
        Ok(Command::ApplyWorker { file, store }) => apply_and_report(&file, &store),
        Ok(Command::ElevatedInject {
            pid,
            dll,
            config,
            timeout_ms,
        }) => {
            let error_file = config.with_file_name("elevated-inject-error.txt");
            let _ = std::fs::remove_file(&error_file);
            match paperpc_mod_engine::inject::inject_host(pid, &dll, &config, timeout_ms) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    let _ = std::fs::write(&error_file, error);
                    ExitCode::from(2)
                }
            }
        }
        Ok(Command::ElevatedShutdown {
            pid,
            dll,
            timeout_ms,
        }) => {
            let error_file = dll.with_file_name("elevated-shutdown-error.txt");
            let _ = std::fs::remove_file(&error_file);
            match paperpc_mod_engine::inject::shutdown_host(pid, &dll, timeout_ms) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    let _ = std::fs::write(&error_file, error);
                    ExitCode::from(2)
                }
            }
        }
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

enum FallbackChoice {
    Retry,
    Quit,
    Cancel,
}

/// Interface Win32 nativa de emergência: quando a UI egui não consegue abrir,
/// mostra texto e botões reais do Windows com as mesmas checkboxes de
/// terminação (widgets, plugins, wallpaper, mods).
fn fallback_control(error: &str, store_path: &Path, settings_path: &Path) -> FallbackChoice {
    use paperpc_platform_windows::native_ui::{DialogButton, DialogItem};

    let english = app_settings::AppSettings::load(settings_path).is_english();
    let title = if english {
        "PaperPC - control interface unavailable"
    } else {
        "PaperPC - interface de controlo indisponível"
    };
    let message = if english {
        format!(
            "The PaperPC control interface could not be opened.\n\n{error}\n\nChoose what to stop, then quit or try again."
        )
    } else {
        format!(
            "Não foi possível abrir a interface de controlo da PaperPC.\n\n{error}\n\nEscolhe o que terminar e depois fecha ou tenta novamente."
        )
    };
    let items = [
        DialogItem {
            label: if english {
                "Widgets (Notchtiva / WindowsNoBarHelper)"
            } else {
                "Widgets (Notchtiva / WindowsNoBarHelper)"
            }
            .to_owned(),
            checked: true,
        },
        DialogItem {
            label: if english {
                "Plugins (embedded host)"
            } else {
                "Plugins (host incorporado)"
            }
            .to_owned(),
            checked: true,
        },
        DialogItem {
            label: if english {
                "Wallpaper (video/image/effects)"
            } else {
                "Wallpaper (vídeo/imagem/efeitos)"
            }
            .to_owned(),
            checked: true,
        },
        DialogItem {
            label: if english {
                "Mods (hooks/DLL injection)"
            } else {
                "Mods (hooks/DLL injection)"
            }
            .to_owned(),
            checked: true,
        },
    ];
    let buttons = [
        DialogButton {
            label: if english { "Cancel" } else { "Cancelar" }.to_owned(),
            id: 2,
        },
        DialogButton {
            label: if english {
                "Try again"
            } else {
                "Tentar novamente"
            }
            .to_owned(),
            id: 1,
        },
        DialogButton {
            label: if english {
                "Close application"
            } else {
                "Fechar aplicação"
            }
            .to_owned(),
            id: 3,
        },
    ];
    let result =
        paperpc_platform_windows::native_ui::show_dialog(title, &message, &items, &buttons);
    match result.button {
        1 => FallbackChoice::Retry,
        3 => {
            if *result.checked.get(3).unwrap_or(&true) {
                let store = ConfigStore::new(store_path.to_path_buf());
                if let Err(error) = paperpc_mods::stop_all(&store, settings_path) {
                    eprintln!("Não foi possível terminar os mods no fallback: {error}");
                }
            }
            FallbackChoice::Quit
        }
        _ => FallbackChoice::Cancel,
    }
}

/// Fallback para o caso em que já existe uma instância em segundo plano mas
/// não responde ao pedido de mostrar a interface.
fn background_fallback(error: &str, settings_path: &Path) -> FallbackChoice {
    use paperpc_platform_windows::native_ui::{DialogButton, DialogItem};

    let english = app_settings::AppSettings::load(settings_path).is_english();
    let title = if english {
        "PaperPC - running in the background"
    } else {
        "PaperPC - em segundo plano"
    };
    let message = if english {
        format!("PaperPC is already running in the background, but the control interface could not be opened.\n\n{error}\n\nChoose an action below.")
    } else {
        format!("A PaperPC já está em segundo plano, mas não foi possível abrir a interface de controlo.\n\n{error}\n\nEscolhe uma ação abaixo.")
    };
    let items = [
        DialogItem {
            label: if english { "Widgets" } else { "Widgets" }.to_owned(),
            checked: true,
        },
        DialogItem {
            label: if english { "Plugins" } else { "Plugins" }.to_owned(),
            checked: true,
        },
        DialogItem {
            label: if english { "Wallpaper" } else { "Wallpaper" }.to_owned(),
            checked: true,
        },
        DialogItem {
            label: if english { "Mods" } else { "Mods" }.to_owned(),
            checked: true,
        },
    ];
    let buttons = [
        DialogButton {
            label: if english { "Cancel" } else { "Cancelar" }.to_owned(),
            id: 2,
        },
        DialogButton {
            label: if english {
                "Show interface"
            } else {
                "Abrir interface"
            }
            .to_owned(),
            id: 1,
        },
        DialogButton {
            label: if english {
                "Close PaperPC"
            } else {
                "Fechar aplicação"
            }
            .to_owned(),
            id: 3,
        },
    ];
    let result =
        paperpc_platform_windows::native_ui::show_dialog(title, &message, &items, &buttons);
    match result.button {
        1 => {
            let _ = control_request::write_show(settings_path);
            FallbackChoice::Retry
        }
        3 => {
            let mut selection = [true; 4];
            for (index, checked) in result.checked.iter().take(4).enumerate() {
                selection[index] = *checked;
            }
            let _ = control_request::write_quit(settings_path, selection);
            FallbackChoice::Quit
        }
        _ => FallbackChoice::Cancel,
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
#[cfg(test)]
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
    wallpaper::run_cli(path, contain, duration)
}

fn convert_wallpaper(input: &Path, output: Option<&Path>, force: bool) -> ExitCode {
    if input.is_dir() {
        let output_root = match output {
            Some(path) => path.to_path_buf(),
            None => match repkg::default_library_output_root() {
                Ok(path) => path,
                Err(error) => {
                    eprintln!("Não foi possível escolher a pasta de saída: {error}");
                    return ExitCode::FAILURE;
                }
            },
        };
        return match library::convert_library(input, &output_root, force) {
            Ok(report) => {
                println!("Biblioteca analisada: {}", report.root.display());
                println!("Saída: {}", report.output_root.display());
                println!("{}", report.summary());
                println!(
                    "Relatório completo: {}",
                    report.output_root.join("paperpc-library.json").display()
                );
                if report.total <= 50 {
                    for wallpaper in &report.wallpapers {
                        let title = wallpaper.title.as_deref().unwrap_or(&wallpaper.folder_name);
                        println!(
                            "- {} [{} | {}] {}{}",
                            title,
                            wallpaper.project_type,
                            wallpaper.render_support,
                            wallpaper
                                .conversion
                                .recommended_image
                                .as_ref()
                                .map(|path| format!(" -> {}", path.display()))
                                .unwrap_or_default(),
                            wallpaper
                                .conversion
                                .error
                                .as_ref()
                                .map(|error| format!(" (erro: {error})"))
                                .unwrap_or_default()
                        );
                    }
                } else {
                    for wallpaper in report
                        .wallpapers
                        .iter()
                        .filter(|item| item.conversion.status == "failed")
                    {
                        println!(
                            "- FALHA {}: {}",
                            wallpaper.folder_name,
                            wallpaper
                                .conversion
                                .error
                                .as_deref()
                                .unwrap_or("erro desconhecido")
                        );
                    }
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Não foi possível analisar a pasta com RePKG: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let output = match output {
        Some(path) => path.to_path_buf(),
        None => match repkg::default_output_dir(input) {
            Ok(path) => path,
            Err(error) => {
                eprintln!("Não foi possível escolher a pasta de saída: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let is_scene_pkg = input
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("scene.pkg"));
    if let Some(parent) = input
        .parent()
        .filter(|dir| is_scene_pkg && dir.join("project.json").is_file())
    {
        return match library::convert_project(parent, &output, force) {
            Ok(analysis) => {
                println!("Conversão concluída em: {}", output.display());
                println!("Wallpaper: {}", analysis.folder_name);
                if let Some(title) = &analysis.title {
                    println!("Título: {title}");
                }
                println!(
                    "project.json: tipo={}, ficheiro={}, preview={}",
                    analysis.project_type,
                    analysis.entry_file.as_deref().unwrap_or("-"),
                    analysis.preview.as_deref().unwrap_or("-")
                );
                println!(
                    "Análise: suporte={}, propriedades={}, áudio={}, vídeo={}",
                    analysis.render_support,
                    analysis.property_count,
                    analysis.supports_audio_processing,
                    analysis.supports_video
                );
                println!(
                    "Conversão: {} estática(s), {} GIF(s), {} vídeo(s)",
                    analysis.conversion.images.len(),
                    analysis.conversion.gifs.len(),
                    analysis.conversion.videos.len()
                );
                if let Some(image) = &analysis.conversion.recommended_image {
                    println!("Imagem recomendada: {}", image.display());
                }
                for note in &analysis.notes {
                    println!("Nota: {note}");
                }
                if let Some(error) = &analysis.conversion.error {
                    eprintln!("Conversão falhou: {error}");
                    ExitCode::FAILURE
                } else {
                    println!(
                        "Relatório: {}",
                        output.join("paperpc-analysis.json").display()
                    );
                    ExitCode::SUCCESS
                }
            }
            Err(error) => {
                eprintln!("Não foi possível converter com RePKG: {error}");
                ExitCode::FAILURE
            }
        };
    }
    match repkg::convert(input, &output) {
        Ok(report) => {
            println!("Conversão concluída em: {}", report.output_dir.display());
            println!("{}", report.summary());
            for image in &report.images {
                println!("Imagem estática: {}", image.display());
            }
            for gif in &report.gifs {
                println!("GIF (não reproduzido pelo PaperPC): {}", gif.display());
            }
            for video in &report.videos {
                println!("Vídeo (não reproduzido pelo PaperPC): {}", video.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Não foi possível converter com RePKG: {error}");
            ExitCode::FAILURE
        }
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
        None => Ok(Command::Ui { minimized: false }),
        Some("--minimized") => {
            reject_extra(args)?;
            Ok(Command::Ui { minimized: true })
        }
        Some("--help") | Some("-h") => {
            reject_extra(args)?;
            Ok(Command::Help)
        }
        Some("--version") | Some("-V") => {
            reject_extra(args)?;
            Ok(Command::Version)
        }
        Some("ui") => {
            let mut minimized = false;
            for argument in args {
                if argument == "--minimized" && !minimized {
                    minimized = true;
                } else {
                    return Err(argument);
                }
            }
            Ok(Command::Ui { minimized })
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
        Some("convert") => {
            let input = args.next().ok_or_else(|| {
                "uso: paperpc convert <ficheiro.pkg|.tex|pasta> [--output <pasta>] [--force]"
                    .to_owned()
            })?;
            let mut output = None;
            let mut force = false;
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--output" if output.is_none() => {
                        let path = args
                            .next()
                            .ok_or_else(|| "uso: --output <pasta>".to_owned())?;
                        output = Some(PathBuf::from(path));
                    }
                    "--output" => return Err("opção --output repetida".to_owned()),
                    "--force" if !force => force = true,
                    "--force" => return Err("opção --force repetida".to_owned()),
                    other => return Err(format!("opção desconhecida: {other}")),
                }
            }
            Ok(Command::ConvertWallpaper {
                input: PathBuf::from(input),
                output,
                force,
            })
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
        Some("--elevated-shutdown") => {
            let pid = args
                .next()
                .ok_or_else(|| "uso interno: --elevated-shutdown <pid> <dll> <timeout>".to_owned())?
                .parse::<u32>()
                .map_err(|_| "uso interno: pid inválido".to_owned())?;
            let dll = args.next().ok_or_else(|| {
                "uso interno: --elevated-shutdown <pid> <dll> <timeout>".to_owned()
            })?;
            let timeout_ms = args
                .next()
                .ok_or_else(|| "uso interno: --elevated-shutdown <pid> <dll> <timeout>".to_owned())?
                .parse::<u32>()
                .map_err(|_| "uso interno: timeout inválido".to_owned())?;
            reject_extra(args)?;
            Ok(Command::ElevatedShutdown {
                pid,
                dll: PathBuf::from(dll),
                timeout_ms,
            })
        }
        Some("--elevated-inject") => {
            let pid = args
                .next()
                .ok_or_else(|| {
                    "uso interno: --elevated-inject <pid> <dll> <config> <timeout>".to_owned()
                })?
                .parse::<u32>()
                .map_err(|_| "uso interno: pid inválido".to_owned())?;
            let dll = args.next().ok_or_else(|| {
                "uso interno: --elevated-inject <pid> <dll> <config> <timeout>".to_owned()
            })?;
            let config = args.next().ok_or_else(|| {
                "uso interno: --elevated-inject <pid> <dll> <config> <timeout>".to_owned()
            })?;
            let timeout_ms = args
                .next()
                .ok_or_else(|| {
                    "uso interno: --elevated-inject <pid> <dll> <config> <timeout>".to_owned()
                })?
                .parse::<u32>()
                .map_err(|_| "uso interno: timeout inválido".to_owned())?;
            reject_extra(args)?;
            Ok(Command::ElevatedInject {
                pid,
                dll: PathBuf::from(dll),
                config: PathBuf::from(config),
                timeout_ms,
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
        "Uso: paperpc [OPÇÃO | ui | config <COMANDO> | image preview <ficheiro.bmp> | convert <ficheiro.pkg|.tex|pasta> | render <bench|gpu|wallpaper>]"
    );
    println!("Sem argumentos, abre a interface gráfica.");
    println!();
    println!("Opções:");
    println!("  -h, --help          Mostra esta ajuda");
    println!("  -V, --version       Mostra a versão");
    println!("  ui [--minimized]    Abre as definições; --minimized inicia oculto na bandeja");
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
        "  wallpaper <ficheiro.bmp|.png|.jpg|.gif|.mp4> Overlay GPU persistente em todos os monitores (--contain, --duration <s>)"
    );
    println!(
        "  convert <ficheiro.pkg|.tex|pasta> [--output <pasta>] [--force]  Extrai/converte com RePKG local e analisa project.json em lote"
    );
    println!();
    println!("PAPERPC_CONFIG_PATH permite escolher o ficheiro de estado ativo.");
    println!("PAPERPC_WATCH_SECONDS define a duração de `config watch` (por omissão: 30).");
    println!("PAPERPC_REPKG_EXE substitui o caminho local de RePKG.exe.");
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::time::Duration;

    use paperpc_config::store::ExtensionKind;
    use paperpc_platform_windows::window::FrameStats;

    #[cfg(test)]
    use super::wallpaper_uv;
    use super::{parse_command, report_render_stats, Command};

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
        assert_eq!(parse(&[]), Ok(Command::Ui { minimized: false }));
        assert_eq!(parse(&["--help"]), Ok(Command::Help));
    }

    #[test]
    fn accepts_version_flag() {
        assert_eq!(parse(&["--version"]), Ok(Command::Version));
    }

    #[test]
    fn parses_ui_command_without_extra_arguments() {
        assert_eq!(parse(&["ui"]), Ok(Command::Ui { minimized: false }));
        assert_eq!(
            parse(&["ui", "--minimized"]),
            Ok(Command::Ui { minimized: true })
        );
        assert_eq!(parse(&["--minimized"]), Ok(Command::Ui { minimized: true }));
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
    fn parses_convert_command() {
        assert_eq!(
            parse(&["convert", "scene.pkg"]),
            Ok(Command::ConvertWallpaper {
                input: PathBuf::from("scene.pkg"),
                output: None,
                force: false,
            })
        );
        assert_eq!(
            parse(&["convert", "wallpapers", "--output", "out", "--force"]),
            Ok(Command::ConvertWallpaper {
                input: PathBuf::from("wallpapers"),
                output: Some(PathBuf::from("out")),
                force: true,
            })
        );
        assert!(parse(&["convert"]).is_err());
        assert!(parse(&["convert", "scene.pkg", "--output"]).is_err());
        assert!(parse(&["convert", "scene.pkg", "--output", "a", "--output", "b"]).is_err());
        assert!(parse(&["convert", "scene.pkg", "--force", "--force"]).is_err());
        assert!(parse(&["convert", "scene.pkg", "--unknown"]).is_err());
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
