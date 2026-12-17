# Instruções para agentes

- Responder em português de Portugal; nomes de código em inglês.
- Ler `paperpc_state.yaml` e este resumo em `PaperPC.md`; abrir só o documento de domínio e os ficheiros necessários à tarefa.
- Fazer uma fatia vertical pequena; procurar implementação existente e preservar alterações alheias.
- A injeção de DLL/hooking é feita apenas pelo motor nativo da própria PaperPC, opt-in (modifications_acknowledged + modifications_enabled), sem elevação silenciosa nem alterações destrutivas; nunca integrar/abrir ferramentas externas como o Windhawk.
- Não criar configurações completas por omissão: widgets/plugins ficam vazios até serem explicitamente ativados.
- Evitar subsistemas/dependências sem requisito verificável; validar a alteração e actualizar apenas documentação directamente afectada.
- Actualizar `paperpc_state.yaml` com resultado, testes, limitações e próximo passo.
- Regra obrigatória em todas as tarefas: no fim, fazer sempre `git add` dos ficheiros alterados, `git commit` e `git push origin <branch-de-trabalho>`; nunca terminar uma tarefa com alterações da tarefa por commitar ou por enviar. Confirmar com `git status` e `git log origin/<branch> -1` antes de responder (sem fazer commit de alterações alheias pré-existentes).
