# ADR 0020: Notchtiva como plugin de processo gerido

- Estado: substituído pelo ADR 0022 (Notchtiva embutido no processo PaperPC).
- Data: 2026-12-16.

## Contexto

O utilizador pediu para usar o projecto Notchtiva como plugin/widget do PaperPC e confirmou que tem autorização escrita para integração. Notchtiva combina frontend React/JavaScript com Tauri 2 e APIs nativas Windows; o PaperPC usa egui e não tem runtime JavaScript. Embutir o frontend exigiria uma nova stack WebView e uma ponte de capacidades; executar o bundle JS directamente não suportaria as APIs Tauri.

## Decisão

- Manter Notchtiva como aplicação Tauri independente e gerida pelo PaperPC, sem o carregar dentro do processo Rust.
- O WebView2 da aplicação Tauri continua a executar o frontend React/JavaScript; não se adiciona motor JS ao PaperPC nem se porta o frontend.
- O executável local é `%APPDATA%\PaperPC\plugins\notchtiva\notchtiva.exe`, substituível por `PAPERPC_NOTCHTIVA_EXE`. O PaperPC não descarrega nem instala a aplicação por omissão.
- O plugin começa desactivado. A sua activação na UI inicia o processo; a desactivação termina o processo e descendentes. Se estiver activo ao abrir a UI, o host tenta iniciá-lo. Fechar a janela para a bandeja preserva o processo; sair do PaperPC termina-o.
- Um Windows Job Object com `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` gere o ciclo de vida e permite os processos descendentes do WebView2. Não se aplicam limites de um único processo ou memória ao plugin.
- A activação é consentimento para o conjunto de funcionalidades documentado: o executável usa as permissões normais do utilizador. O Job Object não bloqueia ficheiros ou rede; a UI e a documentação declaram explicitamente esta limitação.
- A source e os assets do Notchtiva permanecem fora deste repositório; a instalação local é feita a partir do projecto fornecido pelo utilizador, mantendo a licença junto da source.
- A instalação local usa `scripts/install-notchtiva-local.ps1 -Source <pasta-do-projeto>`. O script exige a source local (verifica `src-tauri/tauri.conf.json` e `LICENSE`), copia apenas `src-tauri\target\release\notchtiva.exe` e `LICENSE` para `%APPDATA%\PaperPC\plugins\notchtiva`, recusa substituir um `notchtiva` em execução e não arranca nem descarrega nada. `-Build` corre apenas `npm run tauri build -- --no-bundle` na source local; não guarda binários no repositório.
- A página Plugins mostra o caminho esperado, a alternativa `PAPERPC_NOTCHTIVA_EXE`, o comando do script, o requisito WebView2 e o aviso single-instance. O estado `Exited` (código de saída) permanece visível até reiniciar ou parar, em vez de desaparecer no frame seguinte. Sair do PaperPC termina o Notchtiva explicitamente antes de fechar o host. Quando o plugin está activo, o botão `Parar` termina o processo mantendo a declaração activa; o botão `Desactivar e parar` termina e desactiva.
- Antes de arrancar o processo, o host verifica de forma best-effort se o evento single-instance do Notchtiva já existe (`OpenEventW` sem o sinalizar). Se existir uma instância externa, o estado é `ExternalInstance`/`INSTÂNCIA EXTERNA`, a UI explica o conflito e desactiva os botões de arranque sem terminar nem acordar a instância do utilizador. A verificação pós-arranque de 250 ms mantém-se como fallback caso o evento mude de nome ou ocorra uma corrida.

## Factos de integração verificados na source local

- Produto Tauri `Notchtiva` 0.5.2 (`app.notchtiva.island`), executável `notchtiva.exe`; não usa argumentos de linha de comandos.
- O instalador oficial NSIS é por utilizador (`%LOCALAPPDATA%\Notchtiva`), mas o PaperPC usa o caminho próprio do plugin ou `PAPERPC_NOTCHTIVA_EXE`; não faz descoberta automática do instalador oficial.
- Single-instance por evento nomeado `Local\NotchtivaWakeIslandEvent`: uma segunda instância acorda a primeira e termina.
- Os dados da aplicação são criados pelo próprio Notchtiva via `app_data_dir` do Tauri; não é necessário copiar assets ou configuração.
- Licença `Notchtiva Source-Available License` (não open source): permite uso pessoal não comercial, mas proíbe copiar/redistribuir código ou assets. Por isso não se copia source, assets, marca nem binários para o repositório.
- O executável instalado em `%APPDATA%\PaperPC\plugins\notchtiva\notchtiva.exe` e a `LICENSE` ao lado coincidem com a build release local (0.5.2). Existem testes de integração ignorados por omissão (`starts_and_stops_the_installed_notchtiva` e `detects_an_external_instance_without_terminating_it`) para validar o arranque/paragem real e o conflito single-instance sem afectar o `cargo test` normal.

## Limites

- Uma instância standalone já aberta continua fora do controlo do PaperPC e não é terminada pelo host; a detecção prévia evita acordá-la e a UI pede para a fechar antes de activar a instância gerida. Se o evento single-instance mudar de nome numa versão futura do Notchtiva, a detecção prévia falha em silêncio e o fallback pós-arranque continua a reportar a saída.
- Não há sandbox de ficheiros/rede nem concessão granular de capacidades; não activar o plugin sem consentimento explícito.
- Os restantes plugins e os widgets do catálogo continuam sem runtime.

## Alternativas consideradas

- Incorporar React num WebView do PaperPC: requer uma nova stack de janelas e uma ponte nativa para cada capacidade.
- Executar JavaScript num motor embutido: não fornece as APIs Tauri usadas pelo projecto e implicaria reescrever a integração nativa.
- Portar Notchtiva para egui: substitui a tecnologia e o ciclo de vida do projecto em vez de o suportar como plugin.
