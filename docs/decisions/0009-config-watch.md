# ADR 0009: hot reload com watcher

- Estado: aceite na branch `personalizacao`; rollback de efeitos no sistema e concorrência entre processos continuam por implementar.
- Data: 2026-12-16.

## Contexto

`paperpc config apply` é explícito. O ciclo de configuração prevê observar alterações e reaplicar sem substituir a última configuração válida por uma inválida.

## Decisão

- `paperpc-config::watch` expõe `Fingerprint` (data de modificação e tamanho) e `Debounce`, uma máquina pura que só aceita uma versão depois de a ver estabilizada duas vezes.
- `paperpc config watch <ficheiro.lua>` aplica a configuração inicial, consulta o ficheiro a cada 200 ms e, quando uma versão estabilizada difere da última observada, volta a validar e aplicar.
- Cada reaplicação usa o mesmo worker isolado de `config apply`; a validação nunca corre no processo observador.
- Uma versão inválida é registada como observada para não repetir o erro indefinidamente; o estado ativo mantém a última configuração válida.
- `PAPERPC_WATCH_SECONDS` define a duração da observação (por omissão, 30 s), para tornar o comando testável sem depender de sinais de terminal.

Alternativas consideradas:

- `ReadDirectoryChangesW`: eventos em tempo real, mas mais código e gestão de buffers; o polling cobre a fatia atual.
- Validar no processo observador: eliminaria a criação de processos, mas perderia os limites duros do Job Object.
- Aplicar ao primeiro sinal de alteração: arriscaria ler um ficheiro escrito a meio; o debounce evita isso.

## Consequências

- Dentro de um observador, as aplicações são sequenciais. Dois processos `config watch` em simultâneo podem aplicar versões diferentes; a serialização entre processos fica para uma fatia futura.
- A "versão observada" independe do sucesso da aplicação: uma versão inválida não dispara repetições, mas uma nova alteração volta a disparar.
- Ainda não há efeitos no sistema aplicados pela configuração, portanto não existe rollback de efeitos para testar.
- O comando termina por duração, não por Ctrl+C; sinais e ciclo de vida de serviço ficam para decisão futura.
