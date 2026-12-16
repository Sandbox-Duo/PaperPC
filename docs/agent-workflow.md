# Fluxo de trabalho económico em contexto

## Preparação

1. Ler `paperpc_state.yaml` e a secção relevante de `PaperPC.md`.
2. Abrir **um** documento de domínio conforme a tarefa; não ler o backlog todo para alterar CLI.
3. Inspecionar apenas símbolos/ficheiros diretamente relacionados e os testes próximos.
4. Se faltar uma decisão de produto com impacto grande, parar e pedir escolha; não abrir investigação ilimitada.

## Execução

- Escolher uma única fatia vertical com resultado observável.
- Definir entrada, saída, falha, permissões e critério de aceitação antes da alteração.
- Reutilizar dependências e padrões existentes. Sem nova crate/dependência por antecipação.
- Não fazer auditoria ampla de referências; usar `docs/references.md` e reabrir fontes apenas para uma decisão concreta.
- Testar a alteração e o comportamento preservado; não correr suites maiores sem motivo.

## Fecho de cada turno

Atualizar `paperpc_state.yaml` com resumo, ficheiros alterados, testes, limitações e um único próximo passo. Atualizar documentação apenas quando a decisão/comportamento mudou. Não colar listas de backlog em prompts nem repetir conteúdo já existente nos docs.

## Prompt curto reutilizável

```text
Implementa apenas: <resultado observável>.
Contexto: PaperPC.md + <um documento de domínio>.
Restrições: respeita AGENTS.md; não expandas o âmbito nem adiciones dependências sem necessidade.
Aceitação: <comportamento verificável e teste>.
No fim: corre a validação específica e atualiza paperpc_state.yaml.
```
