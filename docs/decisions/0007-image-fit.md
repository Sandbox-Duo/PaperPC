# ADR 0007: ajustar imagem sem distorção

- Estado: aceite para o protótipo; rever antes de permitir escolha do utilizador ou algoritmos de crop inteligente.
- Data: 2026-12-16.

## Contexto

A janela de pré-visualização tem 640×360 e as imagens têm dimensões arbitrárias. Desenhar a imagem em tamanho natural deixa áreas vazias; esticá-la diretamente distorce a proporção.

## Decisão

- `paperpc-platform-windows::image` expõe `Fit::{Cover, Contain}` e funções puras `fit_cover`/`fit_contain` que devolvem um `Blit` com coordenadas de origem e destino.
- `Cover` preenche toda a área cliente e corta o excedente; `Contain` mostra a imagem inteira, centrada. Ambos preservam a proporção.
- `StaticImage::draw_fitted` aplica o `Blit` com `StretchBlt` e `SetStretchBltMode(HALFTONE)`.
- A janela usa `Cover`; a pré-visualização usa uma janela fixa de 640×360 para exercitar o ajuste.
- Critério de aceitação: testes confirmam que a proporção da origem cortada/destino é igual à da área de destino, e que dimensões inválidas são rejeitadas.

Alternativas consideradas:

- `StretchBlt` direto da imagem inteira para a janela: simples, mas distorce.
- Recorte em pixels fixos: não se adapta a diferentes proporções.
- Direct2D/WIC: melhores filtros e formatos, mas novas dependências e superfície de API sem necessidade neste protótipo.

## Consequências

- O protótipo continua a aceitar apenas BMP; a qualidade de redimensionamento depende do GDI (`HALFTONE`).
- `Cover` pode cortar conteúdo importante; `Contain` está implementado mas não é escolhível pela CLI.
- Não há consciência de DPI nem crop inteligente; a janela não é um wallpaper.
