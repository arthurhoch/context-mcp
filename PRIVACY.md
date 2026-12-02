# Context MCP privacy policy

Context MCP runs on your computer or on infrastructure you operate. It has no
telemetry or analytics. The catalog selects which local files the server may
read and index. SQLite stores projects, search links, wiki pages, revisions,
business rules, tickets, the index, and evidence excerpts on the host.
Project backups and Markdown exports can contain saved material.

When enabled, the HTML wiki displays project pages and their revisions,
business rules, and tickets to readers with a valid device token. The host
serves the wiki and handles Portuguese–English searches locally.

Personal profiles live in a separate SQLite database. The server associates
each device token with at most one profile and stores a SHA-256 hash of each
token. A device linked to a profile can read and edit its entries. The server
operator can access data on the host. Keep the storage directory and backups
private. SQLite stores personal entries and project evidence in plaintext.

MCP responses and the memory supplied by hooks become visible to your client
and the model it uses. Their handling of that content follows their own
policies. Context MCP stores entries explicitly saved through its tools or CLI.
Task coordination sends a fingerprint of the prompt or task label. The hook
does not send the original prompt to Context MCP.

For access controls and backup guidance, see the
[personal memory guide](docs/memoria-pessoal.md). Report security concerns
through the [repository security policy](https://github.com/arthurhoch/context-mcp/security/policy).
