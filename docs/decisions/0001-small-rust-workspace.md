# ADR 0001: começar com um workspace Rust pequeno

- Estado: aceite para a fundação; rever quando a primeira fatia vertical for escolhida.
- Data: 2026-12-15.

## Contexto

O produto previsto cruza UI, sistema Windows, renderização, configuração e extensões. Criar desde já um crate por componente produziria contratos e manutenção sem código que os justifique.

## Decisão

Usar workspace Cargo com uma aplicação (`apps/paperpc`) e uma biblioteca (`crates/paperpc-core`). Manter a entrada CLI fina. Extrair adaptadores Windows/configuração/renderização/plugins apenas quando uma implementação e testes demonstrarem uma fronteira estável.

## Consequências

- O workspace inicial é simples e compila rapidamente.
- APIs e dependências de plataforma não entram no core por acidente.
- A modularidade futura depende de contratos reais, não de diretórios vazios.
- O primeiro ciclo funcional e a UI continuam por escolher.
