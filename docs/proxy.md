# VPS com certificado do Certbot

Use `serve-http` atrás do proxy que apresenta o certificado do Certbot.
O processo aceita apenas endereços de loopback e exige o token do
dispositivo nos endpoints `/mcp`, `/agent-context` e `/personal-memory`. O mesmo catálogo
continua disponível com `context-mcp serve` por stdio.

```sh
context-mcp --config /srv/context-mcp/catalog.toml token create notebook
context-mcp --config /srv/context-mcp/catalog.toml serve-http \
  --listen 127.0.0.1:8080 --host context.exemplo.com
```

No bloco HTTPS do Nginx que usa a configuração do Certbot, encaminhe os
caminhos para o processo local. Preserve a autoridade e o cabeçalho
de autenticação do cliente. [Nginx proxy module](https://nginx.org/en/docs/http/ngx_http_proxy_module.html)

```nginx
location ~ ^/(mcp|agent-context|personal-memory)$ {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;
    proxy_set_header Authorization $http_authorization;
    proxy_buffering off;
}
```

O comando `token create` imprime o segredo na emissão. Use
`token list` e `token revoke <token_id>` com o mesmo catálogo para
administrar os computadores. A revogação passa a valer na próxima requisição.
Use `token create <dispositivo> --profile <perfil>` para ativar a
[memória pessoal](memoria-pessoal.md) naquele computador.

## Clientes

Nos computadores clientes, disponibilize `CONTEXT_MCP_TOKEN` no ambiente do
editor ou automação. Para os [hooks de regras](agentes.md), disponibilize
também `CONTEXT_MCP_URL=https://context.exemplo.com/mcp`.
[Codex MCP](https://developers.openai.com/codex/mcp) · [Cursor MCP](https://cursor.com/docs/mcp)

```sh
codex mcp add context-mcp --url https://context.exemplo.com/mcp \
  --bearer-token-env-var CONTEXT_MCP_TOKEN
```

```json
{
  "mcpServers": {
    "context-mcp": {
      "url": "https://context.exemplo.com/mcp",
      "headers": {
        "Authorization": "Bearer ${env:CONTEXT_MCP_TOKEN}"
      }
    }
  }
}
```
