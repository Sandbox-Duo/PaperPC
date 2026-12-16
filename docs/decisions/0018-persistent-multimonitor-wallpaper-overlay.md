# ADR 0018: overlay GPU persistente multi-monitor

- Estado: aceite para o protótipo BMP.
- Data: 2026-12-16.
- Relação: amplia o host do ADR 0013 e reutiliza a política dos widgets do ADR 0015.

## Contexto

O protótipo anterior abria uma janela durante três segundos no primeiro monitor. O requisito passou a ser manter o wallpaper como camada de fundo, abranger resoluções diferentes e obedecer à política de visibilidade usada pelo ciclo de rendering/widgets.

## Decisão

- `paperpc render wallpaper <ficheiro.bmp>` cria uma janela GPU por monitor enumerado e permanece ativo até Ctrl+C. `--duration <segundos>` (1–86400) limita a execução para testes.
- Cada worker usa coordenadas DPI-aware per-monitor v2, o retângulo físico do monitor para criar a janela e a área de cliente atual para dimensionar a superfície e calcular UV. Não há dimensões fixas para 1080p/1440p/4K.
- Antes do upload, cada worker adapta a imagem à resolução atual do seu monitor e cria uma textura com exactamente essas dimensões, em vez de renderizar à resolução máxima suportada pela GPU. `cover` recorta o excedente; `contain` preserva a imagem completa e preenche as barras a preto. A redução usa média ponderada da área de origem e a ampliação usa interpolação bilinear. A dimensão efectiva da textura é indicada no log de inicialização.
- Cada janela chama a política `collect_visibility`/`decide` e o mesmo `RenderLoop`: `Active` desenha, `Reduced` limita a cadência e `Paused` não desenha. A deteção de fullscreen exige cobertura quase total e janela sem moldura, para janelas normais maximizadas não suspenderem o wallpaper.
- O overlay usa `HWND_BOTTOM`, `WS_EX_NOACTIVATE` e `SW_SHOWNOACTIVATE`: não rouba foco e fica atrás das janelas normais. Pode cobrir ícones do ambiente de trabalho.
- Não usar `WorkerW`/`Progman`, injection ou hooks. Não alterar a preferência persistente de wallpaper do Windows.
- O formato de entrada continua BMP; `.pkg`, `.dxs`, animação, áudio, vídeo e os projetos Wallpaper Engine continuam fora de suporte (ADR 0014). O catálogo de widgets não tem runtime; esta decisão partilha apenas a política de visibilidade.

## Alternativas consideradas

- Tornar o wallpaper persistente via `SystemParametersInfoW`: suportado pelo Windows, mas define uma imagem estática e não oferece o overlay GPU solicitado.
- Parentar a janela a `WorkerW`/`Progman`: não documentado e frágil entre versões do Windows; permanece rejeitado pelo ADR 0013.
- Uma janela por monitor no thread principal: não permite manter corretamente filas de mensagens Win32 independentes; cada monitor recebe um worker próprio.

## Consequências e validação

- O processo CLI permanece ativo; Ctrl+C termina o overlay. A UI/bandeja ainda não inicia, configura ou termina este processo e não existe auto-arranque.
- O overlay pode ocultar ícones. Para ficar garantidamente atrás dos ícones seria necessária outra abordagem, que não faz parte deste ADR.
- Testes unitários verificam retângulos de 1920×1080, 2560×1440, 3840×2160 e origens negativas. O smoke test GPU foi executado no monitor disponível em 1920×1080; não havia hardware 2K/4K para validação GPU real.
- A validação inicial contava frames, mas não confirmava que a imagem aparecia: o worker não carregava a textura e apresentava o shader de fallback. O worker agora faz `upload` do BMP antes de sinalizar que o monitor está pronto.
- A textura é dimensionada de forma independente por monitor; testes unitários cobrem dimensões de saída, barras de `contain`, redução, interpolação de ampliação e rejeição de dados inválidos.
- A política de fullscreen também foi corrigida: janelas maximizadas com moldura já não pausam o renderer; apenas janelas sem moldura que cobrem quase todo o monitor o fazem.
- Após as correções, os três previews BMP executaram no monitor 1920×1080 durante 2 s, com texturas de 1920×1080 e 111 frames cada, sem pausas nem falhas de desenho. O modo `--contain` também foi exercitado num smoke test (112 frames, sem pausas/falhas). Isto valida o pipeline sem erro, mas a confirmação visual manual continua pendente.
- O worker ouve `WM_DISPLAYCHANGE`/`WM_SIZE`; quando a geometria muda, reposiciona a janela para o retângulo actual do monitor (`Window::fit_to_monitor`), recalcula a textura exacta à nova resolução e volta a fazer `upload`. O sinal é consumido com `take_geometry_change()`. Um teste manual em 1920×1080→1280×720→1920×1080 com o overlay ativo terminou com 0 falhas e registou a linha "geometria alterada; janela e textura ajustadas para 1280x720".
- Hot-plug completo (monitor adicionado/removido enquanto corre) continua por validar; o worker ajusta-se ao monitor onde a sua janela está. O desempenho sustentado em 4K continua por medir.
