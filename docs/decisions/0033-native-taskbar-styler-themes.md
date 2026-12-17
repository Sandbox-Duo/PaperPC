# ADR 0033: Temas nativos da barra de tarefas (Windows 11 Taskbar Styler)

## Contexto

O guia `windows-11-taskbar-styling-guide` reúne 40 pastas de temas (com variantes
que totalizam 54 temas no Windows 11 Taskbar Styler) em YAML/XAML styles para a
taskbar. O pedido é que fiquem disponíveis nativamente na PaperPC, sem integrar
com o Windhawk instalado.

## Decisão

- Adaptar o source GPL-3.0 do mod `windows-11-taskbar-styler` (v1.11.2, com os
  54 temas embutidos) para compilar com MSVC no crate `paperpc-hook-host`
  (`cpp/paperpc_taskbar_styler.cpp`), fornecendo a API `Wh_*` através de
  `cpp/paperpc_wh_shim.cpp` sobre o MinHook do motor PaperPC.
- O shim desativa o timer de estatísticas/URLs do mod, usa `xamlDiagnosticsHandling=block`,
  não mostra diálogos (`TaskDialogIndirect` removido) e substitui o subclassing
  Common-Controls por uma implementação própria (evita o comctl32 5.82 legado).
- As partes exclusivas de WinUI2 `ItemsRepeater` (reciclagem de contentores)
  foram simplificadas para não exigir headers WinUI2; os temas são aplicados
  quando os elementos entram na árvore visual.
- A página **Mods** lista os 54 temas (pesquisa por nome/ID) e ativa/desativa o
  tema escolhido injetando `paperpc_hook_host.dll` em `explorer.exe` com
  `taskbar_theme=<id>`; trocar de tema chama `Wh_ModSettingsChanged` na DLL já
  carregada. Continua a exigir `modifications_enabled`.

## Limitações

- A DLL permanece carregada no Explorer após Desativar (os estilos são removidos
  via `Wh_ModUninit`); reiniciar o Explorer depois de Desativar é recomendado.
- Sem watcher de processos: se o Explorer reiniciar, é necessário reativar o tema.
- O source adaptado não reproduz a reciclagem de ItemsRepeater nem diálogos do
  mod original; temas com `clickThroughTaskbar` usam o subclassing próprio.

## Atualização (elevação, UI e desempenho)

- A injeção passa por um helper elevado (`paperpc.exe --elevated-inject <pid> <dll> <config> <timeout>`)
  lançado com `ShellExecuteExW` / `runas`; o UAC é pedido antes de tocar no processo alvo.
- A página Mods executa ativação/desativação em background com indicador animado; os
  54 temas são apresentados numa grelha de duas colunas e a secção Importar passou
  para o fim da página.
- `Wh_Log` do Taskbar Styler fica silencioso por omissão (só com
  `PAPERPC_TASKBAR_DEBUG_LOG=1`), porque escrever em disco em cada mutação da árvore
  visual tornava a taskbar lenta.
