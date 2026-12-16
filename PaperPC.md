# PaperPC — resumo do projeto

## Objetivo

Criar uma aplicação open source para personalização segura e modular do Windows, começando por uma base Rust pequena e evoluindo por fatias verticais testáveis. O produto poderá integrar wallpapers, widgets, temas, plugins e personalização de áreas do ambiente de trabalho, sem exigir uma coleção de aplicações independentes.

## Princípios que não se negociam

- Windows e Rust são o alvo e a linguagem iniciais. A arquitetura separa domínio e APIs específicas do Windows.
- Configuração editável, validação antes de aplicar, hot reload seguro e recuperação para a última configuração válida.
- Sem privilégios de administrador por omissão; sem injection de DLL nem alterações destrutivas ao sistema por omissão.
- Plugins com permissões explícitas, isolamento e falha contida. Não executar código de terceiros sem uma fronteira de segurança definida.
- Pausar trabalho gráfico quando não está visível, em fullscreen/jogo ou em condições de poupança de energia.
- Acessibilidade, teclado, redução de movimento e português/inglês fazem parte dos requisitos.
- Não distribuir conteúdo de terceiros nem prometer compatibilidade com formatos proprietários sem autorização e suporte legal verificado.
- Cada alteração deve compilar, ter testes proporcionais, documentação diretamente relacionada e critérios de aceitação observáveis.

## Âmbito atual

Esta entrega prepara o repositório, um workspace Rust mínimo e o ciclo de configuração Lua: validação isolada, aplicação do estado ativo, hot reload por polling, diagnóstico e rollback para a última válida. Ainda não implementa wallpapers GPU, overlay, plugins, efeitos no sistema nem modificações da taskbar.

Estrutura executável atual:

- `apps/paperpc`: CLI com `--help`, `--version`, `config validate|apply|show|watch|doctor|tree|enable|disable` e `image preview`. Ver `docs/commands.md`.
- `crates/paperpc-core`: constantes, tipos independentes da plataforma, política de visibilidade e modelo declarativo de widgets.
- `crates/paperpc-config`: leitura, validação e estado ativo de configuração Lua, com rollback.
- `crates/paperpc-platform-windows`: isolamento de processos com Job Objects, lock/substituição atómica de ficheiros e protótipo GDI de imagem estática; o resto do workspace continua independente de APIs Windows específicas.
- As integrações Windows de renderização e plugins só serão extraídas para crates quando uma fatia concreta o justificar.

## Decisões e limites

- Lua é uma opção de configuração do PaperPC, não uma característica herdada do Hyprland. A validação usa limites na VM (ADR 0002), corre num Job Object (ADR 0003), a aplicação mantém a última válida (ADR 0004) e o ajuste de imagem é opcional e retrocompatível (ADR 0008); hot reload e efeitos no sistema continuam por definir.
- A API de mods do PaperPC será própria. Windhawk serve de referência funcional, não de base para copiar hooks, injection ou compatibilidade binária.
- `wgpu` e LiquidRust são candidatos, não dependências já aprovadas. Confirmar versões, suporte Windows, licenças e custo antes de os adicionar.
- O trabalho de renderização/wallpapers com GPU decorre nas branches `wallpapers-gpu-system`/`windows-gpu-system`; o trabalho de configuração, CLI, widgets (modelo/gestão) e integração decorre na branch `personalizacao`. Ver `docs/branches/wallpapers-gpu-system-prompt.md` e `docs/branches/integration.md`.
- A personalização da taskbar depende do que as APIs públicas e suportadas do Windows permitem; apresentar limites ao utilizador em vez de prometer qualquer alteração.
- Os objetivos de CPU, memória, latência e FPS são provisórios até haver protótipo, hardware de referência e medições repetíveis.

## Contexto por tarefa

Não carregar toda a especificação em cada turno. Consultar apenas:

| Tarefa | Ler |
|---|---|
| Objetivo e regras globais | `PaperPC.md` |
| Mapa do projeto e onde está cada coisa | `docs/project-map.md` |
| Comandos CLI, env e schema | `docs/commands.md` |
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
