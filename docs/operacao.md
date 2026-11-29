# Configuração e operação

## Catálogo

Passe `--config <catalog.toml>` a `validate`, `index`, `serve`, `export` e `backup`.
Use o mesmo catálogo para [`serve-http` e administração de tokens](proxy.md).
Os [hooks de agentes](agentes.md) usam as regras de negócio do catálogo.
Os campos globais são `config_version = 1`, `projects_dir` e `storage_dir`.
Use disco local para `storage_dir`, fora dos repositórios e das raízes
indexadas. Cada arquivo `.toml` em `projects_dir` declara um `id` estável,
`description` e até 12 blocos `[[sources]]` com `id`, `root`, `kind`,
`include`, `exclude` opcional e `version` opcional. IDs começam com letra
minúscula ASCII ou dígito e podem usar hífen e sublinhado, até 48 bytes.

Os caminhos relativos usam o diretório do TOML onde aparecem. Espaços são
permitidos. Use caminhos nativos e globs com `/`. No Windows, as aspas
simples do TOML preservam as barras invertidas. Os filtros são insensíveis a
maiúsculas. Para referências diretas, copie o nome e a capitalização do
arquivo. Para evitar até a visita a uma árvore, exclua o diretório e seu
conteúdo, como `["**/arquivos-antigos", "**/arquivos-antigos/**"]`.

| Exemplo | Uso |
| --- | --- |
| [Demo](../examples/demo/catalog.toml) | O comando `demo` monta este catálogo e suas fontes fictícias em outro diretório. |
| [Windows](../examples/catalog-windows/catalog.toml) | Exemplos para [pw-autonomo](../examples/catalog-windows/projects/pw-autonomo.toml) e [pw-coletor144](../examples/catalog-windows/projects/pw-coletor144.toml) com as raízes solicitadas. |
| [macOS/Linux](../examples/catalog-macos/catalog.toml) | Exemplo com [Quarkus, Angular e Rust](../examples/catalog-macos/projects/app.toml). Em Linux, ajuste as raízes para caminhos como `/home/exemplo/projetos/backend/src`. |

Em `pw-autonomo`, `manual-de-envio` ilustra uma fonte que aponta somente para
uma subpasta do acervo. Substitua o caminho ilustrativo e `guia-revisao-exemplo`
pela revisão do material. Os exemplos deixam as versões do código dos dois
projetos PW em aberto. Para logs, configure uma raiz estreita e arquivos
escolhidos com `kind = "logs"`. Veja a [fonte de logs da demo](../examples/demo/pw-fixture.toml).

### Contexto geral e projetos relacionados

No TOML global, indique o ID de um projeto do catálogo:

```toml
shared_context = "geral"
```

Use `geral` para padrões de código, decisões comuns e guias de operação.
Ele aceita fontes como qualquer projeto e pode ter apenas registros no
SQLite. Para buscar documentos, indexe as fontes com
`context-mcp --config catalog.toml index geral`. Para registrar uma decisão
de alcance geral, passe `project_id = "geral"` a `record_context`.

No TOML de um projeto, antes dos blocos `[[sources]]`, indique até 12 outros
projetos para incluir em suas buscas:

```toml
related_projects = ["pw-utilitarios"]
```

Cada relação vale na direção em que foi declarada. A busca segue apenas
relações diretas e inclui o contexto geral uma vez. Os dois campos são
opcionais. Reinicie os servidores para carregar alterações no catálogo.
Cada projeto mantém as próprias fontes, versões, referências e registros.
Clientes com acesso ao servidor podem apontar chamadas diretamente para
qualquer projeto do catálogo. As relações definem o alcance da busca padrão.
[Exemplo de contexto geral](../examples/demo/geral.toml) · [Exemplo de relação](../examples/demo/pw-fixture.toml)

Em Windows PowerShell, com a toolchain instalada e ferramentas C nativas:

```powershell
cargo build --locked
$bin = Join-Path (Get-Location) 'target\debug\context-mcp.exe'
$demo = Join-Path ([System.IO.Path]::GetTempPath()) ("context-demo-" + [guid]::NewGuid())
$created = & $bin demo $demo | ConvertFrom-Json
$catalog = Join-Path $demo 'catalog.toml'
& $bin --config $catalog validate
& $bin --config $catalog index pw-fixture
& $bin --config $catalog index geral
& $bin --config $catalog index pw-utilitarios
& $bin --config $catalog export pw-fixture $created.investigation_id
codex mcp add context-mcp -- $bin --config $catalog serve
```

Exemplo do Cursor com caminhos Windows:

```json
{
  "mcpServers": {
    "context-mcp": {
      "command": "C:\\Ferramentas\\context-mcp.exe",
      "args": ["--config", "C:\\ContextMcp\\catalog.toml", "serve"]
    }
  }
}
```

## Índice e fonte atual

