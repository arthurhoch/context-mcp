# Memória pessoal privada

Um perfil na sua VPS reúne preferências, aprendizados, regras de legibilidade,
padrões de arquitetura e requisitos mínimos. Cada computador recebe um token
revogável ligado ao mesmo perfil. Os dados ficam em
`storage_dir/personal/personal.sqlite3`. A busca MCP, as investigações, o projeto
`geral` e os arquivos de regras do Cursor ficam separados dessa base.

## Configurar o perfil

Na VPS, atualize o binário, inclua `/personal-memory` na
[configuração do proxy](proxy.md) e reinicie o serviço. Crie um perfil e emita
um token para cada computador.

```sh
context-mcp --config /srv/context-mcp/catalog.toml personal create profile-example
context-mcp --config /srv/context-mcp/catalog.toml token create profile-example-notebook --profile profile-example
context-mcp --config /srv/context-mcp/catalog.toml token create profile-example-desktop --profile profile-example
```

Cada perfil começa com [padrões de engenharia editáveis](../examples/personal-defaults.toml).
Eles incluem legibilidade, verificação, configuração e arquitetura para Rust,
TypeScript, Java, Python, Go e PowerShell. Use `personal create profile-example --empty`
para começar com o perfil vazio. Preferências e aprendizados entram quando são
gravados.

Tokens antigos continuam funcionando para o catálogo e só recebem memória pessoal
depois de serem substituídos por tokens com `--profile`. Se quiser manter o mesmo
nome de dispositivo, revogue o token anterior antes de emitir o novo. Revogar um
computador preserva o acesso dos demais.

Em cada computador, instale o binário atualizado e forneça ao editor
`CONTEXT_MCP_URL` (a URL HTTPS terminada em `/mcp`) e `CONTEXT_MCP_TOKEN` (o token
daquele computador). As ferramentas de projeto continuam disponíveis com a
[configuração MCP do editor](proxy.md#clientes).

## Ativar em todos os projetos

Instale os hooks na configuração do usuário. Mescle as entradas com as que
já usa e mantenha uma única instalação do hook `context-mcp` para cada evento.
Se houver uma cópia dos mesmos hooks no projeto, retire as entradas duplicadas.
Use o caminho absoluto do binário se o editor não o encontrar no PATH.

| Cliente | Arquivo do usuário | Modelo |
| --- | --- | --- |
| Codex | `$CODEX_HOME/hooks.json` (por padrão `~/.codex/hooks.json`) | [hooks.json do Codex](../examples/agent-project/.codex/hooks.json) |
| Cursor | `~/.cursor/hooks.json` | [hooks.json do Cursor com `--user`](../examples/agent-user/cursor-hooks.json) |

No Codex, revise e autorize o hook em `/hooks`. O modelo consulta o perfil a
cada prompt e após a compactação da conversa. No Cursor desktop, a consulta
privada ocorre ao abrir uma conversa, pelo evento assíncrono `sessionStart`.
Abra um chat novo para carregar
alterações no perfil. Dentro de um chat aberto, peça ao agente para consultar
`context-mcp personal list` se precisar da versão atual. O Cursor não aguarda
o `sessionStart` para enviar o primeiro prompt. [Hooks do Codex](https://learn.chatgpt.com/docs/hooks) · [Hooks do Cursor](https://cursor.com/docs/hooks#sessionstart)

Os padrões sem restrição de projeto valem também em repositórios sem cadastro.
Os hooks reconhecem linguagens pelos manifestos na raiz do workspace. Quando
quiser controlar a seleção, declare os IDs de linguagem no `.context-mcp.toml`.
Em monorepos, liste as linguagens que devem participar. Com um `project_id`
cadastrado, a consulta também inclui entradas específicas desse projeto e
coordena o trabalho entre agentes. No hook de usuário do Cursor com vários
workspaces abertos, a consulta usa apenas as entradas sem escopo, até haver
um único workspace.

Em repositórios sem ID cadastrado, uma indisponibilidade da VPS permite
continuar o chat sem a memória pessoal. Projetos vinculados mantêm a
validação de regras e reservas antes de enviar um prompt.

```toml
project_id = "meu-projeto"
languages = ["rust", "typescript"]
```

Omita `project_id` se só precisar declarar linguagens. Os quatro comandos MCP
mantêm o contrato de projeto existente.

## Gravar e consultar

O agente recebe a orientação para gravar um item quando você pedir para
lembrá-lo. Por exemplo, diga “Guarde na minha memória pessoal que prefiro
exemplos com dados sintéticos”. O agente usa a CLI com o token do computador.
A captura exige uma gravação explícita e não percorre o histórico do chat.

Entrada sem `--project` aplica-se a todos os projetos. Entrada sem
`--language` vale para qualquer linguagem. Combine os filtros para restringir
o alcance. O ID identifica a entrada dentro do perfil. Gravar o mesmo ID
atualiza texto e escopo.

```sh
context-mcp personal set exemplos preference <<'EOF'
Prefiro exemplos que mostrem um cenário reproduzível com dados sintéticos.
EOF

context-mcp personal set isolamento learning <<'EOF'
Ao diagnosticar falhas intermitentes, compare primeiro as execuções pelo mesmo identificador.
EOF

context-mcp personal set arquitetura-rust architecture --language rust <<'EOF'
Separe transportes da lógica de domínio. Mantenha transações SQLite curtas.
EOF

context-mcp personal set testes-importacao minimum-requirement --project meu-projeto <<'EOF'
Ao alterar a importação, verifique o reprocessamento idempotente do mesmo lote.
EOF

context-mcp personal list
context-mcp personal delete isolamento
```

Use `readability` para regras de legibilidade. Cada texto pode ter até 1.200
bytes. `personal list` retorna 20 itens por página. Se retornar
`next_after`, passe esse valor com `personal list --after ID`. O contexto
automático tem um orçamento de 8.000 bytes. Preferências e padrões aparecem
antes dos aprendizados, e entradas específicas aparecem antes das gerais
dentro desses grupos.

Para uma instalação no próprio computador, as operações administrativas
usam `--config /caminho/catalog.toml personal --profile profile-example`. Acrescente a
ação, como `list` ou `set`. Para carregar o perfil sem HTTP, configure
`context-mcp --config /caminho/catalog.toml hook codex --profile profile-example`
ou o comando equivalente do Cursor, conservando `--user` no hook de usuário
do Cursor. O modo MCP stdio permanece disponível.

## Acesso e backup

O servidor identifica o perfil pelo token, que permite ler e editar suas
entradas. O operador da VPS também tem acesso ao banco. O texto fica
em claro no SQLite, em um diretório privado. As entradas injetadas passam
a fazer parte do contexto da conversa do editor. Guarde preferências e
aprendizados, evitando credenciais e material que não deve chegar ao modelo.

O `backup` de investigações não inclui perfis nem tokens. Para migrar ou
fazer backup do perfil, faça uma cópia privada de
`storage_dir/personal/personal.sqlite3` com o mecanismo de backup do SQLite
ou com o serviço e os comandos de escrita parados. Ao restaurar, mantenha
o diretório `personal` privado e emita novos tokens ligados aos perfis.
