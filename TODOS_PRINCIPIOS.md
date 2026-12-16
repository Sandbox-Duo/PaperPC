# PROJETO: PaperPC
## Objetivo
Criar um projeto open source no GitHub, escrito em Rust, que permita personalização completa e segura do Windows num único conjunto integrado, sem obrigar o utilizador a instalar dezenas de ferramentas diferentes. O PaperPC deve unir:
- gestão/renderização de wallpapers com GPU/CPU/shaders;
- interface overlay com estética líquida/moderna;
- widgets e plugins extensíveis;
- personalização da taskbar do Windows inspirada no modelo de mods do Windhawk;
- configuração por Lua com hot reload, inspirada no estilo Hyprland;
- desempenho, segurança, reversibilidade e facilidade de uso.

O projeto deve ser modular, documentado, testável e evoluível por ciclos curtos de desenvolvimento assistido por IA. Não implementar tudo de uma vez: em cada turno, entregar uma fatia vertical funcional, testes, documentação e o próximo prompt de continuação.

## Referências e inspirações
- Hyprland: https://wiki.hypr.land — estética, configuração por Lua, alta personalização, hot reload.
- WallpaperMachine: https://github.com/MMFoundation/WallpaperMachine — referência de renderização de wallpapers no estilo Wallpaper Engine para macOS.
- Sucrose: https://github.com/Taiizor/Sucrose — referência de renderização/interação de wallpapers.
- LiquidRust: https://github.com/al1h3n/liquid-rust — biblioteca Rust para interfaces com tema líquido.
- Windhawk — referência para personalização da taskbar por mods/plugins, mas com API própria do PaperPC; não prometer compatibilidade binária com mods Windhawk. Opcionalmente, permitir adaptação/importação assistida.

## Princípios obrigatórios
1. Tudo o que for design/aparência deve ser alterável pelo utilizador com facilidade: temas, cores, blur, transparência, animações, layout, fontes, ícones, posições, tamanhos e comportamentos.
2. Configuração principal em Lua, com hot reload e validação de schema. Deve existir modo seguro para reverter configurações inválidas.
3. Nada de DLL injection ou modificação destrutiva de ficheiros do Windows por padrão. Usar APIs oficiais quando possível; modificações avançadas devem ser opt-in, com backup e rollback.
4. Plugins/widgets devem ser isolados: falha de um plugin não deve derrubar o PaperPC. Preferir sandbox Lua/WASM e modelo de permissões.
5. O sistema deve funcionar sem admin por padrão. Funcionalidades que exijam privilégios devem pedir permissão explícita.
6. Compatibilidade com Wallpaper Engine deve ser tratada com cuidado legal: suportar assets do utilizador, formatos abertos/exportados e renderização própria; não distribuir conteúdo de terceiros nem prometer engenharia reversa de formatos proprietários sem base legal.
7. Performance: pausar renderização quando não visível, modo jogo/fullscreen, limite de FPS configurável, baixo uso em idle.
8. Acessibilidade: navegação por teclado, contraste, tamanhos escaláveis, respeito por “reduzir animações”.
9. Internacionalização: português e inglês desde o início; strings externalizadas.
10. Documentação viva: cada turno atualiza README, ADRs, docs de plugin/widget e estado do projeto.

## Arquitetura sugerida
- `paperpc-core`: daemon principal, ciclo de vida, config Lua, tema, eventos, IPC.
- `paperpc-overlay`: camada de renderização de widgets/UI com wgpu + LiquidRust/egui ou equivalente.
- `paperpc-wallpaper`: renderer de wallpapers com GPU/CPU/shaders; suporte a imagem, vídeo, web e cenas/shader; cache e pré-carregamento.
- `paperpc-plugin-host`: carregamento de plugins, manifests, permissões, sandbox, hot reload, isolamento de falhas.
- `paperpc-widgets`: widgets internos e API para widgets externos.
- `paperpc-taskbar`: mods de taskbar inspirados no Windhawk, com API própria, preview, rollback e perfis.
- `paperpc-cli`: CLI de instalação, diagnóstico, backup, restauro e empacotamento.
- `paperpc-ui`: painel de configuração visual.
- `paperpc-sdk`: SDK Rust/Lua para plugins e widgets.
- `paperpc-tests`: testes unitários, integração, snapshots visuais e testes de performance.

Tecnologias sugeridas: Rust stable, `windows` crate, `wgpu`, `tokio`, `serde`, `mlua`, `tracing`, `image`, `reqwest`, `notify`, `wasmtime` opcional, WebView2 opcional para wallpapers web. Evitar Electron como dependência principal.

## Sistema de plugins e widgets
Cada plugin/widget deve ter manifest com:
- `id`, `name`, `version`, `author`, `description`, `type` (widget/plugin/taskbar-mod/effect/wallpaper-source);
- `entry`, `permissions` (filesystem, rede, áudio, screenshot, clipboard, janelas, input, sistema);
- `config_schema`, `min_paperpc_version`, `hot_reload`, `sandbox`;
- `lifecycle`: install, enable, disable, unload, migrate;
- `events` suportados e `capabilities`.

