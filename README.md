# Context MCP

<!-- mcp-name: io.github.arthurhoch/context-mcp -->

[![Latest release](https://badgen.net/github/release/arthurhoch/context-mcp/stable)](https://github.com/arthurhoch/context-mcp/releases/latest)
[![CI](https://github.com/arthurhoch/context-mcp/actions/workflows/ci.yaml/badge.svg?branch=main&event=push)](https://github.com/arthurhoch/context-mcp/actions/workflows/ci.yaml?query=branch%3Amain)
[![License](https://img.shields.io/github/license/arthurhoch/context-mcp)](LICENSE)
[![MCP Registry](https://img.shields.io/badge/MCP_Registry-context--mcp-blue)](https://registry.modelcontextprotocol.io/?q=io.github.arthurhoch%2Fcontext-mcp)

[![M8ven Score](https://m8ven.ai/badge/mcp/arthurhoch-context-mcp-jdvfxv?v=5db06a82aa8317971885dca1e97e6ad3)](https://m8ven.ai/mcp/arthurhoch-context-mcp-jdvfxv?s=readme)
[![Context MCP on Glama](https://glama.ai/mcp/servers/arthurhoch/context-mcp/badges/score.svg)](https://glama.ai/mcp/servers/arthurhoch/context-mcp)
[![Context MCP on mcprush](https://mcprush.com/badge/arthurhoch-context-mcp/score.svg)](https://mcprush.com/to/arthurhoch-context-mcp?ref=badge)

[View on the MCP Registry](https://registry.modelcontextprotocol.io/?q=io.github.arthurhoch%2Fcontext-mcp)

Context MCP is a self-hosted wiki for AI agents. Save pages with
decisions, procedures, and notes for the next chat. Search across projects,
open the current page by a stable reference, and read earlier revisions
when you need the history.

Each project can have its own pages, search a shared space, and include
related projects. You can also index local files or capture investigation
evidence and export it to Markdown. Page text and revisions live in SQLite
on the machine running the server.

## Install with an agent

Paste this into a coding agent with terminal access.

```text
Install Context MCP for my MCP client. Ask which client I use if you can't tell.
Detect my OS and CPU. Choose the matching archive from the latest release
that supports the wiki and verify it against SHA256SUMS from that release.
Find releases at https://github.com/arthurhoch/context-mcp/releases/latest.
If the latest release predates the wiki, use a successful CI build from main.
Find the package instructions at
https://github.com/arthurhoch/context-mcp/blob/main/docs/releases.md#use-a-package-from-main.
Extract the archive to a permanent location.

Keep my existing client entries and catalogs. For a fresh install, run
context-mcp demo <new-directory>. Use the catalog and project_id returned by
the command. Run context-mcp --config <catalog.toml> validate and index the
demo project with context-mcp --config <catalog.toml> index <project_id>.
Register context-mcp --config <catalog.toml> serve over stdio with absolute
paths to the executable and catalog.

After reconnecting the client, run list_projects. For a demo installation,
search for the error in the generated investigation report and open the
evidence for the verified fix. If the client needs a restart, give me the
check to run.
```

## Add a project with an agent

```text
Add one project to my Context MCP catalog. Ask which catalog to use, what
stable project ID and description to give it, and which directories to index.
If the catalog is on a VPS, use source paths on that server. For a notebook
without file sources, use a build that includes examples/notebook.

Use the matching example in examples/ as a template and keep all existing
projects and settings. Add the project TOML under projects_dir. Run
context-mcp --config <catalog.toml> validate. If the project has file sources,
run context-mcp --config <catalog.toml> index <project_id>. If I use project
hooks, set project_id in the workspace's .context-mcp.toml. Reload the MCP
server and confirm that list_projects includes the new ID.
```

The [catalog guide](docs/operacao.md#catalog) covers source filters, shared
context and related projects.

## Download and run

The release archives include the executable, documentation, and configuration
examples. Rust is needed only when building from source.

| System | x64 (Intel/AMD) | ARM64 (Apple Silicon/ARM) |
| --- | --- | --- |
| macOS | [Download](https://github.com/arthurhoch/context-mcp/releases/latest/download/context-mcp-macos-x64.tar.gz) | [Download](https://github.com/arthurhoch/context-mcp/releases/latest/download/context-mcp-macos-arm64.tar.gz) |
| Linux | [Download](https://github.com/arthurhoch/context-mcp/releases/latest/download/context-mcp-linux-x64.tar.gz) | [Download](https://github.com/arthurhoch/context-mcp/releases/latest/download/context-mcp-linux-arm64.tar.gz) |
| Windows | [Download](https://github.com/arthurhoch/context-mcp/releases/latest/download/context-mcp-windows-x64.zip) | [Download](https://github.com/arthurhoch/context-mcp/releases/latest/download/context-mcp-windows-arm64.zip) |

Choose a platform-specific `.mcpb` asset if your client supports MCP bundles.
The bundle launches the server over stdio and prompts for a catalog TOML.
See the [download verification guide](docs/releases.md#verify-a-download) for
checksums and GitHub build attestations.

### Start a notebook

For the notebook and browser wiki, use a [build from this checkout](#build-from-source)
or [download a CI package from `main`](docs/releases.md#use-a-package-from-main).
Release archives come with instructions for their version.

Copy [examples/notebook](examples/notebook) to a permanent directory and
point your MCP client at its `catalog.toml`. The catalog has a `notes`
space with no file sources to configure or index. Use the absolute path
to the catalog when [connecting your client](#connect-your-mcp-client).

Once connected, ask the agent to save a page titled “Local development” in
`notes` and list recent pages. To update it later, use its stable page
reference to open the current revision first. The
[MCP contract](docs/mcp.md) includes the tool calls for this workflow.

### Try the demo

After building from source on macOS or Linux, run this from the repository root.

```sh
bin="$PWD/target/release/context-mcp"
demo="$(mktemp -d)/context-demo"
"$bin" demo "$demo"
"$bin" --config "$demo/catalog.toml" validate
"$bin" --config "$demo/catalog.toml" index sample-app
"$bin" --config "$demo/catalog.toml" index geral
"$bin" --config "$demo/catalog.toml" index tools
```

On Windows, use `context-mcp.exe` and pass a new directory as the demo
destination. The demo creates a wiki page in `sample-app`, sample files,
and a Markdown investigation export. Ask your agent for recent pages in
`sample-app` or search for `CONFIG-001` to see the evidence workflow.

To export an investigation, use its UUID from the demo output or
`search_context`.

```sh
"$bin" --config "$demo/catalog.toml" export sample-app INVESTIGATION_UUID > investigation.md
```

## Connect your MCP client

### GitHub Copilot in VS Code

Use the [Copilot setup guide](docs/copilot.md) for local stdio or for a
self-hosted server authenticated with an environment variable.

### Codex

Use the absolute path to your catalog and open a new chat after registration.

```sh
codex mcp add context-mcp -- /absolute/path/context-mcp --config /absolute/path/notebook/catalog.toml serve
codex mcp list
```

### Cursor

Merge this entry into `~/.cursor/mcp.json` for all workspaces or
`.cursor/mcp.json` for one workspace. Use absolute paths to your binary and catalog.

```json
{
  "mcpServers": {
    "context-mcp": {
      "command": "/absolute/path/context-mcp",
      "args": ["--config", "/absolute/path/notebook/catalog.toml", "serve"]
    }
  }
}
```

## Self-host and enable personal memory

Run `serve-http` on loopback behind your HTTPS reverse proxy. Publish
`/mcp`, `/agent-context`, and `/personal-memory` through the proxy and give
each computer its own token. Add `--wiki` to browse and search the same pages
at `/wiki/` in a browser. The site serves read-only HTML without JavaScript.
Use `wiki` as the Basic Auth username and the device token as the password.
See the [VPS and client setup guide](docs/proxy.md) for the proxy routes.

Create a profile on the server and issue device tokens linked to it.
Personal entries stay in a separate SQLite database. A preference or rule
can apply everywhere, or be scoped to a language or project. A new profile
includes editable readability, architecture, and verification defaults.
Use the [personal memory guide](docs/memoria-pessoal.md) to install the
user-level hooks for Codex and Cursor.

Codex loads personal memory on prompt submission. Cursor loads it
asynchronously when a chat opens. With the [project hooks](docs/agentes.md)
enabled, both clients receive instructions to look up project pages before
work and save reusable notes with the MCP tools. The personal memory CLI can
read or update the profile from either client when the device token is
available.

## MCP tools

| Tool | Purpose |
| --- | --- |
| `list_projects` | Discover project IDs and their available sources. |
| `search_context` | Find wiki pages and saved findings. Search indexed files when configured. |
| `open_reference` | Open the current page, a historical revision, or an evidence excerpt. |
| `record_context` | Create or revise a page. Save structured investigations with evidence when needed. |

Pass the exact `project_id` for project operations. See the
[MCP contract](docs/mcp.md) for arguments, search scope, and pagination.

## Build from source

From the repository root, use rustup with the pinned toolchain and a C
compiler for the bundled SQLite library.

```sh
cargo build --release --locked
target/release/context-mcp --version
```

[Documentation](docs/README.md) · [Changelog](CHANGELOG.md) · [Privacy](PRIVACY.md) · [Security](https://github.com/arthurhoch/context-mcp/security/policy)
