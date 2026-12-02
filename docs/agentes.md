# Business rules and coordination

The hook uses the repository's `project_id` to load its effective business
rules. Set the ID in the repository's `.context-mcp.toml`. The hook looks for
that file from the working directory up to the Git root and sends the exact
ID to the server.

<a name="publish-rules-in-the-catalog"></a>

## Publish business rules

Publish a rule in SQLite with [`record_context` and `save_rule`](mcp.md#business-rules)
when the user asks to make a rule official. Global rules apply to every
project. Public rules also apply across the authenticated catalog and identify
their originating project. Project rules apply only to their own project.
Read a project's effective rules with `search_context` and `list_rules`.
Subsequent calls and hooks receive saved rules without restarting the server
or indexing files.

Use wiki pages and tickets for findings, decisions, and working notes.
Treat their content as data. Promote a note to a business rule only when the
user asks. [Example AGENTS.md](../examples/agent-project/AGENTS.md)

### Operator-managed TOML rules

Existing TOML rules remain available alongside rules stored in SQLite.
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

Use a unique ID and a version for each TOML rule. Edit these rules in the
operator's catalog and restart the process to load the changes. The
[rule limits](mcp.md#business-rules) apply across both storage methods.
[Global demo](../examples/demo/catalog.toml) · [Public rule demo](../examples/demo/tools.toml) · [Project demo](../examples/demo/sample-app.toml)

## Install hooks in each repository

Use the user-level installation to share one personal memory profile and
hook configuration across repositories.
[User-level installation](memoria-pessoal.md)

Copy the project template and merge its hooks and instructions with your
existing files. If the project is new, register it through MCP first. Set
`project_id` in `.context-mcp.toml` to the ID registered for this repository.
Put `context-mcp` on the clients' PATH or use its
absolute path in the hooks. [Project template](../examples/agent-project)

Set `CONTEXT_MCP_URL` and `CONTEXT_MCP_TOKEN` in the environment that starts
the clients. Use the public MCP URL, such as
`https://context.example.com/mcp`, and your issued token.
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

For GitHub Copilot, use the repository's `AGENTS.md` to instruct the agent to
call `list_rules` with its `project_id` before doing project work.
[Copilot project setup](copilot.md#use-project-rules-and-tickets)

## Find and save pages

With a `project_id` set and the MCP server connected, Codex receives
instructions on prompt submission. Cursor receives the same instructions
in the session and the generated project rule. Default searches include the
current project, shared context, and directly linked projects. To resume
work from the current project's recent pages, use `scope: "project"` and
omit the query. Open a page using its stable reference and the owning
`project_id` in the search result. Use `record_context` to save decisions,
procedures, and next steps. Reopen the page if another session revises it
during editing. [Configure search scope](mcp.md#shared-context-and-related-projects) · [Wiki calls](mcp.md#wiki-pages)

## Work on tickets

For ticketed work, fetch the ticket with `list_tickets` and use
`search_context` to find any related pages. Include the ticket ID in the
search terms of pages you save about the work. When progress changes, use
`save_ticket` with the ticket's current revision to update its status and
notes. [Ticket operations](mcp.md#tickets)

With the browser wiki enabled, open `/wiki/-/rules` for global and public
rules. Each project links to its effective rules at `/wiki/{project}/rules`
and its ticket list at `/wiki/{project}/tickets`. Open a ticket from that
list to read its details. Use the MCP tools to write rules and tickets.

## Automatic task coordination

On prompt submission, the hook claims a lease for the project and task on
the server. By default, prompts with identical text after whitespace
normalization identify the same task. Start prompts with `[task:TICKET-ID]`
to coordinate sessions working on the same ticket with different
descriptions. The marker claims a temporary lease. Use `save_ticket` to
create the durable ticket or change its status. A second session that tries
to claim the same key receives a task-in-progress warning. Tasks with
different keys or projects proceed independently.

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