Regras:
- Widgets só podem ser carregados/renderizados quando nenhuma janela estiver a tapar a área do widget e não houver app fullscreen exclusivo. Em fullscreen/jogo, pausar ou esconder.
- Deve existir “modo jogo”, “não perturbar” e lista de apps onde widgets são suspensos.
- Widgets devem ser declarativos quando possível, com estado persistente e recuperação de falhas.
- Plugins devem ter permissões explícitas; pedidos de permissão devem ser visíveis e revogáveis.
- Hot reload de Lua/plugins sem reiniciar o daemon; se falhar, manter última versão válida.

## Widgets mínimos (20+)
1. Music Player: usa serviços de áudio do Windows; mostra capa, título, artista, álbum, letra e controlos. Forma 1: compacta, fundo derivado do wallpaper ou da música, botões anterior/play-pausa/próximo. Forma 2: expandida para baixo com barra de progresso e letra/lyrics. Por padrão, hover em área não-botão abre forma 2; hover nos botões mantém forma 1; clique fixa/desfixa; animação suave; sem flicker.
2. Utility Background: abre por padrão à esquerda; ícone de lixo para arrastar ficheiros e enviar para a reciclagem ao soltar; ícone de clipboard para histórico; gestor de screenshots: PrintScreen copia a mais recente; segunda pressão abre/alterna histórico das 2 últimas sem duplicar nem criar condição de corrida.
3. Clock/World Clock: relógio local, múltiplos fusos, formatos configuráveis.
4. Calendar: eventos, integração ICS/CalDAV opcional, mini calendário.
5. Weather: condições atuais, previsão, localização manual/API configurável.
6. System Monitor: CPU, GPU, RAM, VRAM, disco, rede, temperatura quando disponível.
7. Battery/Power: bateria, perfis de energia, tempo restante.
8. Volume Mixer: volume por app, mute, dispositivos de saída.
9. Media Controls: controlo global de sessões multimédia.
10. Lyrics: letras sincronizadas com fallback.
11. Notifications Center: histórico, DND, agrupamento.
12. Clipboard History: histórico com pesquisa, fixar, limpar, privacidade.
13. Screenshot Manager: captura, histórico, copiar, abrir pasta.
14. Quick Notes: notas rápidas persistentes.
15. Todo/Tasks: tarefas locais, lembretes simples.
16. Pomodoro/Focus: temporizador, estatísticas, modo foco.
17. Launcher/Search: pesquisa de apps, ficheiros e comandos.
18. App Dock: ícones, pinned, indicadores de execução.
19. Workspace/Window Switcher: workspaces virtuais e alternador de janelas.
20. Network/Bluetooth: estado, redes, dispositivos.
21. RSS/News: feeds configuráveis.
22. Stocks/Crypto: opcional, com aviso de dados externos.
23. Disk Cleaner: limpeza segura com pré-visualização.
24. File Drop Zone: arrastar ficheiros para copiar/mover/abrir pasta.
25. Audio Visualizer: reage ao áudio do sistema, com FPS limitado.
26. Theme Switcher: alterna perfis de tema.
27. Backup/Restore Widget: exportar/importar configuração.
28. Keyboard Shortcuts Cheatsheet: atalhos do PaperPC.
29. Screen Time/Focus Stats: opcional, local.
30. Device/Peripheral Battery: rato/teclado/headset quando suportado.

## Plugins mínimos (20+)
1. Wallpaper Image Plugin: imagens estáticas, parallax, crop inteligente.
2. Wallpaper Video Plugin: vídeo em loop, pausa em fullscreen, controlo de FPS.
3. Wallpaper Web Plugin: HTML/CSS/JS via WebView2 opcional, com sandbox e permissões.
4. Wallpaper Shader Plugin: shaders WGSL/GLSL, uniforms, áudio-reativo opcional.
5. Wallpaper Scene Plugin: cenas 2D/2.5D com camadas, física simples e interação.
6. Wallpaper Engine Compatibility Plugin: importação de assets do utilizador e formatos suportados legalmente; documentar limitações.
7. Theme Engine Plugin: tokens de design, dark/light, acentos, sincronização.
8. Liquid Glass Effect Plugin: blur, refração, transparência, bordas líquidas via LiquidRust.
9. Acrylic/Mica/Blur Plugin: efeitos nativos e fallback.
10. Rounded Corners/Shadows Plugin: cantos, sombras, animações.
11. Taskbar Center/Left Plugin: alinhamento, ícones, labels, auto-hide.
12. Taskbar Transparency Plugin: transparência, blur, cor dinâmica.
13. Taskbar System Tray Plugin: bandeja, relógio, media, rede, volume.
14. Taskbar Workspace/Dock Plugin: workspaces, dock estilo macOS, indicadores.
15. Taskbar Start/Menu Plugin: menu alternativo configurável.
16. Window Rules/Automation Plugin: regras por app, posição, foco, transparência.
17. Hotkey/Gesture Plugin: atalhos globais e gestos.
18. Audio Visualizer Plugin: FFT, barras, ondas, reação ao sistema.
19. Screenshot/Clipboard Plugin: captura avançada, OCR opcional, histórico.
20. Backup/Sync Plugin: exportar/importar perfis, sync local opcional.
21. Plugin Marketplace Local: repositório de manifests, verificação de assinatura/hash.
22. Permission Manager Plugin: auditoria de permissões e revogação.
23. Performance Governor Plugin: modo jogo, FPS adaptativo, pausa em idle.
24. Accessibility Plugin: alto contraste, escala, redução de animações.
25. i18n/Locale Plugin: traduções e formatos regionais.
26. Developer Tools Plugin: inspector de widgets, logs, replay de eventos.
27. Crash Guard Plugin: isolamento, recuperação e relatório local.
28. Update/Rollback Plugin: atualizações e reversão.
29. Lua Config Plugin: editor, validação, hot reload e exemplos.
30. Windhawk-inspired Taskbar Mod Loader: API própria com preview/rollback; não prometer compatibilidade binária.

