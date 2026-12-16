# Comandos CLI e configuração

Referência rápida dos comandos existentes. Qualquer adição deve actualizar este documento e os testes do parser.

## Comandos

```text
paperpc
paperpc --help
paperpc --version
paperpc ui [--minimized]

paperpc config validate <ficheiro.lua>
paperpc config apply <ficheiro.lua>
paperpc config show
paperpc config watch <ficheiro.lua>
paperpc config doctor [ficheiro.lua]
paperpc config tree
paperpc config widgets
paperpc config enable <widget|plugin> <identificador>
paperpc config disable <widget|plugin> <identificador>

paperpc image preview <ficheiro.bmp>
paperpc render bench
paperpc render gpu <ficheiro.bmp>
paperpc render wallpaper <ficheiro.bmp|png|jpg|gif|mp4|...> [--contain] [--duration <segundos>]
```

| Comando | Efeito | Código de saída |
|---|---|---|
| `paperpc` | Abre a UI (equivalente a `paperpc ui`) | `0`, ou `1` se a UI não iniciar |
| `ui [--minimized]` | Abre configurações; `--minimized` inicia oculta na bandeja. Fechar esconde na bandeja quando System Tray está ativo; clique esquerdo no ícone reabre e o menu direito permite sair | `0`, ou `1` se a UI não iniciar |
| `config validate` | Valida num worker isolado; não grava nada | `0` válida, `1` inválida |
| `config apply` | Valida num worker isolado e substitui o estado ativo se válida | `0` aplicada, `1` rejeitada |
| `config show` | Lê o estado ativo, incluindo `image.fit`, widgets e plugins | `0`, ou `1` se o estado estiver corrompido |
| `config watch` | Aplica e observa alterações; termina após a duração | `0`, ou `1` se o ficheiro inicial faltar |
| `config doctor` | Compara estado ativo e fonte opcional | `0` saudável, `1` com erros |
| `config tree` | Mostra a configuração ativa em árvore | `0`, ou `1` se o estado estiver corrompido |
| `config widgets` | Lista apenas os widgets explicitamente ativos (nunca lista extensões não ativadas) | `0`, ou `1` se o estado estiver corrompido |
| `config enable/disable` | Ativa/desativa um widget ou plugin no estado ativo (idempotente) | `0`, `1` se id inválido ou sem estado ativo |
| `image preview` | Abre uma janela GDI 640×360 durante 2 s | `0`, ou `1` em falha |
| `render bench` | Mede o ciclo de frames sem janela nem backend gráfico | `0` |
| `render gpu` | Apresenta um BMP numa janela de pré-visualização GPU durante 3 s | `0`, ou `1` se a inicialização/apresentação falhar |
| `render wallpaper` | Mantém um overlay GPU de imagem (BMP/PNG/JPEG), GIF animado ou vídeo (MP4/M4V/MOV/WMV/AVI/MKV/WebM/MPG/MPEG/TS/M2TS conforme codecs do Windows Media Foundation) em cada monitor; `--contain` preserva a imagem completa. Sem `--duration`, termina com Ctrl+C; duração de teste: 1–86400 s | `0` ao terminar, ou `1` se algum monitor falhar |

Nota: `config watch` e `config apply` passam pelo worker isolado (`__validate-worker`/`__apply-worker`), que não aparece em `--help`.

A UI altera o estado activo, não o ficheiro Lua original. Sem estado activo, permite criar uma configuração mínima com listas `widgets`/`plugins` vazias. O catálogo contém apenas o widget `windows-no-bar-helper` e o plugin `notchtiva`, ambos no mesmo host Tauri/WebView2 embutido no processo PaperPC; começam desactivados. A página Configuração inclui as definições gerais da aplicação (Auto Run, System Tray, Start Minimized, Hardware Acceleration, Auto Update, Language & Theme e Reset Settings), aparência e Material Lab. A aba **Wallpapers** inclui a biblioteca local, o preview/painel do wallpaper selecionado e os controlos de wallpaper/RePKG. O estado das definições globais fica em `%APPDATA%\PaperPC\settings.json` e a biblioteca em `%APPDATA%\PaperPC\wallpapers-library.json`.

O executável de release usa o subsistema Windows GUI (sem janela de consola). O comando `paperpc` sem argumentos abre a UI; a bandeja reabre a janela e **Sair** termina wallpaper, host embutido e workers. `--minimized`/`ui --minimized` arranca oculto; o auto-arranque no registo do utilizador acrescenta esse argumento quando Start Minimized está ativo.

