use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use paperpc_mod_engine::find_host_dll;
use paperpc_mod_engine::inject::inject_host;

fn fixture_path() -> PathBuf {
    let test_exe = std::env::current_exe().expect("current_exe");
    let deps = test_exe.parent().expect("deps");
    let target = deps.parent().expect("target/debug");
    let candidate = target.join("hook_fixture.exe");
    assert!(
        candidate.is_file(),
        "compila primeiro: cargo build -p paperpc-mod-engine --bin hook_fixture"
    );
    candidate
}

/// Smoke manual: injeta a DLL do motor num processo fixture e confirma pelo
/// log que o Hook Lua em `Sleep` foi executado.
/// Executar com `cargo build -p paperpc-mod-engine --bin hook_fixture` e depois
/// `cargo test -p paperpc-mod-engine -- --ignored`.
#[test]
#[ignore]
fn injects_engine_into_fixture_and_hooks_sleep() {
    let host = find_host_dll().expect("paperpc_hook_host.dll deve existir em target/debug");
    let dir = std::env::temp_dir().join(format!("paperpc-hook-smoke-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("mod.lua");
    fs::write(
        &script,
        r#"
engine.log("script carregado")
engine.hook_function("Sleep", function(args)
  engine.log("Sleep chamado")
  return 0
end)
engine.log("script pronto")
"#,
    )
    .unwrap();
    let config = dir.join("engine-config.json");
    let log = dir.join("engine.log");
    fs::write(
        &config,
        serde_json::json!({
            "script": script.to_string_lossy(),
            "settings": {},
            "log_file": log.to_string_lossy(),
        })
        .to_string(),
    )
    .unwrap();

    let mut child = Command::new(fixture_path())
        .spawn()
        .expect("fixture deve arrancar");
    std::thread::sleep(Duration::from_millis(150));
    let pid = child.id();

    inject_host(pid, &host, &config, 10_000).expect("injecao deve funcionar no fixture");

    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let mut content = String::new();
    while std::time::Instant::now() < deadline {
        content = fs::read_to_string(&log).unwrap_or_default();
        if content.contains("Sleep chamado") && content.contains("script pronto") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        if child.try_wait().ok().flatten().is_some() && content.contains("Sleep chamado") {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&dir);

    assert!(
        content.contains("script pronto"),
        "log inesperado: {content}"
    );
    assert!(
        content.contains("Sleep chamado"),
        "hook Lua nao foi chamado: {content}"
    );
}

/// Smoke manual: carrega o tema nativo Taskbar Styler embutido na DLL do motor
/// dentro de um processo fixture, sem tocar no Explorer real.
/// Executar com `cargo build -p paperpc-mod-engine --bin hook_fixture` e depois
/// `cargo test -p paperpc-mod-engine -- --ignored`.
#[test]
#[ignore]
fn injects_native_taskbar_styler_into_fixture() {
    let host = find_host_dll().expect("paperpc_hook_host.dll deve existir em target/debug");
    let dir = std::env::temp_dir().join(format!("paperpc-taskbar-smoke-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let config = dir.join("taskbar-theme.json");
    let log = dir.join("taskbar-theme.log");
    fs::write(
        &config,
        serde_json::json!({
            "taskbar_theme": "SimplyTransparent",
            "log_file": log.to_string_lossy(),
        })
        .to_string(),
    )
    .unwrap();

    let mut child = Command::new(fixture_path())
        .spawn()
        .expect("fixture deve arrancar");
    std::thread::sleep(Duration::from_millis(150));
    let pid = child.id();
    inject_host(pid, &host, &config, 15_000).expect("injecao do tema nativo deve funcionar");

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut content = String::new();
    while std::time::Instant::now() < deadline {
        content = fs::read_to_string(&log).unwrap_or_default();
        if content.contains("PaperPC taskbar styler inicializado") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        content.contains("PaperPC taskbar styler inicializado"),
        "tema nativo nao inicializou: {content}"
    );
}
