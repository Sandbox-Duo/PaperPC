# Integração de branches

## Estado

- `settings-ui` foi integrado em `main`: UI egui liquid-inspired, bandeja e catálogo declarativo de extensões.
- `wallpapers-gpu-system` foi integrado em `main`: renderer, backend wgpu/WGSL e comandos de preview/wallpaper temporário.
- `personalizacao` não tinha commits exclusivos face a `main`.
- `windows-gpu-system` não tinha commits exclusivos face a `main` e foi removida após a integração.
- `personalizacao`, `settings-ui` e `wallpapers-gpu-system` foram removidas localmente e do remoto depois de confirmar que os seus commits estão contidos em `main`.

## Contratos preservados

- A UI altera o estado ativo via `ConfigStore`; não escreve no Lua original nem carrega extensões.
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

O teste GPU de pipeline está ignorado por depender de um adaptador e janela; a suite normal não comprova rendering real no hardware.