## Taskbar
Inspirar-se no Windhawk para máxima personalização da taskbar do Windows, mas com:
- API própria de mods, manifests e permissões;
- preview antes de aplicar, backup e rollback;
- perfis por app/ambiente;
- mods para alinhamento, transparência, blur, ícones, labels, relógio, media, sistema, workspaces, dock, menu iniciar e contexto;
- isolamento de falhas e modo seguro;
- documentação clara de que não é clone binário do Windhawk.

## Ciclo multi-turno de desenvolvimento
Cada turno deve seguir este formato:
1. `Resumo do turno`: objetivo e âmbito.
2. `Plano`: 3–7 passos.
3. `Alterações`: ficheiros criados/alterados.
4. `Código`: implementação da fatia vertical.
5. `Testes`: unitários/integração/snapshots/performance.
6. `Documentação`: README/docs/ADR.
7. `Riscos e limitações`.
8. `Estado do projeto`: atualizar `paperpc_state.yaml`.
9. `Próximo prompt`: prompt curto para o turno seguinte.

Regras do ciclo:
- Não implementar tudo de uma vez; escolher uma fatia vertical por turno.
- Manter o projeto compilável e testável ao fim de cada turno.
- Se faltar contexto, fazer no máximo 3 perguntas objetivas.
- Preferir código claro, modular e documentado; evitar overengineering.
- Atualizar dependências apenas quando necessário.
- Nunca quebrar compatibilidade sem migração e nota de versão.
- Sempre incluir critérios de aceitação mensuráveis.

## Roadmap sugerido (10 turnos)
Turno 1: discovery, arquitetura, ADRs, workspace Rust, estado do projeto.
Turno 2: core, config Lua, tema, hot reload, CLI básica.
Turno 3: overlay/wgpu + LiquidRust, camada de widgets e regra fullscreen.
Turno 4: wallpaper renderer imagem/vídeo/shader e cache.
Turno 5: plugin host, manifests, permissões, sandbox e hot reload.
Turno 6: taskbar API, mods básicos, preview/rollback.
Turno 7: widgets batch 1 — Music Player, Utility Background, Clock, System Monitor, Volume.
Turno 8: widgets batch 2 — Calendar, Weather, Clipboard, Screenshot, Launcher, Dock.
Turno 9: plugins batch 1 — themes, liquid glass, taskbar mods, automation, performance.
Turno 10: compatibilidade, testes, performance, documentação, release MVP.

## Critérios de aceitação
- Arranque do daemon < 2s em máquina média.
- Idle com widgets ocultos: CPU < 1% e memória < 150 MB.
- Widgets pausam em fullscreen/jogo e retomam sem flicker.
- Hot reload de config/plugin < 500 ms; falha reverte para última versão válida.
- Plugin crash não derruba o core.
- Music Player cumpre as duas formas e transições por hover/clique.
- Utility Background trata lixo, clipboard e PrintScreen sem duplicação.
- Taskbar mods têm preview, backup e rollback.
- Documentação de plugin/widget e exemplos Lua funcionais.
- Testes mínimos: unitários, integração, snapshot visual e performance.

## Formato de resposta esperado
Responder em português de Portugal. Ser direto, técnico e prático. Incluir código apenas quando necessário. Em cada turno, entregar:
- resumo;
- plano;
- ficheiros alterados;
- código/diff;
- testes;
- docs;
- riscos;
- estado atualizado;
- próximo prompt.

## Estado do projeto
Manter um ficheiro `paperpc_state.yaml` com:
```yaml
project: PaperPC
version: 0.1.0
current_turn: 1
completed:
  - ...
pending:
  - ...
decisions:
  - ...
known_issues:
  - ...
next_prompt: "..."