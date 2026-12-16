# PaperPC

Aplicação open source em Rust para personalização segura do Windows: wallpapers GPU (imagens, GIF animado e vídeo), biblioteca local de wallpapers, widgets/plugins React embutidos, configuração Lua validada e UI egui.

## Funcionalidades principais

- **Wallpapers**: aba dedicada com biblioteca local (Add wallpaper/Add folder, pesquisa, ordenação, filtro por pasta, miniaturas, pré-visualização e painel do wallpaper selecionado com Display, Placement, FPS, Quality, GPU, Sound/Volume, efeito WGSL, Set wallpaper/Remove/Pause/Stop/Remove from library e metadados). Aceita BMP/PNG/JPEG, GIF animado e vídeo (MP4/M4V/MOV/WMV/AVI/MKV/WebM/MPG/MPEG/TS/M2TS conforme os codecs do Windows Media Foundation); opções Lua `wallpaper = { ... }` equivalentes. O preview mostra badges de áudio e shaders e tem botão **Ampliar**; vídeos reproduzem-se animados nessa janela. O botão de sites sugeridos abre um menu com botões **Abrir** por site e **Fechar**. Em Win+D, o wallpaper permanece visível sem cobrir a taskbar nem usar WorkerW/Progman.
- **Notchtiva**: plugin embutido no host Tauri/WebView2 partilhado, com Voice to Text nativo (`SpeechRecognizer`), opções Lua de escala/alinhamento/offset/separadores/estilo/tema e teclado corrigido.
- **WindowsNoBarHelper**: widget React na borda do ecrã (topmost, hitbox configurável), lançadores/ícones, arrastar ficheiros para a lixeira, esvaziar lixeira com confirmação e abrir a última captura.
- **Definições gerais**: Auto Run (registo HKCU do utilizador), System Tray, Start Minimized, Hardware Acceleration, Auto Update (verifica releases estáveis e pede confirmação antes de fechar/actualizar/reiniciar), Language & Theme e Reset Settings. A interface reabre na última aba usada; o painel da bandeja apresenta botões textuais para abrir, pausar, silenciar, parar ou fechar.
- **RePKG opcional**: conversão local de `.pkg`/`.tex` e análise em lote de bibliotecas; ao adicionar um projeto Wallpaper Engine à biblioteca, escolhe um único meio renderizável (vídeo > imagem/GIF grande > pré-visualização), preserva shaders/fontes como metadados e usa RePKG externo local.
- **Personalizações Lua por plugin/widget**: botão **Lua** junto de cada item do catálogo (e em Detalhes) para gerir várias personalizações `.lua` por extensão; apenas uma pode ficar equipada. Criar gera e abre um template `.lua` validado; equipar valida na VM Lua isolada, aplica apenas `widget_options["<id>"]` ao estado ativo e mantém o item ativo.

## Requisitos

- Windows 10/11 x64.
- Rust stable e Cargo (MSRV 1.85).
- WebView2 Runtime (Notchtiva/WindowsNoBarHelper), Windows Media Foundation e Media Feature Pack para vídeo compatível (MP4/H.264, etc.).
- Opcional: Python 3.14 para gerar pacotes do GitHub com `builder.bat`; o builder instala PyWebView/PyInstaller fixados em `requirements-setup.txt`.

## Compilar e executar (release)

```powershell
cargo build --release -p paperpc
.\target\release\paperpc.exe
```

O build release usa subsistema GUI (sem janela de consola). `paperpc ui --minimized` inicia oculto na bandeja.

## Verificar

```powershell
cargo fmt --all -- --check
cargo test --workspace
```

## Pacotes para GitHub (`builder.bat`)

O `builder.bat` cria/usa `.venv` com Python 3.14 (via `py -3.14` ou `C:\Python314\python.exe`) e executa `builder.py`, que corre `cargo fmt --check`, `cargo test --workspace`, `cargo build --release -p paperpc` e gera em `dist/github/`:

- `PaperPC-<versao>-windows-x64-portable.zip` — `PaperPC.exe`, `PaperPC-Setup.exe`, `LEIA-ME.txt`, README e exemplos;
- `PaperPC-<versao>-source.zip` — código-fonte do projeto;
- `PaperPC.exe` — executável isolado;
- `PaperPC-Setup.exe` — instalador autónomo PyWebView/PyInstaller, com escolha e memória da pasta, preservação de definições/personalizações e actualizações confirmadas;
- `PaperPC-<versao>-release-notes.md` — notas de release;
- `latest.json` — manifesto de versões e SHA-256, incluindo o Setup;
- `SHA256SUMS.txt` — checksums SHA-256.

Os intermediários do PyInstaller e as caches Python do projeto são removidos no fim da build; as caches do Cargo e do `.venv` são mantidas.

Para disponibilizar actualizações automáticas, publica `latest.json` e `PaperPC-Setup.exe` como assets da release estável GitHub com tag `v<versao>`. O Setup valida os digests SHA-256 da API e do manifesto; a aplicação só fecha após confirmação do utilizador. Os dados pessoais em `%APPDATA%\PaperPC` não são removidos.

```bat
builder.bat
```

Opções: `builder.bat --skip-tests --skip-build` reutiliza o executável release existente; `--version X` altera a versão nos nomes.

## Exemplos de configuração Lua

- `examples/minimal.lua`
- `examples/dark-contain.lua`
- `examples/wallpaper-mp4.lua`

```powershell
.\target\release\paperpc.exe config validate examples/wallpaper-mp4.lua
.\target\release\paperpc.exe config apply examples/wallpaper-mp4.lua
```

## Limites

- Sem DLL injection, hooks em processos alheios, WorkerW/Progman, elevação silenciosa ou alteração de resolução.
- Shaders `.dxs`/DXBC e runtime de cenas proprietárias do Wallpaper Engine continuam fora do suporte; os efeitos de wallpaper são WGSL próprios. Projetos `.pkg`/cenas são convertidos para um único vídeo/imagem/GIF ou, em último recurso, para a pré-visualização.
- RePKG é externo, local e opcional, sem sandbox de ficheiros/rede. A importação da biblioteca corre na thread da UI e pode demorar alguns segundos por projeto.
- A verificação automática depende da publicação de uma release estável compatível (`latest.json` e `PaperPC-Setup.exe`) em `Sandbox-Duo/PaperPC`; sem assets publicados, o Setup não instala actualizações.
- Tradução pt/en e tema claro cobrem as superfícies principais; restantes textos herdados continuam em português.
- As personalizações Lua ficam em `%APPDATA%\PaperPC\customizations\<id>\*.lua` com o estado equipado em `%APPDATA%\PaperPC\customizations.json`; o template abre no editor associado a `.lua` (fallback Notepad) e não há editor integrado.
- A biblioteca fica em `%APPDATA%\PaperPC\wallpapers-library.json`; as cópias convertidas ficam em `%LOCALAPPDATA%\PaperPC\library\imports`. Não há ainda reprodução de cenas/partículas nem execução de `.dxs`.
