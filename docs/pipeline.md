# Git and CI

The repository uses the `main` branch and the
`https://github.com/arthurhoch/context-mcp.git` remote. The workflows follow
the `db-mcp` workflows at revision `197833f72f8c2579dd0752ea014e260c7244a6c6`.
The adapted workflow files come with their license notice.
[db-mcp license](../.agents/skills/LICENSE.db-mcp)

- **CI.** Formatting, Clippy, tests, and packaging for Linux, macOS, and
  Windows on x64 and ARM64. The Context MCP tests use temporary SQLite
  databases and cover stdio, HTTP, HTTPS, and hook contracts.
- **Security.** Cargo Audit, actionlint, CodeQL, dependency review on pull
  requests, and Dependabot updates. Third-party actions are pinned to commit
  SHAs. The `chrono` maintenance advisory exception is in
  [audit.toml](../.cargo/audit.toml).
- **Dependency merges.** The GitHub ruleset for `main` requires `CI passed`
  and `review` on a branch that is up to date. The auto-merge workflow merges
  Dependabot Cargo updates after both checks pass and starts CI on `main`.
- **Release.** The `vX.Y.Z` tag must match the version in `Cargo.toml`. The
  workflow validates the packages, generates checksums, and attests the
  artifacts before publishing them on GitHub. MCPB bundles run the binary
  over stdio.
- **MCP Registry.** The workflow uses GitHub OIDC and verifies the published
  manifest's checksum and attestation before registration.

The repository tracks the configuration in [workflows](../.github/workflows).
Tests and the demo use synthetic catalogs. Packages include example
configuration and hooks. CI generates the demo in a temporary directory.
