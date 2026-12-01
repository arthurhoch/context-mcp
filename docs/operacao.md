# Configuration and operation

<a name="catálogo"></a>

## Catalog

Pass `--config <catalog.toml>` to `validate`, `index`, `serve`, `export`, and
`backup`. Use the same catalog for [`serve-http` and token management](proxy.md).
The [agent hooks](agentes.md) use business rules from the catalog. Global
fields are `config_version = 1`, `projects_dir`, and `storage_dir`. Put
`storage_dir` on a local disk outside repositories and indexed roots. Each
`.toml` file in `projects_dir` declares a stable `id`, a `description`, and up
to 12 `[[sources]]` blocks with `id`, `root`, `kind`, `include`, and optional
`exclude` and `version` fields. IDs start with a lowercase ASCII letter or
digit, may include hyphens and underscores, and can be up to 48 bytes long.

Relative paths resolve from the directory of the TOML file where they appear.
Paths may contain spaces. Use native paths and `/` in globs. On Windows,
single-quoted TOML strings preserve backslashes. Filters are case-insensitive.
When making a direct reference, copy the filename and its capitalization.
To skip an entire subtree, exclude the directory and its contents, for
example `["**/arquivos-antigos", "**/arquivos-antigos/**"]`.

| Example | Use |
| --- | --- |
| [Notebook](../examples/notebook/catalog.toml) | Minimal catalog without file sources. |
| [Demo](../examples/demo/catalog.toml) | The `demo` command generates notes, files, and a sample investigation. |
| [Windows](../examples/catalog-windows/catalog.toml) | [app-example](../examples/catalog-windows/projects/app-example.toml) and [worker-example](../examples/catalog-windows/projects/worker-example.toml) use sample paths. |
| [macOS/Linux](../examples/catalog-macos/catalog.toml) | Sample [code and documentation](../examples/catalog-macos/projects/app.toml) sources. On Linux, use paths such as `/home/example/projects/app/src`. |

A project can contain only pages stored in SQLite. For logs, configure a
root and select files with `kind = "logs"`. [Demo configuration](../examples/demo/sample-app.toml)

<a name="contexto-geral-e-projetos-relacionados"></a>

### Shared context and related projects

Set the ID of a catalog project in the global TOML.

```toml
shared_context = "geral"
```

Use `geral` for coding standards, decisions that apply across projects, and
operational guides. It accepts sources like any project and can consist
entirely of entries stored in SQLite. To search its documents, index its
sources with `context-mcp --config catalog.toml index geral`. To record a
decision that applies across projects, pass `project_id = "geral"` to
`record_context`.

In a project's TOML file, list up to 12 other projects before the
`[[sources]]` blocks to include them in its searches.

```toml
related_projects = ["tools"]
```

Each relationship applies in the direction specified. Search follows only
direct relationships and includes the shared context once. Both fields are
optional. Restart the servers to load catalog changes. Each project has its
own sources, versions, references, and entries. Clients with server access
can target any project in the catalog directly. Relationships define the
default search scope. [Shared context example](../examples/demo/geral.toml) · [Related projects example](../examples/demo/sample-app.toml)

Run the following in Windows PowerShell with the Rust toolchain and native
C tools installed.

```powershell
cargo build --locked
$bin = Join-Path (Get-Location) 'target\debug\context-mcp.exe'
$demo = Join-Path ([System.IO.Path]::GetTempPath()) ("context-demo-" + [guid]::NewGuid())
$created = & $bin demo $demo | ConvertFrom-Json
$catalog = Join-Path $demo 'catalog.toml'
& $bin --config $catalog validate
& $bin --config $catalog index sample-app
& $bin --config $catalog index geral
& $bin --config $catalog index tools
& $bin --config $catalog export sample-app $created.investigation_id
codex mcp add context-mcp -- $bin --config $catalog serve
```

The Cursor example uses Windows paths.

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

<a name="índice-e-fonte-atual"></a>

## Index and current sources

