# PaperPC Mod Creator

Template e realce de sintaxe adaptados do `windhawk-vscode` (GPL-3.0) para a
criação de mods PaperPC.

## Conteúdo

- `templates/paperpc-mod.cpp` — template base usado pela secção **Criar mod** na
  página Mods do PaperPC. Usa blocos `// ==PaperPCMod==`,
  `// ==PaperPCModReadme==`, `// ==PaperPCModSettings==` e funções `PaperPC_*`.
- `vscode/syntaxes/cpp.injection.json` — realce para blocos de metadados,
  definições YAML e README em ficheiros `.wh.cpp` / `.cpp` / `.pc.cpp`; aceita
  tanto `WindhawkMod` como `PaperPCMod`.

## Compatibilidade de nomes

O tradutor nativo aceita os dois prefixos:

- PaperPC: `PaperPC_Log`, `PaperPC_GetIntSetting`, `PaperPC_GetStringSetting`,
  `PaperPC_GetBoolSetting`, `PaperPC_SetFunctionHook`, `PaperPC_SetFunctionHookT`,
  `PaperPC_ModInit`, `PaperPC_ModUninit`, `PaperPC_ModSettingsChanged`.
- Windhawk: `Wh_Log`, `Wh_GetIntSetting`, `Wh_GetStringSetting`,
  `Wh_GetBoolSetting`, `Wh_SetFunctionHook`, `Wh_SetFunctionHookT`,
  `Wh_ModInit`, `Wh_ModUninit`, `Wh_ModSettingsChanged`.

O código gerado/importado é traduzido para o pacote nativo `mod.yaml` +
`mod.lua` do PaperPC (`kind: paperpc-mod`). Importar nunca ativa o mod: a
ativação exige confirmação explícita e, se houver hooks, a opção Modificações
ligada. Traduções C++ parciais são assinaladas.

## VS Code (opcional)

Copia `vscode/syntaxes/cpp.injection.json` para uma extensão/gramática local ou
usa-o como referência para realçar `.wh.cpp`; o editor integrado do PaperPC não
depende do VS Code.
