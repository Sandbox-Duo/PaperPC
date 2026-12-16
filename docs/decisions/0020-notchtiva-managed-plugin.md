# ADR 0020: Notchtiva como plugin de processo gerido

- Estado: aceite.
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

## Limites

- Uma instância standalone já aberta pode ser despertada pela protecção single-instance do Notchtiva; esse processo não fica sob controlo do PaperPC e deve ser fechado antes de activar a instância gerida.
- Não há sandbox de ficheiros/rede nem concessão granular de capacidades; não activar o plugin sem consentimento explícito.
- Os restantes plugins e os widgets do catálogo continuam sem runtime.

## Alternativas consideradas

- Incorporar React num WebView do PaperPC: requer uma nova stack de janelas e uma ponte nativa para cada capacidade.
- Executar JavaScript num motor embutido: não fornece as APIs Tauri usadas pelo projecto e implicaria reescrever a integração nativa.
- Portar Notchtiva para egui: substitui a tecnologia e o ciclo de vida do projecto em vez de o suportar como plugin.
