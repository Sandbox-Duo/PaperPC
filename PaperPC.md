# PaperPC

Aplicação open source em Rust para personalização segura do Windows: wallpapers, widgets e plugins. A UI e a CLI estão implementadas; existe um overlay GPU persistente para imagens BMP, mas ainda não há runtime de widgets/plugins nem suporte a projetos Wallpaper Engine.

## Regras

- Sem DLL injection, hooks em processos alheios, elevação silenciosa ou alterações destrutivas.
- Configuração inválida não substitui a última válida; capacidades são negadas por omissão.
- Widgets/plugins não são activados por omissão nem carregados só por constarem no estado.
- Windows e Rust são o alvo e a linguagem iniciais; a arquitetura separa domínio e APIs específicas do Windows.
- Não executar código de terceiros sem fronteira de segurança definida. Permissões são explícitas e negadas por omissão.
- Pausar trabalho gráfico quando não está visível, em fullscreen/jogo ou em condições de poupança de energia.
- Acessibilidade, teclado, redução de movimento e português/inglês fazem parte dos requisitos.
- Não distribuir conteúdo de terceiros nem prometer suporte para formatos proprietários sem autorização e suporte legal verificado. Os projetos do Wallpaper Engine (`.dxs` DXBC/HLSL e `scene.pkg`) não são suportados; ver ADR 0014.
- Fazer alterações pequenas, testadas e reversíveis; metas de desempenho são provisórias.

## O que existe

- `apps/paperpc`: CLI de configuração/diagnóstico, UI egui com páginas de configuração, widgets, plugins e Material Lab, e pré-visualização de imagens.
- `paperpc ui`: catálogo de sete widgets e quatro plugins; opções Lua tipadas podem ser validadas, persistidas e inspeccionadas, mas ainda não há runtime de extensões.
- `crates/paperpc-config`: validação Lua isolada, estado activo, hot reload e diagnóstico.
- `crates/paperpc-core`: política de visibilidade e modelos declarativos; Clock sem rendering.
- `crates/paperpc-renderer`: ciclo de frames, leitor BMP, UV e métricas sem dependência de backend.
- `crates/paperpc-renderer-gpu`: protótipo `wgpu` 26.0.1 com shader WGSL e janela Win32.
- `crates/paperpc-platform-windows`: Job Objects, lock atómico, GDI, janelas e factos de visibilidade.
- `paperpc render wallpaper`: overlay GPU persistente com uma janela por monitor, dimensões DPI-aware e política de visibilidade partilhada; não altera o wallpaper persistente do Windows e pode cobrir os ícones.

## Próximo passo e documentação

O próximo passo está em `paperpc_state.yaml`. Consultar apenas o documento necessário:

- CLI/schema: `docs/commands.md`
- Módulos e limites: `docs/architecture.md`
- Branches: `docs/branches/integration.md`
- Funcionalidades futuras: `docs/backlog.md`
- Referências analisadas: `docs/references.md`
- Decisões: `docs/decisions/`

Detalhes históricos estão nos commits e ADRs; não devem ser copiados para prompts nem para o estado corrente.

Verificação habitual: `cargo fmt --all -- --check` e `cargo test --workspace`.

O ciclo Lua valida scripts numa VM limitada (ADR 0002), usa um Job Object (ADR 0003) e conserva a última configuração válida (ADR 0004). O hot reload e a serialização das aplicações estão implementados (ADRs 0009 e 0010); rollback de efeitos do sistema e runtime de extensões continuam por definir.

- `wgpu` 26.0.1 é o backend GPU adotado (MIT/Apache-2.0, DX12/Vulkan no Windows, MSRV 1.84), sem alterar o MSRV 1.85 do workspace; ver ADR 0012.
- A UI utiliza egui; não usa LiquidRust nem oferece blur/transparência nativos. O Material Lab apresenta uma simulação visual local desenhada em egui, não refração/blur real de framebuffer nem efeitos aplicados ao desktop. A personalização da taskbar depende de APIs públicas suportadas.
- `render bench` mede o ciclo com desenho vazio, não o custo do backend ou FPS do monitor.
- O overlay de wallpaper aceita BMP; projetos Wallpaper Engine (`scene.pkg`/`.dxs`) continuam sem suporte. O comando permanece ativo até Ctrl+C, salvo `--duration`.

## Contexto por tarefa

Não carregar toda a especificação em cada turno. Consultar apenas:

| Tarefa | Ler |
|---|---|
| Objetivo e regras globais | `PaperPC.md` |
| Módulos e dependências | `docs/architecture.md` |
| Widgets, plugins e funcionalidades planeadas | `docs/backlog.md` |
| Aprendizagens verificadas das referências | `docs/references.md` |
| Ciclo de trabalho económico em tokens | `docs/agent-workflow.md` |
| Estado e próximo passo | `paperpc_state.yaml` |

## Começar

Requer Rust/Cargo. Na raiz:

```powershell
cargo run -p paperpc -- --help
cargo run -p paperpc -- config validate config.lua
cargo test --workspace
```

Estado atual e próximo passo: `paperpc_state.yaml`.
