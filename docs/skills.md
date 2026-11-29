# Skills

O checkout local de `db-mcp` foi consultado em modo de leitura no commit
`197833f72f8c2579dd0752ea014e260c7244a6c6`. A revisão pública citada no pedido
foi `0c88dbebcb62d98e1b485c2cc8d730cec391646f`. O checkout continha alterações
não commitadas na versão do pacote, documentação, adaptadores e testes de
sessão. As cinco skills, seus auxiliares, o manifesto, o contrato
MCP e o teste stdio estavam sem alterações locais. Foram consultados os TOMLs
locais, inclusive seus ajustes ainda não publicados. O adaptador de banco e a
dependência SQLx do checkout não foram importados.

| Skill | Origem | Adaptação |
| --- | --- | --- |
| [human-readable-code](../.agents/skills/human-readable-code/SKILL.md) | iam-apps, via db-mcp | Convenções preservadas. O auxiliar Rust usa projeto, evidência e SQLite. |
| [simple-software-architecture](../.agents/skills/simple-software-architecture/SKILL.md) | iam-apps, via db-mcp | Fronteiras de catálogo, leitura, memória, índice e stdio. |
| [rust-best-practices](../.agents/skills/rust-best-practices/SKILL.md) | Apollo GraphQL | Erros sanitizados para SQLite e arquivos. |
| [rust-async-patterns](../.agents/skills/rust-async-patterns/SKILL.md) | wshobson/agents | I/O bloqueante, admissão limitada e concorrência entre processos. |
| [rust-testing](../.agents/skills/rust-testing/SKILL.md) | affaan-m/ECC | Raízes temporárias, fixtures sintéticas, stdio real e WAL. |
| [context-mcp](../.agents/skills/context-mcp/SKILL.md) | context-mcp | Skill para projetos consumidores. |

O [manifesto](../.agents/skills/manifest.json) mantém os caminhos e revisões
das origens. Os três `LICENSE.upstream` foram preservados, bem como os
auxiliares de leitura e metadados. A cópia da licença do checkout está em
[LICENSE.db-mcp](../.agents/skills/LICENSE.db-mcp).

Para adotar a skill de uso, copie sua pasta para `.agents/skills/context-mcp/`
no projeto consumidor e acrescente o [trecho de AGENTS.md](consumer-agents.md)
com o ID escolhido no catálogo. O trecho também pode ser usado sozinho.
