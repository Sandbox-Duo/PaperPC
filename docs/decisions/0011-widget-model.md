# ADR 0011: modelo declarativo de widgets

- Estado: aceite na branch `personalizacao`; UI e rendering de widgets ficam para a branch de rendering.
- Data: 2026-12-16.

## Contexto

O backlog começa pelos widgets depois da imagem estática. Ainda não há UI nem superfície de overlay, mas o domínio precisa de regras estáveis antes de qualquer rendering: identidade, capacidades, concessão de permissões, contenção de falhas e pausa por visibilidade.

## Decisão

Criar `paperpc-core::widget` com regras puras:

- `WidgetId`: minúsculas, dígitos e `-`, até 64 caracteres.
- `Capability`: `clock`, `files`, `network`, `media`, `system-info`, `clipboard`; negadas por omissão.
- `Permissions`: conjunto de capacidades concedidas explicitamente.
- `WidgetManifest`: id, nome, versão e capacidades pedidas; validação sem código executável.
- `activate(ActivationRequest)`: só ativa se todas as capacidades pedidas foram concedidas; caso contrário devolve `WidgetError` com o nome da capacidade em falta.
- `WidgetState::{Inactive, Active, Failed(String)}`.
- `contain_failure`: uma falha converte o widget em `Failed` sem pânico nem propagação.
- `should_draw`: só desenha se o widget estiver `Active` e `Visibility` permitir (reutiliza `paperpc_core::visibility`).

## Limites

- Isto é uma regra declarativa; **não** demonstra isolamento em runtime. A concessão de capacidades não impede um widget de aceder a nada enquanto o código do widget não estiver isolado num processo ou em sandbox.
- Não existe carregador de widgets, UI, posições, estado persistente nem rendering.
- `WidgetManifest` não inclui ainda `config_schema`, `lifecycle` nem `events`; entram quando houver um primeiro widget real.
- A integração com o schema Lua e com a branch `wallpapers-gpu-system`/`windows-gpu-system` fica para um PR conjunto.

## Alternativas consideradas

- Começar por UI/widget visual: exigiria rendering e não pode ser validado neste branch sem colidir com o colega.
- Manifesto completo desde já: excesso de campos sem caso real a usá-los.
- Permitir capacidades implícitas: contrariaria o princípio de negar por omissão.
