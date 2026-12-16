# ADR 0005: protótipo de imagem estática com GDI

- Estado: aceite para o protótipo headless; rever antes de animação, shaders ou formatos dinâmicos.
- Data: 2026-12-16.

## Contexto

O backlog coloca imagem estática e ciclo de visibilidade antes de overlay/widgets. A arquitetura não aprovou `wgpu`, WebView2 nem outros backends de renderização, e exige uma prova antes de novas dependências.

## Decisão

Usar a API Win32 GDI já disponível através de `windows-sys` (funcionalidades `Win32_Graphics_Gdi` e `Win32_UI_WindowsAndMessaging`) para o primeiro protótipo:

- `paperpc-platform-windows::image::StaticImage` carrega um BMP com `LoadImageW`, lê dimensões com `GetObjectW` e permite ler pixels num contexto de dispositivo em memória (`CreateCompatibleDC`/`GetPixel`).
- Não cria janela, não desenha no ecrã, não altera o wallpaper e não tem loop de frame.
- O handle GDI é libertado no `Drop`.
- Critério de aceitação observável: carregar um BMP 2×2 gerado no teste, obter dimensões 2×2, ler dois pixels diferentes e rejeitar coordenadas fora da imagem.

Alternativas consideradas:

- `wgpu`: adequado para shaders/animação, mas exigiria nova dependência, adapter e superfície antes de haver uma imagem estática a mostrar; diferido até existir protótipo e medição.
- WebView2: conteúdo ativo com riscos de privacidade e peso de instalação; não é necessário para imagem estática.
- WIC para PNG/JPEG: útil no futuro, mas acrescenta superfície de API sem necessidade imediata.

## Consequências

- O protótipo suporta apenas BMP, o formato nativo do `LoadImageW`. PNG/JPEG, redimensionamento, crop e parallax ficam para decisões futuras.
- GDI é suficiente para provar carregamento e amostragem, mas não é uma base para animação ou efeitos; a troca para outro backend não invalida os tipos de domínio já escritos.
- Contextos de dispositivo GDI não são partilháveis entre threads; `StaticImage` não é `Send` nem `Sync`, o que é intencional.
- A política de visibilidade em `paperpc-core::visibility` ainda não está ligada a factos reais do Windows nem a uma superfície gráfica.
