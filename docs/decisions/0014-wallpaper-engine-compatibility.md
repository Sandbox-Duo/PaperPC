# ADR 0014: compatibilidade com projetos do Wallpaper Engine

- Estado: aceite — **não suportar runtime/.dxs nesta fase**; parcialmente revisto pelo ADR 0021 (RePKG externo) e pelo ADR 0024 (wallpaper MP4 e efeitos WGSL próprios; `.dxs` continua fora).
- Data: 2026-12-16.

## Contexto

Foram fornecidos três projetos do Wallpaper Engine para avaliação: `TESTE2_WALLAPER_ENGINE_SOUND.zip`, `TESTE1_WALLAPER_ENGINE_NO_SOUND.zip` e `TESTE2_WALLAPER_ENGINE_NO_SOUND.zip`. Inspeção direta dos ficheiros em 2026-12-16:

- `project.json`: `type` = `scene`; `supportsaudioprocessing` = `true` nos três; `supportsvideo` = `true` em dois; propriedades com `slider`, `color`, `combo`, `bool`, `group`, condições (`condition`) e `scenetexture`. Um deles declara integração com Spotify.
- `shaders/blobsSM40/*.dxs`: cada blob começa com o wrapper `SHDV0069` e contém a assinatura `DXBC` (DXBC shader bytecode, Shader Model 4.0). São HLSL já compilado para DirectX, não código-fonte.
- `scene.pkg`: contentor proprietário do Wallpaper Engine com a cena e os seus recursos.

O PaperPC usa `wgpu` 26.0.1 e dois shaders WGSL próprios (`WALLPAPER_SHADER` e `FALLBACK_SHADER`, ADR 0012/0013), com um leitor BMP puro e um host de janela para wallpaper.

## Decisão

- **Não há compatibilidade de shaders com o Wallpaper Engine.** Os blobs `.dxs` são DXBC/HLSL; o `naga` usado pelo `wgpu` não tem front-end HLSL/DXBC e não converte estes blobs para WGSL.
- Não implementar carregamento de `scene.pkg`, `project.json` ou `scenetexture`: são formatos e propriedades proprietários, sem documentação pública verificada nesta análise.
- Não implementar processamento de áudio do sistema (visualizador) nem vídeo nesta branch. `supportsaudioprocessing` e `supportsvideo` dos projetos fornecidos não têm equivalente no PaperPC.
- Não copiar, extrair ou redistribuir os assets dos ficheiros fornecidos para o repositório.

Alternativas consideradas:

- Traduzir DXBC em WGSL: rejeitado. Além de não existir conversor no `wgpu`/`naga`, os blobs não contêm o código-fonte e dependem das convenções de recursos do runtime do Wallpaper Engine.
- Executar os `.dxs` com D3D11 em paralelo com o backend D3D12 do `wgpu`: rejeitado; seriam dois pipelines gráficos independentes, sem partilha de superfície e com risco de conflito.
- Engenharia reversa de `scene.pkg`: rejeitada; contrária ao princípio de usar apenas APIs suportadas e de não prometer compatibilidade com formatos proprietários sem autorização e suporte legal verificado (`PaperPC.md`).

## Consequências

- `paperpc render wallpaper <ficheiro.bmp>` aceita apenas BMP com os shaders WGSL do PaperPC; o overlay multi-monitor e a duração estão definidos no ADR 0018, mas não abre projetos do Wallpaper Engine.
- O feedback de testes que o utilizador enviar sobre renderização e som será tratado como observação sobre o protótipo do PaperPC, não como prova de compatibilidade com o Wallpaper Engine.
- Compatibilidade futura só faz sentido com shaders próprios com código-fonte e licença verificada (por exemplo HLSL compilado para SPIR-V e depois convertido para WGSL), um manifesto de recursos equivalente ao `project.json` e uma decisão legal sobre formatos de terceiros. Cada um destes pontos precisa de um requisito verificável e de uma fatia própria.

## Smoke test das pré-visualizações fornecidas

Em 2026-12-16, os três `preview.gif` indicados foram convertidos temporariamente para BMP usando apenas o primeiro frame e apresentados com `paperpc render gpu`:

| Projeto | Dimensão / frames GIF | Resultado do preview BMP |
|---|---:|---|
| `TESTE2_WALLAPER_ENGINE_SOUND` | 160×160 / 50 | sucesso, 144 frames desenhados, 0 falhas |
| `TESTE2_WALLAPER_ENGINE_NO_SOUND` | 256×256 / 77 | sucesso, 26 frames desenhados, 151 ticks pausados pela política de visibilidade, 0 falhas |
| `TESTE1_WALLAPER_ENGINE_NO_SOUND` | 160×160 / 48 | sucesso, 149 frames desenhados, 0 falhas |

