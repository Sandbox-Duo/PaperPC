# Integração de branches

## Estado

- `settings-ui` foi integrado em `main`: UI egui liquid-inspired, bandeja e catálogo declarativo de extensões.
- `wallpapers-gpu-system` foi integrado em `main`: renderer, backend wgpu/WGSL e comandos de preview/wallpaper temporário.
- `liquid-glass-ui` foi integrado em `main` por fast-forward e publicado: Material Lab, ajustes de wallpaper/qualidade e suporte a opções Lua explícitas de widgets.
- Notchtiva foi adicionado como plugin Tauri/React gerido em processo separado; o frontend JavaScript continua no WebView2 do próprio plugin e não é incorporado no PaperPC.
- `personalizacao` não tinha commits exclusivos face a `main`.
- `windows-gpu-system` não tinha commits exclusivos face a `main` e foi removida após a integração.
- `personalizacao`, `settings-ui` e `wallpapers-gpu-system` foram removidas localmente e do remoto depois de confirmar que os seus commits estão contidos em `main`.

## Contratos preservados

- A UI altera o estado ativo via `ConfigStore`; não escreve no Lua original nem carrega extensões.
- `widget_options` aceita apenas opções explícitas validadas e persistidas; não cria defaults nem ativa widgets. A UI/CLI pode apresentar os valores, mas ainda não existe runtime visual dos widgets.
- Notchtiva só arranca após opt-in na página Plugins; o Job Object encerra o processo/descendentes, mas não bloqueia acesso a ficheiros ou rede.
- O renderer reutiliza `paperpc_core::visibility` e o ciclo comum de `paperpc-renderer`.
- Os comandos `config` e o schema Lua permanecem separados da apresentação GPU.
- `render wallpaper` mantém um overlay BMP por monitor enquanto o processo corre; não altera o wallpaper persistente do Windows.
- Os ficheiros partilhados `Cargo.toml`, `Cargo.lock`, `apps/paperpc/src/main.rs`, `PaperPC.md`, `docs/architecture.md` e `paperpc_state.yaml` foram conciliados na integração.

## Verificação da integração

Executar em `main`:

```powershell
cargo fmt --all -- --check
cargo test --workspace
cargo build -p paperpc
```

No commit de integração anterior, `cargo test --workspace` teve 115 testes passados e 1 teste GPU ignorado. Para o host Notchtiva, `cargo fmt --all -- --check`, `cargo test -p paperpc -p paperpc-platform-windows` (42 passaram), `cargo build -p paperpc` e `npm run tauri -- build --no-bundle` passaram. O teste GPU continua dependente de adaptador/janela; a suite normal não comprova rendering real no hardware.
