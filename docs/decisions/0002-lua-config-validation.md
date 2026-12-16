# ADR 0002: validar configuração Lua num interpretador com limites

- Estado: aceite para a fatia de validação; limites processuais acrescentados no ADR 0003. Rever antes de aplicar configurações ou ativar hot reload.
- Data: 2026-12-15.

## Contexto

O PaperPC prevê configuração editável em Lua, mas precisa de provar uma fronteira de segurança antes de executar código de configuração. A primeira fatia funcional apenas valida um ficheiro e reporta erros; não aplica nem recarrega nada.

## Decisão

Criar `crates/paperpc-config` com `mlua` 0.12.3 (funcionalidades `lua54` e `vendored`) e expor `paperpc config validate <ficheiro.lua>`. A dependência é necessária porque validar um ficheiro que devolve uma tabela Lua exige executar Lua; `mlua` é mantido, permite limites na VM e tem licença MIT, tal como o Lua vendored.

- Compilar Lua 5.4 a partir do código-fonte incluído (`vendored`), sem dependência de uma instalação de Lua no sistema. A construção exige um compilador C; no Windows o `cc` encontra o Visual Studio instalado.
- Usar apenas as bibliotecas `table` e `string`. Remover explicitamente `io`, `os`, `package`, `debug`, `require`, `load`, `loadfile`, `dofile`, `print`, `warn`, `pcall`, `xpcall` e `coroutine` do ambiente global.
- Limitar a heap Lua a 4 MiB (`set_memory_limit`) e o tamanho do ficheiro a 1 MiB.
- Instalar um hook global a cada 1024 instruções e falhar após 1 000 000 instruções (`set_global_hook`).
- Validar `schema_version = 1`, `theme` como tabela e `theme.mode` em `system`, `light` ou `dark`.
- A CLI devolve `0` em caso de sucesso, `1` para configuração inválida e `2` para uso inválido. `--help` e `--version` continuam disponíveis.

Alternativas consideradas:

- Validar apenas texto sem executar Lua: não apanha valores calculados nem erros de runtime; insuficiente para o formato escolhido.
- `rlua`: projeto descontinuado e sem manutenção ativa.
- Luau com `sandbox()` e interrupções: exigiria adotar outra linguagem/VM; guardado para uma decisão futura.
- Processo separado com Job Object do Windows: mais forte; implementado na fatia seguinte (ADR 0003) e usado por `paperpc config validate`.

## Consequências e limitações

- A validação cobre apenas tipos, versão e valores permitidos. Não aplica nem observa alterações no sistema.
- **Isto não é uma sandbox processual.** Os limites são cooperativos ao nível da VM Lua: o hook conta instruções da VM, não tempo real, e funções nativas C não são interrompidas por ele. O limite de memória cobre alocações da heap Lua, mas não memória usada pelo processo fora dela. Não existe timeout wall-clock rigoroso dentro do mesmo processo.
- A validação passou a correr num processo filho com limites duros (ADR 0003). O Job não nega ficheiros/rede; a remoção das APIs Lua continua a ser a contenção de acesso. Aplicar configurações, hot reload e plugins ainda exigem decisões adicionais.
- A dependência `mlua` e o compilador C necessário para o Lua vendored passam a fazer parte dos requisitos de construção.
