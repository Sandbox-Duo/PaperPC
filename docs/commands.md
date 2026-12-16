# Comandos CLI e configuração

Referência rápida do que existe hoje no branch `personalizacao`. Qualquer adição deve atualizar este documento e os testes de parser.

## Comandos

```text
paperpc --help
paperpc --version

paperpc config validate <ficheiro.lua>
paperpc config apply <ficheiro.lua>
paperpc config show
paperpc config watch <ficheiro.lua>
paperpc config doctor [ficheiro.lua]

paperpc image preview <ficheiro.bmp>
```

| Comando | Efeito | Código de saída |
|---|---|---|
| `config validate` | Valida num worker isolado; não grava nada | `0` válida, `1` inválida |
| `config apply` | Valida num worker isolado e substitui o estado ativo se válida | `0` aplicada, `1` rejeitada |
| `config show` | Lê o estado ativo | `0`, ou `1` se o estado estiver corrompido |
| `config watch` | Aplica e observa alterações; termina após a duração | `0`, ou `1` se o ficheiro inicial faltar |
| `config doctor` | Compara estado ativo e fonte opcional | `0` saudável, `1` com erros |
| `image preview` | Abre uma janela GDI 640×360 durante 2 s | `0`, ou `1` em falha |

Nota: `config watch` e `config apply` passam pelo worker isolado (`__validate-worker`/`__apply-worker`), que não aparece em `--help`.

## Variáveis de ambiente

| Variável | Por omissão | Uso |
|---|---|---|
| `PAPERPC_CONFIG_PATH` | `%APPDATA%\PaperPC\active.conf` (fallback: pasta temporária) | Ficheiro de estado ativo |
| `PAPERPC_WATCH_SECONDS` | `30` | Duração de `config watch` |

## Schema Lua (`schema_version = 1`)

```lua
return {
    schema_version = 1,       -- obrigatório, inteiro, apenas 1
    theme = {
        mode = "system",      -- obrigatório: system | light | dark
    },
    image = {                 -- opcional
        fit = "cover",        -- opcional: cover (omissão) | contain
    },
}
```

Regras:

- A configuração deve devolver uma tabela.
- `io`, `os`, `package`, `debug`, `require`, `load`, `loadfile`, `dofile`, `print`, `warn`, `pcall`, `xpcall` e `coroutine` estão ausentes.
- Apenas as bibliotecas `table` e `string` são carregadas.
- Limites: 1 000 000 instruções na VM, 4 MiB de heap Lua, ficheiro até 1 MiB, 5 s de tempo de parede, 256 MiB de Job e um único processo.
- Exemplos validados por teste: `examples/minimal.lua`, `examples/dark-contain.lua`.

## Formato do estado ativo

Ficheiro de texto com chaves:

```text
schema_version=1
theme.mode=dark
image.fit=cover
```

`image.fit` é opcional ao ler estados antigos (omite-se e assume `cover`). O formato é interno e sem promessa de compatibilidade entre versões.
