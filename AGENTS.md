# context-mcp

Prefixe comandos de desenvolvimento com `rtk` quando disponível. Use
`rtk proxy` para comandos sem wrapper e Cargo diretamente sem rtk.

Leia [o contrato MCP](docs/mcp.md) para alterar ferramentas, parâmetros,
evidências, paginação ou erros. Leia [a configuração e a operação](docs/operacao.md)
para alterar caminhos, filtros, índice, concorrência, backup ou restauração.

- `human-readable-code` para legibilidade, nomes, fluxo e documentação.
- `simple-software-architecture` para responsabilidades de módulos e transações.
- `rust-best-practices` para tipos, erros, ownership e dependências Rust.
- `rust-async-patterns` para admissão, chamadas bloqueantes e concorrência.
- `rust-testing` para testes de integração e concorrência com dados sintéticos.

As skills e os créditos ficam em [docs/skills.md](docs/skills.md). Preserve
`project_id` explícito nas operações de projeto. Use stdout exclusivamente
para JSON-RPC durante `serve`, mantenha diagnósticos em stderr e evite
registrar conteúdo recuperado nos diagnósticos.

Rode os checks com a toolchain fixada.

```sh
rtk cargo fmt --check
rtk cargo clippy --all-targets --locked -- -D warnings
rtk cargo test --all-targets --locked
```
