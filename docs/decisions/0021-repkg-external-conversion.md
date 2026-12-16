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
- A pasta de saída predefinida é `%LOCALAPPDATA%\PaperPC\converted\<pasta-do-pacote>\<nome>`, fora do repositório e sem colisões entre três `scene.pkg` com o mesmo nome.
- O PaperPC passa a descodificar **imagens estáticas** BMP, PNG e JPEG extraídas (`png` 0.18.1, MIT OR Apache-2.0; `zune-jpeg` 0.5.17, MIT OR Apache-2.0 OR Zlib), para que um resultado de RePKG possa ser escolhido como wallpaper.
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
