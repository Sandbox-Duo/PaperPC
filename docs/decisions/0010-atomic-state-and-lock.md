# ADR 0010: substituição atómica e serialização do estado ativo

- Estado: aceite na branch `personalizacao`.
- Data: 2026-12-16.

## Contexto

O ADR 0004 substituía o estado ativo com `remove_file` + `rename`, deixando uma janela em que o ficheiro pode desaparecer. Dois processos `config watch` ou `config apply` podiam escrever o estado ao mesmo tempo e deixar um snapshot incompleto. O ADR 0009 deixou explicitamente a serialização entre processos como pendente.

## Decisão

- `paperpc-platform-windows::file_lock` expõe:
  - `lock_file`: lock exclusivo de um ficheiro auxiliar com `LockFileEx` em modo não bloqueante, com espera limitada a 2 segundos e erro explícito se não o obtiver;
  - `replace_file`: substituição com `MoveFileExW` e `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`.
- `ConfigStore::apply` adquire o lock ao lado do estado ativo (`<estado>.lock`), escreve o temporário e substitui com `replace_file`. O lock é libertado no `Drop`, mesmo em erro.
- O temporário continua a ser escrito antes de tocar no estado ativo, por isso uma falha de escrita não altera a última configuração válida.

Alternativas consideradas:

- Mutex em memória: não protege contra processos diferentes; o `config watch` e o `config apply` correm em processos separados.
- `CreateFile` com `FILE_SHARE_NONE` sobre o estado ativo: impediria leitores legítimos de o ler enquanto se escreve; um lock auxiliar é menos intrusivo.
- Pipe nomeado ou serviço: demasiada infraestrutura para uma fatia pequena.

## Consequências e limitações

- Um processo que fique com o lock preso pendura os outros durante, no máximo, 2 segundos e depois recebe um erro claro; não há recuperação automática.
- `ConfigStore` passa a depender de `paperpc-platform-windows`, o que é intencional: a substituição atómica e o lock são específicos do Windows.
- Um leitor pode ler o estado no instante entre a validação e a escrita, mas nunca vê um ficheiro meio escrito, porque a substituição é atómica.
- O rollback de efeitos no sistema continua por fazer: ainda não existem efeitos aplicados.
