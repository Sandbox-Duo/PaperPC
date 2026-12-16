# Comandos CLI e configuração

Referência rápida dos comandos existentes. Qualquer adição deve actualizar este documento e os testes do parser.

## Comandos

```text
paperpc
paperpc --help
paperpc --version
paperpc ui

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
paperpc render wallpaper <ficheiro.bmp> [--contain] [--duration <segundos>]
```

| Comando | Efeito | Código de saída |
|---|---|---|
| `paperpc` | Abre a UI (equivalente a `paperpc ui`) | `0`, ou `1` se a UI não iniciar |
| `ui` | Abre configurações; fechar esconde na bandeja, cujo menu permite reabrir ou sair | `0`, ou `1` se a UI não iniciar |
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
| `render wallpaper` | Mantém um overlay GPU BMP em cada monitor; `--contain` preserva a imagem completa. Sem `--duration`, termina com Ctrl+C; duração de teste: 1–86400 s | `0` ao terminar, ou `1` se algum monitor falhar |

Nota: `config watch` e `config apply` passam pelo worker isolado (`__validate-worker`/`__apply-worker`), que não aparece em `--help`.

A UI altera o estado activo, não o ficheiro Lua original. Sem estado activo, permite criar uma configuração mínima com listas `widgets`/`plugins` vazias. O catálogo contém Clock, Calendar, Weather, System Monitor, Battery/Power, Volume Mixer, Media Controls, Notchtiva, Theme Engine, Liquid Glass Effects, Taskbar Customization e Hotkeys/Gestures. Os widgets e plugins começam desactivados. Notchtiva é a excepção com runtime: a página Plugins inicia e termina um processo Tauri separado quando o utilizador o activa; os restantes IDs continuam declarativos. IDs fora do catálogo podem ser desactivados, mas não declarados pela UI.

Notchtiva executa o frontend React/JavaScript no WebView2 da sua aplicação Tauri, fora do processo Rust do PaperPC. Para instalar o plugin no utilizador actual, na pasta da source autorizada executa `npm ci` e `npm run tauri -- build --no-bundle`; copia `src-tauri\target\release\notchtiva.exe` para `%APPDATA%\PaperPC\plugins\notchtiva\notchtiva.exe`. Também é possível definir `PAPERPC_NOTCHTIVA_EXE` para um executável alternativo. Activar Notchtiva na UI grava o plugin activo e arranca-o; desactivá-lo termina o processo e descendentes. Fechar a janela do PaperPC apenas o esconde na bandeja; escolher **Sair** termina o plugin. O comando CLI `config enable plugin notchtiva` apenas declara o plugin e não inicia processos até a UI arrancar.

Activar Notchtiva dá ao processo as permissões normais da conta Windows. A aplicação pode aceder ao clipboard, controlar funcionalidades do sistema, registar atalhos, abrir aplicações e alojar partilha LAN quando activada no próprio Notchtiva. O Job Object gere o ciclo de vida, mas não é sandbox e não bloqueia ficheiros ou rede. Uma instância standalone já aberta pode ser despertada pela protecção single-instance do Notchtiva e não ficará sob controlo do PaperPC; fecha-a antes de activar o plugin gerido.

O comando `render wallpaper` cria uma janela `WS_POPUP` não ativável por monitor, dimensionada com coordenadas DPI-aware. Reutiliza a política `Active`/`Reduced`/`Paused` e permanece ativa até Ctrl+C; `--duration 3` é útil para um smoke test. O overlay fica no fundo da ordem Z, pode cobrir os ícones, não é gerido pela UI/bandeja e não altera o wallpaper persistente do Windows. Os projetos Wallpaper Engine (`scene.pkg`/`.dxs`) não são aceites; a entrada tem de ser BMP.

## Variáveis de ambiente

| Variável | Por omissão | Uso |
|---|---|---|
| `PAPERPC_CONFIG_PATH` | `%APPDATA%\PaperPC\active.conf` (fallback: pasta temporária) | Ficheiro de estado ativo |
| `PAPERPC_WATCH_SECONDS` | `30` | Duração de `config watch` |
| `PAPERPC_NOTCHTIVA_EXE` | `%APPDATA%\PaperPC\plugins\notchtiva\notchtiva.exe` | Executável do plugin Notchtiva gerido pela UI |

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
}
```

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
            require_fullscreen = true,
            edge_trigger_px = 8,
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
widget=windows-no-bar-helper
widget-option.windows-no-bar-helper.side=right
widget-option.notchtiva.scale_percent=110
plugin=notchtiva
```

`image.fit`, `widget`, `widget-option.*` e `plugin` são opcionais ao ler estados antigos (assumem `cover` e listas vazias). O formato é interno e sem promessa de compatibilidade entre versões.

O manifesto declarativo `clock` continua apenas no core como modelo de testes; já não é apresentado no catálogo da UI nem aceita `widget_options`. Notchtiva e WindowsNoBarHelper correm no mesmo host Tauri/WebView2 embutido (ADRs 0022/0023); propriedades do catálogo externo que exijam injection/hooks em processos alheios (taskbar, Start Menu, Notification Center, File Explorer) não são aceites.