Notchtiva e WindowsNoBarHelper usam o mesmo host Tauri/WebView2 embutido no processo PaperPC (sem `notchtiva.exe`), iniciado apenas quando um dos itens está ativo. Corre com as permissões normais do utilizador; o WebView2 mantém processos de browser próprios, mas não há sandbox de ficheiros/rede. Uma instância standalone do Notchtiva continua a impedir o arranque embutido através do evento single-instance e não é terminada pelo host.

O comando `render wallpaper` cria uma janela `WS_POPUP` não ativável por monitor, dimensionada com coordenadas DPI-aware. Reutiliza a política `Active`/`Reduced`/`Paused` e permanece ativa até Ctrl+C; `--duration 3` é útil para um smoke test. O overlay fica no fundo da ordem Z, pode cobrir os ícones, não é gerido pela UI/bandeja e não altera o wallpaper persistente do Windows. Aceita BMP/PNG/JPEG, GIF animado (GIF87a/89a com transparência, interlace e disposal) e vídeo compatível com Media Foundation; o formato é detetado pela assinatura antes da extensão. `.dxs`/cenas proprietárias do Wallpaper Engine continuam fora do suporte.

## Builder de pacotes GitHub

`builder.bat` cria/usa `.venv` com Python 3.14 e chama `builder.py`, que valida (`cargo fmt --check`), testa (`cargo test --workspace`), compila release e gera em `dist/github/` o pacote portátil (`PaperPC-<versao>-windows-x64-portable.zip`), o código-fonte (`PaperPC-<versao>-source.zip`), `PaperPC.exe`, `latest.json`, notas de release e `SHA256SUMS.txt`. Opções: `--skip-fmt`, `--skip-tests`, `--skip-build`, `--output-dir`, `--version`.

A aba **Wallpapers** na UI reúne a biblioteca local e os controlos de wallpaper. `Add wallpaper` e `Add folder` abrem diálogos nativos (`GetOpenFileNameW`/`SHBrowseForFolderW`); a biblioteca aceita imagens (BMP/PNG/JPEG), GIF, vídeo, `.pkg`/`.tex` e pastas de projeto (`project.json`), converte `.pkg`/`.tex` com RePKG para `%LOCALAPPDATA%\PaperPC\library\imports\<id>` e escolhe um único meio renderizável por projeto: vídeo extraído, depois imagem/GIF grande que não seja máscara/ícone, depois a pré-visualização do projeto. Guarda nome, tipo, pasta, tamanho, dimensões, duração/FPS/códice (vídeo), contagem de shaders/fontes e erros de conversão. A grelha tem pesquisa, ordenação (recentes/nome/tamanho), filtro por pasta, paginação de 24 itens, miniaturas (primeiro frame de imagem/GIF/vídeo) e badge Ativo; o painel direito mostra pré-visualização, metadados e controlos Display/Placement/FPS/Quality/GPU/Sound/Volume/efeito WGSL, Set wallpaper/Remove/Pause/Stop e Remove from library. A página **Configuração** contém as definições gerais da aplicação, aparência e Material Lab. O preview mostra badges de áudio (Ligado/Desligado/volume ou sem faixa) e de shaders (efeito WGSL ativo e shaders do projeto); **Ampliar** abre uma janela grande com o meio principal (imagem/GIF grande ou primeiro frame do vídeo) e badges. **Onde encontrar wallpapers** abre um menu com Moewalls/MotionBGs/DesktopHut, botões **Abrir** por site e **Fechar**; apenas URLs http/https são aceites e abertos no navegador predefinido via `ShellExecuteW`.
Cada widget/plugin do catálogo tem um botão **Lua** (e **Personalizações Lua** em Detalhes) para gerir personalizações: os ficheiros ficam em `%APPDATA%\PaperPC\customizations\<id>\*.lua` e o estado equipado em `%APPDATA%\PaperPC\customizations.json` (no máximo uma equipada por extensão). **Nova personalização Lua (.lua)** valida e escreve um template com `schema_version`, `theme` e `widget_options["<id>"]` (a partir dos defaults e opções atuais) e abre-o no editor associado (fallback Notepad). **Equipar** valida o ficheiro na VM Lua isolada, aplica apenas `widget_options["<id>"]` ao estado ativo, garante o item ativo e sincroniza o host; **Desequipar** e **Apagar** (com confirmação) removem essas opções do estado ativo quando aplicável. O resto do ficheiro de personalização é ignorado.

## Variáveis de ambiente

| Variável | Por omissão | Uso |
|---|---|---|
| `PAPERPC_CONFIG_PATH` | `%APPDATA%\PaperPC\active.conf` (fallback: pasta temporária) | Ficheiro de estado ativo |
| `PAPERPC_WATCH_SECONDS` | `30` | Duração de `config watch` |

