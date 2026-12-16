# ADR 0026: Biblioteca local de wallpapers, importação total e GIF animado

- Estado: aceite e implementado nesta fatia.
- Data: 2026-12-16.
- Relação: complementa os ADRs 0014/0021/0024/0025 (wallpaper, RePKG, efeitos e UI).

## Contexto

O pedido era uma biblioteca local completa na aba **Wallpapers**, ao estilo do WallpaperLive: adicionar ficheiros e pastas, traduzir/importar `.pkg`/shaders do Wallpaper Engine para um único wallpaper renderizável, mostrar miniaturas/pré-visualizações e permitir pesquisar, ordenar, filtrar, selecionar, definir, pausar, parar e remover wallpapers. Também era necessário suportar “todos os ficheiros” de wallpaper (imagens, vídeo, GIF e projetos) sem deixar de respeitar a regra de não usar WorkerW/Progman, hooks, DLL injection ou alterar a resolução/work area.

## Decisão

- **Biblioteca persistente**: `WallpaperLibrary` em `%APPDATA%\PaperPC\wallpapers-library.json` (schema 1, escrita atómica via `.tmp` + rename), com `WallpaperEntry` contendo id, nome, `source_path`, `render_path`, tipo (`video`/`image`/`gif`), origem, pasta, data, tamanho, dimensões, duração/FPS/códice (quando aplicável), pré-visualização, detalhes, contagem de shaders/fontes e erro opcional. Entradas cujo meio e origem desapareceram são descartadas ao carregar; caminhos canónicos Windows perdem o prefixo `\\?\` antes de serem guardados/mostrados.
- **Adicionar ficheiros/pastas**: `Add wallpaper` usa `GetOpenFileNameW` e `Add folder` usa `SHBrowseForFolderW` (com `CoInitializeEx`/`CoUninitialize` e `BIF_NEWDIALOGSTYLE`, sem elevação). Ficheiros multimédia entram diretamente; `project.json`, pastas de projeto e `.pkg`/`.tex` acompanhados de `project.json` passam pela conversão do projeto; `.pkg`/`.tex` isolados são extraídos com RePKG. A pasta é percorrida em profundidade, ignorando o interior de projetos já identificados e registando erros por ficheiro sem abortar os restantes.
- **Conversão para um único wallpaper**: para projetos `scene`/`video` com `project.json`, o RePKG externo local extrai o pacote para `%LOCALAPPDATA%\PaperPC\library\imports\<id>`; a escolha do meio renderizável é feita por candidatos ordenados e validados:
  1. vídeos extraídos (maiores primeiro; MP4/H.264, etc.);
  2. imagens/GIF grandes que não sejam máscaras, ícones, partículas, botões, placeholders ou similares, ordenados por resolução e bónus de nomes `background`/`cropped`/`wallpaper`;
  3. pré-visualização do projeto (`preview.gif`/imagem);
  4. restantes imagens/máscaras como último recurso.
  Cada candidato só é aceite se descodificar/abrir; se falhar, tenta o seguinte. Se tudo falhar mas existir `preview`, é usado como fallback com aviso no campo `error`. `.dxs`/DXBC e cenas/partículas não são executados; a contagem de shaders/fontes é apenas informativa.
- **Deteção por assinatura**: `sniff_media_kind`/descrição de imagem verificam primeiro os magic bytes (GIF87a/89a, PNG, JPEG, BMP, `ftyp`/EBML para vídeo), recorrendo à extensão apenas como fallback. Isto resolve pacotes RePKG que extraem ficheiros `.png` cujo conteúdo real é GIF animado e evita erros “Invalid PNG signature”.
- **GIF animado**: descodificador interno em `apps/paperpc/src/gif.rs` (GIF87a/GIF89a, LZW, tabelas global/local, transparência, interlace, disposal 0/1/2/3, limite de frames/dimensões), com `decode_gif_first_frame` para miniaturas e descodificação completa para reprodução. O worker de wallpaper aceita `MediaSource::Gif` e avança frames pelos atrasos do ficheiro; o mesmo caminho serve `render wallpaper`, a UI/bandeja e Lua.
- **UI Wallpapers**: nova página com topo `Add wallpaper`/`Add folder`/`Onde encontrar wallpapers`, grelha paginada de 24 itens com miniaturas em cache egui (`TextureHandle`), nome, tipo/dimensões e badge Ativo; pesquisa por nome/caminho, ordenação (recentes/nome/tamanho), filtro por pasta; painel direito com pré-visualização, metadados, controlos de display/placement/FPS/quality/GPU/som/volume/efeito WGSL e ações Set wallpaper/Remove/Pause/Stop/Remove from library; barra de estado com resumo. O botão Set wallpaper persiste a configuração ativa (`wallpaper.path` = `render_path`) e arranca o host de wallpaper existente. Remover da biblioteca também para o wallpaper ativo se for essa a entrada selecionada.
- **Fallback Unicode**: a UI carrega fontes de sistema (`msyh.ttc`/`simsun.ttc`/`malgun.ttf`, `seguisym.ttf`) como fallback de proportional/monospace para mostrar títulos de wallpapers CJK/emojis em vez de caixas vazias, sem embutir fontes de terceiros no repositório.

## Consequências

- A biblioteca funciona localmente e offline; a única dependência externa opcional é o RePKG já existente para `.pkg`/`.tex`. Números canónicos limpos (`C:\...`) tornam os caminhos legíveis e comparáveis com `wallpaper.path`.
- Projetos `.pkg`/cenas complexas passam a ter um único wallpaper reproduzível (vídeo, imagem, GIF ou preview), mas continuam sem fidelidade total a shaders `.dxs`, partículas, animações de cena ou áudio de projeto.
- A importação de pastas grandes corre na thread da UI e pode bloquear temporariamente a janela durante a conversão RePKG; a conversão é sequencial e sem sandbox de rede/ficheiros.
- GIFs são reproduzidos por descodificação CPU e upload de textura quando o frame muda; vídeos de alta resolução continuam dependentes do Media Foundation e do hardware/codecs instalados.
- O overlay mantém as regras anteriores: sem WorkerW/Progman, sem alterar o wallpaper persistente do Windows nem a resolução/work area.
