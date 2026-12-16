# PaperPC

Aplicação open source em Rust para personalização do Windows: wallpapers, widgets e plugins. A UI e a CLI estão implementadas; existe um overlay GPU persistente para imagens BMP/PNG/JPEG e vídeo MP4 com 20 efeitos WGSL próprios, conversão opcional de `.pkg`/`.tex` com RePKG externo local e um host Tauri/WebView2 embutido partilhado que serve o plugin Notchtiva e o widget WindowsNoBarHelper (sem `notchtiva.exe` separado). Não há suporte a shaders `.dxs`/runtime de cenas do Wallpaper Engine nem outros widgets/plugins sem runtime real.

## Regras

- Sem DLL injection, hooks em processos alheios, elevação silenciosa ou alterações destrutivas.
- Configuração inválida não substitui a última válida; capacidades são negadas por omissão.
- Widgets/plugins não são activados por omissão nem carregados só por constarem no estado.
- Windows e Rust são o alvo e a linguagem iniciais; a arquitetura separa domínio e APIs específicas do Windows.
- Não executar código de terceiros sem fronteira de segurança definida. Permissões são explícitas e negadas por omissão.
- Pausar trabalho gráfico quando não está visível, em fullscreen/jogo ou em condições de poupança de energia.
- Acessibilidade, teclado, redução de movimento e português/inglês fazem parte dos requisitos.
- Não distribuir conteúdo de terceiros nem prometer suporte para formatos proprietários sem autorização e suporte legal verificado. Shaders `.dxs` (DXBC/HLSL) e o runtime de cenas do Wallpaper Engine continuam fora do suporte; `.pkg`/`.tex` só podem ser traduzidos por CLI externa opcional RePKG (ADR 0021). Ver ADR 0014.
- Fazer alterações pequenas, testadas e reversíveis; metas de desempenho são provisórias.

## O que existe

- `apps/paperpc`: CLI de configuração/diagnóstico, UI egui com páginas de configuração, widgets, plugins e Material Lab, e pré-visualização de imagens.
- `paperpc ui`: interface egui com barra superior e abas (estilo Windhawk), tema claro/escuro/sistema e idioma (navegação/definições/wallpaper em pt/en), catálogo apenas com extensões reais (`notchtiva` e `windows-no-bar-helper`; itens falsos removidos). Ambos correm no mesmo host Tauri/WebView2 embutido no processo PaperPC (`crates/notchtiva-embedded`) e são activados/iniciados/parados pela UI, sem executável externo. O Notchtiva inclui a aba Voice to Text (transcrição nativa do Windows, toggle ou segurar para falar) e opções Lua de escala/alinhamento/offset/separadores/tema; o WindowsNoBarHelper é um painel React lateral (predefinição: aparece na borda direita mesmo com janelas à frente, topmost, com lançadores configuráveis, arrastar ficheiros para a lixeira, esvaziar lixeira com confirmação e abrir a última captura de ecrã). A aba **Wallpapers** inclui todos os controlos explícitos do wallpaper (imagem/MP4, display, placement, FPS, quality, GPU, som/volume, efeito WGSL, Set/Remove/Pause/Stop e RePKG); a página Configuração inclui as definições gerais da aplicação (Auto Run, System Tray, Start Minimized, Hardware Acceleration, Auto Update, Language & Theme, Reset Settings), aparência e Material Lab. O wallpaper permanece visível/animado em "Mostrar área de trabalho" (Win+D) através de topmost temporário apenas enquanto o desktop está em foreground (sem WorkerW/Progman) e volta para trás das janelas quando outra aplicação é ativada. Fechar para a bandeja mantém o wallpaper e clicar no ícone reabre.
- `crates/paperpc-config`: validação Lua isolada, estado activo, hot reload e diagnóstico.
- `crates/paperpc-core`: política de visibilidade e modelos declarativos; Clock sem rendering.
- `crates/paperpc-renderer`: ciclo de frames, leitores estáticos BMP/PNG/JPEG, UV e métricas sem dependência de backend.
- `crates/paperpc-renderer-gpu`: protótipo `wgpu` 26.0.1 com shader WGSL, 20 variações de efeitos próprios, preferências de GPU/filtro e janela Win32.
- `crates/paperpc-platform-windows`: Job Objects, lock atómico, GDI, janelas e visibilidade, auto-arranque no registo do utilizador, descodificação MP4 (Media Foundation) e áudio de vídeo (MediaPlayer WinRT).
- `paperpc render wallpaper`: overlay GPU persistente com uma janela por monitor para imagens BMP/PNG/JPEG ou vídeo MP4 (loop, FPS/qualidade/GPU/som/efeitos configuráveis em Lua e UI), dimensões DPI-aware, placement fill/fit/stretch/center/span, geometria validada por monitor e política de visibilidade partilhada; também pode ser iniciado, pausado e parado pela UI/bandeja. Não altera o wallpaper persistente do Windows e pode cobrir os ícones.
- `paperpc convert <ficheiro.pkg|.tex|pasta> [--output <pasta>] [--force]` e o botão correspondente na página Configuração usam o RePKG externo local (não distribuído; `scripts/install-repkg-local.ps1`) para extrair imagens estáticas para `%LOCALAPPDATA%\PaperPC\converted\...` ou, em lote, para `%LOCALAPPDATA%\PaperPC\library\<projecto>`. A análise lê `project.json` (tipo, título, preview, ficheiro, flags de áudio/vídeo, propriedades, tags, workshop) e escreve `paperpc-analysis.json` por wallpaper e `paperpc-library.json` na raiz, com cache incremental e classificação de suporte; a UI executa a pasta em segundo plano e permite escolher uma imagem PNG/JPEG/BMP recomendada ou um vídeo MP4 extraído; GIFs não são reproduzidos e shaders `.dxs`/animações não são executados.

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

