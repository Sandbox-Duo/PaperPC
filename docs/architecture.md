# Arquitetura inicial

## Regra principal

Manter o início pequeno. Separar módulos quando houver uma fronteira funcional ou de segurança real; não criar um crate vazio para cada funcionalidade planeada.

```text
apps/
  paperpc/                 CLI, primeira UI e arranque; sem lógica de domínio
crates/
  paperpc-core/            tipos e regras independentes do sistema operativo
  paperpc-platform-windows/ APIs Windows, Job Objects e processos geridos; sem lógica de domínio
  paperpc-config/            leitura e validação de configuração Lua; sem aplicar nem reload
  paperpc-renderer/          superfície, ciclo de frames, UV e medições; sem backend nativo
  paperpc-renderer-gpu/      backend wgpu, apresentação em HWND, shader WGSL e 20 efeitos próprios
  paperpc-plugin-api/        (futuro) contratos declarativos e capacidades
docs/
  decisions/                decisões que alterem contratos ou dependências
```

Os componentes marcados como futuro são destinos possíveis, não trabalho aprovado. A implementação atual contém `apps/paperpc`, `crates/paperpc-core`, `crates/paperpc-config` (validação), `crates/paperpc-renderer` (ciclo observável), `crates/paperpc-renderer-gpu` (backend `wgpu` e WGSL), `crates/paperpc-platform-windows` (isolamento de processos, janela GDI, auto-arranque no registo, Media Foundation/MP4 e MediaPlayer WinRT para áudio de vídeo) e `crates/notchtiva-embedded` (host Tauri/WebView2 embutido partilhado por Notchtiva e WindowsNoBarHelper).

## Direção das dependências

```text
apps/paperpc -> paperpc-config -> mlua (Lua 5.4 vendored)
             |               \
             |                -> paperpc-platform-windows -> windows-sys
             +-> paperpc-platform-windows -> windows-sys
             |
             +-> paperpc-core
                  ^        ^
                 |        |
       platform / config / renderer (futuros adaptadores)
```

