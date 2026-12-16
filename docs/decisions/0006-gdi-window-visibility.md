# ADR 0006: janela GDI e factos de visibilidade

- Estado: aceite para o protótipo; rever antes de overlay, multi-monitor ou efeitos de composição.
- Data: 2026-12-16.

## Contexto

O ADR 0005 criou um carregador de imagem headless. O passo seguinte do backlog exige uma superfície observável e a ligação da política de visibilidade (`paperpc-core::visibility`) a factos reais do Windows.

## Decisão

- `paperpc-platform-windows::window::Window` regista uma classe Win32, cria uma janela com `CreateWindowExW`, processa mensagens com `PeekMessageW`/`DispatchMessageW` e desenha o `StaticImage` com `BitBlt` num DC obtido por `GetDC`.
- `run` recebe uma duração e termina automaticamente; o comando `paperpc image preview <ficheiro.bmp>` usa 2 segundos para tornar o protótipo observável sem deixar janelas abertas.
- `collect_visibility` converte factos do Windows em `VisibilityInput`: `IsIconic` para oculto, a janela de primeiro plano para fullscreen e `GetSystemPowerStatus` para energia. A política pura do core decide `Active`/`Reduced`/`Paused`; quando `Paused`, o loop não desenha.
- A deteção de fullscreen usa `EnumDisplayMonitors` e `MonitorFromWindow` para associar a janela própria e a janela de primeiro plano ao seu monitor. Só conta fullscreen quando ambas estão no mesmo monitor e a cobertura é de pelo menos 95% (`fullscreen_from_rects`).
- O estado de energia é `LowPower` quando o modo poupança está ativo (`SystemStatusFlag`) ou a bateria está baixa/crítica (`BatteryFlag` 2 ou 4). Estar apenas a bateria não é tratado como poupança; falha da API implica `Normal`.

Alternativas consideradas:

- `WM_PAINT` com ponteiro para a imagem: exigiria partilhar um handle GDI não-`Send` entre o `WndProc` e o chamador; desenhar no loop é mais simples para um protótipo estático.
- Layering/alpha com `WS_EX_LAYERED`: pertence a overlay e composição, não a imagem estática; diferido.
- Hooks de fullscreen: fora de âmbito e contrários às regras do projeto; a heurística de janela de primeiro plano é suficiente para medir o ciclo.

## Consequências e limitações

- A janela é uma janela Win32 normal, não um wallpaper nem um overlay; não altera a taskbar nem o ambiente de trabalho do utilizador.
- A pausa é testada com factos injectados no loop (`run_with`): oculto e fullscreen não desenham, visível desenha. O teste não atualiza uma janela real; verifica a ligação entre decisão e desenho.
- A deteção cobre apenas o monitor primário e usa uma aproximação por retângulos; jogos em mods exclusivos ou janelas de primeiro plano que não cobrem o ecrã podem não ser detetados.
- A janela não é `Send`/`Sync` e deve ser usada na thread que a criou.
- A listagem de monitores e a associação por janela estão implementadas; o comportamento com monitor desligado em modo suspensão ainda não foi medido.
