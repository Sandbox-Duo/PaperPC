# PaperPC

Aplicação open source em Rust para personalização segura do Windows: wallpapers, widgets e plugins. Existe agora uma primeira UI e integração com a bandeja; ainda não existe runtime de wallpaper/widget/plugin.

## Regras

- Sem DLL injection, hooks em processos alheios, elevação silenciosa ou alterações destrutivas.
- Configuração inválida não substitui a última válida; capacidades são negadas por omissão.
- Widgets/plugins não são activados por omissão nem carregados só por constarem no estado.
- Fazer alterações pequenas, testadas e reversíveis; metas de desempenho são provisórias.

## O que existe

- `apps/paperpc`: CLI de configuração/diagnóstico e pré-visualização BMP GDI.
- `paperpc ui`: painel egui liquid-inspired com catálogo dos widgets/plugins básicos e valores base seguros apenas informativos; as listas activas continuam vazias por omissão e não há runtime de extensões.
- `crates/paperpc-config`: validação Lua isolada, estado activo, hot reload e diagnóstico.
- `crates/paperpc-core`: política de visibilidade e modelos declarativos; Clock sem rendering.
- `crates/paperpc-platform-windows`: Job Objects, lock atómico, GDI e factos de visibilidade.

## Próximo passo e documentação

O próximo passo está em `paperpc_state.yaml`. Consultar um documento adicional apenas quando necessário:

- CLI/schema: `docs/commands.md`
- Módulos e limites: `docs/architecture.md`
- Branches: `docs/branches/integration.md`
- Funcionalidades futuras: `docs/backlog.md`
- Referências analisadas: `docs/references.md`
- Decisões: `docs/decisions/`

Detalhes históricos estão nos commits e ADRs; não devem ser copiados para prompts nem para o estado corrente.

Verificação habitual: `cargo fmt --all -- --check` e `cargo test --workspace`.
