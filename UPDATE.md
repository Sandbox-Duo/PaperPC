# PaperPC — Open Beta 1.0, Beta 10

**Versão:** `1.0.0-beta.10`  
**Canal:** Open Beta  
**Versão estável planeada:** `1.0.0`

## Corrigido

- Corrigida a ativação de mods com hooking quando o processo alvo ainda não está em execução: o mod fica ativo e um watcher injeta-o quando o processo aparecer; adicionado `taskbar_transparent` à configuração do wallpaper.
- O tradutor `.wh.cpp` deixou de rejeitar definições YAML complexas: suporta escalares em bloco (`|`, `>-`, etc.), listas/mapas inline (`[...]`) e listas aninhadas (`- - target`), como no mod Windows 11 Settings Styler; foram também adicionadas APIs Lua `wh_*` equivalentes às funções Windhawk mais usadas (settings, storage de valores, log e operações de hook).
- Corrigida a UI de wallpapers: botões de adicionar/pasta traduzidos PT/EN, miniaturas assíncronas (sem bloquear a UI), grelha adaptativa com tiles 158x138, badge Ativo em pill e scrim nos badges de pré-visualização.
- Corrigida a colocação da janela do wallpaper no ambiente de trabalho, incluindo o fallback `Progman`/`WorkerW`, para o wallpaper permanecer visível com Win+D sem cobrir ícones ou janelas.
- Corrigida a deteção de visibilidade para não pausar o wallpaper indevidamente ao mostrar o ambiente de trabalho; a pausa continua a aplicar-se a ecrã oculto e aplicações que cobrem quase todo o monitor.
- Corrigida a persistência das opções de wallpaper e das personalizações Lua ao ativar e restaurar perfis.
- Melhorado o arranque faseado da interface e dos componentes em segundo plano, reduzindo bloqueios da UI.

## Novidades

