# Changelog

## 0.3.1

- Update the SQLite bindings, MCP SDK, Tokio, and other Rust dependencies.
  The `serde_json` update includes fixes for RUSTSEC-2026-0649 and RUSTSEC-2026-0650.
- Check direct and transitive Rust dependencies daily. Merge Dependabot Cargo
  updates after CI and dependency review pass against the current `main`.
- Add an optional Buy Me a Coffee link to support development.

## 0.3.0

- Create projects and manage wiki pages, business rules, tickets, and search
  relationships through MCP. The SQLite catalog supports a shared space and
  direct project links without per-project configuration files.
- Browse pages and their revisions, effective rules, and tickets by status
  in the authenticated HTML wiki.
- Search wiki pages in both directions between Portuguese and English with
  a built-in vocabulary. Existing pages are searchable without reindexing.
- Share one revocable token across your computers. Codex and Cursor hooks
  load updated rules and coordinate work on the same ticket.
- Migrate existing project SQLite databases on startup. Preserve project
  records and search settings in backup and restore.

## 0.2.0

- Add private personal profiles with preferences, learnings, and engineering
  defaults. Scope entries to a language, a project, or both.
- Load private memory through Codex and Cursor user hooks across registered and
  unregistered projects. Codex refreshes on each prompt. Cursor loads memory
  asynchronously when a conversation opens.
- Link each computer's revocable bearer token to a personal profile. Existing
  tokens retain catalog access. Issue a profile-linked token to access personal
  memory. Add `/personal-memory` to the reverse proxy routes.
- Add GitHub Copilot setup instructions, an English README, and release
  verification and privacy documentation.

## 0.1.0

- Introduce the four MCP tools for project discovery, search, evidence retrieval,
  and investigation recording, plus Markdown export and a synthetic demo.
- Support authenticated self-hosting, shared project context, published business
  rules, and task coordination hooks for Codex and Cursor.
