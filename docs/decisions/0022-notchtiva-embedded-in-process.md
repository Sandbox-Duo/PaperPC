# ADR 0022: Notchtiva embutido no processo PaperPC

- Estado: aceite por pedido explícito do responsável do projecto; substitui o ADR 0020.
- Data: 2026-12-16.
- Relação: revê o ADR 0020 (processo gerido) e mantém o plugin desactivado por omissão; o ADR 0023 alarga o mesmo host Tauri/WebView2 a WindowsNoBarHelper e às opções Lua/áudio-para-texto.

## Contexto

O ADR 0020 optou por executar Notchtiva como `notchtiva.exe` separado gerido por Job Object. O responsável do projecto rejeitou manter plugins em `.exe` e pediu explicitamente a opção de integrar o código directamente para o Notchtiva correr dentro da ferramenta PaperPC. O ADR 0020 registava autorização escrita para integração do projecto fornecido.

## Decisão

- Copiar o backend Tauri/Rust, configuração, ícones, capabilities e frontend já compilado (`dist/`) do Notchtiva 0.5.2 para o crate workspace `crates/notchtiva-embedded`; o crate é compilado e ligado ao binário `paperpc`. O `notchtiva.exe` deixa de ser usado pelo plugin e o script de instalação do executável é removido.
- O Notchtiva continua desactivado por omissão. Ao activar/iniciar o plugin, `start_embedded()` cria o `tauri::App` com `any_thread()` e corre `app.run_return()` numa thread própria (`notchtiva-embedded`), com janela WebView2, bandeja e atalhos próprios do Notchtiva. O processo PaperPC e o event loop egui continuam no thread principal.
- A instância adquire o evento `Local\NotchtivaWakeIslandEvent`; se já existir uma instância standalone ou outra instância, o estado é `ExternalInstance`/`INSTÂNCIA EXTERNA` e o arranque é recusado. O handle é fechado em `stop()`/`Drop`.
- `tauri.conf.json` do crate embutido não define `devUrl`/`beforeDevCommand`: mesmo em builds `debug`, o Tauri carrega os assets de `frontendDist: "dist"` embutidos no binário em vez de tentar `http://127.0.0.1:1420`. Um teste verifica esta configuração para evitar a página de erro "127.0.0.1 recusou-se a ligar".
- `set_overlay_click_through` remove `WS_EX_NOACTIVATE` quando o cursor está sobre a superfície interactiva e volta a adicioná-lo em click-through; sem isso a janela WebView2 nunca podia receber foco de teclado e os inputs do Notchtiva rejeitavam caracteres.
- `Parar`/`Desactivar`/`Sair` usam `EmbeddedNotchtiva::stop()`: coloca a flag de paragem, pede `AppHandle::exit(0)` apenas se a thread ainda estiver viva, junta a thread e fecha o evento single-instance. Os loops de media/estatísticas, cursor e clipboard verificam a flag.
- A thread de wake-listener do single-instance foi omitida no modo embutido. O WebView2 continua a criar processos filhos de browser (`msedgewebview2.exe`), apesar de não existir `notchtiva.exe` separado.
- A licença Source-Available do Notchtiva e a autorização registada no ADR 0020 permanecem aplicáveis; `crates/notchtiva-embedded/SOURCE-NOTICE.md` documenta origem, versão e adaptações. O ficheiro LICENSE não estava presente na cópia local no momento da integração.

## Alternativas consideradas

- Manter processo gerido (ADR 0020): rejeitado pelo responsável do projecto.
- Portar Notchtiva para Rust/egui nativo: adiado; substituiria a UI e o modelo do projecto.
- Continuar com `.exe` externo e reforçar sandbox: preterido neste pedido.

## Consequências e limites

- Não há isolamento de processo entre Notchtiva e PaperPC: um panic/bug no plugin ou no WebView pode afectar o host; o WebView2 mantém os seus processos de browser.
- O arranque/paragem embutido é suportado em sequência (evento single-instance libertado); se o Notchtiva sair sozinho pelo seu menu Quit, o host detecta a thread terminada e o estado passa a `Exited`.
- O `managed_process`/Job Object continua disponível para outros processos geridos, mas já não é usado pelo Notchtiva.
- A validação manual da janela WebView2 embutida e do ciclo activar/parar/sair continua necessária; os testes unitários normais não abrem a UI.
