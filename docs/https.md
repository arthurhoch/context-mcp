# HTTPS na VPS com tokens por computador

`serve-https` publica as quatro ferramentas MCP por Streamable HTTP no
endpoint `/mcp`. O binário termina TLS e valida `Authorization: Bearer` em
cada requisição. A VPS pode usar um endereço IP e uma autoridade
certificadora (CA) criada por você. O catálogo, os projetos relacionados e
o contexto geral são os mesmos que o comando `serve` usa via stdio.
Ao atualizar de uma versão anterior ao HTTPS, rode `index <project_id>`
uma vez em cada projeto indexado para aplicar o filtro dos novos tokens.

## Certificado próprio

Como usuário dedicado ao processo da VPS, crie os arquivos abaixo em um
diretório novo. Troque `203.0.113.10` pelo IP que os clientes usarão. Se
usar um nome, use `DNS:seu-nome` no SAN e informe o mesmo nome em
`--host` e na URL. O OpenSSL é usado localmente para emitir o certificado.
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

cat > server.ext <<EOF
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature,keyEncipherment
extendedKeyUsage=serverAuth
subjectAltName=IP:$vps_ip
EOF

openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial \
  -extfile server.ext -days 365 -sha256 -out server.pem
openssl verify -CAfile ca.pem -verify_ip "$vps_ip" server.pem
)
```

Distribua apenas `ca.pem` para os computadores clientes, por um canal que
permita confirmar sua origem. Guarde `ca.key` separadamente para renovar
o certificado. O processo de HTTPS precisa de `server.pem` e `server.key`.
Também pode receber um certificado PEM já emitido, seguido dos intermediários
na ordem da cadeia, com a chave PEM correspondente. Reinicie o processo
depois de trocar os arquivos do certificado.

## Criar, listar e revogar tokens

Os exemplos assumem o binário em `/home/contextmcp/bin/context-mcp` e o
catálogo em `/home/contextmcp/config/catalog.toml`.

```sh
bin=/home/contextmcp/bin/context-mcp
catalog=/home/contextmcp/config/catalog.toml
"$bin" --config "$catalog" token create notebook
"$bin" --config "$catalog" token create desktop
"$bin" --config "$catalog" token list
```

`create` imprime o segredo uma vez em `token`. Guarde-o no computador
correspondente. Use o `token_id` de `list` para revogar:

```sh
"$bin" --config "$catalog" token revoke UUID-DO-TOKEN
```

Cada nome de dispositivo aceita um token ativo. Para emitir outro com o
mesmo nome, revogue o anterior. O token revogado recebe HTTP 401 na próxima
requisição, inclusive em uma conexão já aberta. Uma chamada autorizada que
já estava em andamento pode terminar. Quem possui um token ativo tem acesso
às quatro ferramentas e pode operar sobre os projetos do catálogo. O nome do
dispositivo identifica o token para administração.
Vincule o token a um perfil com `token create <dispositivo> --profile <perfil>`
para acessar a [memória pessoal](memoria-pessoal.md).

`storage_dir/https-tokens.sqlite3` guarda hashes SHA-256 e o histórico de
revogação. Mantenha esse diretório privado. O `backup` da memória captura
`context.sqlite3`. Ao restaurar em uma VPS ou diretório novo, emita tokens
para os computadores que devem acessar a nova instalação.

## Iniciar o servidor

Para acesso por outros computadores, indique a interface e a autoridade
que os clientes usarão. O endereço de escuta padrão é `127.0.0.1:8443`.
Repita `--host` para aceitar mais de uma autoridade.

```sh
"$bin" --config "$catalog" serve-https \
  --listen 0.0.0.0:8443 --host "$vps_ip:8443" \
  --cert "$tls_dir/server.pem" --key "$tls_dir/server.key"
```

Libere a porta TCP escolhida para os computadores autorizados. Para
conferir o certificado e a autenticação de outro computador, execute
`curl --cacert ca.pem -i https://203.0.113.10:8443/mcp`. Uma conexão TLS
bem-sucedida sem token retorna HTTP 401.

O endpoint aceita clientes sem cabeçalho `Origin`, valida `Host` e limita
cada corpo a 160 KiB. O transporte é sem sessão MCP persistente, com
autorização por requisição. [Especificação Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http)

## Conectar o Codex e o Cursor

Disponibilize `CONTEXT_MCP_TOKEN` no ambiente em que o cliente é iniciado.
Use o valor de `token` emitido para aquele computador. Para o Codex CLI,
`CODEX_CA_CERTIFICATE` pode apontar para a cópia local do `ca.pem`.
[Configuração MCP do Codex](https://developers.openai.com/codex/mcp) · [CA personalizada no Codex](https://github.com/openai/codex/blob/main/codex-rs/http-client/README.md)

```sh
export CODEX_CA_CERTIFICATE=/caminho/local/ca.pem
codex mcp add context-mcp-vps \
  --url https://203.0.113.10:8443/mcp \
  --bearer-token-env-var CONTEXT_MCP_TOKEN
```

No Cursor, adicione a entrada a `.cursor/mcp.json` ou `~/.cursor/mcp.json`.
Configure a confiança na CA no computador. O Cursor CLI também documenta
`NODE_EXTRA_CA_CERTS` para carregar uma CA em PEM ao iniciar.
[Configuração MCP do Cursor](https://cursor.com/docs/mcp) · [CA no Cursor CLI](https://cursor.com/docs/cli/reference/configuration)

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
