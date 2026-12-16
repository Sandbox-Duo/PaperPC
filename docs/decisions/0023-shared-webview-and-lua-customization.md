# ADR 0023: motor WebView2 partilhado, widget WindowsNoBarHelper e personalização em Lua

- Estado: proposta aceite como direcção; implementação faseada.
- Data: 2026-12-16.
- Relação: continua ADR 0016/0022; aplica as regras de APIs suportadas do `PaperPC.md`.

## Contexto

O cliente pediu:
- um único motor WebView2 partilhado por vários temas/plugins/widgets, sem vários motores WebView2 simultâneos;
- remoção de plugins/widgets falsos/de demonstração;
- personalização do PaperPC, dos plugins e do futuro widget `WindowsNoBarHelper` através de ficheiros Lua;
- widget React `WindowsNoBarHelper` (painel lateral em fullscreen/na borda, lançador de apps, lixeira com arrastar de ficheiros, esvaziar lixeira, abrir última captura de ecrã);
- correcção de escrita de texto no Notchtiva embutido e nova aba de áudio-para-texto;
- catálogo exaustivo de propriedades em `catalogo_completo_opcoes_rust_win11.md`.

## Decisão

### Limite de APIs suportadas

O catálogo fornecido inclui propriedades que dependem de injecção/hooks em processos alheios (árvore XAML de `explorer.exe`, `StartMenuExperienceHost.exe`, `ShellExperienceHost.exe`, `File Explorer`, hooks COM/XAML e `SHAppBarMessage`/`SPI_SETWORKAREA`). Essas propriedades **não são implementadas**: violam a regra do projecto de não usar DLL injection, hooks em processos alheios, mensagens de shell não documentadas ou alterações não suportadas do sistema. Aplicam-se apenas APIs suportadas sobre janelas próprias (DWM attributes, janela overlay), Shell APIs documentadas e ficheiros/configuração do utilizador. O esquema Lua deve rejeitar explicitamente propriedades dessas categorias em vez de as aceitar e ignorar.

### Motor WebView2 partilhado

Substituir o modelo de um Tauri/WebView2 por plugin/widget por um host WebView2 único no processo PaperPC, com vistas React registadas por tema/plugin/widget (ex.: Notchtiva e WindowsNoBarHelper) e uma única inicialização do runtime WebView2, com criação/libertação de vistas conforme os itens activos. Enquanto esse host não existir, não se adicionam plugins/widgets falsos ao catálogo; o único plugin real é Notchtiva e o widget WindowsNoBarHelper só entra no catálogo quando a vista React e o runtime estiverem funcionais.

### WindowsNoBarHelper

- Vista React servida pelo host WebView2 partilhado, overlay próprio sem roubar foco excepto ao interagir.
- Visível/ativado apenas em contexto fullscreen/na borda direita do monitor; painel externo com lançadores configuráveis (por omissão: lixeira, Gestor de Tarefas, Spotify, etc. apenas quando instalados/configurados), abrir última captura e integração com a lixeira por APIs Shell documentadas.
- Personalização em Lua: tamanho, lado, fonte, aplicações/ícones e conteúdo do painel.

### Lua

Toda a personalização do PaperPC (tema, imagem, opções de plugins/widgets, Notchtiva e WindowsNoBarHelper) passa a ser declarada num ficheiro Lua validado; o estado activo deixa de ser fonte de personalização. Chaves de propriedades não suportadas ou inseguras são rejeitadas com erro de validação. Os defaults/base Lua serão fornecidos pelo utilizador numa iteracão posterior.

### Notchtiva

- Corrigida a recepção de teclado no overlay embutido: `WS_EX_NOACTIVATE` é removido quando a superfície deixa de ser click-through e readicionado ao sair, permitindo focar a WebView2 e escrever em inputs.
- A aba áudio-para-texto (mic osculado/segurar ou toggle, transcrição em tempo real) e a personalização Lua de tamanho/conteúdo/posição exigem porta nativa de reconhecimento de voz e alterações ao frontend React; ficam para fatia própria com decisão de dependências/permissões de microfone.

## Consequências

- Removidos do catálogo os sete widgets e quatro plugins falsos (`clock`, `calendar`, `weather`, `system-monitor`, `battery-power`, `volume-mixer`, `media-controls`, `theme-engine`, `liquid-glass-effects`, `taskbar-customization`, `hotkeys-gestures`); `widget_options` desses IDs é rejeitado.
- A UI fica inicialmente sem widgets até WindowsNoBarHelper estar funcional; não se apresenta UI falsa.
- O host WebView2 partilhado, WindowsNoBarHelper, o novo esquema Lua completo e a transcrição de voz do Notchtiva são as próximas fatias verificáveis, cada uma com testes próprios.
