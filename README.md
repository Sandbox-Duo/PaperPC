# PaperPC

Base open source para uma aplicação modular de personalização segura do Windows, escrita em Rust.

- [Resumo e princípios](PaperPC.md)
- [Arquitetura e limites entre módulos](docs/architecture.md)
- [ADR 0002 — validação de configuração Lua](docs/decisions/0002-lua-config-validation.md)
- [ADR 0003 — isolamento de processos](docs/decisions/0003-process-isolation.md)
- [ADR 0004 — aplicação e rollback de configuração](docs/decisions/0004-config-apply-rollback.md)
- [ADR 0005 — protótipo de imagem estática](docs/decisions/0005-static-image-backend.md)
- [ADR 0006 — janela GDI e visibilidade](docs/decisions/0006-gdi-window-visibility.md)
- [ADR 0007 — ajuste de imagem sem distorção](docs/decisions/0007-image-fit.md)
- [ADR 0008 — ajuste de imagem na configuração](docs/decisions/0008-image-fit-in-config.md)
- [ADR 0009 — hot reload com watcher](docs/decisions/0009-config-watch.md)
- [ADR 0010 — estado ativo atómico e serializado](docs/decisions/0010-atomic-state-and-lock.md)
- [Prompt do branch `wallpapers-gpu-system`](docs/branches/wallpapers-gpu-system-prompt.md)
- [Backlog de widgets, plugins e funcionalidades](docs/backlog.md)
- [Análise das referências](docs/references.md)
- [Fluxo de trabalho e poupança de contexto](docs/agent-workflow.md)
- [Estado e próximo passo](paperpc_state.yaml)
- [Mapa do projeto](docs/project-map.md)
- [Comandos CLI e configuração](docs/commands.md)
- [Contrato de integração entre branches](docs/branches/integration.md)

## Requisitos

- Rust stable e Cargo (MSRV declarada: 1.85).

## Verificar

```powershell
cargo fmt --all -- --check
cargo test --workspace
cargo run -p paperpc -- --help
cargo run -p paperpc -- config validate config.lua
cargo run -p paperpc -- config apply config.lua
cargo run -p paperpc -- config show
cargo run -p paperpc -- config watch config.lua
cargo run -p paperpc -- config doctor config.lua
cargo run -p paperpc -- config tree
cargo run -p paperpc -- config enable widget clock
cargo run -p paperpc -- image preview imagem.bmp
```

Exemplos de configuração: `examples/minimal.lua` e `examples/dark-contain.lua`.

O workspace inclui a fundação e o ciclo de configuração Lua (`schema_version = 1`, `theme.mode` em `system`, `light` ou `dark`, `image.fit` opcional em `cover` ou `contain`, e listas opcionais `widgets`/`plugins` de ids ativos): validação isolada num Job Object, aplicação do estado ativo, hot reload por polling, diagnóstico, gestão de widgets/plugins ativos (`config enable/disable/tree`) e manutenção da última configuração válida quando uma nova falha. `PAPERPC_CONFIG_PATH` escolhe o ficheiro de estado. Existe uma janela GDI de pré-visualização de BMP por 2 s (640×360, com recorte sem distorção), com pausa de desenho quando oculta ou em fullscreen. Ainda não há wallpaper GPU, overlay, widgets com UI ou plugins com execução em sandbox.
