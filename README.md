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
when you need the history. Publish business rules and track tickets for
each project through the same MCP tools.

Set a shared space and each project's direct links through MCP. Default
searches include their pages automatically. You can also index local files
or capture investigation evidence and export it to Markdown. SQLite stores
these records and the page revision history on the machine running the server.
Portuguese queries can find English wiki pages and English queries can find
Portuguese pages through a [local search vocabulary](docs/mcp.md#search_context).

## Install with an agent

Paste this into a coding agent with terminal access.

```text
Install Context MCP for my MCP client. Ask which client I use if you can't tell.
Detect my OS and CPU. Choose the matching archive from the latest release
that supports SQLite projects, search configuration, rules, and tickets.
Verify it against SHA256SUMS.
Find releases at https://github.com/arthurhoch/context-mcp/releases/latest.
If the release lacks these MCP actions, use a successful CI build from main.
Find the package instructions at
https://github.com/arthurhoch/context-mcp/blob/main/docs/releases.md#use-a-package-from-main.
Extract the archive to a permanent location.

Keep my existing client entries and catalogs. For a fresh wiki, create a
catalog.toml with config_version = 1 and storage_dir = "storage" in a
permanent directory. Register context-mcp --config <catalog.toml> serve
over stdio with absolute paths to the executable and catalog.

After connecting the client, call list_projects. For this repository, reuse
its configured project_id or look for the repository name in the results.
If its wiki needs a project, register it with record_context and
action=create_project. If the client needs a restart, give me the check to run.
```

## Add a project with an agent

```text
Add one project to the connected Context MCP server. Call list_projects
and reuse the project if it already exists. If the ID or description is
unclear, ask me. Use record_context with action=create_project, project_id
and description. Confirm that list_projects includes the ID.

If I want the editor hooks to select the project automatically, set the
same project_id in this repository's .context-mcp.toml. Call search_context
with action=list_rules before project work. Save decisions, procedures,
and handoff notes as wiki pages for that project. Use save_ticket to track
work and save_rule when I ask to publish an official rule. If I ask to index
server files, follow the operator's source configuration guide.
```

To include other projects automatically, ask the agent to set up the shared
space and direct links with `configure_project_search`.
[Search configuration](docs/mcp.md#shared-context-and-related-projects) · [Source filters](docs/operacao.md#catalog)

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

Save this `catalog.toml` in a permanent directory and use its absolute path
when [connecting your client](#connect-your-mcp-client).

```toml
config_version = 1
storage_dir = "storage"
```

Ask the agent to create a project named `notes` and save a page titled
“Local development.” Ask the agent to record a ticket or publish a rule
when you need one. The browser wiki shows these records from SQLite.
To search common pages from every project, ask the agent to create a project
named `general` and set it as shared context. [MCP calls](docs/mcp.md)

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
`/mcp`, `/agent-context`, and `/personal-memory` through the proxy. Use one
token on all your computers or issue separate revocable tokens. Add
`--wiki` to search pages and view rules and tickets from `/wiki/`.
The site serves read-only HTML without JavaScript.
Use `wiki` as the Basic Auth username and the device token as the password.
See the [VPS and client setup guide](docs/proxy.md) for the proxy routes.

Create a profile on the server and issue your shared token with `--profile`.
Personal entries stay in a separate SQLite database. A preference or rule
can apply everywhere, or be scoped to a language or project. A new profile
includes editable readability, architecture, and verification defaults.
Use the [personal memory guide](docs/memoria-pessoal.md) to install the
user-level hooks for Codex and Cursor.

Codex loads personal memory on prompt submission. Cursor loads it
asynchronously when a chat opens. The [project hooks](docs/agentes.md)
load the rules in effect for the project and guide agents to look up pages
and tickets. For Copilot, add the example instructions to `AGENTS.md` so it
fetches project rules with MCP. [Copilot project setup](docs/copilot.md#use-project-rules-and-tickets)

## MCP tools

| Tool | Purpose |
| --- | --- |
| `list_projects` | Discover project IDs, search links, and available sources. |
| `search_context` | Find wiki pages and saved findings, list rules and tickets, and search indexed files when configured. |
| `open_reference` | Open the current page, a historical revision, or an evidence excerpt. |
| `record_context` | Create projects, configure shared search, save rules and tickets, and record pages and investigations. |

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

## Support the project

If you find this project useful, you can support its development on [Buy Me a Coffee](https://buymeacoffee.com/arthurhoch).
