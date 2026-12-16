# ADR 0003: validar configuração num processo isolado

- Estado: aceite; rever antes de dar permissões a plugins ou de aplicar configurações.
- Data: 2026-12-15.

## Contexto

O ADR 0002 reduziu as APIs Lua e impôs limites cooperativos na VM, mas não dá timeout de parede, não interrompe funções nativas e não limita processos descendentes. Para confiar na validação de ficheiros de terceiros é necessário um limite externo ao interpretador.

## Decisão

- Introduzir `crates/paperpc-platform-windows` com `windows-sys` 0.101.0 (funcionalidades `Win32_Foundation`, `Win32_Security`, `Win32_System_JobObjects`, `Win32_System_Threading`). A dependência é necessária para chamar a API de Job Objects do Windows.
- `paperpc config validate <ficheiro.lua>` passa a validar num processo filho da própria aplicação, usando o comando interno oculto `__validate-worker`. A validação em-processo ficou apenas dentro do worker.
- Criar um Job com `JOB_OBJECT_LIMIT_ACTIVE_PROCESS = 1`, `JOB_OBJECT_LIMIT_JOB_MEMORY = 256 MiB` e `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
- Terminar o Job após 5 segundos de tempo de parede, através de um watchdog que chama `TerminateJobObject`. O limite é verificado por teste com um processo que não termina.
- Capturar `stdout` e `stderr` num ficheiro temporário em vez de um pipe, para que matar o processo não deixe a leitura bloqueada. A saída é convertida com `from_utf8_lossy`.
- Criar o processo com `CREATE_NO_WINDOW`.

Alternativas consideradas:

- Apenas watchdog com `Child::kill()`: não impede processos descendentes nem aplica limite de memória; insuficiente.
- AppContainer do Windows: daria contenção de ficheiros/rede, mas exige declaração de capacidades e muito mais superfície; não justificada para validar um ficheiro.
- Serviço com conta dedicada: exigiria instalação e privilégios, contrariando o princípio de funcionar sem admin.

## Consequências e limitações

- Existe uma janela curta entre `spawn` e `AssignProcessToJobObject` na qual o processo ainda não está no Job. O worker é código próprio e não inicia outros processos, pelo que o risco é limitado; uma futura implementação pode usar `CREATE_SUSPENDED` para a eliminar.
- O Job Object limita tempo, memória e número de processos, mas **não** nega acesso a ficheiros ou rede. A contenção de APIs continua a depender da remoção de globais Lua do ADR 0002.
- A crate é específica do Windows; o resto do workspace permanece independente da plataforma.
- A aplicação de configurações, hot reload e rollback continuam por implementar.
