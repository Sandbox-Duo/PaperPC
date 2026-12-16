# Contrato de integração entre branches

Trabalho paralelo:

- `personalizacao`: configuração, CLI, hot reload, diagnóstico, integração, modelo de widgets.
- `wallpapers-gpu-system` / `windows-gpu-system`: sistema de renderização, wallpapers com GPU e UI/rendering de widgets.

Nota: existe uma branch `windows-gpu-system` criada no remoto pelo colega; é tratada como a mesma frente de rendering até haver decisão contrária.

## Fronteira

| `personalizacao` pode alterar | `wallpapers-gpu-system` / `windows-gpu-system` pode alterar |
|---|---|
| `crates/paperpc-config/**` | `crates/paperpc-renderer/**` (novo) e/ou módulos de rendering em `paperpc-platform-windows` |
| `apps/paperpc/src/main.rs` (comandos e orquestração) | código de rendering atrás de uma entrada própria |
| `crates/paperpc-core/src/visibility.rs`, `widget.rs` (regras puras) | consumo das regras puras, sem as redefinir |
| `crates/paperpc-platform-windows/src/file_lock.rs`, `lib.rs` | `crates/paperpc-platform-windows/Cargo.toml` (features windows-sys necessárias) |

Regra comum: **não alterar o schema Lua nem os comandos `config`** a partir do branch de rendering; a integração com a configuração (ex.: obter o `image.fit`, `widgets` ou `plugins` ativos) faz-se por API em `paperpc-config` ou por PR combinado.

## API de integração com a configuração

O branch de rendering/UI deve consumir o estado ativo através de:

- `paperpc_config::store::ConfigStore::current()` → `Option<Config>` com `theme.mode`, `image.fit`, `widgets.enabled` e `plugins.enabled`;
- `paperpc_config::ImageFit` → `paperpc_platform_windows::image::Fit` (mapeamento já feito na CLI);
- `paperpc_core::visibility::decide(...)` para pausa;
- `paperpc_core::widget::{activate, should_draw, WidgetState, Permissions}` para widgets.

Não duplicar estas regras no rendering.

## Ficheiros partilhados (risco de conflito)

- `Cargo.toml`, `Cargo.lock`
- `apps/paperpc/src/main.rs`
- `crates/paperpc-platform-windows/Cargo.toml`
- `docs/architecture.md`, `PaperPC.md`, `paperpc_state.yaml`

Para estes ficheiros:

1. Manter as alterações mínimas.
2. Registar em `paperpc_state.yaml` o que foi tocado.
3. Integrar por PR com rebase sobre a branch de destino e correr `cargo fmt --all -- --check` + `cargo test --workspace`.

## Integração com a configuração

Quando o branch de rendering quiser usar o estado ativo, a API pública deve passar por `paperpc-config::store::ConfigStore::current()` e `paperpc_config::ImageFit` (mapeada para `paperpc_platform_windows::image::Fit` na CLI), para evitar duas leituras divergentes do estado.

## Ordem sugerida de merge

1. Um PR de `personalizacao` → `main` com o ciclo de configuração estável.
2. Um PR de `wallpapers-gpu-system` → `main` com o protótipo de rendering, rebased.
3. Se houver conflito em `main.rs` ou `Cargo.toml`, resolve-se num PR conjunto pequeno, preferindo manter a lógica de configuração intacta.

## Critério de aceitação da integração

- `cargo fmt --all -- --check` e `cargo test --workspace` passam em `main`.
- `--help`, `--version`, `config validate|apply|show|watch|doctor` e `image preview` continuam a funcionar.
- Limitações e decisões do rendering ficam em ADR e `paperpc_state.yaml`.
