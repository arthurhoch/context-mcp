# GitHub Copilot in VS Code

Context MCP works in Copilot agent sessions as a local stdio process or as a
self-hosted Streamable HTTP server. These examples use the native Copilot
configuration in a workspace-root `.mcp.json`. You can use the same
`mcpServers` object in your Copilot user configuration for all workspaces.
[VS Code MCP configuration](https://code.visualstudio.com/docs/agents/reference/mcp-configuration)

## Local stdio

Download and extract your [release archive](https://github.com/arthurhoch/context-mcp/releases/latest)
or [CI package](releases.md#use-a-package-from-main). Use your existing catalog
or run `context-mcp demo <new-directory>` and use the returned `catalog` path.
Merge this entry into `.mcp.json`.

```json
{
  "mcpServers": {
    "context-mcp": {
      "type": "stdio",
      "command": "/absolute/path/context-mcp",
      "args": ["--config", "/absolute/path/context-demo/catalog.toml", "serve"]
    }
  }
}
```

Use absolute paths on the host that runs Copilot. On Windows, use
`context-mcp.exe` and paths such as `C:/tools/context-mcp/context-mcp.exe`.
Open **Chat: Open Customizations**, select **MCP Servers**, and enable
Context MCP if needed. Accept the server trust prompt if VS Code shows one.
To check a demo installation, ask Copilot to search for the error in the
generated investigation report. Use the `project_id` returned by the demo
and open the evidence for the verified fix.
[Manage MCP servers in VS Code](https://code.visualstudio.com/docs/agents/run/manage-mcp-servers)

## Self-hosted HTTP

Follow the [proxy instructions](proxy.md) to deploy the server and issue a
device token. Set `CONTEXT_MCP_TOKEN` in the environment that runs Copilot.
Edit the source JSON to reference that variable.

```json
{
  "mcpServers": {
    "context-mcp": {
      "type": "http",
      "url": "https://context.example.com/mcp",
      "headers": {
        "Authorization": "Bearer ${CONTEXT_MCP_TOKEN}"
      }
    }
  }
}
```

Replace the example HTTPS URL with your own. Copilot can use the four MCP
tools through either transport.

## Use project rules and tickets

Merge the [example instructions](../examples/agent-project/AGENTS.md) into
`AGENTS.md` at the repository root and set its Context MCP project ID in
`.context-mcp.toml`. The instructions tell Copilot to fetch effective rules
through `search_context` before doing project work. For a project registered
as `sample-app`, the tool arguments are shown below.
[VS Code custom instructions](https://code.visualstudio.com/docs/agents/reference/custom-instructions-reference)

```json
{"action":"list_rules","project_id":"sample-app"}
```

For work on a ticket, use the same project ID and fetch the ticket through
`list_tickets`. Update its progress with `save_ticket` and the current
revision. [Ticket operations](mcp.md#tickets)

The Copilot setup uses repository instructions and MCP tool calls.
Use the [project hook setup](agentes.md#install-hooks-in-each-repository)
and [personal memory guide](memoria-pessoal.md) for Codex or Cursor.
