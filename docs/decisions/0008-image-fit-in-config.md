# ADR 0008: ajuste de imagem na configuração

- Estado: aceite; a escolha é opcional e retrocompatível.
- Data: 2026-12-16.

## Contexto

O ADR 0007 implementou `Cover` e `Contain` na janela, mas o modo estava fixo no código. A janela de pré-visualização precisa de ler a configuração ativa sem obrigar todos os ficheiros antigos a mudar.

## Decisão

- `image.fit` é um campo opcional da configuração Lua, com valores `cover` e `contain`.
- O valor por omissão é `cover`; `schema_version` mantém-se em `1` porque a adição é opcional e não altera o significado dos ficheiros válidos anteriores.
- `Config` passa a incluir `ImageConfig { fit }`; a validação rejeita valores inválidos e tipos incorretos com mensagem específica.
- O estado ativo passa a guardar `image.fit=...`. Estados antigos sem essa linha continuam a ser lidos com `cover`.
- `paperpc config show` apresenta `image.fit`, e `image preview` usa o modo ativo para desenhar.

Alternativas consideradas:

- Bump para `schema_version = 2`: quebraria configurações existentes sem benefício, pois o campo é opcional.
- Modo fixo no código: não permitiria testar a ligação entre configuração e desenho.
- Campo obrigatório: obrigaria a atualizar todos os exemplos e ficheiros válidos antigos.

## Consequências

- Configurações sem `image` ou sem `image.fit` continuam válidas e mantêm o comportamento anterior.
- A janela recebe o modo através de `run_with_fit`; `Window::run` mantém `Cover` como omissão.
- Ainda não existe UI para escolher o modo; a escolha é feita no ficheiro Lua.
