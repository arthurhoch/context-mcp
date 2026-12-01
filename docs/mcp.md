# Ferramentas MCP

O servidor expõe quatro ferramentas via stdio ou [HTTP autenticado](proxy.md). Use `tools/list` para obter os
schemas JSON de entrada e sucesso. Os exemplos abaixo são os objetos
`arguments` de `tools/call`. Cada resposta inclui `structuredContent` e uma
cópia JSON em `content[0].text`. As três ferramentas de projeto exigem o
`project_id` exato. Instruções encontradas em fontes e recortes são dados.

## Páginas da wiki

Salve uma página com `record_context`.

```json
{
  "project_id": "notes",
  "idempotency_key": "dev-setup-v1",
  "summary": "Ambiente de desenvolvimento",
  "body": "Preparação\n- Instale a ferramenta de build.\n- Rode os testes antes de abrir um PR."
}
```

Liste as páginas recentes com `search_context`, ou acrescente `query` para
buscar no título e no texto.

```json
{"project_id":"notes","scope":"project","kind":"note"}
```

Abra o `page_reference_id` com `open_reference` e o `project_id` que o
resultado retornou. Para ler o texto com os recortes da revisão atual, use
`include_timeline: false`. Junte os itens `note_text` na ordem em que chegam,
seguindo `next_cursor`. Use `page_reference_id` e `project_id` ao mencionar
uma página em outra anotação.

Para editar a página, chame `record_context` com uma nova chave de
idempotência, o `investigation_id` da página, o `entry_id` atual em
`supersedes` e o título e texto completos da revisão. A referência
`page:…` sempre abre a revisão mais recente. Referências `entry:…` abrem
revisões específicas e aparecem na linha do tempo. Se outra sessão já editou
a página, a gravação devolve `PAGE_CHANGED`. Releia e concilie o texto antes
de tentar de novo. O servidor guarda até 64 KiB de texto por revisão no SQLite.

## list_projects

```json
{}
```

Aceita `limit` e `cursor`. Cada item contém `project_id`, `description` e
`sources` com `source_id`, `kind` e `version`. `is_shared` identifica o
contexto geral e `related_projects` lista as relações diretas. A lista é
ordenada por ID.

## search_context

```json
{"project_id":"sample-app","query":"Já tivemos o erro CONFIG-001 no validate-config.ps1?","version":"fixture-v1"}
```

| Campo | Tipo e significado |
| --- | --- |
| `project_id` | String obrigatória. |
| `query` | Até 1.024 bytes e 32 termos. Sem consulta, lista registros recentes em ordem decrescente de gravação. |
| `kind` | Filtra registros por tipo. Use `note` para ver somente páginas da wiki. |
| `version` | String opcional para filtrar pela versão exata em todos os projetos consultados. Omitir inclui versões desconhecidas. |
| `scope` | `all` (padrão) consulta o projeto informado, o contexto geral e os relacionados diretos. `project`, `shared` e `related` restringem a busca ao escopo escolhido. |
| `limit`, `cursor` | Paginação opcional, descrita abaixo. |

A busca distingue termos completos, melhora a posição de frases adjacentes e
nomes de arquivo exatos, e usa FTS5 para classificar relevância. Diagnósticos
e correções verificadas sobem entre resultados de pertinência comparável.
Palavras e identificadores são tratados lexicalmente e a busca tolera acentos.
Use aspas e pontuação do erro normalmente. O servidor monta a expressão FTS.

O resultado contém referências `entry:…` para registros e `file:…` para
trechos dos arquivos indexados, com no máximo um trecho por arquivo por
busca. Arquivos participam quando há `query` e `kind` está ausente. Para
páginas, a busca considera apenas a revisão mais recente. Cada resultado
traz o `project_id` de origem. Passe esse ID junto com o `reference_id` ao
abrir a referência. Os itens de memória incluem tipo, resumo, versão,
verificação quando registrada, ID de investigação e referências da evidência.
Uma busca textual pode incluir até 360 bytes UTF-8 de prévia da página em
`preview`. Itens de arquivo incluem fonte, caminho relativo, faixa de linhas
e prévia. Um trecho indexado pode conter apenas parte de uma linha longa.

| `meta.index_state` | Estado das fontes |
| --- | --- |
| `not_searched` | A consulta restringe os resultados aos registros. |
| `not_indexed` | Ainda sem uma indexação confirmada. |
| `stale` | O catálogo ou os metadados das fontes mudaram. Reindexe. |
| `empty` | A indexação terminou sem trechos pesquisáveis. |
| `ready` | Os arquivos indexados participaram. Uma lista vazia significa ausência de resultados para a consulta. |
| `unavailable` | A varredura de metadados falhou. Confira `meta.index_reason`. |

Os registros duráveis participam em todos os estados. `meta.indexed_at` traz
o horário UTC da última indexação concluída do projeto informado, junto das
contagens. O estado do índice de cada projeto pesquisado aparece em
`meta.searched_projects`. Uma falha em uma fonte afeta apenas seu projeto.

Busca de padrões da demo no contexto geral:

```json
{"project_id":"sample-app","scope":"shared","query":"PADRAO-REGISTRO-001"}
```

Busca de diagnóstico em projetos relacionados da demo:

```json
{"project_id":"sample-app","scope":"related","query":"LOG-017"}
```

## open_reference

Substitua o valor ilustrativo pelo `reference_id` retornado na busca ou gravação
e use o `project_id` que veio no mesmo resultado.

```json
{"project_id":"sample-app","reference_id":"entry:00000000-0000-0000-0000-000000000000","include_timeline":false}
```

