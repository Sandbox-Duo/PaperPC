# Mapa do projeto

Este documento é o índice de orientação para humanos e agentes. Diz **onde está cada coisa** e **o que está feito**, sem duplicar o conteúdo dos ADRs.

## Onde fica cada documento

| Documento | Para que serve |
|---|---|
| `PaperPC.md` | Objetivo, princípios e âmbito atual (ler sempre) |
| `paperpc_state.yaml` | Estado, decisões, problemas conhecidos e próximo passo |
| `docs/architecture.md` | Módulos, dependências e ciclo de configuração |
| `docs/backlog.md` | Inventário de funcionalidades possíveis (não é contrato) |
| `docs/references.md` | Aprendizagens das referências públicas |
| `docs/agent-workflow.md` | Ciclo de trabalho económico em contexto |
| `docs/commands.md` | Referência de comandos CLI, variáveis de ambiente e schema |
| `docs/branches/` | Trabalho paralelo e prompts de coordenação |
| `docs/decisions/NNNN-*.md` | Decisões de arquitetura (ADRs) |

## Crates

| Crate | Responsabilidade | Não pode |
|---|---|---|
| `crates/paperpc-core` | Tipos e regras puras, independentes da plataforma (`visibility`, `widget`) | Importar APIs Windows, UI, renderização ou Lua |
| `crates/paperpc-config` | Validação Lua, estado ativo, hot reload, diagnóstico | Aplicar efeitos no sistema |
| `crates/paperpc-platform-windows` | Job Objects, lock/substituição atómica, GDI/janela e factos de visibilidade | Conter lógica de domínio de configuração |
| `crates/paperpc-renderer` | Superfície lógica, ciclo de frames, BMP, UV e métricas | Depender de backend ou APIs Windows |
| `crates/paperpc-renderer-gpu` | Backend wgpu e shader WGSL para apresentar imagens num HWND | Alterar a preferência nativa do Windows ou interpretar projetos proprietários |
| `apps/paperpc` | CLI, primeira UI `egui` e orquestração | Conter regras de domínio ou executar extensões |

## Estado por área

| Área | Estado | Onde |
|---|---|---|
| Validação Lua isolada | Feito: APIs removidas, limites de VM, Job Object | `paperpc-config`, `paperpc-platform-windows` |
| Schema (`schema_version`, `theme.mode`, `image.fit`, `widgets`, `plugins`) | Feito, retrocompatível | `crates/paperpc-config/src/lib.rs` |
| Gestão de ativos | Feito: `config enable/disable <widget|plugin> <id>`, `config tree` | `crates/paperpc-config/src/store.rs`, CLI |
| Estado ativo + rollback lógico | Feito: lock interprocessos 2 s, substituição atómica | `crates/paperpc-config/src/store.rs` |
| Hot reload | Feito: polling 200 ms + debounce | `crates/paperpc-config/src/watch.rs`, `config watch` |
| Diagnóstico | Feito: estado ativo vs fonte, validade | `crates/paperpc-config/src/diagnose.rs`, `config doctor` |
| Visibilidade/energia | Feito na política e recolha Windows; monitores múltiplos | `paperpc-core::visibility`, `paperpc-platform-windows::window` |
| Imagem estática GDI | Protótipo: BMP, Blit, Cover/Contain, janela 640×360 2 s | `paperpc-platform-windows::{image,window}` |
| Widgets (modelo) | Feito: id, capacidades, permissões, falha contida, gate de desenho | `paperpc-core::widget` |
| UI de configurações | Protótipo: editar estado activo, listar/desactivar extensões declaradas, bandeja | `apps/paperpc/src/ui.rs` |
| Catálogo de widgets/plugins | Feito: 7 widgets e 4 plugins identificados com valores base informativos; sem persistência individual, runtime ou concessão de permissões | `apps/paperpc/src/extension_catalog.rs`, `apps/paperpc/src/ui.rs` |
| Renderização/wallpapers GPU | Overlay BMP persistente por monitor, DPI-aware e com política de visibilidade; sem compatibilidade Wallpaper Engine | `paperpc-renderer`, `paperpc-renderer-gpu`, `render wallpaper` |
| Runtime de wallpaper/widgets/plugins, efeitos no sistema e taskbar | Não iniciado | — |

## Decisões (ADRs)

- `0001` — workspace Rust pequeno.
- `0002` — validação Lua com limites de VM.
- `0003` — processo isolado com Job Object.
- `0004` — aplicar mantendo a última válida (estado em texto).
- `0005` — protótipo de imagem estática com GDI.
- `0006` — janela GDI e factos de visibilidade.
- `0007` — ajuste de imagem sem distorção.
- `0008` — `image.fit` opcional na configuração.
- `0009` — hot reload com watcher.
- `0010` — substituição atómica e serialização do estado ativo.
- `0011` — ciclo declarativo de rendering e métricas.
- `0012` — apresentação GPU com wgpu e WGSL.
- `0013` — primeiro host de wallpaper e shader fallback.
- `0014` — limites de compatibilidade com Wallpaper Engine.
- `0015` — modelo declarativo de widgets.
- `0016` — widgets e plugins ativos na configuração.
- `0017` — primeira UI e integração com a bandeja.
- `0018` — overlay GPU persistente multi-monitor.

## Branches

- `main` — integra configuração, UI liquid-inspired, renderer GPU e overlay BMP persistente multi-monitor.
- `personalizacao` e `wallpapers-gpu-system` — trabalhos integrados em `main`.
- `windows-gpu-system` — branch sem commits exclusivos, removida após confirmar a integração em `main`.

Ver `docs/branches/integration.md` para o contrato de integração.