O ciclo Lua valida scripts numa VM limitada (ADR 0002), usa um Job Object (ADR 0003) e conserva a última configuração válida (ADR 0004). O hot reload e a serialização das aplicações estão implementados (ADRs 0009 e 0010). Notchtiva e WindowsNoBarHelper correm no mesmo host embutido no processo PaperPC numa thread Tauri/WebView2 (ADRs 0022/0023): não há `notchtiva.exe` separado, mas o WebView2 continua a criar processos de browser; ambos começam desactivados e o host só arranca quando um deles é activado. As opções reais em `widget_options` são validadas e rejeitam chaves/valores desconhecidos; as restantes propriedades do catálogo externo que exijam hooks/injecção em processos alheios ou alteração de work area continuam rejeitadas. A transcrição de voz usa `Windows.Media.SpeechRecognition` e depende do microfone e do pacote de idioma de voz do Windows. Sem isolamento de processo nem sandbox de ficheiros/rede; a licença Source-Available e a autorização registada no ADR 0020 continuam aplicáveis (ver `crates/notchtiva-embedded/SOURCE-NOTICE.md`).

- `wgpu` 26.0.1 é o backend GPU adotado (MIT/Apache-2.0, DX12/Vulkan no Windows, MSRV 1.84), sem alterar o MSRV 1.85 do workspace; ver ADR 0012.
- A UI utiliza egui; não usa LiquidRust nem oferece blur/transparência nativos. O Material Lab apresenta uma simulação visual local desenhada em egui, não refração/blur real de framebuffer nem efeitos aplicados ao desktop. A personalização da taskbar depende de APIs públicas suportadas.
- `render bench` mede o ciclo com desenho vazio, não o custo do backend ou FPS do monitor.
- `convert` requer RePKG instalado localmente em `%APPDATA%\PaperPC\tools\repkg\RePKG.exe` ou `PAPERPC_REPKG_EXE`; o build local do RePKG depende de .NET e emite avisos de vulnerabilidades conhecidas em `SixLabors.ImageSharp` 2.1.9 da source fornecida. O processo corre num Job Object com tempo/memória limitados, sem sandbox de ficheiros/rede.
- O overlay de wallpaper aceita BMP, PNG, JPEG e vídeo MP4 (Media Foundation) com efeitos WGSL próprios (ADR 0024); GIF e shaders `.dxs`/runtime de cenas do Wallpaper Engine continuam sem suporte. `paperpc convert` traduz `.pkg`/`.tex` com RePKG externo opcional (ADR 0021), sem prometer compatibilidade com o Wallpaper Engine. O comando CLI permanece ativo até Ctrl+C ou remoção de todos os monitores, salvo `--duration`; na UI/bandeja `Stop` termina os workers e `Sair` fecha tudo sem deixar janelas órfãs. O build/execução habitual é `cargo build --release -p paperpc` (release sem consola). Para gerar os pacotes completos para GitHub, usa `builder.bat` (cria/usa `.venv` com Python 3.14 e gera portátil, código-fonte, executável, checksums, notas e `latest.json` em `dist/github/`).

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