- **Builder deixa de depender do npm/Nx para o Mod Creator**: o build Node ficava preso no reify de ~1700 pacotes (Cypress/Nx). O PaperPC Mod Creator passa a ser uma extensão VS Code autónoma (`mod-creator/paperpc-extension`: `extension.js` + `package.json`, interface webview PaperPC com Metadados/Código/Definições/README) empacotada sem npm; `builder.py` compila o workspace Rust e copia apenas os artefactos prontos para o ZIP portátil e `dist/x64/`.
- **Builder compila tudo e só inclui compilados**: `cargo build --release --workspace`, frontend do Mod Creator (`npm run build-ext` → `vscode/webview`) e extensão VS Code (`npm run webpack-prod` → `dist/extension.js`); os ZIPs portátil e `dist/x64/` contêm apenas `PaperPC.exe`, `paperpc_hook_host.dll`, Setup/links/notas e `mod-creator/vscode/` já compilado (dist + webview + assets), sem fontes nem exemplos.
- **Botão estático "Criar um mod"**: removido o criador integrado da página Mods; no canto inferior direito da interface principal existe agora um botão fixo que abre o **PaperPC Mod Creator** (extensão VS Code), incluída pelo `builder.py` no ZIP portátil.
- **Ficheiros em falta do Mod Creator**: adicionado o projeto frontend completo (`mod-creator/frontend`, React/Nx renomeado para PaperPC) necessário para gerar a pasta `vscode/webview/`, além do contrato IPC e da extensão VS Code já incluídos.
- **PaperPC Mod Creator (extensão VS Code integrada)**: pasta `mod-creator/vscode` copiada do `windhawk-vscode` e renomeada para PaperPC (`paperpc.*`, PaperPC Mod Creator, template PaperPC_*/PaperPCMod, contrato `@paperpc/webview-ipc-contract`); o template/realce aceitam também os nomes Windhawk.
- **Chunks de redesenho mais pequenos**: imagens estáticas com cobertura parcial usam blocos de 96×96 píxeis e até 16 blocos por frame (33 ms), redesenhando progressivamente áreas recém-expostas ao arrastar janelas sobre a textura persistente.
- **Configurar mods**: mods com hooking/definições têm botão **Configurar** na página Mods, com formulário gerado a partir do esquema original (`$name`, `$description`, `$options` — checkboxes, números, ComboBox, listas de texto e objetos aninhados) e gravação das definições no estado do mod; continua disponível **Editar Lua** (`config.lua`). O criador de mods passou a ter abas Metadados / Código / Definições / README, com edição separada dos blocos YAML e Markdown.
- **Criar mods PaperPC**: nova secção na página Mods com template adaptado do `windhawk-vscode` (`mod-creator/templates/paperpc-mod.cpp` + realce VS Code `mod-creator/vscode/syntaxes/cpp.injection.json`), campos de metadados (ID/nome/descrição/autor/processo alvo), editor de código, validação, guardar `.cpp` e importar sem ativar. O tradutor aceita aliases `PaperPC_*`/`Ppc_*` e blocos `==PaperPCMod*==` a par de `Wh_*`/`==WindhawkMod*==`; o hook host expõe também `paperpc_*` em Lua. Documentação PT-PT/EN/PT-BR/zh-CN e READMEs atualizados com o motor nativo, catálogo, perfis/Lua e criador de mods.
- Cobertura parcial do wallpaper: novo módulo `coverage` (subtração de retângulos puros + `covering_rects` Win32/DWM, ignorando janelas ocultas/minimizadas/cloaked/ferramentas/layered e o próprio wallpaper), regiões visíveis calculadas a cada 100 ms, scissor com textura persistente no `GpuRenderer::render_regions` (fallback completo se a superfície não suportar `COPY_DST`), `taskbar_transparent` mantém a faixa da barra visível, pausa total quando a região visível fica vazia.
- Benchmark de modos (`sync`, `sync 0ms`, `chunked`): novo `benchmark.rs` com `BenchResult::score`, `best_mode`, cache key (sha256+resolução+GPU) e testes; a execução de benchmark real em H.264/HEVC fica para validação manual com ficheiros de teste.
- Interface mais limpa: removidos textos introdutórios redundantes nas páginas Wallpapers, Início, Mods e Perfis; aviso de risco dos mods só aparece quando as modificações estão desativadas; cards do catálogo de mods simplificados (nome + categoria, id/versão/autor, descrição curta, utilizadores + avaliação em estrelas, datas e GitHub) com ações Detalhes/Instalar/Ativar.
- O motor nativo passou a analisar e registar as APIs Windhawk usadas por cada `.wh.cpp` (`windhawk_apis`) no manifesto traduzido; o hook host expõe `wh_log`, `wh_get_string_setting`, `wh_get_int_setting`, `wh_get_bool_setting`, `wh_free_*`, `wh_get_mod_storage_path`, `wh_get_*`/`wh_set_*`/`wh_delete_value` e `wh_apply_hook_operations` para scripts Lua/config.lua. Suporte a `Wh_SetFunctionHookT` e metadados extra (github, homepage, architecture, compilerOptions).
- Opções de descodificação de vídeo `auto`, `sync` e `sync_zero`, com pré-descodificação de um frame no modo `sync_zero`.
- Opção `prescale` para redimensionar fontes grandes antes do upload para a GPU, quando aplicável.
- O builder inclui estas notas de atualização nos artefactos da release e nos ZIPs portátil e de código-fonte, e verifica que a versão documentada coincide com a versão compilada.
- Versão beta em SemVer: `1.0.0-beta.10`. A versão estável será `1.0.0`, sem sufixo beta.

- Rework UI/UX com design system centralizado (`Palette` dark/light, `Typography`, `Radii`, `Spacing`) e remoção do global `UI_DARK`; navegação com tabs medidas pelo conteúdo e underline `accent`, Home com dashboard de estado atual e ações rápidas, Configuração com feedback Guardado e Perfis com cards/ativo evidente, proteção segmented e password só quando aplicável.
- Página Mods com aviso de risco, filtros avançados colapsados por omissão e confirmação explícita ao ativar mods/temas.
- Nova vista de Detalhes do mod: cabeçalho com versão/autor/processo/arquitetura/licença/slug, descrição, CTA Instalar/Importar ou Ativar/Desativar com confirmação, tabs Detalhes/Definições/Código Fonte/Changelog, renderização Markdown (títulos, listas, negrito, código, links clicáveis), imagens/screenshots carregadas em segundo plano com lightbox, cache em memória e fallback offline com dados locais/retry.

