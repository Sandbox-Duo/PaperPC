# PaperPC

Aplicação open source para personalizar o ambiente de trabalho no Windows, com wallpapers animados, widgets e plugins.

[Site oficial](https://sandbox-duo.github.io/PaperPC/) · [Documentação PT-PT](https://sandbox-duo.github.io/PaperPC/pt-PT/) · [Versões](https://github.com/Sandbox-Duo/PaperPC/releases) · [Código-fonte](https://github.com/Sandbox-Duo/PaperPC)

**Idiomas:** [Português (Portugal)](README.md) · [Português (Brasil)](README.pt-BR.md) · [English](README.en.md) · [简体中文](README.zh-CN.md)

## Funcionalidades

- Biblioteca de wallpapers com imagens BMP/PNG/JPEG, GIF animado e vídeo compatível com os codecs do Windows Media Foundation.
- Controlos de monitor, posicionamento, FPS, qualidade, GPU, som, volume e efeitos WGSL próprios; preview ampliado de GIF e vídeo.
- Otimização: modo de descodificação `decode` (`auto`/`sync`/`sync_zero`, streaming frame-a-frame), `prescale` para poupar GPU/VRAM em fontes 4K (sem mudar a resolução do Windows) e aviso quando o wallpaper passa de 100 MB.
- Importação de `.zip` como wallpaper (extração com proteção anti zip-slip) e conversão local opcional de projectos Wallpaper Engine via RePKG.
- Plugin Notchtiva e widget WindowsNoBarHelper, ambos desactivados até serem activados pelo utilizador.
- Configuração Lua declarativa e validada, com templates de personalização para extensões suportadas.
- Perfis (Settings Profiles): aba própria na navegação para criar/activar/apagar perfis e exportar/importar `.ppc` com escolha do que incluir (widgets, personalizações, plugins, wallpapers, definições).
- Modificações (opt-in, desligado por omissão): aviso de risco e aceitação explícita nas Definições, com deteção da instalação Windhawk e inventário local só de leitura. A página própria **Windhawk** apresenta 20 mods reais verificados (ID, versão, autor, licença e origem no catálogo oficial e no código-fonte oficial), permite atualizar o catálogo oficial apenas por ação explícita (com cache offline), filtrar/pesquisar e ver o estado instalado. O Windhawk é quem executa os mods; a PaperPC não injeta código, não faz hooks nem carrega mods nos seus processos. Cada operação (Instalar, Ativar/Desativar, Configurar, Atualizar, Remover) exige consentimento explícito, abre a aplicação Windhawk e mostra os passos manuais — a PaperPC não escreve no registo, INI ou armazenamento interno do Windhawk. O Material Lab foi removido da interface.
- **Mods PaperPC**: página própria **Mods** para importar e gerir (1) mods PaperPC declarativos em JSON (allow-list: `theme`, `image.fit`, parâmetros de wallpaper; ativar/desativar com snapshot/rollback, nunca ativados automaticamente), (2) temas/configurações Windhawk (YAML/JSON/TXT, ex.: LayerMicaUI) apenas como dados — pré-visualizar/copiar, associar ao mod Windhawk correto e nunca aplicar — e (3) classificação explícita de mods Windhawk C++ (`.wh.cpp`) como incompatíveis, com a razão. Os mods Windhawk são geridos na página **Windhawk**; a associação de um YAML não o aplica (é preciso copiá-lo para o separador Settings do mod no Windhawk).
- Bandeja do sistema, preferências de arranque, actualização com confirmação e preservação de definições/personalizações.
- Otimização de recursos: o vídeo e o áudio pausam automaticamente quando o wallpaper está oculto ou em fullscreen, retomando no alt-tab.
- Discord Rich Presence opcional, desligado por predefinição e configurável nas definições; não requer servidor Discord.
- Conversão local opcional de projectos Wallpaper Engine através de uma instalação externa de RePKG.

## Requisitos

- Windows 10/11 x64.
- WebView2 Runtime para Notchtiva e WindowsNoBarHelper.
- Codecs Windows Media Foundation para vídeo.
- Rust stable e Cargo para compilar; Python 3.14 apenas para criar pacotes com `builder.bat`.

## Instalar ou executar

Transfere `PaperPC-Setup.exe` na [página de versões](https://github.com/Sandbox-Duo/PaperPC/releases) para instalar. O Setup permite escolher a pasta e guarda as preferências e personalizações em `%APPDATA%\PaperPC`; as actualizações substituem os binários sem remover esses dados.

Para compilar e executar em Windows:

```powershell
cargo build --release -p paperpc
.\target\release\paperpc.exe
```

Iniciar minimizado na bandeja:

```powershell
.\target\release\paperpc.exe ui --minimized
```

Para criar pacotes portáteis, o Setup, checksums e notas de release, executa `builder.bat`. Requer Python 3.14.

## Configuração Lua

Os ficheiros Lua devolvem uma tabela `schema_version = 1`. Valida antes de aplicar:

```powershell
.\target\release\paperpc.exe config validate examples/minimal.lua
.\target\release\paperpc.exe config apply examples/minimal.lua
```

Exemplos: [configurações gerais](examples/) e [templates Notchtiva/WindowsNoBarHelper](examples/lua-templates/). Lua só altera opções explicitamente permitidas; não cria plugins ou widgets e não controla todas as definições da aplicação. Os templates podem ser copiados para a pasta de personalizações da extensão e equipados pela opção **Lua** na interface.

## CLI e testes

`paperpc --help` apresenta os comandos disponíveis, incluindo `config validate/apply/show/watch/doctor/tree`, `image preview`, `convert` e `render`. A conversão precisa de RePKG instalado localmente.

```powershell
cargo fmt --all -- --check
cargo test --workspace
```

## Licença

O PaperPC é distribuído sob a **GNU General Public License v3.0** (`GPL-3.0-only`). Vê [`LICENSE`](LICENSE) e [`NOTICE`](NOTICE). Partes do subsistema de Modificações são derivadas/adaptadas do Windhawk (GPL-3.0). O crate `crates/notchtiva-embedded` (Notchtiva 0.5.2) mantém a sua licença própria — ver `crates/notchtiva-embedded/SOURCE-NOTICE.md`.

## Segurança e suporte

A configuração Lua é validada numa VM limitada e sem APIs como `io`, `os`, `package`, `debug` e `require`; isto não constitui uma sandbox de processo ou de sistema de ficheiros. Por omissão não há DLL injection, hooks em processos alheios nem elevação silenciosa; a secção Modificações (opt-in, desligada por omissão) apenas desbloqueia o encaminhamento para o Windhawk na página **Windhawk**, sempre com confirmação explícita e sem escrita no registo/INI/armazenamento interno do Windhawk. Shaders DXBC e cenas proprietárias do Wallpaper Engine não são executados.

Consulte a [documentação em quatro idiomas](https://sandbox-duo.github.io/PaperPC/pt-PT/) para o schema completo, opções permitidas, instruções de templates, CLI, instalação, compilação e resolução de problemas. O site de apresentação e a documentação são publicados pelo workflow do GitHub Pages quando as alterações chegam à branch `main`.
