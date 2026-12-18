# PaperPC Mod Creator

Interface (extensão VS Code) e template adaptados do `windhawk-vscode`
(GPL-3.0), renomeados para PaperPC: `vscode/` contém a extensão completa com
comandos, views, configurações e textos `paperpc.*`/PaperPC, e
`webview-ipc-contract/` o contrato IPC renomeado para `@paperpc/webview-ipc-contract`.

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

## Extensão VS Code (`mod-creator/vscode`)

A pasta `vscode/` é a cópia adaptada da extensão original:

- `name`: `paperpc-mod-creator`, `displayName`: `PaperPC Mod Creator`;
- comandos/views/configurações `paperpc.*`, língua `paperpc-compiler-output`,
  gramática `source.cpp.paperpc`;
- `files/mod_template.wh.cpp` usa `==PaperPCMod==` e funções `PaperPC_*`
  (o realce aceita também `WindhawkMod`);
- `src/coreClient` espera `paperpc-core.dll` / `paperpc-core-bridge.node`
  (nomes renomeados do core Windhawk); o motor nativo do PaperPC continua a
  traduzir `.wh.cpp`/`.cpp` com ambos os prefixos.

Para compilar a extensão (Node.js/npm necessários):

```powershell
cd mod-creator/vscode
npm install
npm run webpack
```

O editor integrado do PaperPC (`Mods → Criar mod PaperPC`) não depende do VS
Code nem de npm.

## Frontend da interface (`mod-creator/frontend`)

A pasta `frontend/` contém o projeto React/Nx original do `windhawk-frontend`,
renomeado para PaperPC (`paperpc-frontend`, `@paperpc/webview-ipc-contract`),
necessário para gerar a pasta `vscode/webview/` usada pela extensão:

```powershell
cd mod-creator/frontend
npm install
npm run build-ext
# copiar dist/apps/paperpc-frontend/* para mod-creator/vscode/webview/
```

O `builder.py` inclui toda a pasta `mod-creator/` no ZIP portátil; o ZIP de
código-fonte já inclui os ficheiros versionados.
