# ADR 0012: backend GPU com `wgpu` e shader WGSL

- Estado: aceite para a pré-visualização GPU; wallpaper de ambiente de trabalho e efeitos adicionais nas fatias seguintes.
- Data: 2026-12-16.
- Relação: complementa o ADR 0011 (que adiou a decisão até existir requisito verificável).

## Contexto

O ADR 0011 criou o ciclo observável e confirmou os dados do `wgpu` sem o adotar. O pedido seguinte foi concluir o sistema de renderização com shaders nesta branch. O requisito verificável passou a existir: um shader WGSL que amostra uma imagem e aplica `Cover`/`Contain` não é realizável com o `StretchBlt` do protótipo GDI sem perder o controlo do pipeline.

`wgpu` 26.0.1 foi verificado em 2026-12-16: licença `MIT OR Apache-2.0`, MSRV 1.84 (o workspace declara 1.85), backends DX12 e Vulkan de primeira classe no Windows, cerca de 24 k SLoC e 189 KiB na crate. Não há custo monetário; o custo é a árvore de dependências (`naga`, `wgpu-core`, `wgpu-hal`, `windows`) e o tempo de compilação. A versão 31.0.1 exigiria subir o MSRV para 1.87, o que foi evitado para não perturbar o merge com `personalizacao`.

## Decisão

- Adicionar `crates/paperpc-renderer-gpu`, com `wgpu` 26.0.1 (`std`, `parking_lot`, `dx12`, `vulkan`, `wgsl`) e `raw-window-handle` 0.6. O MSRV do workspace não mudou.
- Criar a superfície a partir do `HWND` da janela Win32 existente com `SurfaceTargetUnsafe::RawHandle`. A janela continua a pertencer a `paperpc-platform-windows`; o renderer é declarado depois dela e destruído antes.
- Usar um pipeline WGSL com um triângulo que cobre o ecrã e uma textura RGBA8 amostrada por `textureSample`. `uv_scale`/`uv_offset` são calculados por funções puras em `paperpc-renderer::uv`; fora de `[0, 1]` o shader devolve a cor de fundo, o que desenha as barras do `Contain`.
- Adicionar um leitor BMP puro em `paperpc-renderer::bmp` (BI_RGB, 24/32 bpp, top-down e bottom-up), para o backend GPU não depender de GDI. O `StaticImage` GDI permanece intacto.
- Expor `Window::run_with_renderer` e `Window::client_size` para que backends externos usem o mesmo ciclo, a mesma política de visibilidade e as mesmas métricas.
- Adicionar `paperpc render gpu <ficheiro.bmp>`: inicializa o adaptador, carrega a textura, desenha por 3 segundos e imprime `FrameStats`. A falha de inicialização do adaptador é reportada ao chamador; falhas de apresentação são contidas pelo `RenderLoop`.

Alternativas consideradas:

- `wgpu` 31.0.1: mais recente, mas exige MSRV 1.87 e aumenta o conflito potencial com a branch de configuração.
- DirectComposition/D3D12 diretos: mais controlo, mas sem benefício demonstrado para um shader de imagem estática e com muito mais código unsafe.
- Manter `StretchBlt`: não permite shaders e não acelera em GPU.
- Usar o carregador GDI para o backend GPU: introduziria DC/HBITMAP no caminho GPU e acoplamento desnecessário.

## Consequências e limitações

- `render gpu` respeita a política de visibilidade real: se a janela de primeiro plano cobre o monitor ou a janela está oculta, não desenha. Num ambiente sem ecrã interativo pode reportar apenas `Paused`.
- O teste `renders_one_frame_through_the_wgsl_pipeline` está `#[ignore]` porque depende de adaptador GPU e de uma janela; foi executado manualmente com sucesso neste ambiente.
- Há um único shader de apresentação. Animação, parallax, vídeo, WebView e efeitos de composição continuam fora de âmbito.
- A superfície é recriada quando o tamanho da janela muda; a textura é carregada uma vez por execução.
- A janela GPU é uma janela normal, não um wallpaper do ambiente de trabalho.
- A validação local usa a toolchain GNU do `rustup` e `dlltool` do WinLibs porque o MSVC instalado não tem `link.exe`; nenhuma configuração de toolchain foi acrescentada ao repositório.
