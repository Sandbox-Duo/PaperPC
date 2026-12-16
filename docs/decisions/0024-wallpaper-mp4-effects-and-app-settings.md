# ADR 0024: Wallpaper MP4, efeitos WGSL, opções Lua/UI e definições da aplicação

- Estado: aceite e implementado nesta fatia.
- Data: 2026-12-16.
- Relação: revê parcialmente o ADR 0014 (vídeo/efeitos) e alarga o ADR 0023 (opções Lua); mantém `.dxs`/cenas proprietárias do Wallpaper Engine fora do suporte.

## Contexto

O pedido acrescentou: correcção da bandeja/fecho e do arrastar para a lixeira do WindowsNoBarHelper, MP4 como wallpaper, opções completas de wallpaper em Lua e na UI (display, placement, FPS, quality, GPU, sound/volume), tradução de shaders de wallpapers com muitas variações, definições gerais da aplicação e execução release sem consola.

Foi analisada a cópia local `SPIRV-Cross-WallpaperEngine` (commit `ad4d02220b01c1800e5a4e6671d6d8ca8ab07783`): é um snapshot upstream do SPIRV-Cross sem alterações específicas do Wallpaper Engine. Lê apenas SPIR-V e escreve GLSL/HLSL/MSL/JSON; não lê DXBC nem `.dxs` e não emite WGSL. Portanto não resolve `.dxs` (DXBC/HLSL compilado) sem descompilador DXBC, reconstrução do runtime proprietário e decisão legal própria (ADR 0014).

## Decisão

- **Wallpaper**: o host `WallpaperHost` aceita imagem BMP/PNG/JPEG e vídeo MP4/M4V/MOV. O vídeo é descodificado em processo com o Windows Media Foundation Source Reader (`RGB32` → RGBA), em loop, com limite de FPS, pausa/retoma, seleção de monitores, placement `fill`/`fit`/`stretch`/`center`/`span` (união dos monitores), qualidade (filtro linear/nearest), preferência de GPU (auto/integrada/dedicada), aceleração de hardware (fallback adapter quando desligada) e som opcional via `Windows.Media.Playback.MediaPlayer` com volume. O overlay continua a não alterar o wallpaper persistente do Windows nem a resolução do ecrã.
- **Opções Lua**: nova tabela opcional `wallpaper = { path, display, placement, fps, quality, gpu, sound, volume, effect }`, validada com rejeição de chaves/valores desconhecidos e persistem no estado ativo. A UI edita as mesmas opções e guarda no estado ativo.
- **Efeitos WGSL**: em vez de integrar SPIRV-Cross/DXBC, o renderer passa a ter um shader WGSL próprio com 20 variações (none, aurora, plasma, wave, ripple, kaleidoscope, crt, noir, neon, pixelate, vignette, mirror, chroma, drift, zoom, twilight, vhs, holo, dream, frost), parametrizadas por tempo e aspeto. Isto dá variações reais e testáveis sem código proprietário nem hooks.
- **Aplicação**: `%APPDATA%\PaperPC\settings.json` guarda Auto Run (registo `HKCU\...\Run` com `--minimized` quando Start Minimized), System Tray, Start Minimized, Hardware Acceleration, Auto Update, Language (pt/en, parcial nas superfícies novas/nav) e Theme (system/light/dark na UI). Reset Settings repõe defaults, remove auto-arranque, para wallpaper/host e repõe configuração mínima. Auto Update fica persistido e preparado, mas sem feed/artefactos de release configurados não instala binários.
- **Consola**: o build release usa `#![windows_subsystem = "windows"]`; comandos CLI tentam anexar a consola pai quando invocados a partir de um terminal.
- **Arranjos**: bandeja ganha `request_repaint` em abrir/sair, clique esquerdo reabre (menu no botão direito/saída); fechar só esconde com System Tray ativo. WindowsNoBarHelper usa predefinição `require_fullscreen=false`, `edge_trigger_px=24` (4–80), reafirma `HWND_TOPMOST` periodicamente, tem estilo glass renovado e o arrastar para a lixeira foi mantido no backend Tauri; janelas WebView2 usam `noRedirectionBitmap` e fundo transparente para evitar artefactos de arranque.

## Consequências e limites

- `.dxs`/DXBC e cenas proprietárias do Wallpaper Engine continuam fora do suporte; o SPIRV-Cross local não foi integrado. Fontes SPIR-V/GLSL com licença verificada poderiam ser traduzidas offline via `naga`, mas não há runtime de cenas.
- O vídeo usa CPU para Media Foundation e cópia por frame para a textura; não há cache de frames nem descodificação por hardware garantida. O áudio do vídeo depende do MediaPlayer WinRT e do codec instalado.
- Auto Update não tem servidor/feed nem substituição automática de executável nesta fatia; a opção é persistida e a UI informa o limite. A tradução English cobre navegação, definições gerais, wallpaper e estados principais; restantes textos herdados continuam em português.
- O overlay continua a poder cobrir ícones e não altera o wallpaper persistente do Windows.
