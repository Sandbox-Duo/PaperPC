# Arquitetura inicial

## Regra principal

Manter o início pequeno. Separar módulos quando houver uma fronteira funcional ou de segurança real; não criar um crate vazio para cada funcionalidade planeada.

```text
apps/
  paperpc/                 CLI, primeira UI e arranque; sem lógica de domínio
crates/
  paperpc-core/            tipos e regras independentes do sistema operativo
  paperpc-platform-windows/ isolamento de processos com Job Objects; sem lógica de domínio
  paperpc-config/            leitura e validação de configuração Lua; sem aplicar nem reload
  paperpc-renderer/          (futuro) superfície de renderização e ciclo de frames
  paperpc-plugin-api/        (futuro) contratos declarativos e capacidades
docs/
  decisions/                decisões que alterem contratos ou dependências
```

Os componentes marcados como futuro são destinos possíveis, não trabalho aprovado. A implementação atual contém `apps/paperpc`, `crates/paperpc-core`, `crates/paperpc-config` (validação) e `crates/paperpc-platform-windows` (isolamento de processos).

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
- A UI desktop usa `eframe`/`egui` com backend `glow`; `tray-icon` mantém a aplicação na bandeja quando a janela é fechada. Não inicia automaticamente com o Windows.
- O estilo é liquid-inspired (camadas, cantos arredondados e paleta escura); LiquidRust, `wgpu`, transparência e blur nativos ainda não estão integrados.
- Adaptadores convertem eventos do sistema em tipos do core; não expõem handles nativos para toda a aplicação.
- Preferir mensagens/eventos explícitos em vez de estado global partilhado.
- Introduzir IPC apenas quando processos separados forem necessários para isolamento, ciclo de vida ou privilégios.
- Não introduzir WebView2, Tokio ou Wasmtime até um protótipo provar a necessidade. O protótipo de UI usa eframe/egui; o renderer do branch `wallpapers-gpu-system` permanece separado.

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
- Manifestos declaram capacidades; negar por omissão e permitir revogação. A sandbox efetiva tem de ser demonstrada, não inferida do formato do manifesto.
- Web wallpapers executam conteúdo ativo: não ativar acesso a ficheiros, rede local, clipboard ou sistema sem desenho explícito de permissões.
- Falhas de renderizador/plugin devem ser limitadas ao componente e deixar uma forma de recuperação.
- Suspensão de wallpaper, mute e qualidade reduzida são estados independentes; não sobrescrever preferências persistentes do utilizador ao suspender. A decisão pura está em `paperpc-core::visibility`; a recolha de factos Windows (oculto, fullscreen por monitor e energia) está em `paperpc-platform-windows::window`.

## Rendering/performance

Começar por imagem estática e lifecycle observável antes de vídeo, web, shaders ou efeitos de vidro. Existe um protótipo GDI que carrega BMP, lê pixels (ADR 0005), ajusta a imagem à janela sem distorção com `StretchBlt` (ADR 0007) e pausa o desenho quando oculto ou em fullscreen (ADR 0006); ainda é uma janela normal, não um wallpaper ou overlay. Suspender por ecrã quando possível; testar monitores múltiplos, fullscreen, bloqueio/suspensão e retomada. Definir orçamento de CPU/memória/FPS depois de medir um protótipo em hardware declarado.

## Decisões ainda abertas

- Próximo caminho vertical: wallpaper, widget/overlay ou aplicação de configuração.
- Expansão da UI, rendering Windows, backend gráfico, Lua para aplicação/hot reload versus configuração declarativa.
- Modelo de processos/permissões, instalação e atualização.
- Alcance realista e suportado da personalização da taskbar.

Registar decisões duradouras em `docs/decisions/` com contexto, decisão, alternativas e consequências.
