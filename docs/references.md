# Análise das referências

Análise de documentação, árvores de código e ficheiros-fonte públicos consultados em 2026-12-15. São referências de comportamento e arquitetura, não código para copiar. Verificar branch/licença atuais antes de qualquer reutilização.

## Hyprland

- [Repositório](https://github.com/hyprwm/Hyprland) · [documentação de configuração](https://wiki.hypr.land/Configuring/).
- O README documenta configuração recarregada ao guardar, IPC por socket e plugins. A configuração principal documentada é declarativa; a referência original a “Lua inspirada no Hyprland” não é factual. Lua pode continuar a ser uma escolha independente do PaperPC.
- **Aplicar:** reload previsível, IPC com contrato explícito, configuração legível e extensibilidade com limites.
- **Não inferir:** um compositor Wayland substitui APIs/arquitetura de desktop Windows.

## WallpaperMachine

- [Repositório](https://github.com/MMFoundation/WallpaperMachine) · [política de apresentação observada no código](https://github.com/WallpaperMachine/WallpaperMachine/blob/main/App/Services/Desktop/WallpaperPresentationPolicy.swift).
- É uma aplicação Swift/AppKit para macOS/Apple silicon que reproduz determinados wallpapers de cena, vídeo e web. A política analisada separa apresentação global, suspensão por ecrã, áudio, mute e qualidade reduzida; mantém a escolha play/pause do utilizador separada da suspensão automática.
- **Aplicar:** modelar visibilidade e suspensão por monitor; não misturar estado temporário com preferências persistentes.
- **Limite:** APIs AppKit e código Swift não são diretamente reutilizáveis no Windows.

## Sucrose

- [Repositório](https://github.com/Taiizor/Sucrose) · [README](https://github.com/Taiizor/Sucrose/blob/develop/README.md).
- O README descreve wallpapers interativos, vários ecrãs/resoluções, APIs de áudio/sistema, WebView/CEF e pausa automática em fullscreen, com opção de poupança em bateria. A árvore mostra componentes distintos de Portal, serviços e partilhas.
- **Aplicar:** tratar fullscreen, energia e múltiplos ecrãs como requisitos do lifecycle, não como otimização posterior; separar UI e serviços.
- **Limite:** a implementação é principalmente .NET/C# e as integrações não são contratos Windows automaticamente adequados ao PaperPC.

## LiquidRust

- [Repositório](https://github.com/al1h3n/liquid-rust) · [API pública](https://github.com/al1h3n/liquid-rust/blob/main/src/lib.rs).
- Biblioteca Rust para glass/refração sobre `wgpu`; expõe conceitos `Scene`, `Container`, `Glass`, `Material` e `Renderer`, com shaders próprios. O README declara suporte a uma versão concreta de `wgpu`; confirmar compatibilidade e licença antes da adoção.
- **Aplicar:** integrar como efeito opcional atrás de uma abstração de rendering, depois de existir um compositor/superfície; oferecer fallback acessível.
- **Não inferir:** a biblioteca fornece aplicação desktop, widget system ou integração Windows completa.

## Windhawk

- [Repositório](https://github.com/ramensoftware/windhawk) · [arquitetura publicada](https://github.com/ramensoftware/windhawk/blob/main/ARCHITECTURE.md).
- O README descreve mods C++ compilados e carregados nos processos visados. A arquitetura confirma engine DLLs e injection/hooking global, além de uma workspace Rust para lógica partilhada e frontends separados.
- **Aplicar:** catálogo, edição/inspeção, contratos claros, UI separada do core e CLI podem informar o produto.
- **Não copiar:** injection/hooks nem prometer compatibilidade com mods Windhawk. O modelo PaperPC mantém essas técnicas fora do caminho normal e exige avaliação de segurança antes de qualquer exceção.

## Regras de reutilização

- Não copiar código, shaders, assets, marcas ou formatos sem verificar licença e compatibilidade.
- Preferir dependências com licença e manutenção verificadas; registar a decisão e a versão fixada.
- Inspecionar apenas ficheiros relevantes à decisão atual. Evitar clonar repositórios inteiros ou manter código externo dentro deste projeto sem uma tarefa explícita.
