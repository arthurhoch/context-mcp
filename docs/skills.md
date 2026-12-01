# Skills

The adaptation consulted the local `db-mcp` checkout at commit
`197833f72f8c2579dd0752ea014e260c7244a6c6` in read-only mode. The public
reference was revision `0c88dbebcb62d98e1b485c2cc8d730cec391646f`.
The checkout included uncommitted changes to the package version,
documentation, adapters, and session tests. The five source skills, their
supporting files, the manifest, the MCP contract, and the stdio test came
from committed files. The configuration review included unpublished changes
to the local TOML files.

| Skill | Source | Adaptation |
| --- | --- | --- |
| [human-readable-code](../.agents/skills/human-readable-code/SKILL.md) | iam-apps, via db-mcp | The Rust reference uses projects, evidence, and SQLite to illustrate the source conventions. |
| [simple-software-architecture](../.agents/skills/simple-software-architecture/SKILL.md) | iam-apps, via db-mcp | Boundaries for catalogs, reads, memory, indexing, and stdio. |
| [rust-best-practices](../.agents/skills/rust-best-practices/SKILL.md) | Apollo GraphQL | Sanitized SQLite and file errors. |
| [rust-async-patterns](../.agents/skills/rust-async-patterns/SKILL.md) | wshobson/agents | Blocking I/O, bounded admission, and concurrency across processes. |
| [rust-testing](../.agents/skills/rust-testing/SKILL.md) | affaan-m/ECC | Temporary roots, synthetic fixtures, stdio processes, and WAL. |
| [context-mcp](../.agents/skills/context-mcp/SKILL.md) | context-mcp | Skill for projects that use Context MCP. |

The [manifest](../.agents/skills/manifest.json) records source paths and
revisions. The adapted skills include the three `LICENSE.upstream` files,
supporting references, and metadata. The copy of the checkout's license is
in [LICENSE.db-mcp](../.agents/skills/LICENSE.db-mcp).

To use the skill in another project, copy its directory to
`.agents/skills/context-mcp/`. Add the [AGENTS.md snippet](consumer-agents.md)
with the project ID from the catalog. You can also use the snippet on its own.
