# VPS HTTPS with per-device tokens

`serve-https` exposes the four MCP tools over Streamable HTTP at `/mcp`.
The binary terminates TLS and validates the `Authorization: Bearer` header
on every request. You can use the VPS's IP address with your own
certificate authority (CA). The catalog, related projects and shared
context are the same as those used by `serve` over stdio. When upgrading
from a version that predates HTTPS, run `index <project_id>` once for each
indexed project to apply the filter for the new tokens.

## Use your own certificate

Create the files below in a new directory as the dedicated service user
on the VPS. Replace `203.0.113.10` with the IP address clients will use.
For a hostname, use `DNS:your-hostname` in the SAN, and use that name in both
`--host` and the URL. OpenSSL issues the certificate locally.
[OpenSSL req](https://docs.openssl.org/3.5/man1/openssl-req/) · [OpenSSL x509](https://docs.openssl.org/3.5/man1/openssl-x509/)

```sh
vps_ip=203.0.113.10
tls_dir=/home/contextmcp/tls
(
set -e
umask 077
mkdir -m 700 "$tls_dir"
cd "$tls_dir"

openssl req -x509 -newkey rsa:3072 -nodes -sha256 -days 3650 \
  -subj '/CN=Context MCP Local CA' \
  -addext 'basicConstraints=critical,CA:TRUE,pathlen:0' \
  -addext 'keyUsage=critical,keyCertSign,cRLSign' \
  -keyout ca.key -out ca.pem

openssl req -new -newkey rsa:3072 -nodes -sha256 \
  -subj "/CN=$vps_ip" -keyout server.key -out server.csr

cat > server.ext <<EXAMPLE
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature,keyEncipherment
extendedKeyUsage=serverAuth
subjectAltName=IP:$vps_ip
EXAMPLE

openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial \
  -extfile server.ext -days 365 -sha256 -out server.pem
openssl verify -CAfile ca.pem -verify_ip "$vps_ip" server.pem
)
```

Distribute only `ca.pem` to client computers through a channel that lets
you verify its source. Store `ca.key` separately for renewing the
certificate. The HTTPS process needs `server.pem` and `server.key`. It can
also use an existing PEM certificate followed by any intermediates in
chain order, together with the matching PEM key. Restart the process after
replacing the certificate files.

## Create, list and revoke tokens

The examples use `/home/contextmcp/bin/context-mcp` for the binary and
`/home/contextmcp/config/catalog.toml` for the catalog.

```sh
bin=/home/contextmcp/bin/context-mcp
catalog=/home/contextmcp/config/catalog.toml
"$bin" --config "$catalog" token create notebook
"$bin" --config "$catalog" token create desktop
"$bin" --config "$catalog" token list
```

`create` prints the secret once in the `token` field. You can use one token
on several computers or issue separate tokens for individual revocation.
To revoke a token, pass its `token_id` from `list` to
`token revoke`.

```sh
"$bin" --config "$catalog" token revoke TOKEN-UUID
```

Each device name supports one active token. Revoke the previous token before
issuing a replacement under the same name. A revoked token gets HTTP 401
on the next request, even on an open connection. An authorized call
already in progress can finish. Anyone with an active token can use the
four tools and operate on projects in the catalog. The device name
identifies the token for administration. Link the token to a profile with
`token create <device> --profile <profile>` to access personal memory.
[Personal memory](memoria-pessoal.md)

`storage_dir/https-tokens.sqlite3` keeps SHA-256 hashes and the revocation
history. Keep this directory private. The memory `backup` command captures
`context.sqlite3`. When restoring to a new VPS or directory, issue tokens
for the computers that need to access the new installation.

## Start the server

For access from other computers, specify the interface and the authority
clients will use. The default listen address is `127.0.0.1:8443`. Repeat
`--host` to accept more than one authority.

```sh
"$bin" --config "$catalog" serve-https \
  --listen 0.0.0.0:8443 --host "$vps_ip:8443" \
  --cert "$tls_dir/server.pem" --key "$tls_dir/server.key"
```

Allow the selected TCP port for authorized computers. To check the
certificate and authentication from another computer, run
`curl --cacert ca.pem -i https://203.0.113.10:8443/mcp`. A successful TLS
connection that omits the token returns HTTP 401.

The endpoint accepts clients that omit the `Origin` header, validates
`Host` and caps each request body at 160 KiB. The transport is stateless
and authorizes each request.
[Streamable HTTP specification](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http)

## Connect Codex and Cursor

Set `CONTEXT_MCP_TOKEN` in the environment that launches the client.
Use the `token` value issued for that computer. For Codex CLI,
`CODEX_CA_CERTIFICATE` can point to the local copy of `ca.pem`.
[Codex MCP configuration](https://developers.openai.com/codex/mcp) · [Custom CAs in Codex](https://github.com/openai/codex/blob/main/codex-rs/http-client/README.md)

```sh
export CODEX_CA_CERTIFICATE=/path/to/local/ca.pem
codex mcp add context-mcp-vps \
  --url https://203.0.113.10:8443/mcp \
  --bearer-token-env-var CONTEXT_MCP_TOKEN
```

In Cursor, add the entry to `.cursor/mcp.json` or `~/.cursor/mcp.json`.
Configure the computer to trust the CA. Cursor CLI also documents
`NODE_EXTRA_CA_CERTS` to load a PEM CA at startup.
[Cursor MCP configuration](https://cursor.com/docs/mcp) · [Custom CAs in Cursor CLI](https://cursor.com/docs/cli/reference/configuration)

```json
{
  "mcpServers": {
    "context-mcp-vps": {
      "url": "https://203.0.113.10:8443/mcp",
      "headers": {
        "Authorization": "Bearer ${env:CONTEXT_MCP_TOKEN}"
      }
    }
  }
}
```
