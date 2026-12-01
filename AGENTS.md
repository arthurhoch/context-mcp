# context-mcp

Prefix development commands with `rtk` when available. Use `rtk proxy` for
commands without a wrapper. Run Cargo directly when `rtk` is unavailable.

Read the [MCP contract](docs/mcp.md) before changing tools, parameters,
evidence, pagination, or errors. Read [configuration and operations](docs/operacao.md)
before changing paths, filters, indexing, concurrency, backup, or restore.

- `human-readable-code` for readability, names, control flow, and documentation.
- `simple-software-architecture` for module responsibilities and transactions.
- `rust-best-practices` for types, errors, ownership, and Rust dependencies.
- `rust-async-patterns` for admission control, blocking calls, and concurrency.
- `rust-testing` for integration and concurrency tests with synthetic data.

See [docs/skills.md](docs/skills.md) for skills and credits. Keep `project_id`
explicit in project operations. During `serve`, reserve stdout for JSON-RPC,
send diagnostics to stderr, and keep retrieved content out of diagnostics.

Run the checks with the pinned toolchain.

```sh
rtk cargo fmt --check
rtk cargo clippy --all-targets --locked -- -D warnings
rtk cargo test --all-targets --locked
```
