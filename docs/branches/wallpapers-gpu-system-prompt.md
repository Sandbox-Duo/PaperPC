# Registo do trabalho `wallpapers-gpu-system`

O branch foi integrado em `main`; o antigo prompt de execução deixou de ser aplicável.

## Conteúdo integrado

- `paperpc-renderer`: superfície lógica, ciclo de frames, leitor BMP, UV e métricas.
- `paperpc-renderer-gpu`: backend wgpu 26.0.1 e shaders WGSL.
- CLI `render bench`, `render gpu` e `render wallpaper`.
- Overlay BMP persistente por monitor durante a vida do processo; não altera o wallpaper persistente do Windows.
- Limitações de compatibilidade com projetos Wallpaper Engine registadas no ADR 0014.

## Limites para trabalho futuro

- Não assumir que os widgets/plugins do catálogo têm runtime.
- Não adicionar compatibilidade com formatos proprietários sem requisito e autorização verificados.
- Preservar os contratos atuais de `config`, Lua e visibilidade; consultar `PaperPC.md`, `docs/architecture.md` e `paperpc_state.yaml` antes de implementar uma nova fatia.
