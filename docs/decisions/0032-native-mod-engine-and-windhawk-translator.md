# ADR 0032: Motor nativo de mods (DLL injection + hooking) e tradutor Lua/YAML

## Contexto

A integração anterior apenas lia o inventário do Windhawk e abria a aplicação
externa; o dono do projeto pediu que a PaperPC tenha o seu próprio motor de
hooking/injeção de DLL e que mods Windhawk `.wh.cpp` sejam compatíveis através
de um tradutor Lua/YAML, sem abas nem integração com a ferramenta externa.

## Decisão

- Remover a página Windhawk, catálogo oficial, `modifications.rs` e qualquer
  abertura de `windhawk.exe`/escrita no armazenamento do Windhawk.
- Criar `crates/paperpc-mod-engine` (injeção nativa x64 com OpenProcess,
  VirtualAllocEx, CreateRemoteThread(LoadLibraryW), chamada remota de
  exportações, tradutor `.wh.cpp` -> `mod.yaml` + `mod.lua`, YAML mínimo) e
  `crates/paperpc-hook-host` (DLL injetada com MinHook + Lua/mlua).
- O motor continua opt-in: `modifications_acknowledged` e
  `modifications_enabled` em Configuração, nada é injetado por omissão e a
  injeção ocorre apenas nos processos alvo listados pelo mod aquando da
  ativação.
- O tradutor cobre metadados, definições YAML e guardas booleanas simples
  (`if (settings.x) { ... return FALSE/TRUE; }`). Outras chamadas C++ são
  reportadas nos avisos do mod e a tradução fica marcada como parcial.

## Limitações

- Apenas processos x64 do mesmo utilizador/sessão; processos elevados exigem
  execução elevada (sem elevação silenciosa).
- Hooks recebem até quatro argumentos inteiros/ponteiros; argumentos
  flutuantes ou adicionais não são traduzidos.
- A DLL permanece carregada no processo alvo após Desativar (os hooks são
  desligados); processos iniciados depois da ativação não são apanhados
  automaticamente nesta fatia.
- Mods que alteram código C++ arbitrário não são totalmente traduzíveis para
  Lua; a compatibilidade é declarada honestamente como parcial.