Este teste só valida a apresentação GPU de imagens estáticas derivadas dos previews. Não carregou `scene.pkg`, não executou shaders `.dxs`, não reproduziu a animação dos GIFs e não testou áudio, vídeo ou compatibilidade com o Wallpaper Engine.

Depois da implementação do overlay do ADR 0018, os mesmos primeiros frames foram apresentados em `paperpc render wallpaper ... --duration 2` no monitor disponível (1920×1080):

| Projeto | Resultado do overlay BMP |
|---|---|
| `TESTE2_WALLAPER_ENGINE_SOUND` | sucesso, 112 frames desenhados, 0 falhas |
| `TESTE2_WALLAPER_ENGINE_NO_SOUND` | sucesso, 112 frames desenhados, 0 falhas |
| `TESTE1_WALLAPER_ENGINE_NO_SOUND` | sucesso, 111 frames desenhados, 0 falhas |

O overlay smoke test valida o lifecycle persistente limitado e o dimensionamento do monitor em 1080p. Continua sem testar os pacotes, shaders, animação, áudio ou vídeo originais; 1440p/4K só têm validação unitária de dimensões, sem monitor físico correspondente.

## Reavaliação da opção 2 (2026-12-16)

O pedido para carregar `scene.pkg`, `scene.json` e shaders `.dxs` da diretória local de wallpapers foi reavaliado antes de qualquer implementação:

- A documentação oficial disponível em `docs.wallpaperengine.io` é documentação de criação/editor para autores de wallpapers (cenas, web, vídeo, partículas, SceneScript), não uma especificação pública do runtime nem do formato `scene.pkg`/`scene.json`/`.dxs`.
- O adenda de Workshop da Steam apenas refere exportação/uso dos conteúdos em dispositivos móveis pelos subscritores; não concede autorização para um runtime alternativo nem documenta o contentor ou as convenções de recursos dos shaders.
- Não foi fornecida autorização escrita específica nem documentação verificável para os formatos proprietários do Wallpaper Engine. A integração de C++/D3D11 para executar DXBC não elimina esta dependência legal/técnica: continuaria a exigir engenharia reversa do contentor e do runtime de cenas, animações e áudio.

**Decisão revista pelo ADR 0021 (2026-12-16):** o responsável do projecto pediu explicitamente a integração do RePKG local como CLI externo opcional para traduzir `.pkg`/`.tex` em imagens. Essa conversão fica definida no ADR 0021, sem bundling e sem promessa de compatibilidade. Execução de shaders `.dxs`, runtime de cenas/efeitos/áudio, animações e vídeo/GIF continuam fora do suporte; compatibilidade com projetos do Wallpaper Engine continua a não ser prometida.

**Análise de `SPIRV-Cross-WallpaperEngine` (2026-12-16):** a cópia local é um snapshot sem alterações do SPIRV-Cross upstream no commit `ad4d02220b01c1800e5a4e6671d6d8ca8ab07783`; aceita apenas SPIR-V e produz GLSL/HLSL/MSL/JSON, sem DXBC nem WGSL. Não foi integrada. O ADR 0024 adiciona 20 variações de efeitos WGSL próprios e vídeo MP4; `.dxs` continua rejeitado.

**Análise de `linux-wallpaperengine` (2026-12-16):** o projecto local `linux-wallpaperengine-main` foi inspeccionado como possível referência para `.dxs`:

- Licença GPL-3.0; o PaperPC não declara licença compatível e não foram copiados/ligados código, shaders ou assets GPL.
- É um runtime Linux/OpenGL (X11/Wayland, SDL2, GLFW/GLEW, FFmpeg, MPV, PulseAudio, FFTW); não tem build Windows directo e os submódulos `glslang-WallpaperEngine`/`SPIRV-Cross-WallpaperEngine` nem sequer estão preenchidos nesta cópia local.
- Não traduz `.dxs`/DXBC: `AssetLocator` lê fontes GLSL `.vert`/`.frag`/`.h` do contentor (`shaders/...`), e `GLSLContext::toGlsl` faz GLSL→SPIR-V→GLSL para OpenGL. O RePKG já extrai essas fontes GLSL, mas o PaperPC não as executa.
- A análise de biblioteca passou a contar blobs `.dxs` presentes no projecto e fontes GLSL `.vert`/`.frag` extraídas, registando ambos como não suportados. `.dxs` continua fora do suporte; uma futura tradução DXBC→WGSL/SPIR-V ou um runtime de cenas exigiria decisão própria de licença/dependências.