## Limitações e possíveis problemas

- O motor PaperPC continua a ser Lua/MinHook nativo: não compila C++ arbitrário, WinRT/XAML, VisualTreeWatcher ou COM do Windhawk; mods que dependem de lógica C++/XAML extensa (ex.: Windows 11 Settings Styler) são importados com tradução parcial e hooks sem corpo C++ traduzido. A análise dos 837 mods de referência mostra que as APIs mais usadas são Wh_Log, Wh_GetIntSetting, Wh_ModInit, Wh_ModUninit, Wh_GetStringSetting, Wh_FreeStringSetting, Wh_SetFunctionHook, Wh_ModSettingsChanged, Wh_Set/GetIntValue e Wh_ModAfterInit.
- A vista de Detalhes depende da API pública do Windhawk para README/código-fonte/versões; sem rede mostra o fallback local. Imagens de README são carregadas apenas por HTTPS e o cache de detalhes é em memória (por sessão). A tradução PT/EN de algumas páginas herdadas (Definições/Perfis/Mods) continua a ser consolidada.
- Esta é uma versão beta: podem existir erros ainda não detetados. A validação visual em diferentes configurações multi-monitor, resoluções 4K e codecs continua dependente do Windows e do hardware.
- O atualizador automático consulta releases estáveis; as versões beta têm de ser obtidas manualmente na página de releases. A versão estável `1.0.0` pode ser reconhecida como atualização da beta.
- Shaders `.dxs` e cenas proprietárias do Wallpaper Engine não são executados.
- A conversão de `.pkg`/`.tex` requer o RePKG externo instalado pelo utilizador; vídeo depende dos codecs disponíveis no Windows Media Foundation.

## Abrir recursos do projeto

- [Site oficial](https://sandbox-duo.github.io/PaperPC/)
- [Documentação PT-PT](https://sandbox-duo.github.io/PaperPC/pt-PT/) · [English](https://sandbox-duo.github.io/PaperPC/en/)
- [README PT-PT](https://github.com/Sandbox-Duo/PaperPC/blob/main/README.md) · [README English](https://github.com/Sandbox-Duo/PaperPC/blob/main/Assets/README.en.md) · [README Português do Brasil](https://github.com/Sandbox-Duo/PaperPC/blob/main/Assets/README.pt-BR.md) · [README 简体中文](https://github.com/Sandbox-Duo/PaperPC/blob/main/Assets/README.zh-CN.md)
- [Licença GPL-3.0](https://github.com/Sandbox-Duo/PaperPC/blob/main/LICENSE) · [Avisos de terceiros](https://github.com/Sandbox-Duo/PaperPC/blob/main/NOTICE) · [Licença do Notchtiva embutido](https://github.com/Sandbox-Duo/PaperPC/blob/main/crates/notchtiva-embedded/SOURCE-NOTICE.md) · [Licença do MinHook](https://github.com/Sandbox-Duo/PaperPC/blob/main/crates/paperpc-hook-host/third_party/minhook/LICENSE)
- [Código-fonte no GitHub](https://github.com/Sandbox-Duo/PaperPC) · [Releases](https://github.com/Sandbox-Duo/PaperPC/releases)

## GitHub

O proprietário do repositório é a organização **Sandbox-Duo**:

- [Seguir o perfil proprietário/organização Sandbox-Duo](https://github.com/Sandbox-Duo)
- [Perfis dos contribuidores do PaperPC](https://github.com/Sandbox-Duo/PaperPC/graphs/contributors)

**Full Changelog**: https://github.com/Sandbox-Duo/PaperPC/commits/1.0.0-beta.10

# Proximos Objetivos
- `Otimização` interface do aplicativo e melhoria de interpretação a nível de `design` e `intuição` no projeto.
- Porte para `Linux` (Provavelmente: `CachyOS`, `Fedora`, `Debian`) e `MacOS` (O que vai acontecer é que vai demorar muito para isso pois acabar a ferramenta e depois adptar para linux apos fazer as versões todas para linux o projeto pode avançar para o MacOS)