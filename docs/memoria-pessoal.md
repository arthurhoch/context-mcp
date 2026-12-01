# Private personal memory

A profile on your VPS stores preferences, lessons, readability rules,
architecture patterns and minimum requirements. Each computer gets its own
revocable token linked to the same profile. The data lives in
`storage_dir/personal/personal.sqlite3`, in a database separate from MCP
search, investigations, the `geral` project and Cursor rule files.

## Set up a profile

On the VPS, update the binary, add `/personal-memory` to the proxy
configuration and restart the service. Create a profile and issue a token
for each computer. [Proxy configuration](proxy.md)

```sh
context-mcp --config /srv/context-mcp/catalog.toml personal create profile-example
context-mcp --config /srv/context-mcp/catalog.toml token create profile-example-notebook --profile profile-example
context-mcp --config /srv/context-mcp/catalog.toml token create profile-example-desktop --profile profile-example
```

Each profile starts with editable engineering defaults. They cover
readability, verification, configuration and architecture for Rust,
TypeScript, Java, Python, Go and PowerShell. Use
`personal create profile-example --empty` to start with an empty profile.
Preferences and lessons appear as you save them.
[Engineering defaults](../examples/personal-defaults.toml)

Existing tokens retain catalog access. To load personal memory, replace
them with tokens issued with `--profile`. To reuse a device name, revoke
the old token before issuing the new one. Revoking one computer's token
preserves access for the others.

Install the updated binary on each computer. Set `CONTEXT_MCP_URL` to the
HTTPS URL ending in `/mcp` and `CONTEXT_MCP_TOKEN` to that computer's token in
the editor environment. Connect the editor to the MCP server to use project
tools. [MCP client setup](proxy.md#clients)

## Enable personal memory across projects

Install the hooks in your user configuration. Merge them with your existing
hooks and keep one `context-mcp` entry per event. Remove duplicate
`context-mcp` entries from the project configuration. Use the absolute path
to the binary if the editor cannot find it on PATH.

| Client | User configuration | Template |
| --- | --- | --- |
| Codex | `$CODEX_HOME/hooks.json` (usually `~/.codex/hooks.json`) | [Codex hooks.json](../examples/agent-project/.codex/hooks.json) |
| Cursor | `~/.cursor/hooks.json` | [Cursor hooks.json with `--user`](../examples/agent-user/cursor-hooks.json) |

In Codex, review and authorize the hook in `/hooks`. The example loads the
profile on each prompt and after conversation compaction. Cursor desktop
uses its asynchronous `sessionStart` event to load private memory when you
open a conversation. Open a new chat to pick up profile changes, or ask
the agent to run `context-mcp personal list` for the latest entries in the
current chat. The first Cursor prompt can run before `sessionStart`
completes. [Codex hooks](https://learn.chatgpt.com/docs/hooks) · [Cursor hooks](https://cursor.com/docs/hooks#sessionstart)

Defaults with no project scope apply to unregistered repositories as well.
The hooks detect languages from manifest files at the workspace root.
List language IDs in `.context-mcp.toml` to choose which languages to
include, for example in a monorepo. With a registered `project_id`, the
lookup includes project-specific entries and coordinates work between
agents. When the Cursor user hook sees multiple workspaces, it loads only
unscoped entries until there is a single workspace.

If the VPS is unavailable, chats in repositories without a registered
project ID can continue without personal memory. Linked projects still
validate rules and leases before submitting a prompt.

```toml
project_id = "meu-projeto"
languages = ["rust", "typescript"]
```

Omit `project_id` if you only need to specify languages. The four MCP
tools continue to use the project contract.

## Save and retrieve entries

To save an entry, tell the agent what you want it to remember. For
example, ask it to remember that you prefer examples with synthetic data.
The agent uses the CLI with the computer's token. The command writes only
the entry you supply.

Omit `--project` to apply an entry to all projects. Omit `--language` to
apply it to all languages. Combine the filters to narrow the scope. The
ID identifies the entry within the profile. Saving the same ID updates its
text and scope.

```sh
context-mcp personal set exemplos preference <<'EXAMPLE'
I prefer examples that show a reproducible scenario with synthetic data.
EXAMPLE

context-mcp personal set isolamento learning <<'EXAMPLE'
When diagnosing intermittent failures, first compare runs that share the same identifier.
EXAMPLE

context-mcp personal set arquitetura-rust architecture --language rust <<'EXAMPLE'
Separate transports from domain logic. Keep SQLite transactions short.
EXAMPLE

context-mcp personal set testes-importacao minimum-requirement --project meu-projeto <<'EXAMPLE'
When changing the import process, verify that reprocessing the same batch is idempotent.
EXAMPLE

context-mcp personal list
context-mcp personal delete isolamento
```

Use `readability` for readability rules. Each entry can contain up to 1,200
bytes of text. `personal list` returns 20 entries per page. If it returns
`next_after`, pass that value to `personal list --after ID`. Automatic
context has an 8,000-byte budget. Preferences and defaults come before
lessons. Within those groups, specific entries come before general entries.

For a local installation, use
`--config /path/to/catalog.toml personal --profile profile-example` for
administrative actions such as `list` and `set`. To load the profile without
HTTP, configure the hook with
`context-mcp --config /path/to/catalog.toml hook codex --profile profile-example`
or the equivalent Cursor command. Keep `--user` in the Cursor user hook.
Use `serve` to continue serving MCP over stdio.

<a name="acesso-e-backup"></a>

## Access and backup

The server uses the token to select a profile. The token grants read and
write access to its entries, and the VPS operator can also access the
database. SQLite stores the entries in plain text in a private directory.
Injected entries become part of the editor's conversation context. Save
preferences and lessons that you can share with the model and keep
credentials out of them.

Use a separate backup for profiles. The investigation `backup` command
covers project memory. To back up or migrate a profile, make a private
copy of `storage_dir/personal/personal.sqlite3` with SQLite's backup
mechanism or while the service and write commands are stopped. When
restoring, keep the `personal` directory private and issue new tokens
linked to the profiles.
