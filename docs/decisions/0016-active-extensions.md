# ADR 0016: widgets e plugins ativos na configuração

- Estado: aceite; o runtime de widgets e a maioria dos plugins continuam por fazer. Notchtiva é gerido fora do processo principal (ADR 0020).
- Data: 2026-12-16.

## Contexto

O ADR 0015 criou o modelo declarativo de widgets. Faltava representar na configuração quais os widgets e plugins **ativos** e geri-los sem editar o Lua à mão. O pedido inclui "adicionar os plugins ativos, widgets ativos etc.".

## Decisão

- O schema Lua ganha dois campos opcionais, retrocompatíveis:
  - `widgets = { "clock", "weather" }`
  - `plugins = { "theme-engine" }`
  - cada um é uma sequência contínua de identificadores (sem chaves nomeadas, sem duplicados, máx. 256), com minúsculas, dígitos, `-` e `_` até 64 caracteres; a omissão significa lista vazia.
- O schema também aceita `widget_options = { clock = { ... } }`. As opções são primitivas tipadas, validadas por widget e opcionais; não são gerados defaults e podem ser guardadas sem activar o widget.
- O estado ativo passa a registrar linhas repetíveis `widget=<id>` e `plugin=<id>`; estados antigos sem essas linhas são lidos como listas vazias (retrocompatível).
- As opções explícitas são persistidas como `widget-option.<id>.<chave>=<valor>`; duplicados, tipos errados, valores fora do intervalo e acções ainda não suportadas são rejeitados.
- Os identificadores são consistentes entre Lua e o modelo core: minúsculas, dígitos, `-` e `_`, até 64 caracteres.
- `ConfigStore::enable` / `disable` (`ExtensionKind::{Widget, Plugin}`) atualizam o estado ativo de forma idempotente, passando pela mesma validação, lock e substituição atómica do `apply`. Sem estado ativo devolvem erro a pedir `config apply` primeiro.
- CLI: `paperpc config enable <widget|plugin> <id>`, `config disable <widget|plugin> <id>` e `config tree` (vista em árvore da configuração ativa).
- `config validate`/`config show`/`config doctor` mostram também as listas e opções explícitas.

## Limites

- A maioria das entradas **não carrega nem executa** widgets/plugins. A excepção é Notchtiva, que a UI pode iniciar como processo externo após opt-in (ADR 0020).
- A declaração de Notchtiva não concede permissões individualizadas nem constitui uma sandbox; o processo mantém os direitos normais do utilizador.
- Não há verificação de existência do widget/plugin (essa validação pertence ao registo/host, quando existir).
- O pedido de capacidades (`Capability`/`Permissions`) do ADR 0015 não está ainda ligado ao schema Lua; um plugin ativo não é uma concessão de permissões.
- Não há migração de schema; o campo opcional mantém `schema_version = 1`.

## Alternativas consideradas

- Guardar listas como string separada por vírgulas: frágil com ids e pior diagnóstico; linhas repetíveis são simples e validáveis.
- Tornar as listas obrigatórias: quebraria configurações existentes.
- Validar contra um catálogo fixo de widgets no core: prematuro sem host/UI; fica para o registo.
