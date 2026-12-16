# ADR 0023: motor WebView2 partilhado, widget WindowsNoBarHelper e personalização em Lua

- Estado: aceite e implementado (host Tauri/WebView2 único com Notchtiva + WindowsNoBarHelper;SpeechRecognizer nativo; opções Lua para estes dois itens).
- Data: 2026-12-16.
- Relação: continua ADR 0016/0022; aplica as regras de APIs suportadas do `PaperPC.md`.

## Contexto

O cliente pediu:
- um único motor WebView2 partilhado por vários temas/plugins/widgets, sem vários motores WebView2 simultâneos;
- remoção de plugins/widgets falsos/de demonstração;
- personalização do PaperPC, dos plugins e do futuro widget `WindowsNoBarHelper` através de ficheiros Lua;
- widget React `WindowsNoBarHelper` (painel lateral em fullscreen/na borda, lançador de apps, lixeira com arrastar de ficheiros, esvaziar lixeira, abrir última captura de ecrã);
- correcção de escrita de texto no Notchtiva embutido e nova aba de áudio-para-texto;
- catálogo exaustivo de propriedades em `catalogo_completo_opcoes_rust_win11.md`.

## Decisão

### Limite de APIs suportadas

O catálogo fornecido inclui propriedades que dependem de injecção/hooks em processos alheios (árvore XAML de `explorer.exe`, `StartMenuExperienceHost.exe`, `ShellExperienceHost.exe`, `File Explorer`, hooks COM/XAML e `SHAppBarMessage`/`SPI_SETWORKAREA`). Essas propriedades **não são implementadas**: violam a regra do projecto de não usar DLL injection, hooks em processos alheios, mensagens de shell não documentadas ou alterações não suportadas do sistema. Aplicam-se apenas APIs suportadas sobre janelas próprias (DWM attributes, janela overlay), Shell APIs documentadas e ficheiros/configuração do utilizador. O esquema Lua deve rejeitar explicitamente propriedades dessas categorias em vez de as aceitar e ignorar.

### Motor WebView2 partilhado

Implementado no crate `crates/notchtiva-embedded`: uma única aplicação Tauri/WebView2 embutida no processo PaperPC hospeda duas vistas React na mesma inicialização — a janela `main` do Notchtiva e a janela `nobar` do WindowsNoBarHelper. O host é iniciado quando o plugin `notchtiva` ou o widget `windows-no-bar-helper` está ativo; a configuração é enviada ao host via `EmbeddedNotchtiva::apply_settings` e lida pelas vistas via comando `get_embedded_settings`/eventos de settings. Não se cria um segundo runtime Tauri/WebView2 por widget.

### WindowsNoBarHelper

- Vista React (`frontend/nobar`, bundle em `dist/nobar.{html,js,css}`) na janela `nobar` do host partilhado.
- A janela fica oculta até o cursor chegar à borda configurada (direita/por omissão; esquerda suportada) e, por omissão, só em fullscreen foreground (`foreground_is_fullscreen`); `require_fullscreen=false` permite testar sem fullscreen. Ao sair do painel/fullscreen fica oculta.
- Painel com lançadores configuráveis; predefinições: lixeira, Gestor de Tarefas, Spotify e última captura de ecrã. `ShellExecuteW` para iniciar apps; `SHFileOperationW` com `FOF_ALLOWUNDO` para mover ficheiros largados para a lixeira; botão direito na lixeira confirma e usa `SHEmptyRecycleBinW`; última captura procura em Pictures/Screenshots, OneDrive/Pictures/Screenshots e Videos/Captures.
- Personalização Lua em `widget_options["windows-no-bar-helper"]`: `side` (`left`/`right`), `width` 140–480, `height` 180–1400, `font_family`, `font_size` 9–32, `require_fullscreen`, `edge_trigger_px` 1–40, `apps` (`id=nome=target|...`, com `builtin:trash`/`builtin:last_screenshot`) e `icons` (`id=ícone|...`).

### Lua

O schema Lua existente aceita opções reais apenas para `notchtiva` e `windows-no-bar-helper`; os IDs falsos continuam rejeitados. Opções Notchtiva: `scale_percent` 50–200, `alignment`, `offset_x`, `offset_y`, `hidden_tabs`, `tab_order`, `bar_style`, `theme`. As opções são validadas, persistidas no estado activo e aplicadas ao host embutido. A personalização total do PaperPC e as bases default fornecidas pelo utilizador ficam para a próxima iteracão; propriedades do catálogo que exigem injection/hooks em processos alheios continuam rejeitadas por princípio.

### Notchtiva

- Correcção de teclado: `WS_EX_NOACTIVATE` é removido quando a superfície deixa de ser click-through e readicionado ao sair, permitindo focar a WebView2 e escrever em inputs.
- Nova aba React “Voice to Text” (`AudioTextPanel`) com modo toggle e hold-to-talk, texto parcial/final, copiar/limpar. O backend usa `Windows.Media.SpeechRecognition` (`SpeechRecognizer`, constraint Dictation, sessão contínua com `ResultGenerated`/`HypothesisGenerated`) e emite eventos `notchtiva://transcription`; requer pacote de idioma de voz e microfone do Windows, reportando erro se indisponíveis.
- O frontend React foi copiado para `crates/notchtiva-embedded/frontend/` e reconstruído para `dist/`; a personalização Lua é aplicada ao config do frontend e às posições x/y da janela no backend.

## Consequências

- Removidos do catálogo os sete widgets e quatro plugins falsos anteriormente existentes; agora existem apenas o widget `windows-no-bar-helper` e o plugin `notchtiva`, ambos com runtime real no host partilhado. `widget_options` dos IDs antigos continua rejeitado.
- O WebView2 mantém processos de browser filhos, mas há um único host Tauri/WebView2 no processo PaperPC para Notchtiva e WindowsNoBarHelper.
- A transcrição depende do reconhecimento de voz do Windows e pode não estar disponível em todos os idiomas/instalações; não há modelo local alternativo nem cache de transcrições.
- As propriedades de taskbar/Start Menu/Notification Center/File Explorer do catálogo anexo continuam fora do suporte por exigirem hooks/injecção em processos alheios.
