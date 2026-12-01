# Regras de negócio e coordenação

O contexto automático combina regras publicadas no catálogo com o
`project_id` do repositório em que o agente está rodando. Cada projeto tem
seu próprio `.context-mcp.toml`. O hook encontra esse arquivo a partir do
diretório de trabalho, até a raiz Git, e envia o ID exato ao servidor.

## Publicar regras no catálogo

Use o mesmo formato nas três situações:

```toml
[[business_rules]]
id = "validar-configuracao"
version = "1"
text = "Valide a configuração antes de iniciar o serviço."
```

| Local da declaração | Alcance |
| --- | --- |
| TOML global do catálogo | Todos os projetos. |
| TOML de um projeto com `public = true` | Todos os projetos autenticados no catálogo, com a origem identificada. |
| TOML de um projeto | Esse projeto. |

Os IDs são únicos no catálogo. A versão é obrigatória e o texto pode ter até
600 bytes por regra. O catálogo rejeita combinações que ultrapassem 8.000 bytes
de regras e metadados para um projeto. Reinicie o processo compartilhado
após editar ou publicar regras. As próximas chamadas recebem a versão nova,
independentemente da indexação de arquivos. `shared_context` e os projetos
relacionados continuam disponíveis na busca de documentação e investigações.
[Demo global](../examples/demo/catalog.toml) · [Demo pública](../examples/demo/tools.toml) · [Demo de projeto](../examples/demo/sample-app.toml)

As regras de negócio são publicadas pelo operador do catálogo.
`record_context` continua registrando descobertas e decisões como memória
pesquisável. Use o [AGENTS.md de exemplo](../examples/agent-project/AGENTS.md)
para comportamento do agente e uso das evidências.

## Instalar os hooks em cada repositório

Para usar o mesmo perfil de memória pessoal e os hooks em todos os
repositórios, siga a [instalação por usuário](memoria-pessoal.md).

Copie o [modelo de projeto](../examples/agent-project), mesclando os hooks
e instruções com os arquivos existentes. Troque o `project_id` de
`.context-mcp.toml` pelo ID cadastrado para o repositório. Deixe
`context-mcp` no PATH dos clientes ou use o caminho absoluto nos hooks.

Disponibilize `CONTEXT_MCP_URL` e `CONTEXT_MCP_TOKEN` no ambiente em que os
clientes iniciam. Use a URL pública do MCP, como
`https://context.exemplo.com/mcp`, e o token emitido para o computador.
Configure também o [servidor MCP do Codex ou Cursor](proxy.md#clientes)
para o agente usar as ferramentas de busca e evidência durante o trabalho.
Em uma instalação local, o comando de cada hook pode usar
`context-mcp --config /caminho/catalog.toml hook codex` ou `hook cursor`.

- **Codex.** Autorize os hooks do repositório. `UserPromptSubmit` consulta e
  injeta as regras em cada envio. O modelo de configuração carrega as regras,
  as instruções da wiki e o perfil vinculado novamente no `SessionStart` após
  compactar a conversa. `Stop` libera a reserva do turno.
  [Hooks do Codex](https://learn.chatgpt.com/docs/hooks)
- **Cursor.** Abra o repositório como workspace confiável. `sessionStart`
  entrega contexto quando disponível. Antes de cada prompt, `beforeSubmitPrompt`
  atualiza o arquivo local `.cursor/rules/context-mcp.generated.mdc` com
  `alwaysApply: true` quando as regras mudam. O AGENTS.md orienta a leitura
  desse arquivo caso ele ainda não apareça no contexto. `stop` ou `sessionEnd`
  libera a reserva.
  Adicione `/.cursor/rules/context-mcp.generated.mdc` ao `.gitignore` do
  repositório consumidor.
  [Hooks do Cursor](https://cursor.com/docs/hooks) · [Regras do Cursor](https://cursor.com/docs/rules)

Em uma automação, instale os mesmos hooks, o binário e as credenciais no
ambiente que executa o agente. O projeto com hooks autorizados bloqueia o
envio normal quando a consulta falha ou a tarefa está reservada.

## Consulta e gravação de páginas

Com um `project_id` definido e o servidor MCP conectado, o Codex recebe
instruções no envio do prompt. O Cursor recebe as mesmas instruções na
sessão e na regra gerada do projeto. Para retomar sem um assunto definido, o
fluxo começa pelas páginas recentes do projeto. Se houver um ticket, o agente
busca pelo ID e o inclui nos termos da anotação. Para ler a página atual,
o agente usa a referência estável e pode pular o histórico. O agente usa
`record_context` para guardar decisões, procedimentos e próximos passos e
reabre a página se outra sessão tiver revisado o texto durante a edição.
[Exemplos das chamadas MCP](mcp.md#páginas-da-wiki)

## Coordenação automática de tarefas

No envio, cada hook reserva a combinação de projeto e tarefa na VPS. Por
padrão, textos iguais após normalizar espaços identificam a mesma tarefa.
Use `[task:ID-DO-TICKET]` no início dos prompts para coordenar duas sessões
do mesmo ticket com descrições diferentes. Uma segunda sessão que tente
reservar a mesma chave recebe o aviso de tarefa em andamento. Tarefas com
outras chaves e outros projetos seguem independentemente.

A reserva expira em 30 minutos após o envio para permitir a retomada quando
um cliente fecha abruptamente. Sessões longas podem ultrapassar a reserva.
O servidor guarda identificadores derivados por hash, o tipo de cliente e a
expiração, em `storage_dir/coordination.sqlite3`. O hook envia a impressão
digital do prompt ou ticket. O texto do prompt fica no cliente. As reservas
ficam separadas do backup da memória.

O hook e as ferramentas usam o mesmo token revogável. O endpoint de
coordenação é `POST /agent-context`. Use as [rotas do proxy](proxy.md)
para encaminhar a coordenação e a memória pessoal. O comando local `hook`
aceita o evento JSON do cliente pela entrada padrão e escreve a resposta
JSON na saída padrão.
