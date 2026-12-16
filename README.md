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
- [ADR 0013 — primeira UI e integração com a bandeja](docs/decisions/0013-ui-shell-and-tray.md)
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
cargo run -p paperpc -- ui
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

O workspace inclui uma primeira UI de configurações (`paperpc ui`) com estilo liquid-inspired, estado activo, gestão declarativa de widgets/plugins e bandeja do sistema. Fechar a janela esconde a aplicação na bandeja; não há auto-arranque com o Windows. A UI pode guardar tema/ajuste, criar um estado mínimo e desactivar ids declarados. Não executa plugins nem renderiza widgets; plugins sem catálogo não podem ser activados pela UI. O efeito de vidro/blur LiquidRust ainda não está integrado. O ciclo Lua inclui validação isolada num Job Object, aplicação, hot reload, diagnóstico e recuperação lógica. Existe também uma pré-visualização GDI temporária de BMP; ainda não há wallpaper de desktop nem runtime de widgets/plugins.