## Schema Lua (`schema_version = 1`)

```lua
return {
    schema_version = 1,       -- obrigatório, inteiro, apenas 1
    theme = {
        mode = "system",      -- obrigatório: system | light | dark
    },
    image = {                 -- opcional
        fit = "cover",        -- opcional: cover (omissão) | contain
    },
    wallpaper = {             -- opcional
        path = "C:\\Videos\\wallpaper.mp4",
        display = "all",      -- all | 1..16 (índice do monitor)
        placement = "fill",   -- fill | fit | stretch | center | span
        fps = 30,             -- 0 (ilimitado) ou 1..240
        quality = "optimized",-- optimized | high | low
        gpu = "auto",         -- auto | integrated | dedicated
        sound = false,        -- booleano ou "on"/"off" (áudio de MP4)
        volume = 70,          -- 0..100
        effect = "none",      -- 20 efeitos WGSL próprios (none, aurora, plasma, ...)
    },
}
```

Chaves desconhecidas em `theme`, `image`, `wallpaper` são rejeitadas. `wallpaper.display` seleciona todos os monitores ou um monitor; `placement=span` expande a imagem pela união dos monitores selecionados. O nº de monitores/efeitos disponíveis aparece na UI.

`widgets` e `plugins` são listas opcionais de IDs: quando omitidas, ficam vazias. `widget_options` é uma tabela opcional de opções explícitas; omiti-la ou usar `{}` não gera configurações predefinidas. Os widgets/plugins falsos antigos (`clock`, `calendar`, `weather`, `system-monitor`, `battery-power`, `volume-mixer`, `media-controls`, `theme-engine`, `liquid-glass-effects`, `taskbar-customization`, `hotkeys-gestures`) são rejeitados. Os únicos itens reais são o plugin `notchtiva` e o widget `windows-no-bar-helper`, ambos servidos pelo host WebView2 embutido partilhado.

```lua
return {
    schema_version = 1,
    theme = { mode = "system" },
    plugins = { "notchtiva" },
    widgets = { "windows-no-bar-helper" },
    widget_options = {
        notchtiva = {
            scale_percent = 100,
            alignment = "center",
            offset_x = 0,
            offset_y = 20,
            hidden_tabs = "web,calls",
            tab_order = "music,transcribe",
            bar_style = "wave",
            theme = "obsidian",
        },
        ["windows-no-bar-helper"] = {
            side = "right",
            width = 300,
            height = 500,
            font_family = "Segoe UI",
            font_size = 14,
            require_fullscreen = false,
            edge_trigger_px = 24,
            apps = "trash=Lixeira=builtin:trash|taskmgr=Gestor de Tarefas=taskmgr.exe|shot=Última captura=builtin:last_screenshot",
            icons = "trash=T|taskmgr=G|shot=S",
        },
    },
}
```

Regras:

- A configuração deve devolver uma tabela.
- `io`, `os`, `package`, `debug`, `require`, `load`, `loadfile`, `dofile`, `print`, `warn`, `pcall`, `xpcall` e `coroutine` estão ausentes.
- Apenas as bibliotecas `table` e `string` são carregadas.
- Limites: 1 000 000 instruções na VM, 4 MiB de heap Lua, ficheiro até 1 MiB, 5 s de tempo de parede, 256 MiB de Job e um único processo.
- Exemplos validados por teste: `examples/minimal.lua`, `examples/dark-contain.lua`.

## Formato do estado ativo

Ficheiro de texto com chaves:

```text
schema_version=1
theme.mode=dark
image.fit=cover
wallpaper.display=all
wallpaper.placement=fill
wallpaper.fps=30
wallpaper.quality=optimized
wallpaper.gpu=auto
wallpaper.sound=false
wallpaper.volume=70
wallpaper.effect=none
wallpaper.path=C:\Videos\wallpaper.mp4
widget=windows-no-bar-helper
widget-option.windows-no-bar-helper.side=right
widget-option.notchtiva.scale_percent=110
plugin=notchtiva
```

`image.fit`, `wallpaper.*`, `widget`, `widget-option.*` e `plugin` são opcionais ao ler estados antigos (assumem `cover`, defaults de wallpaper e listas vazias). O formato é interno e sem promessa de compatibilidade entre versões.

O manifesto declarativo `clock` continua apenas no core como modelo de testes; já não é apresentado no catálogo da UI nem aceita `widget_options`. Notchtiva e WindowsNoBarHelper correm no mesmo host Tauri/WebView2 embutido (ADRs 0022/0023); propriedades do catálogo externo que exijam injection/hooks em processos alheios (taskbar, Start Menu, Notification Center, File Explorer) não são aceites.
