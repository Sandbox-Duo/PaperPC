# Backlog funcional

Inventário reestruturado do pedido inicial. É uma lista de possibilidades, não uma promessa de entrega nem um contrato de compatibilidade. Priorizar por fatias verticais e dependências; não criar uma implementação por cada linha.

## Requisitos transversais

- Personalizar temas, cores, blur, transparência, animação, layout, fontes, ícones, posição, tamanho e comportamento.
- Configuração editável; validação, reload e rollback seguros.
- Funcionar sem admin por omissão; capacidades/permissões explícitas e revogáveis.
- Pausar em fullscreen/jogos, ocultação, idle e condições de energia configuráveis.
- Teclado, contraste, escala e redução de movimento; português e inglês com strings externalizadas.
- Portabilidade de configurações, backup/restauro, logging local, diagnóstico e recuperação.

## Primeira sequência sugerida

1. Base do workspace, CLI, logging e decisões de arquitetura.
2. Um caminho vertical escolhido, com estado, erro e teste observáveis.
3. Imagem estática e ciclo de visibilidade por ecrã; só depois formatos dinâmicos.
4. Overlay/widgets com regras de fullscreen e acessibilidade.
5. Configuração editável/hot reload com validação e rollback.
6. API de plugins apenas após definir isolamento/capacidades demonstráveis.
7. Explorar taskbar apenas dentro dos limites documentados e testáveis das APIs Windows.

## Widgets planeados

### Primeira experiência

- **Music Player:** capa, faixa, artista, álbum, letra e controlos; modo compacto e modo expandido com progresso/letra. Hover fora dos botões expande; hover nos controlos mantém compacto; clique fixa/desfixa. Fundo derivado do wallpaper/música, transições suaves, sem flicker.
- **Utility Background:** painel inicialmente à esquerda; zona de reciclagem para ficheiros arrastados, clipboard e gestor de screenshots. PrintScreen copia a captura mais recente; a segunda pressão abre/alternar histórico das duas últimas sem duplicados nem corrida.
- **Clock/World Clock**, **Calendar** (ICS/CalDAV opcional), **Weather** (localização/API configuráveis).
- **System Monitor** (CPU/GPU/RAM/VRAM/disco/rede/temperatura quando disponível), **Battery/Power** e **Volume Mixer** por aplicação.

### Media, captura e produtividade

- Media Controls; Lyrics sincronizadas com fallback; Audio Visualizer com limite de FPS.
- Notifications Center com histórico/DND; Clipboard History com pesquisa/fixação e opções de privacidade.
- Screenshot Manager; Quick Notes; Todo/Tasks; Pomodoro/Focus.
- Launcher/Search para apps, ficheiros e comandos; Keyboard Shortcuts Cheatsheet.

### Ambiente e sistema

- App Dock; Workspace/Window Switcher; Network/Bluetooth.
- RSS/News; Stocks/Crypto opcional com indicação de dados externos.
- Disk Cleaner com pré-visualização segura; File Drop Zone para copiar/mover/abrir pasta.
- Theme Switcher; Backup/Restore Widget; Screen Time/Focus Stats local e opcional; bateria de periféricos quando suportada.

## Plugins/extensões planeados

### Fontes e rendering de wallpapers

- Imagem estática com crop inteligente/parallax; vídeo em loop; HTML via WebView2 opcional; shader WGSL/GLSL; cenas 2D/2.5D.
- Importação de assets do utilizador compatíveis com formatos legalmente suportados, com limitações documentadas. Não redistribuir conteúdo nem contornar DRM.
- Cache, pré-carregamento, pausa em fullscreen e limites de recursos são requisitos do host, não privilégios implícitos do plugin.

### Aparência

- Theme Engine; Liquid Glass; Acrylic/Mica/Blur; Rounded Corners/Shadows; acessibilidade e internacionalização.
- LiquidRust é um candidato de rendering, não um sistema de temas nem uma dependência aprovada.

### Taskbar e automação

- Alinhamento, transparência/blur, system tray, dock/workspaces, menu iniciar e contexto.
- Window Rules/Automation; Hotkey/Gesture; Performance Governor/modo jogo.
- API de mods própria, preview, perfis, rollback e modo seguro. Não alegar compatibilidade binária Windhawk.

### Desenvolvimento, segurança e manutenção

- Plugin Marketplace local com verificação de assinatura/hash; Permission Manager; Developer Tools/inspector/logs/replay.
- Crash Guard; Update/Rollback; Lua Config editor/validação/exemplos, caso Lua seja aprovada.
- Backup/Sync opcional, screenshot/clipboard e OCR opcional.

## Contrato futuro de plugins/widgets

Quando houver um host e modelo de segurança, definir manifest versionado com: `id`, `name`, `version`, `author`, `description`, `type`, `entry`, `permissions`, `config_schema`, versão mínima do PaperPC, `hot_reload`, `sandbox`, lifecycle, eventos e capabilities. Validar formato e compatibilidade antes de ativar. A lista declarada de permissões não constitui por si só isolamento.

Tipos inicialmente considerados: widget, plugin, taskbar-mod, effect e wallpaper-source. Reduzir/alterar esta lista quando o primeiro caso real revelar as fronteiras necessárias.

## Critérios de aceitação a tornar mensuráveis

- Nenhum crash de uma extensão derruba o processo principal; demonstrar com teste de falha.
- Reload inválido mantém a última configuração válida e apresenta diagnóstico legível.
- Pausa/retoma não altera a preferência play/pause do utilizador e não produz duplicação/flicker.
- Taskbar: preview, backup e rollback só se forem tecnicamente suportados pelo método escolhido.
- Metas iniciais sugeridas no documento original — arranque <2 s, idle <1% CPU / <150 MB e reload <500 ms — permanecem provisórias até benchmark repetível em hardware documentado.
