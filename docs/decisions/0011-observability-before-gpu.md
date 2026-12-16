# ADR 0011: renderer observável antes de adotar GPU

- Estado: aceite para o protótipo; o backend GPU foi introduzido pelo ADR 0012 assim que existiu um requisito verificável (shader WGSL).
- Data: 2026-12-16.

## Contexto

Os ADR 0005 a 0008 criaram um carregador de imagem, uma janela GDI, a ligação da política de visibilidade e o ajuste sem distorção. O objetivo da branch `wallpapers-gpu-system` é evoluir para renderização e wallpapers com GPU, mas ainda não há hardware de referência, orçamento de desempenho nem uma operação que GDI não consiga fazer. Era preciso, primeiro, tornar o ciclo de rendering observável (ativo, reduzido, pausado) e medível sem introduzir uma dependência pesada por impulso.

`wgpu` foi verificado em 2026-12-16: versão 31.0.1, licença `MIT OR Apache-2.0`, suporte Windows de primeira classe em DX12 e Vulkan, MSRV 1.87, cerca de 29 k SLoC e 445 KiB só na crate (com `naga`, `wgpu-core` e backends na árvore de dependências). Não há custo monetário; o custo é de compilação, tamanho e manutenção. O workspace declara `rust-version = "1.85"`, pelo que a versão atual exigiria subir o MSRV. A versão 26.0.1 tem MSRV 1.84 e seria tecnicamente possível, mas continuaria sem um requisito que a justificasse.

## Decisão

- Introduzir `crates/paperpc-renderer`, independente de backend e sem APIs Windows: `Surface` (dimensões lógicas), `RenderLoop` (decisão por tick), `FrameStats` (contadores e tempos) e `FrameOutcome`.
- Reutilizar `paperpc_core::visibility::RenderingState`; a política não é duplicada. `Active` desenha sempre, `Reduced` desenha no máximo a cada 100 ms (`DEFAULT_REDUCED_INTERVAL`), `Paused` nunca desenha.
- Conter falhas de desenho: o erro fica em `FrameStats::last_error` e em `failed_draws`, e o ciclo continua. `Window::run_with_fit` mantém o comportamento anterior de reportar o erro ao chamador.
- A janela GDI passa a usar esse ciclo e expõe `run_with_report`. A superfície é redimensionada a cada tick com `GetClientRect`, mantendo a pré-visualização existente intacta.
- Adicionar `paperpc render bench`: 32 ticks com os três estados, sem janela nem configuração, imprimindo contagens, fps e tempos médios/máximos de desenho.
- **Não adicionar `wgpu` nesta fatia.** Candidato confirmado para a fatia GPU: `wgpu` 31.0.1 (com subida de MSRV para 1.87) ou 26.0.1 se o MSRV não puder subir. Nenhum outro backend nativo é adotado sem medição que o justifique.

Alternativas consideradas:

- Adotar `wgpu` 31.0.1 já: rejeitado por exigir MSRV 1.87 e por não haver ainda requisito verificável nem hardware de referência.
- Adotar `wgpu` 26.0.1 (MSRV 1.84): viável, mas acrescentaria a árvore de dependências antes de haver uma medição que provasse a necessidade.
- Usar DirectComposition/D3D12 diretamente: mais baixo nível e sem fronteira de segurança adicional, contrário ao princípio de começar pequeno.
- Manter o loop GDI sem medição: chumbaria os critérios de estado observável e desempenho deste branch.

## Consequências e limitações

- A pré-visualização continua em GDI e não é um wallpaper nem um overlay; nada é escrito no ambiente de trabalho do utilizador.
- `render bench` usa uma ação de desenho vazia: mede o ciclo, não o custo do backend nem FPS de ecrã.
- `avg_draw_ms`/`max_draw_ms` medem apenas o tempo dentro da chamada de desenho fornecida pelo adaptador.
- O limite de 100 ms para `Reduced` é um valor inicial arbitrário, a rever com medições repetíveis.
- `Surface` contém só dimensões lógicas; ainda não possui textura, swapchain ou device.
- Falhas de inicialização do adaptador continuam a ser devolvidas ao chamador; só falhas dentro do desenho são contidas.
- Validação local feita com a toolchain GNU do `rustup` e `dlltool` do WinLibs, porque o MSVC instalado não tem `link.exe`. Nenhuma configuração de toolchain foi acrescentada ao repositório.
