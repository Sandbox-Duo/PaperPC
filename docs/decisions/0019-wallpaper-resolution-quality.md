# ADR 0019: resolução do wallpaper sem alterar o ecrã e qualidade de geração de textura

- Estado: aceite na branch `liquid-glass-ui`; rever antes de animação, vídeo ou cache em disco.
- Data: 2026-12-16.

## Contexto

O pedido exigiu que o PaperPC nunca mude a resolução do PC: deve adaptar o wallpaper à resolução activa e melhorar a qualidade. A análise do código e da referência `WallpaperLive` mostrou:

- O PaperPC já gera uma textura com a dimensão exacta do monitor activo e **não** contém nenhuma chamada a `ChangeDisplaySettings`, `ChangeDisplaySettingsEx` ou `SetDisplayConfig`; a resolução do Windows só é lida (`EnumDisplayMonitors`/`GetMonitorInfoW`).
- Defeito encontrado: no `render wallpaper`, o modo `--contain` gerava a textura com barras em `fit_to_resolution`, mas o passo de desenho usava sempre `uv::cover`, o que **cortava** a imagem em vez de mostrar as barras. As barras existiam na textura mas eram recortadas no ecrã.
- Defeito encontrado: na mudança de geometria, a textura era sempre regenerada mesmo quando a resolução do monitor não mudava (por exemplo `WM_SIZE`).
- Qualidade: a redução já usava média por área (caixa 1:1 ponderada); a ampliação usava interpolação bilinear simples.
- Referência `WallpaperLive`: usa `Fill`/`Fit` via `panscan` (1.0/0.0), filtros de qualidade (`spline36`/`catmull_rom`/`bilinear`/`lanczos`) e `linear_downscaling`/`sigmoid_upscaling`, além de cache por resolução do monitor. Não altera a resolução do ecrã.

## Decisão

- **Nunca alterar a resolução do ecrã.** O PaperPC só lê a geometria do monitor e adapta a textura; não há APIs de mudança de modo de vídeo no código. Fica explicitamente proibido usar `ChangeDisplaySettings*`/`SetDisplayConfig`.
- **Corrigir o `contain`:** o passo de desenho usa `uv::cover` no modo `Cover` e `uv::contain` no modo `Contain`, através de `wallpaper_uv(texture, target, contain)`, testada para garantir que os modos produzem transformações diferentes e sem distorção.
- **Evitar trabalho inútil:** na mudança de geometria, a textura só é regenerada quando (largura, altura) do monitor difere da textura actual.
- **Melhorar a ampliação:** substituir o bilinear por uma janela bicúbica **Mitchell-Netravali (B = C = 1/3)**, que interpola com transição suave sem os halos fortes do Catmull-Rom. A redução mantém a média ponderada por área de origem (equivalente a caixa 1:1); a transformação 1:1 copia pixels exactos. Os pesos são normalizados e clamped a fontes fora de limites.
- Mantém-se o custo em CPU numa única geração de textura por mudança de resolução; a escala 2K/4K real continua por medir.

## Alternativas consideradas

- `spline36`/`lanczos`: maior qualidade teórica, mas mais custo e risco de anéis; ficam para um backend GPU de filtragem se necessário.
- Gerar a textura em GPU com o shader em vez de CPU: exigiria passar a imagem original ao shader e mudar o formato de upload; diferido.
- Cache em disco por resolução (à WallpaperLive): útil para vídeo/GIF, não faz sentido para um BMP estático simples.
- Alterar a resolução do ecrã para a imagem: **rejeitado** pelo requisito.

## Consequências e limites

- O ecrã nunca é alterado; a janela do overlay acompanha o monitor e redimensiona a superfície, mas o modo de vídeo permanece do utilizador.
- O `Contain` passa a mostrar a imagem inteira com barras (a preto) e o `Cover` continua a cortar o excedente mantendo a proporção.
- A qualidade é melhorada só na geração da textura (CPU); o filtro da amostragem no shader continua linear.
- Não há suporte a vídeo/GIF nem cache; Wallpaper Engine `.pkg`/`.dxs` continua fora de suporte.
- O WIP alheio em `crates/paperpc-config/src/lib.rs` (`widget_options`) não foi tocado; o meu trabalho foi validado com esse ficheiro no HEAD.
