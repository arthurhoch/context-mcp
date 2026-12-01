# Business rules and coordination

The hook uses the repository's `project_id` to load the business rules
published in the catalog. Each project has its own `.context-mcp.toml`.
The hook looks for it from the working directory up to the Git root and
sends the exact ID to the server.

## Publish rules in the catalog

Use the same format for all scopes.

```toml
[[business_rules]]
id = "validar-configuracao"
version = "1"
text = "Validate the configuration before starting the service."
```

| Where the rule is declared | Scope |
| --- | --- |
| Global catalog TOML | All projects. |
| Project TOML with `public = true` | All projects in the authenticated catalog, with the originating project identified. |
| Project TOML | That project. |

Rule IDs are unique across the catalog. Each rule requires a version and
can contain up to 600 bytes of text. The catalog rejects rule and metadata
combinations that exceed 8,000 bytes for a project. Restart the shared
process after editing or publishing rules. Subsequent calls receive the
new rules independently of file indexing. Searches for documentation and
investigations can still include `shared_context` and related projects.
[Global demo](../examples/demo/catalog.toml) · [Public rule demo](../examples/demo/tools.toml) · [Project demo](../examples/demo/sample-app.toml)

The catalog operator publishes business rules. Use `record_context` to save
findings and decisions as searchable memory. The example instructions
describe how the agent should work with rules and evidence.
[Example AGENTS.md](../examples/agent-project/AGENTS.md)

## Install hooks in each repository

Use the user-level installation to share one personal memory profile and
hook configuration across repositories.
[User-level installation](memoria-pessoal.md)

Copy the project template and merge its hooks and instructions with your
existing files. Set `project_id` in `.context-mcp.toml` to the ID registered
for this repository. Put `context-mcp` on the clients' PATH or use its
absolute path in the hooks. [Project template](../examples/agent-project)

Set `CONTEXT_MCP_URL` and `CONTEXT_MCP_TOKEN` in the environment that starts
the clients. Use the public MCP URL, such as
`https://context.example.com/mcp`, and the token issued for that computer.
Configure the MCP server in Codex or Cursor so the agent can search and
open evidence while it works. For a local installation, the hook command
can use `context-mcp --config /path/to/catalog.toml hook codex` or
`hook cursor`. [MCP client setup](proxy.md#clients)

- **Codex.** Authorize the repository hooks. `UserPromptSubmit` loads
  and injects the rules on each prompt. The example configuration reloads the
  rules, wiki instructions and linked profile at `SessionStart` after
  conversation compaction. `Stop` releases the turn's lease.
  [Codex hooks](https://learn.chatgpt.com/docs/hooks)
- **Cursor.** Open the repository as a trusted workspace. `sessionStart`
  provides context when available. Before each prompt, `beforeSubmitPrompt`
  updates `.cursor/rules/context-mcp.generated.mdc` with `alwaysApply: true`
  when the rules change. The example AGENTS.md tells the agent to read this
  file if it has yet to appear in context. `stop` or `sessionEnd` releases the
  lease. Add `/.cursor/rules/context-mcp.generated.mdc` to the consumer
  repository's `.gitignore`.
  [Cursor hooks](https://cursor.com/docs/hooks) · [Cursor rules](https://cursor.com/docs/rules)

For automation, install the same hooks, binary and credentials in the
environment that runs the agent. In projects with authorized hooks, a
failed lookup or an existing task lease blocks prompt submission.

## Find and save pages

With a `project_id` set and the MCP server connected, Codex receives
instructions on prompt submission. Cursor receives the same instructions
in the session and the generated project rule. To resume work on an
unspecified topic, the agent starts with the project's recent pages. For
ticketed work, it searches by ticket ID and includes the ID in the page's
search terms. It opens the current revision using the stable page reference
and can skip the history. The agent uses `record_context` to save decisions,
procedures and next steps. It reopens the page if another session revises it
during editing. [MCP call examples](mcp.md#wiki-pages)

## Automatic task coordination

On prompt submission, the hook claims a lease for the project and task on
the VPS. By default, prompts with identical text after whitespace
normalization identify the same task. Start prompts with `[task:TICKET-ID]`
to coordinate sessions working on the same ticket with different
descriptions. A second session that tries to claim the same key receives a
task-in-progress warning. Tasks with different keys or projects proceed
independently.

A lease expires 30 minutes after prompt submission so work can resume if a
client closes unexpectedly. Long sessions can outlast the lease. The server
stores hashed identifiers, client type and expiration in
`storage_dir/coordination.sqlite3`. The hook sends a fingerprint of the prompt
or ticket, and the prompt text stays with the client. Leases are stored
separately from memory backups.

The hook and tools use the same revocable token. The coordination endpoint
is `POST /agent-context`. Use the proxy routes to forward coordination and
personal memory requests. The local `hook` command reads a client JSON
event from standard input and writes the JSON response to standard output.
[Proxy routes](proxy.md)
