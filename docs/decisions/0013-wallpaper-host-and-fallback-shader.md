# ADR 0013: janela de wallpaper e shader de fallback

- Estado: aceite; fecha o protótipo de renderização desta branch.
- Data: 2026-12-16.
- Relação: continua os ADR 0011 e 0012.

## Contexto

O ADR 0012 entregou a pré-visualização GPU com um shader WGSL, mas o objetivo da branch inclui wallpapers e falhas de renderização contidas. Faltavam duas coisas verificáveis: uma superfície que ocupe um monitor e um comportamento visível quando a imagem não pode ser apresentada.

## Decisão

- `Window::new_wallpaper(Rect)` cria uma janela `WS_POPUP` com `WS_EX_TOOLWINDOW`, posicionada sobre um monitor e enviada para `HWND_BOTTOM`. Não aparece na taskbar e não altera a configuração de wallpaper do Windows.
- `paperpc render wallpaper <ficheiro.bmp> [--contain]` usa o primeiro monitor devolvido por `EnumDisplayMonitors`, o backend GPU do ADR 0012 e o mesmo `run_with_renderer`. O modo `--contain` usa `paperpc_renderer::uv::contain`; por omissão usa `cover`.
- Adicionar um segundo shader WGSL (`FALLBACK_SHADER`): um gradiente vertical com dois parâmetros de cor. É usado sempre que não existe textura carregada, de modo que uma falha de imagem nunca deixa uma janela preta sem explicação.
- O teste ignorado do backend passa a exercitar os dois pipelines (fallback e textura) num frame real.

Alternativas consideradas:

- `SystemParametersInfoW(SPI_SETDESKWALLPAPER)`: altera a preferência persistente do utilizador e só aceita ficheiros estáticos; contrário à regra de não mexer na configuração ativa nesta branch.
- Tornar a janela filha de `WorkerW`/`Progman` para ficar atrás dos ícones: técnica não documentada e frágil entre versões do Windows; rejeitada.
- Deixar a limpeza preta quando não há textura: simples, mas não observável como fallback.

## Consequências e limitações

- A janela de wallpaper cobre os ícones do ambiente de trabalho; não é o wallpaper persistente do Windows e não sobrevive ao comando.
- Só é usado o primeiro monitor; seleção por monitor, DPI por monitor e MultiMonitor em mudança ficam para uma fatia futura.
- A duração é fixa em 3 segundos, para o protótipo não deixar janelas abertas.
- O gradiente de fallback é fixo; não há parâmetros na CLI nem na configuração para o alterar.
- Não há animação, parallax, vídeo, WebView, plugins, UI de widgets nem alterações ao schema Lua.
- A política de visibilidade continua a poder pausar o wallpaper: em fullscreen ou com a janela oculta, nenhum frame é desenhado. Num ambiente sem ecrã interativo, o comando pode reportar apenas `Paused`.
- A validação local usa a toolchain GNU do `rustup` e `dlltool` do WinLibs porque o MSVC instalado não tem `link.exe`; nada foi escrito no repositório a esse respeito.
