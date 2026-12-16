# ADR 0025: Aba Wallpapers, wallpaper em "Mostrar área de trabalho" e builder Python 3.14

- Estado: aceite e implementado nesta fatia.
- Data: 2026-12-16.
- Relação: complementa os ADRs 0014/0024 (wallpaper/efeitos) e 0023 (UI/host embutido).

## Contexto

O pedido apontou três lacunas: faltava a aba dedicada **Wallpapers** na navegação; ao clicar no botão do Windows que minimiza todas as janelas/Show Desktop (Win+D), o wallpaper desaparecia porque o desktop ficava por cima da janela `WS_POPUP` no fundo da ordem Z; e era necessário um builder reproduzível (`builder.bat`/`builder.py`) usando `.venv` com Python 3.14 para gerar pacotes completos para o GitHub.

A regra do projeto continua a proibir WorkerW/Progman, hooks, DLL injection e alteração de work area/resolução.

## Decisão

- **Aba Wallpapers**: `Page::Wallpapers` + ícone próprio na navegação; a página contém todos os controlos de wallpaper (imagem/MP4, display, placement, FPS, qualidade, GPU, som/volume, 20 efeitos WGSL, Set/Remove/Pause/Stop e conversão/análise RePKG). A página Configuração fica com as definições gerais da aplicação, aparência e Material Lab.
- **Mostrar área de trabalho / minimizar tudo**:
  - o worker de wallpaper deteta quando o foreground é o desktop (`Progman`/`WorkerW`/`SHELLDLL_DefView`/`SysListView32`, via `GetForegroundWindow`/`GetAncestor`/`GetClassNameW`);
  - enquanto o desktop está em primeiro plano, chama `SetWindowPos(HWND_TOPMOST, SWP_NOACTIVATE)` na própria janela de wallpaper para continuar visível acima do desktop (a taskbar mantém-se visível);
  - quando outra aplicação fica em primeiro plano, repõe `SetWindowPos(HWND_BOTTOM, SWP_NOACTIVATE)` para voltar atrás das janelas normais;
  - `collect_visibility` deixa de considerar o desktop como fullscreen, para o wallpaper continuar a animar em Win+D;
  - `WM_SYSCOMMAND SC_MINIMIZE` e `WM_SIZE SIZE_MINIMIZED` são ignorados/restaurados em janelas de wallpaper.
  - Não se usa WorkerW/Progman nem se altera o z-order de outras janelas.
- **Builder**: `builder.bat` localiza Python 3.14 (`py -3.14` ou `C:\Python314\python.exe`), cria/recria `.venv` com 3.14 e executa `builder.py`. O `builder.py` usa apenas a biblioteca standard, corre `cargo fmt --check`, `cargo test --workspace` e `cargo build --release -p paperpc`, e cria em `dist/github/`:
  - `PaperPC-<versao>-windows-x64-portable.zip` (PaperPC.exe, LEIA-ME, README/PaperPC, docs completos, exemplos, aviso de source do Notchtiva);
  - `PaperPC-<versao>-source.zip` (ficheiros do projeto, incluindo alterações não commitadas);
  - `PaperPC.exe` isolado;
  - `PaperPC-<versao>-release-notes.md`, `latest.json` (versão/commit/rustc/assets/SHA-256) e `SHA256SUMS.txt`.
  - Opções `--skip-fmt`, `--skip-tests`, `--skip-build`, `--output-dir`, `--version`. `.venv` e `dist/` ficam no `.gitignore`.

## Consequências

- A aba Wallpapers existe e é o local principal para configurar candidatos, monitor, efeitos e conversão; a Configuração mantém as preferências da aplicação.
- Em Win+D o wallpaper permanece visível e animado; ao voltar a qualquer aplicação, regressa para trás dessa janela. Continua a não alterar o wallpaper persistente do Windows e pode cobrir os ícones do desktop.
- Os pacotes de release ficam reproduzíveis com um comando (`builder.bat`), sem dependências Python externas; requerem Python 3.14 e Rust/Cargo instalados localmente.
