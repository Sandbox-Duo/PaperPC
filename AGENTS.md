# Instruções para agentes de código

- Responder em português de Portugal; manter nomes de código em inglês.
- Começar por `paperpc_state.yaml` e `PaperPC.md`; ler apenas o documento de domínio necessário.
- Antes de editar, inspecionar os ficheiros diretamente envolvidos e procurar implementação existente.
- Fazer uma fatia vertical pequena; não criar subsistemas ou dependências sem requisito verificável.
- Não implementar injection de DLL, hooks em processos alheios, elevação silenciosa ou alterações destrutivas.
- Preservar alterações preexistentes; não inicializar Git nem alterar remotes sem pedido explícito.
- Cada alteração concluída deve ser commitada e enviada para o GitHub (`git commit` + `git push`) no fim da fatia, automaticamente e sem pedir confirmação por cada alteração; se não existir repositório ou remote, inicializar Git e configurar o remote automaticamente com o URL do repositório fornecido pelo utilizador.
- Executar validações específicas e atualizar apenas documentação/estado diretamente afetados.
- No fim, registar alterações, testes, limitações e um próximo passo curto em `paperpc_state.yaml`.
- Não gerar uma configuração padrão com todos os widgets/plugins. Manter listas vazias por omissão e incluir apenas extensões explicitamente ativadas.