`index <project_id>` varre os candidatos aceitos, calcula SHA‑256 e troca só
os arquivos novos, alterados ou removidos quando a configuração é a mesma.
Use `index <project_id> --rebuild` para substituir todo o índice do projeto.
Após mudar raízes, filtros ou rótulos de versão, reinicie os servidores para
recarregar o catálogo e reindexe o projeto. O estado e o horário UTC ficam
no SQLite. A busca compara os caminhos, tamanhos e horários de modificação
atuais com os da última indexação. Uma edição que preserve esses metadados
pode exigir reindexação explícita. Abrir uma referência compara o SHA‑256
do arquivo inteiro, inclusive quando o arquivo tem mudanças locais em Git.

O índice aceita texto em UTF-8 e UTF‑16 com BOM, com extensões conhecidas de
código e documentação. Logs usam uma lista própria de extensões. A varredura
ignora links simbólicos abaixo da raiz, nomes de credenciais, arquivos e
diretórios ocultos, diretórios de logs em fontes de código/docs, diretórios de
build e extensões binárias. A política de conteúdo descarta dados binários e
padrões comuns de segredo, inclusive em saídas coladas e campos da memória.
A filtragem é heurística. Escolha material autorizado e mantenha a base e os
backups privados. O arquivo SQLite guarda texto local em claro.

Cada arquivo pode ter até 1 MiB. Cada varredura permite até 100 mil entradas,
20 mil candidatos, 256 MiB de arquivos elegíveis e 128 MiB de texto novo ou
alterado. Se esses limites forem atingidos ou se a fonte falhar durante a
leitura, refine as raízes e refaça o índice. Uma raiz inteira indisponível deixa
a busca na memória disponível. Remova a fonte do catálogo e reindexe se ela
não fizer mais parte do projeto. Referências capturadas mantêm o histórico.

## Concorrência

Um processo por cliente, quatro operações de I/O admitidas por processo e
até três segundos de espera por contenção no SQLite. Os clientes compartilham
`context.sqlite3` sob o mesmo `storage_dir`. Cada operação usa sua própria
conexão, com WAL e sincronização FULL. Se houver conflito na geração do índice,
só a geração confirmada fica visível. As gravações de memória, os recortes e
o índice de busca desses registros são confirmados juntos. Mantenha o ID do
projeto estável para recuperar sua memória após reiniciar ou restaurar.

O projeto usa `rmcp` e Tokio para o protocolo e para isolar o I/O bloqueante.
Axum, axum-server e Rustls implementam a escuta HTTPS. Getrandom fornece
entropia do sistema para emitir tokens.
`rusqlite` traz SQLite com FTS5 e a operação de snapshot. `cap-std` e
`cap-fs-ext` limitam a leitura por diretório e impedem seguir links nas fontes.
`globset` e `regex` implementam filtros. Serde, JSON, TOML e Schemars cobrem
configuração e schemas. SHA‑256 identifica conteúdo e UUID gera IDs. Clap
define os comandos. Em Unix, `libc` fornece a opção de abertura sem bloqueio.

## Exportação Markdown

`context-mcp --config catalog.toml export <project_id> <investigation_id>`
escreve Markdown em stdout. A linha do tempo segue a ordem de gravação e
inclui referências, data UTC, versões, revisões, perguntas, respostas e
verificações disponíveis. Cada evidência mostra a origem, o recorte histórico
e o hash capturado. Para artefatos de arquivo, o hash corresponde ao arquivo
inteiro no momento da captura. Para saída colada, corresponde ao texto colado.
A exportação lê uma visão consistente do SQLite, inclusive com as fontes
originais indisponíveis. O arquivo gerado contém os recortes históricos.

## Backup e restauração

Use diretórios novos com pais existentes. A operação SQLite `VACUUM INTO`
captura um snapshot consistente, incluindo commits presentes no WAL.
`restore` verifica a identificação, a versão de schema e a integridade básica
da cópia antes de gravar a base restaurada. Os snapshots contêm memória,
evidências e índice dos projetos. Use o [backup separado de perfis](memoria-pessoal.md#acesso-e-backup)
para a memória pessoal. Guarde também os TOMLs para reabrir o mesmo catálogo.
As fontes ficam no filesystem. Caso a localização das fontes mude, corrija
as raízes e reindexe. O recorte histórico registra a origem capturada.
[SQLite Online Backup](https://sqlite.org/backup.html)

Com a demo do README:

```sh
"$bin" --config "$demo/catalog.toml" backup "$demo/backup"
"$bin" restore "$demo/backup" "$demo/restored"
cat > "$demo/restored.toml" <<'TOML'
config_version = 1
projects_dir = "projects"
storage_dir = "restored"
shared_context = "geral"
TOML
"$bin" --config "$demo/restored.toml" validate
"$bin" --config "$demo/restored.toml" serve
```

Conecte um cliente a `restored.toml` e repita a pergunta sobre PW-MOEDA-042.
O teste abaixo confirma a recuperação de uma gravação ainda no WAL e de seu
recorte, além da independência dos bancos após restaurar.

```sh
cargo test --locked --test stdio online_backup_includes_wal_and_restores_to_independent_storage
```
