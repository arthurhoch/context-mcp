# VPS setup with a Certbot certificate

Run `serve-http` behind the proxy that presents the Certbot certificate.
The process listens on loopback and requires a device token at
`/mcp`, `/agent-context` and `/personal-memory`. Use the same catalog with
`context-mcp serve` for stdio.

```sh
context-mcp --config /srv/context-mcp/catalog.toml token create notebook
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

`token create` prints the secret when it issues the token. Use `token list`
and `token revoke <token_id>` with the same catalog to manage device tokens.
Revocation takes effect on the next request. Use
`token create <device> --profile <profile>` to enable personal memory for
that device. [Personal memory](memoria-pessoal.md)

## Browser wiki

`--wiki` enables browsing at `/wiki/`. Open the HTTPS URL in your browser
and enter `wiki` as the username and your revocable device token as the
password. The wiki lists projects, searches pages and shows their text and
revisions from the same SQLite database the MCP tools use. To ask an agent
to open a specific page or revision, give it the project and MCP reference
shown in the page header. Use MCP clients to create and edit pages. Run
the server over stdio for local tool access.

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
