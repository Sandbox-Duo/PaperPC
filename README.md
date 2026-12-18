# PaperPC

Aplicação open source para personalizar o ambiente de trabalho no Windows, com wallpapers animados, widgets e plugins.

[Site oficial](https://sandbox-duo.github.io/PaperPC/) · [Documentação PT-PT](https://sandbox-duo.github.io/PaperPC/pt-PT/) · [Versões](https://github.com/Sandbox-Duo/PaperPC/releases) · [Código-fonte](https://github.com/Sandbox-Duo/PaperPC)

**Idiomas:** [Português (Portugal)](README.md) · [Português (Brasil)](Assets/README.pt-BR.md) · [English](Assets/README.en.md) · [简体中文](Assets/README.zh-CN.md)

## Funcionalidades

- Biblioteca de wallpapers com imagens BMP/PNG/JPEG, GIF animado e vídeo compatível com os codecs do Windows Media Foundation.
- Controlos de monitor, posicionamento, FPS, qualidade, GPU, som, volume e efeitos WGSL próprios; preview ampliado de GIF e vídeo.
- Otimização: modo de descodificação `decode` (`auto`/`sync`/`sync_zero`, streaming frame-a-frame), `prescale` para poupar GPU/VRAM em fontes 4K (sem mudar a resolução do Windows) e aviso quando o wallpaper passa de 100 MB.
- Importação de `.zip` como wallpaper (extração com proteção anti zip-slip) e conversão local opcional de projectos Wallpaper Engine via RePKG.
- Plugin Notchtiva e widget WindowsNoBarHelper, ambos desactivados até serem activados pelo utilizador.
- Configuração Lua declarativa e validada, com templates de personalização para extensões suportadas.
- Perfis (Settings Profiles): aba própria na navegação para criar/activar/apagar perfis e exportar/importar `.ppc` com escolha do que incluir (widgets, personalizações, plugins, wallpapers, definições).
- Modificações (opt-in, desligado por omissão): aviso de risco e aceitação explícita nas Definições para usar o **motor nativo** de hooking/DLL injection da própria PaperPC. Não há integração com o Windhawk instalado nem abertura de ferramentas externas; o motor (`crates/paperpc-mod-engine` + `crates/paperpc-hook-host`) injeta `paperpc_hook_host.dll` (MinHook + Lua) apenas nos processos alvo x64 em execução quando um mod é ativado.
- **Mods PaperPC**: página própria **Mods** para pesquisar o catálogo público Windhawk (com filtros avançados e detalhes), importar e gerir (1) mods declarativos em JSON e (2) mods Lua/YAML nativos, incluindo a tradução de mods `.wh.cpp` para `mod.yaml` + `mod.lua` (metadados, definições YAML, APIs `Wh_*`/`PaperPC_*`; lógica C++ não traduzida é assinalada como tradução parcial). Importar nunca ativa; ativar um mod com hooks exige Modificações ligadas e um watcher injeta o mod quando o processo alvo aparece.
- **Criar mods**: secção **Criar mod PaperPC** na página Mods com template adaptado do `windhawk-vscode` (`mod-creator/templates/paperpc-mod.cpp` e realce `mod-creator/vscode/syntaxes/cpp.injection.json`), editor de código, validação, guardar `.cpp` e importar. Aceita `PaperPC_*`/`==PaperPCMod==` e `Wh_*`/`==WindhawkMod==`.
- **Temas nativos da barra de tarefas**: a página **Mods** inclui os 54 temas/variantes do guia Windows 11 Taskbar Styling (SimplyTransparent, DockLike, FluentGlass, LayerMicaUI, LiquidGlass, OS26, One UI 8.5, Minecraft Hotbar, etc.), aplicados pelo motor nativo em `explorer.exe` (x64) sem depender do Windhawk instalado. Ativar/Desativar exige a opção Modificações ligada, pede elevação (UAC) e mostra uma animação de carregamento; os 54 temas aparecem numa grelha pesquisável e a secção Importar fica no fim da página Mods.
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

Para criar pacotes portáteis, o Setup, checksums e notas de release, executa `builder.bat`. Requer Python 3.14. O builder inclui o `UPDATE.md` nas releases; atualiza esse ficheiro antes de cada release. A beta atual é `1.0.0-beta.10`; a versão estável será `1.0.0`.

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

O PaperPC é distribuído sob a **GNU General Public License v3.0** (`GPL-3.0-only`). Vê [`LICENSE`](LICENSE) e [`NOTICE`](NOTICE). O tradutor de mods adapta ideias de parsing de metadados do Windhawk (GPL-3.0) e o motor usa MinHook (BSD-2-Clause); ver `NOTICE`. O crate `crates/notchtiva-embedded` (Notchtiva 0.5.2) mantém a sua licença própria — ver `crates/notchtiva-embedded/SOURCE-NOTICE.md`.

## Segurança e suporte

A configuração Lua é validada numa VM limitada e sem APIs como `io`, `os`, `package`, `debug` e `require`; isto não constitui uma sandbox de processo ou de sistema de ficheiros. Por omissão não há DLL injection, hooks em processos alheios nem elevação silenciosa; a secção Modificações (opt-in, desligada por omissão) desbloqueia o motor nativo de injeção/hooking da PaperPC na página **Mods**; sem opt-in não há injeção nem hooks e nunca há elevação silenciosa. Shaders DXBC e cenas proprietárias do Wallpaper Engine não são executados.

Consulte a [documentação em quatro idiomas](https://sandbox-duo.github.io/PaperPC/pt-PT/) para o schema completo, opções permitidas, instruções de templates, CLI, instalação, compilação e resolução de problemas. O site de apresentação e a documentação são publicados pelo workflow do GitHub Pages quando as alterações chegam à branch `main`.

- Ao fechar, a PaperPC apresenta um diálogo Windows nativo com checkboxes já ativas (widgets, plugins, wallpaper, mods) para escolher o que terminar; se a interface egui não abrir, o mesmo painel nativo Serve de fallback com Tentar novamente / Terminar / Cancelar.

- Cada mod de hooks pode ter um `config.lua` editado dentro da própria PaperPC (botão Editar Lua na página Mods), com validação de sintaxe; o motor carrega-o ao ativar o mod. Se a aplicação estiver em segundo plano e não abrir a interface, uma segunda instância usa um painel Win32 nativo com Abrir interface / Terminar / Cancelar.

## Estrutura do repositório

- `README.md` é o README principal em português de Portugal e permanece na raiz.
- `Assets/README.*.md` contém os READMEs traduzidos.
- `Assets/PaperPC-32x32.ico` é o ícone oficial usado pela aplicação, pelo instalador e pelo builder; `Assets/PaperPC.png` guarda a imagem de marca do projeto.
- `docs/` contém o site e a documentação publicada; os seus recursos web mantêm-se em `docs/assets/`.