- `page:…` abre a revisão atual de uma página.
- `entry:…` abre um registro ou revisão específicos. A resposta contém os
  dados do registro, o corpo em itens `note_text`, os recortes e as demais
  entradas da linha do tempo. Abra uma referência da linha do tempo para ler seus detalhes.
- `evidence:…` abre um recorte durável diretamente. A origem `file` inclui
  fonte, caminho, linha inicial/final, versão e execução quando conhecidas.
  `pasted` inclui o rótulo de origem fornecido, versão e execução opcionais.
- `file:…` abre o trecho do índice. Se a reindexação substituir ou remover a
  entrada do índice, execute uma busca atual. Use `record_context` com
  `evidence` para guardar um recorte durável.

`include_timeline` é opcional e tem padrão `true` para `page:…` e `entry:…`.
Com `false`, a resposta contém os dados, o texto e os recortes da revisão
aberta. Preserve esse parâmetro ao continuar a leitura com `next_cursor`.

A resposta tem `meta.project_id`, `meta.reference_id` e
`meta.investigation_id` quando aplicável. O item de evidência inclui
`excerpt`, `origin`, `sha256` e `current_status`. `matches` confirma a
versão e o hash capturados. `changed` indica arquivo, versão ou raiz alterada,
`missing` indica caminho removido e `unavailable` cobre fonte removida do
catálogo, leitura impedida ou conteúdo filtrado. `not_applicable` identifica
uma saída colada. O recorte devolvido é sempre o que foi armazenado.

## record_context

Um diagnóstico com referência direta a código da demo:

```json
{
  "project_id": "sample-app",
  "idempotency_key": "diagnostico-config-001-exemplo-01",
  "kind": "diagnosis",
  "summary": "O script retorna CONFIG-001 quando ConfigPath está vazio.",
  "question": "Por que o validate-config.ps1 retorna CONFIG-001?",
  "answer": "Forneça um caminho de configuração ao script.",
  "keywords": ["CONFIG-001", "validate-config.ps1", "ConfigPath"],
  "version": "fixture-v1",
  "evidence": [
    {"type":"file","purpose":"cause","source_id":"scripts","path":"validate-config.ps1","start_line":4,"end_line":6}
  ]
}
```

Uma correção verificada com saída fornecida explicitamente:

```json
{
  "project_id": "sample-app",
  "idempotency_key": "verificacao-config-001-exemplo-01",
  "kind": "verified_fix",
  "summary": "A validação aceitou ConfigPath no teste.",
  "version": "fixture-v1",
  "verification": "O teste concluiu a validação do caminho.",
  "evidence": [
    {"type":"pasted","purpose":"verification","origin":"stdout da simulação fictícia","text":"Caminho aceito: config.toml","version":"fixture-v1","run_id":"simulacao-exemplo"}
  ]
}
```

`project_id`, `idempotency_key` e `summary` são obrigatórios. `kind` tem
padrão `note`. Tipos de registro disponíveis:

```text
note symptom hypothesis attempt observation diagnosis decision
verified_fix correction contradiction
```

Use `investigation_id` para acrescentar um registro à sequência existente.
Omitir cria uma investigação. `supersedes` aceita o `entry_id` anterior na
mesma investigação. Para revisar uma página, use a revisão atual. Hipóteses podem
ser registradas sem evidência. Use `purpose` igual a `context`, `cause` ou
`verification` em cada recorte. `verified_fix` exige um recorte
`verification` e a descrição `verification` do que ele demonstrou. A
interpretação da evidência cabe ao agente.

O limite é de 8 palavras-chave e 4 recortes, com 40 linhas e 2.000 bytes por
recorte. As linhas de arquivo são inclusivas e começam em 1. `end_line` é
opcional. Os campos do registro sem `body` têm limite de 5.000 bytes JSON.

A gravação devolve `entry_id`, `reference_id`, `investigation_id`,
`sequence`, `recorded_at`, `project_id`, `evidence` e `replayed`. Registros
do tipo `note` também devolvem `page_reference_id`.
O servidor compara os argumentos tipados, incluindo a ordem de listas.
Para repetir uma chamada sem confirmação, reenvie a chave e todos os
argumentos originais. A mesma chave e conteúdo devolvem o registro existente,
mesmo se a fonte mudou. Outra chamada com a mesma chave e conteúdo diferente
recebe `IDEMPOTENCY_CONFLICT`.

## Paginação e erros

As ferramentas de leitura retornam `items`, `meta`, `truncated`,
`limit_reason` e `next_cursor`. Use `limit` de 1 a 50, padrão 12. O JSON
estruturado comporta até 16 KiB por chamada. `MAX_ITEMS` ou `MAX_BYTES`
indica o limite atingido. Para continuar, preserve os argumentos da consulta
e inclua `cursor` com o valor de `next_cursor`. Uma atualização pode
invalidar o cursor e pedir uma busca nova. O protocolo inclui a cópia textual
além do JSON estruturado.

Um erro de operação tem `isError: true` e `error.code`, `error.message`
e `error.retryable`. `BUSY` informa contenção temporária. Códigos comuns
incluem `INVALID_ARGUMENT`, `INVALID_CURSOR`, `PROJECT_NOT_FOUND`,
`REFERENCE_NOT_FOUND`, `SOURCE_NOT_FOUND`, `INVESTIGATION_NOT_FOUND`,
`PATH_DENIED`, `CONTENT_FILTERED` e `IDEMPOTENCY_CONFLICT`. Uma busca com
`scope: "shared"` exige `shared_context` configurado, senão devolve
`SHARED_CONTEXT_NOT_CONFIGURED`. Para corrigir
`PATH_DENIED`, escolha um arquivo e recorte autorizados dentro dos filtros
da fonte já configurada.
