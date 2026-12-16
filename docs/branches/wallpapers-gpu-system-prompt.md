# Prompt para o colega — branch `wallpapers-gpu-system`

Copia o bloco abaixo para o agente que vai trabalhar no sistema de renderização.

```text
Estás a trabalhar no repositório PaperPC (Rust, Windows) no branch `wallpapers-gpu-system`.

Antes de editar:
1. Lê `AGENTS.md`, `PaperPC.md`, `paperpc_state.yaml` e `docs/architecture.md` na raiz do repositório.
2. Lê apenas a secção de rendering do `docs/backlog.md`; não faças pesquisa ampla.
3. Inspeciona o código existente em `crates/paperpc-platform-windows` (janela GDI, `StaticImage`) e confirma o estado da branch com `git status` e `git log`.

Objetivo do teu branch:
- Implementar o sistema de renderização e de wallpapers com GPU do PaperPC.
- Começar por um protótipo pequeno e observável: superfície de renderização, imagem estática/wallpaper, ciclo de visibilidade e pausa em fullscreen/oculta/poupança, e medição de desempenho.
- Podes propor e adicionar uma dependência de rendering (por exemplo `wgpu`) se justificares a escolha, confirmando versão, suporte Windows, licença e custo antes de a adicionar.
- Preservar o protótipo GDI existente até o substituíres de forma verificável; não apagues a janela de pré-visualização sem necessidade.

Regras e limites:
- Responde em português de Portugal; nomes de código em inglês.
- Faz uma fatia vertical pequena de cada vez; não implementes UI, widgets, plugins, taskbar, hot reload de configuração nem alterações ao schema Lua.
- Não alteres a configuração ativa nem os comandos `config`; a integração com a configuração será feita por quem estiver no branch `personalizacao`.
- Nada de injection, hooks em processos alheios, elevação silenciosa ou alterações destrutivas.
- Sem privilégios de administrador por omissão; falhas de renderização devem ser contidas.
- Cada alteração concluída: `cargo fmt --all -- --check`, `cargo test --workspace`, atualizar apenas a documentação diretamente afetada e `paperpc_state.yaml`, e fazer commit + push para `origin` no branch `wallpapers-gpu-system`.
- Se precisares de tocar em ficheiros partilhados (`apps/paperpc/src/main.rs`, `crates/paperpc-core`, `Cargo.toml`), mantém as alterações mínimas e documenta em `paperpc_state.yaml` para facilitar o merge.

Critérios de aceitação:
- O protótipo compila, tem testes proporcionais e demonstra o ciclo de rendering com estado observável (ativo, reduzido, pausado).
- Limitações e decisões ficam registadas num ADR em `docs/decisions/` e no `paperpc_state.yaml`.
- Não quebras `--help`, `--version`, `config validate|apply|show|watch` nem os testes existentes.

No fim, resume ficheiros alterados, testes, limitações e o próximo passo.
```