`index <project_id>` scans matching files, computes their SHA-256 hashes, and
updates only new, changed, or removed files when the configuration stays the
same. Use `index <project_id> --rebuild` to replace the entire project index.
After changing roots, filters, or version labels, restart the servers to
reload the catalog and reindex the project. SQLite stores the status and UTC
timestamp. Search compares current paths, sizes, and modification times
against the last completed index run. An edit that preserves this metadata
may require explicit reindexing. Opening a reference compares the hash of
the entire file, including any local changes in Git.

The index accepts UTF-8 or BOM-marked UTF-16 text for recognized code and
documentation extensions. Logs use their own extension list. The scan skips
symbolic links below the root, credential filenames, hidden files and
directories, log directories in code and documentation sources, build
directories, and binary extensions. Content filtering rejects binary data
and common secret patterns, including in pasted excerpts and memory fields.
Filtering uses heuristics. Choose authorized material and keep the database
and its backups private. SQLite stores text on disk in plaintext.

Each file can be up to 1 MiB. Each scan allows up to 100,000 entries, 20,000
candidates, 256 MiB of eligible files, and 128 MiB of new or changed text.
If the scan reaches a limit or fails to read a source, refine the roots and
reindex. Memory remains searchable when an entire root is unavailable. When
a source is no longer part of a project, remove it from the catalog and
reindex. Captured references retain their history.

<a name="concorrência"></a>

## Concurrency

Each client runs one process. Each process admits four I/O operations, and
SQLite waits up to three seconds for locks. Clients that use the same
`storage_dir` share `context.sqlite3`. Each operation uses a separate
connection with WAL and FULL synchronization. If index generations conflict,
only the committed generation becomes visible. Memory writes, excerpts, and
their search index commit together. Keep the project ID stable so its memory
remains available after a restart or restore.

The project uses `rmcp` and Tokio for the protocol and to isolate blocking
I/O. Axum, axum-server, and Rustls implement the HTTPS listener. Getrandom
provides system entropy for issuing tokens. `rusqlite` provides SQLite with
FTS5 and snapshot support. `cap-std` and `cap-fs-ext` restrict reads to allowed
directories and prevent the server from following links within sources.
`globset` and `regex` implement filters. Serde, JSON, TOML, and Schemars handle
configuration and schemas. SHA-256 identifies content, and UUIDs are used
for IDs. Clap defines the commands. On Unix, `libc` provides the nonblocking
open flag.

<a name="exportação-markdown"></a>

## Markdown export

`context-mcp --config catalog.toml export <project_id> <investigation_id>`
writes Markdown to stdout for an investigation or wiki page. The timeline
follows recording order and includes references, UTC dates, page revisions,
and available questions, answers, and verification details. Each evidence
item includes its origin, captured excerpt, and hash. For a file, the hash
covers the entire file at the time of capture. For pasted output, it covers
the pasted text. The export reads a consistent SQLite snapshot even when the
original sources are unavailable. The generated file contains the historical
excerpts.

<a name="backup-e-restauração"></a>

## Backup and restore

Use new directories with existing parents. SQLite's `VACUUM INTO` takes a
consistent snapshot, including commits present in the WAL. `restore` checks
the backup's identity, schema version, and basic integrity before writing
the restored database. Snapshots contain project memory, evidence, and the
search index. Use a [separate profile backup](memoria-pessoal.md#access-and-backup)
for personal memory. Keep the TOML files so you can reopen the same catalog.
Sources remain on the filesystem. If they move, update the roots and reindex.
Historical excerpts retain the origin recorded at capture.
[SQLite Online Backup](https://sqlite.org/backup.html)

Use the demo from the README to try a backup and restore.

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

Connect a client to `restored.toml` and repeat the question about CONFIG-001.
The following test confirms that the restore recovers an entry still in the
WAL and its excerpt, and that both databases operate independently afterward.

```sh
cargo test --locked --test stdio online_backup_includes_wal_and_restores_to_independent_storage
```
