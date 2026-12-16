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
- [ADR 0011 — rendering observável antes da GPU](docs/decisions/0011-observability-before-gpu.md)
- [ADR 0012 — apresentação GPU com wgpu](docs/decisions/0012-wgpu-backend-and-wgsl-shader.md)
- [ADR 0013 — host de wallpaper e shader fallback](docs/decisions/0013-wallpaper-host-and-fallback-shader.md)
- [ADR 0014 — compatibilidade com Wallpaper Engine](docs/decisions/0014-wallpaper-engine-compatibility.md)
- [ADR 0015 — modelo declarativo de widgets](docs/decisions/0015-widget-model.md)
- [ADR 0016 — widgets/plugins ativos na configuração](docs/decisions/0016-active-extensions.md)
- [ADR 0017 — primeira UI e integração com a bandeja](docs/decisions/0017-ui-shell-and-tray.md)
- [ADR 0018 — overlay GPU persistente multi-monitor](docs/decisions/0018-persistent-multimonitor-wallpaper-overlay.md)
- [Registo do trabalho `wallpapers-gpu-system`](docs/branches/wallpapers-gpu-system-prompt.md)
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
cargo run -p paperpc -- render bench
cargo run -p paperpc -- render gpu imagem.bmp
cargo run -p paperpc -- render wallpaper imagem.bmp --contain --duration 3
```

Exemplos de configuração: `examples/minimal.lua` e `examples/dark-contain.lua`.

O workspace inclui uma UI liquid-inspired (`paperpc ui`) com catálogo informativo de sete widgets e quatro plugins, IDs estáveis e valores base seguros sugeridos. Estes valores não são persistidos individualmente; declarar um ID só altera a lista no estado activo, não executa código nem concede capacidades. Widgets/plugins continuam desactivados por omissão e ainda não têm runtime. A UI pode guardar tema/ajuste; fechar a janela esconde-a na bandeja, sem auto-arranque. O efeito de vidro/blur LiquidRust não está integrado. O ciclo Lua inclui validação isolada num Job Object, aplicação, hot reload, diagnóstico e recuperação lógica. O comando `render wallpaper` mantém um overlay GPU de BMP por monitor até Ctrl+C; `--duration 3` limita a execução a três segundos. Não altera o wallpaper persistente do Windows e pode cobrir os ícones. Projetos Wallpaper Engine continuam sem suporte.
