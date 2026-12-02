# VPS setup with a Certbot certificate

Run `serve-http` behind the proxy that presents the Certbot certificate.
The process listens on loopback and requires a device token at
`/mcp`, `/agent-context` and `/personal-memory`. Use the same catalog with
`context-mcp serve` for stdio.

For a new wiki, save the following as `/srv/context-mcp/catalog.toml`.

```toml
config_version = 1
storage_dir = "storage"
```

```sh
context-mcp --config /srv/context-mcp/catalog.toml token create shared
context-mcp --config /srv/context-mcp/catalog.toml serve-http \
  --listen 127.0.0.1:8080 --host context.example.com --wiki
```

In the Nginx HTTPS server block configured with Certbot, forward these
paths to the local process. Preserve the incoming authority and
authentication header.
[Nginx proxy module](https://nginx.org/en/docs/http/ngx_http_proxy_module.html)

```nginx
location ~ ^/(mcp|agent-context|personal-memory|wiki(/.*)?)$ {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;
    proxy_set_header Authorization $http_authorization;
    proxy_buffering off;
}
```

`token create` prints the secret when it issues the token. Set the same
`CONTEXT_MCP_TOKEN` on your computers to share one key. Issue separate tokens
if you need per-device revocation. Use `token list` and `token revoke <token_id>`
with the same catalog. Revocation takes effect on the next request for every
client using that token. To use personal memory with one key, create a profile
first and issue the shared token with `--profile`.
[Personal memory setup](memoria-pessoal.md)

## Browser wiki

`--wiki` enables browsing at `/wiki/`. Open the HTTPS URL in your browser
and enter `wiki` as the username and your revocable device token as the
password. The wiki lists projects with their page counts and latest documents.
Open **Catalog rules** for global and public rules. Each project links to its
effective rules, tickets, and searchable wiki pages with revision history.
Searching from a project page includes the shared context and direct links.
Select **This project only** to restrict the search to the current project.
The panel reads the same SQLite database as the MCP tools. To give an agent a
specific wiki page or revision, copy the project ID and MCP reference from
the page header. Create projects, set search links, and edit pages, rules, and
tickets through an MCP client. Use stdio for local tool access. [MCP tools](mcp.md)

<a name="clientes"></a>

## Clients

Set `CONTEXT_MCP_TOKEN` in the editor or automation environment. Set
`CONTEXT_MCP_URL=https://context.example.com/mcp` if you use the business
rule hooks.
[Business rule hooks](agentes.md) · [Codex MCP](https://developers.openai.com/codex/mcp) · [Cursor MCP](https://cursor.com/docs/mcp)

```sh
codex mcp add context-mcp --url https://context.example.com/mcp \
  --bearer-token-env-var CONTEXT_MCP_TOKEN
```

```json
{
  "mcpServers": {
    "context-mcp": {
      "url": "https://context.example.com/mcp",
      "headers": {
        "Authorization": "Bearer ${env:CONTEXT_MCP_TOKEN}"
      }
    }
  }
}
```
