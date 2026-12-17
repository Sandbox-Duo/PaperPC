# ADR 0034: Diálogo de fecho nativo e fallback Win32

## Contexto

Ao fechar a PaperPC não era explícito o que ia ser terminado, e se a interface
egui não conseguisse abrir o utilizador ficava sem controlos.

## Decisão

- `paperpc-platform-windows::native_ui` cria um diálogo Win32 modal com
  `Static`, `BS_AUTOCHECKBOX` e botões, sem resource/compiler de outro idioma:
  todos os textos são fornecidos pela aplicação (PT/EN conforme `AppSettings`).
- Antes de sair, a UI mostra quatro checkboxes pré-ativadas (Widgets, Plugins,
  Wallpaper, Mods) com o estado atual; Cancelar anula o fecho. A seleção é
  guardada e usada no `Drop` para terminar apenas os componentes escolhidos.
- Widgets e Plugins partilham o host Notchtiva incorporado; parar um para ambos.
- `paperpc_mods::stop_all` termina o tema nativo da taskbar e os mods com hooks,
  e restaura o `Config` baseline quando o mod ativo é declarativo.
- Se `ui::run` falhar, `main` abre o mesmo diálogo nativo com ação extra
  "Tentar novamente" / "Terminar" / "Cancelar".

## Limitações

- O diálogo é modal na thread da UI (a janela Win32 continua responsiva).
- No fallback, componentes que nunca arrancaram não têm nada para terminar.
- Configurações avançadas ( idioma, estilos ) dependem dos textos passados pela app.
