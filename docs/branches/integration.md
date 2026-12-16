# Integração de branches

## Estado

- `settings-ui` foi integrado em `main`: UI egui liquid-inspired, bandeja e catálogo declarativo de extensões.
- `wallpapers-gpu-system` foi integrado em `main`: renderer, backend wgpu/WGSL e comandos de preview/wallpaper temporário.
- `liquid-glass-ui` foi integrado localmente em `main` por fast-forward: Material Lab, ajustes de wallpaper e qualidade de imagem. O suporte a opções Lua explícitas de widgets foi concluído na mesma linha de commits; falta publicar `main`.
- `personalizacao` não tinha commits exclusivos face a `main`.
- `windows-gpu-system` não tinha commits exclusivos face a `main` e foi removida após a integração.
- `personalizacao`, `settings-ui` e `wallpapers-gpu-system` foram removidas localmente e do remoto depois de confirmar que os seus commits estão contidos em `main`.

## Contratos preservados

- A UI altera o estado ativo via `ConfigStore`; não escreve no Lua original nem carrega extensões.
- `widget_options` aceita apenas opções explícitas validadas e persistidas; não cria defaults nem ativa widgets. A UI/CLI pode apresentar os valores, mas ainda não existe runtime visual dos widgets.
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

Após o fast-forward local de `liquid-glass-ui` e o suporte a opções Lua, `cargo fmt --all -- --check`, `cargo test --workspace` (115 passaram, 1 ignorado) e `cargo build -p paperpc` passaram. O teste GPU de pipeline está ignorado por depender de um adaptador e janela; a suite normal não comprova rendering real no hardware.
