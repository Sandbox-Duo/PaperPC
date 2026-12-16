# ADR 0013: primeira UI e integração com a bandeja

- Estado: aceite para o protótipo da branch `settings-ui`.
- Data: 2026-12-16.

## Contexto

O projecto precisava de uma interface para configuração e de continuar a correr quando a janela fosse fechada. O renderer GPU está a ser desenvolvido separadamente.

## Decisão

- Usar `eframe`/`egui` para a primeira UI nativa Rust, com backend `glow`.
- Usar `tray-icon` para reabrir a janela ou terminar a aplicação. Fechar a janela esconde-a; não há auto-arranque com o Windows.
- A UI lê e altera apenas o estado activo via `ConfigStore`; não escreve no Lua original.
- A UI pode criar um estado mínimo sem activar widgets/plugins. Pode desactivar ids declarados, mas não activa plugins desconhecidos nem concede capacidades.
- Mostrar um catálogo local de sete widgets e quatro plugins com IDs estáveis e valores base conservadores; todos os IDs começam desactivados.
- Os valores base são informativos: o schema Lua v1 e o estado activo não os guardam por extensão.
- Usar hierarquia de painel de controlo, navegação lateral, cartões arredondados, contornos subtis e brilhos ambiente em camadas para uma estética liquid-inspired.
- Simular profundidade apenas com composição egui; não adicionar LiquidRust, `wgpu`, blur ou transparência nativa nesta fatia.

## Consequências e limites

- A UI é um primeiro painel funcional, não o editor Lua nem o runtime de extensões.
- As superfícies translúcidas são estilizadas e não desfocam o conteúdo atrás da janela.
- Nenhum widget do catálogo tem runtime; o Clock é o único com manifesto e regras de ciclo no core.
- Plugins têm IDs e valores base catalogados, mas não têm runtime/lifecycle. A sua declaração não carrega código.
- O processo continua vivo apenas enquanto o ícone da bandeja estiver activo; não existe integração de arranque automático.
- Reavaliar LiquidRust quando o renderer/UI tiver uma superfície real e uma decisão de compatibilidade/licença.
