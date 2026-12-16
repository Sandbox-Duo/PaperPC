# ADR 0021: conversão opcional de `.pkg`/`.tex` com RePKG externo

- Estado: aceite por pedido explícito do responsável do projecto; revê parcialmente o ADR 0014.
- Data: 2026-12-16.
- Relação: ADR 0014 (compatibilidade Wallpaper Engine), ADR 0018 (overlay) e ADR 0019 (qualidade/resolução).

## Contexto

O utilizador pediu para usar o projecto local `repkg-master` (RePKG, licença MIT) como CLI para traduzir os wallpapers `.pkg`/`.tex` da diretória `C:\Users\zeman\Downloads\wallpapers` e integrar esse fluxo na aplicação. O README do RePKG declara que os formatos PKG/TEX foram obtidos por engenharia reversa independente; o projecto não é distribuído nem guardado neste repositório.

Esta decisão não constitui verificação jurídica nem autorização do detentor dos direitos do Wallpaper Engine. Regista apenas que o responsável do projecto pediu esta integração opcional, mantendo-a local, explícita e sem promessa de compatibilidade.

## Decisão

- Integrar RePKG **apenas como CLI externo opcional e instalado localmente pelo utilizador**, em `%APPDATA%\PaperPC\tools\repkg\RePKG.exe` ou via `PAPERPC_REPKG_EXE`. O script `scripts/install-repkg-local.ps1 -Source <pasta>` constrói a source local com `dotnet build` (ou copia um `-BuildDir` existente) e instala o executável e dependências sem guardar binários no repositório.
- O processo RePKG é executado apenas por acção explícita: `paperpc convert <ficheiro.pkg|.tex> [--output <pasta>]` ou o botão `Converter com RePKG` na página Configuração. Não corre no arranque nem em segundo plano.
- A execução usa o Job Object já existente em `paperpc-platform-windows` com limite de 300 s e 1 GiB de memória; não é uma sandbox de ficheiros ou rede.
- A pasta de saída predefinida para um ficheiro é `%LOCALAPPDATA%\PaperPC\converted\<pasta-do-pacote>\<nome>`, fora do repositório e sem colisões entre três `scene.pkg` com o mesmo nome. A conversão em lote usa `%LOCALAPPDATA%\PaperPC\library\<caminho-relativo-do-projecto>`.
- `paperpc convert <diretório> [--output <pasta>] [--force]` descobre recursivamente projectos (pastas com `project.json` ou `.pkg`/`.tex`), analisa o `project.json` como dados (tipo, título, ficheiro de entrada, preview, flags de áudio/vídeo, contagem/tipos/nomes de propriedades, tags, workshop), converte o pacote com RePKG e escreve `paperpc-analysis.json` por wallpaper e `paperpc-library.json` na raiz. Projectos em cache (análise mais recente que o manifesto/pacote) são saltados; `--force` reconverte. A UI executa a pasta em segundo plano e mostra o resumo e até 16 candidatos com botão para usar a imagem recomendada.
- Cada análise classifica o suporte (`static_image`, `static_image_partial`, `video_gif_only`, `video_project_unsupported`, `web_unsupported`, `no_package`, `conversion_failed`) e regista notas dependentes do manifesto (áudio/vídeo declarados, cena com shaders/partículas/animações não executados, candidato que parece máscara/partícula). Conta também `source_dxs_blobs` (ficheiros `.dxs` DXBC na pasta do projecto) e `extracted_glsl_sources` (`.vert`/`.frag` extraídos), marcando-os como não executados/traduzidos. A imagem recomendada é uma heurística por nome e tamanho; o relatório lista todas as imagens extraídas.
- O PaperPC passa a descodificar **imagens estáticas** BMP, PNG e JPEG extraídas (`png` 0.18.1, MIT OR Apache-2.0; `zune-jpeg` 0.5.17, MIT OR Apache-2.0 OR Zlib), para que um resultado de RePKG possa ser escolhido como wallpaper. `serde`/`serde_json` são usados apenas para ler e escrever os manifestos/relatórios de análise.
- Continuam fora desta fatia: execução de shaders `.dxs` DXBC/HLSL, runtime de cenas/efeitos/partículas/áudio do Wallpaper Engine, animação, GIF e vídeo. O RePKG pode extrair `.mp4`/`.gif`, mas o PaperPC apenas os lista e não os reproduz.
- Não se copia código, assets, marca ou binários do RePKG para o repositório; a licença MIT e `THIRD-PARTY-NOTICES.txt` são copiados para a instalação local.

## Alternativas consideradas

- Incorporar/portar RePKG em Rust ou C# dentro do processo PaperPC: rejeitado nesta fatia; aumentaria a superfície de confiança e misturaria código de terceiros no repositório.
- Executar `.dxs` com D3D11/C++: continua rejeitado sem decisão própria e sem runtime de cenas documentado.
- Reproduzir vídeo/GIF no overlay: adiado para proposta separada com licença, decoder, isolamento, cache e formatos.

## Consequências e limites

- O fluxo funciona com os três projectos locais: `paperpc convert` extrai imagens estáticas e vídeos; apenas as imagens estáticas PNG/JPEG/BMP podem ser apresentadas no overlay.
- O build local do RePKG usa a solução fornecida e emite avisos de vulnerabilidades conhecidas em `SixLabors.ImageSharp` 2.1.9; o binário não é distribuído pelo PaperPC e deve ser actualizado na source local quando possível.
- O RePKG corre com as permissões normais do utilizador e sem sandbox; a conversão pode ler/escrever ficheiros nas pastas indicadas.
- A integração não promete compatibilidade com o Wallpaper Engine nem executa os seus shaders ou animações.