- O core não importa APIs Windows, UI, renderizadores, rede ou runtimes de plugins.
- O host Tauri/WebView2 está em `crates/notchtiva-embedded` e é embutido no processo PaperPC numa thread própria (`any_thread` + `run_return`); uma única inicialização hospeda as janelas `main` (Notchtiva) e `nobar` (WindowsNoBarHelper) (ADRs 0022/0023). Não há `notchtiva.exe` separado nem um segundo runtime WebView2 por widget.
- O frontend React/JavaScript do Notchtiva e do WindowsNoBarHelper corre no WebView2 desse host Tauri; o PaperPC não incorpora nem adiciona outro runtime JavaScript.
- A UI desktop usa `eframe`/`egui` com backend `glow`; `tray-icon` mantém a aplicação na bandeja quando a janela é fechada (se System Tray estiver ativo). Auto Run usa apenas `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; Start Minimized acrescenta `--minimized`. O build release usa subsistema GUI sem consola.
- O estilo é liquid-inspired (camadas, cantos arredondados e paleta escura); LiquidRust, `wgpu`, transparência e blur nativos ainda não estão integrados.
- Adaptadores convertem eventos do sistema em tipos do core; não expõem handles nativos para toda a aplicação.
- Preferir mensagens/eventos explícitos em vez de estado global partilhado.
- Introduzir IPC apenas quando processos separados forem necessários para isolamento, ciclo de vida ou privilégios.
- Não introduzir daemon, WebView2, Tokio ou Wasmtime até um protótipo provar a necessidade. A UI usa eframe/egui; `wgpu` 26.0.1 foi adotado no ADR 0012 sem alterar o MSRV do workspace. Lua está limitada a `paperpc-config`; ver ADR 0002.

## Ciclo de configuração proposto

1. Ler para um modelo temporário.
2. Validar sintaxe, versão e valores permitidos em `paperpc-config`, dentro do Job Object.
3. Preparar recursos sem alterar a configuração ativa.
4. Aplicar como operação substituível e serializada; se falhar, manter a última versão válida e reportar o erro (estado ativo, ADR 0004; substituição atómica e lock, ADR 0010).
5. Observar alterações e reaplicar apenas versões estáveis (implementado em `config watch`, ADR 0009). A serialização entre processos está implementada (ADR 0010); falta o rollback de efeitos no sistema, que ainda não existem.

A validação Lua usa bibliotecas mínimas, APIs removidas e limites de instruções/memória na VM (ADR 0002), e corre dentro de um Job Object com timeout de parede, limite de memória e no máximo um processo (ADR 0003). O Job não nega ficheiros/rede. O estado ativo, o hot reload (ADR 0009) e a serialização de aplicações (ADR 0010) estão implementados; efeitos no sistema, rollback de efeitos e plugins continuam fora de âmbito.

## Segurança e plataforma

- Usar APIs suportadas/documentadas do Windows e permissões mínimas.
- Funcionalidade privilegiada tem de ser opt-in, explicada e separada da operação normal.
- Nunca carregar plugins nativos não confiáveis dentro do processo principal.
- Notchtiva e WindowsNoBarHelper correm embutidos no processo PaperPC apenas após opt-in explícito (ADRs 0022/0023); o WebView2 mantém processos filhos de browser próprios, mas não há isolamento de processo nem sandbox de ficheiros/rede. O WindowsNoBarHelper usa apenas APIs Shell documentadas sobre ficheiros e janelas próprias (lixeira, lançadores, captura) e nunca hooks em processos alheios.
- Manifestos declaram capacidades; negar por omissão e permitir revogação. A sandbox efetiva tem de ser demonstrada, não inferida do formato do manifesto.
- Web wallpapers executam conteúdo ativo: não ativar acesso a ficheiros, rede local, clipboard ou sistema sem desenho explícito de permissões.
- Falhas de renderizador/plugin devem ser limitadas ao componente e deixar uma forma de recuperação.
- Suspensão de wallpaper, mute e qualidade reduzida são estados independentes; não sobrescrever preferências persistentes do utilizador ao suspender. A decisão pura está em `paperpc-core::visibility`; a recolha de factos Windows (oculto, fullscreen por monitor e energia) está em `paperpc-platform-windows::window`.

## Rendering/performance

Começar por imagem estática e lifecycle observável antes de vídeo, web, shaders ou efeitos de vidro. Existe um protótipo GDI para pré-visualização (ADRs 0005–0007). `paperpc-renderer` fornece um ciclo de frames com `Active`/`Reduced`/`Paused` e métricas (ADR 0011); `paperpc render bench` mede-o sem janela. O backend GPU (ADR 0012) apresenta BMP com WGSL e ajuste UV. `paperpc render wallpaper <ficheiro.bmp> [--contain]` mantém um overlay não ativável por monitor até Ctrl+C (ADR 0018), com DPI awareness per-monitor, dimensões obtidas do monitor e do cliente da janela e a mesma política de visibilidade; `--duration` limita o tempo para smoke tests. O overlay pode cobrir ícones, não altera o wallpaper persistente do Windows e não usa WorkerW/Progman. O ciclo actual repinta em estado ativo; mudanças de resolução (sinal `WM_DISPLAYCHANGE`/`WM_SIZE`) reconfiguram janela e textura do monitor. O PaperPC nunca altera a resolução do ecrã: adapta a textura à resolução activa com redimensionamento por área (redução) e bicúbico Mitchell-Netravali (ampliação), e usa `uv::contain` no modo `Contain` (ADR 0019). Medição e otimização de 4K e hot-plug completo continuam por validar.

## Decisões ainda abertas

- Primeiro runtime de widget, começando por dados locais e mantendo capacidades negadas por omissão.
- Ligar as opções Lua declarativas a ciclos de vida e rendering sem executar código Lua arbitrário como widget.
- Concessão de capacidades e APIs Windows necessárias aos widgets de sistema, multimédia e rede.
- Modelo de processos/permissões, instalação e atualização.
- Alcance realista e suportado da personalização da taskbar.

Registar decisões duradouras em `docs/decisions/` com contexto, decisão, alternativas e consequências.
