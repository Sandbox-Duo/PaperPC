# ADR 0004: aplicar configuração mantendo a última válida

- Estado: aceite para a fatia de aplicação; hot reload e efeitos no sistema continuam por decidir.
- Data: 2026-12-15.

## Contexto

A validação já decorre num Job Object (ADR 0003), mas a configuração ainda não podia ser tornada ativa. O ciclo de configuração prevê aplicar como operação substituível e recuperar a última versão válida quando uma nova falha.

## Decisão

- `paperpc-config::store::ConfigStore` guarda o estado ativo num ficheiro de texto: `schema_version=N` e `theme.mode=...`.
- `paperpc config apply <ficheiro.lua>` valida e escreve num único comando, executado dentro do worker isolado (`__apply-worker`). `paperpc config show` lê o estado atual.
- A escrita usa um ficheiro temporário e só substitui o destino depois de a validação e a escrita temporária terminarem sem erro. Se a nova configuração for inválida, o ficheiro ativo não é alterado.
- `PAPERPC_CONFIG_PATH` permite escolher o ficheiro de estado; por omissão usa `%APPDATA%\PaperPC\active.conf`, com fallback para a pasta temporária.
- Não há efeito no sistema: a "aplicação" significa tornar a configuração ativa no estado do PaperPC. Tema, wallpaper e UI continuam por implementar.

Alternativas consideradas:

- JSON com `serde`: legível e extensível, mas acrescenta dependências sem necessidade nesta fatia; o formato textual é suficiente e interno.
- Guardar o código Lua original: obrigaria a reexecutar scripts ao ler o estado; pior para segurança e diagnóstico.
- Estado apenas em memória: perderia a configuração ao fechar a aplicação e não permitiria recuperação.

## Consequências e limitações

- A substituição não é atómica ao nível do sistema de ficheiros: o destino é removido antes do `rename`. Se o processo for interrompido nessa janela, o estado ativo pode ficar ausente. Uma futura fatia pode usar `MoveFileExW` com `MOVEFILE_REPLACE_EXISTING`.
- O formato do ficheiro de estado é interno, sem promessa de compatibilidade; mudanças de schema exigirão migração explícita.
- Não existe watcher, hot reload, concorrência entre applies nem assinatura do estado. A aplicação é um comando explícito.
- A gravação ocorre dentro do Job Object, pelo que continua sujeita aos limites de tempo e memória.
