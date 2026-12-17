# PaperPC

Aplicativo open source para personalizar a área de trabalho do Windows, com wallpapers animados, widgets e plugins.

[Site oficial](https://sandbox-duo.github.io/PaperPC/) · [Documentação completa](https://sandbox-duo.github.io/PaperPC/docs/pt-BR/) · [Versões](https://github.com/Sandbox-Duo/PaperPC/releases) · [Código-fonte](https://github.com/Sandbox-Duo/PaperPC)

**Idiomas:** [Português (Portugal)](README.md) · [Português (Brasil)](README.pt-BR.md) · [English](README.en.md) · [简体中文](README.zh-CN.md)

## Recursos

- Biblioteca de wallpapers com imagens BMP/PNG/JPEG, GIF animado e vídeos compatíveis com os codecs do Windows Media Foundation.
- Controles de monitor, posicionamento, FPS, qualidade, GPU, som, volume e efeitos WGSL próprios; prévia ampliada de GIF e vídeo.
- Plugin Notchtiva e widget WindowsNoBarHelper, ambos desativados até serem ativados pelo usuário.
- Configuração Lua declarativa e validada, com templates de personalização para extensões compatíveis.
- Bandeja do sistema, preferências de inicialização, atualizações com confirmação e preservação de configurações/personalizações.
- Discord Rich Presence opcional, desativado por padrão e controlado nas configurações; não exige servidor Discord.
- Conversão local opcional de projetos Wallpaper Engine usando uma instalação externa do RePKG.

## Requisitos

- Windows 10/11 x64.
- WebView2 Runtime para Notchtiva e WindowsNoBarHelper.
- Codecs do Windows Media Foundation para vídeo.
- Rust stable e Cargo para compilar; Python 3.14 somente para gerar pacotes com `builder.bat`.

## Instalar ou executar

Baixe `PaperPC-Setup.exe` na [página de versões](https://github.com/Sandbox-Duo/PaperPC/releases) para instalar. O Setup permite escolher a pasta e mantém preferências e personalizações em `%APPDATA%\PaperPC`; as atualizações substituem os binários sem remover esses dados.

Para compilar e executar no Windows:

```powershell
cargo build --release -p paperpc
.\target\release\paperpc.exe
```

Iniciar minimizado na bandeja:

```powershell
.\target\release\paperpc.exe ui --minimized
```

Para gerar pacotes portáteis, o Setup, checksums e notas de versão, execute `builder.bat`. É necessário Python 3.14.

## Configuração Lua

Os arquivos Lua retornam uma tabela com `schema_version = 1`. Valide antes de aplicar:

```powershell
.\target\release\paperpc.exe config validate examples/minimal.lua
.\target\release\paperpc.exe config apply examples/minimal.lua
```

Exemplos: [configurações gerais](examples/) e [templates Notchtiva/WindowsNoBarHelper](examples/lua-templates/). Lua só altera opções explicitamente permitidas; não cria plugins ou widgets nem controla todas as configurações do aplicativo. Copie os templates para a pasta de personalizações da extensão e ative-os pela opção **Lua** na interface.

## CLI e testes

`paperpc --help` lista os comandos disponíveis, incluindo `config validate/apply/show/watch/doctor/tree`, `image preview`, `convert` e `render`. A conversão exige RePKG instalado localmente.

```powershell
cargo fmt --all -- --check
cargo test --workspace
```

## Segurança e suporte

A configuração Lua é validada em uma VM limitada e sem APIs como `io`, `os`, `package`, `debug` e `require`; isso não é um sandbox de processo ou sistema de arquivos. Não há DLL injection, hooks em processos alheios ou elevação silenciosa. Shaders DXBC e cenas proprietárias do Wallpaper Engine não são executados.

Consulte a [documentação em quatro idiomas](https://sandbox-duo.github.io/PaperPC/docs/pt-BR/) para o schema completo, opções permitidas, templates, CLI, instalação, compilação e solução de problemas. O site de apresentação e a documentação são publicados pelo workflow do GitHub Pages quando as alterações chegam à branch `main`.
