# ADR 0027: Personalizações Lua por plugin/widget e melhorias de preview/sites

- Estado: aceite e implementado nesta fatia.
- Data: 2026-12-16.
- Relação: complementa os ADRs 0002/0023/0024/0026 (Lua isolado, plugins/widgets, UI e wallpapers).

## Contexto

Pedido do utilizador:
- na interface, ao lado de cada plugin/widget, ter uma opção para criar personalizações Lua; cada item pode ter várias personalizações, mas só uma pode estar equipada, e criar abre um ficheiro `.lua` de template;
- na aba Wallpapers, o botão de sites sugeridos deve abrir um menu com botões para abrir cada site e um close;
- no preview de wallpaper devem aparecer áudio e shaders e existir opção de ampliar o ecrã de preview;
- nenhum ficheiro/branch existente deve ser apagado.

## Decisão

- **Ficheiros de personalização**: `%APPDATA%\PaperPC\customizations\<id>\custom-NN.lua`, com estado de equipadas em `%APPDATA%\PaperPC\customizations.json` (`equipped: { "<id>": "<ficheiro>" }`). O nome é gerado com `create_new` para evitar sobrescrever ficheiros; apenas nomes simples `.lua` sem separadores são aceites.
- **Template**: `customizations.rs` gera um ficheiro Lua completo e válido (`schema_version`, `theme`, `widget_options["<id>"]`) com defaults reais das extensões (`notchtiva`/`windows-no-bar-helper`) fundidos com as opções atuais do estado ativo. O template é validado com `paperpc_config::validate_lua` antes de ser escrito. Criar abre o ficheiro com `ShellExecuteW` (`open`); se não houver associação, tenta `notepad.exe` com o caminho citado. O editor é externo; não há editor Lua integrado.
- **Equipar/guardar**: `apply_file` valida o ficheiro em `paperpc_config::validate_file` (VM Lua isolada, limites e globais removidas), extrai apenas `widget_options["<id>"]`, substitui essas opções no estado ativo e adiciona a extensão à lista de widgets/plugins ativos. O estado ativo é escrito via `ConfigStore::apply` (atómico, com lock); só depois `customizations.json` é marcado com o ficheiro equipado, garantindo no máximo um por extensão. Desequipar/Apagar o equipado remove `widget_options["<id>"]` do estado ativo (sem desativar a extensão) e sincroniza o host embutido. Apagar exige confirmação na UI. Erros de validação/aplicação mantêm o estado ativo anterior.
- **UI**: botão **Lua** (ícone `Code`) junto de cada card ativo/em destaque e botão **Personalizações Lua** em Detalhes; modal com explicação, lista de ficheiros, badges `EQUIPADA`, acções Nova/Equipar/Desequipar/Abrir/Apagar e Fechar. O template não é equipado automaticamente.
- **Sites sugeridos**: `WALLPAPER_SITES` fixo (`moewalls.com`, `motionbgs.com`, `desktophut.com`); o botão abre um `egui::Window` centrado com uma linha por site, botão **Abrir** e **Fechar**/X. `open_url` aceita apenas `http://`/`https://` (máx. 2048 caracteres, sem controlos) e chama `ShellExecuteW`; não descarrega ficheiros.
- **Preview**: o preview pequeno e a janela **Ampliar** desenham badges sobre a imagem com o estado de áudio (`Ligado · volume%`, `Desligado` ou `sem faixa`) e de shaders (efeito WGSL ativo e contagem de shaders/fontes do projeto). A janela ampliada usa o meio principal renderizável em vez do `preview.gif` pequeno (imagem/GIF grande ou primeiro frame do vídeo, com fallback para a pré-visualização), em textura até 1280×720, e fecha com X/Fechar.
- **Preservação**: não foram removidos ficheiros nem branches neste trabalho; todas as alterações são aditivas ou substituições compatíveis nos ficheiros existentes.

## Consequências

- Várias personalizações por extensão podem coexistir sem alterar o schema Lua público; o Lua continua a ser a única fonte de opções aplicadas e continua validado na VM isolada. O estado equipado vive fora do Lua ativo.
- Equipar uma personalização ativa a extensão e pode arrancar o host WebView2; desequipar remove as opções mas não desativa o item.
- A abertura do `.lua` depende da aplicação associada no Windows (ou Notepad como fallback); o utilizador pode editar e voltar a clicar **Equipar** para reaplicar.
- **Som em segundo plano**: `AudioControl` partilhado (atómicos) entre a thread da UI/bandeja e o worker de vídeo; o worker aplica mudo/volume a cada ciclo de preparação (`apply_state`). A bandeja ganha o item **Silenciar áudio**/**Reativar áudio** (desativado se não houver vídeo com som) e a UI tem botões Mute/Unmute junto dos controlos e das ações; o volume deslizado na UI aplica-se em tempo real. O estado de mudo é apenas da sessão em curso e não altera `wallpaper.sound`/volume guardados.
- A janela ampliada descodifica uma imagem/GIF ou o primeiro frame do vídeo em resolução maior na primeira abertura (cache em memória); em vídeos de alta resolução pode demorar brevemente.
- Abrir sites só usa URLs fixos http/https via ShellExecuteW, sem downloads automáticos nem credenciais.
