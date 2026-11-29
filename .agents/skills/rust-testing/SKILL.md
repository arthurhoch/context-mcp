---
name: rust-testing
description: Test observable context-mcp behavior with synthetic sources, temporary SQLite files and real stdio MCP processes. Use when adding or changing tests.
---

# Tests

Adapted from affaan-m/ECC. Source revision and license are recorded in
../manifest.json and LICENSE.upstream.

- Cover observable behavior and failure paths. Reproduce a bug before fixing it
  when practical.
- Use temporary files and directories. Keep test catalogs and data independent
  from user projects and label fictional logs and source files as fixtures.
- Start real child processes for stdio, migrations, concurrent commits and WAL
  backup. Assert on observable responses and persisted data.
- Synchronize on observable state, channels or barriers. Exercise waiting on a
  held SQLite writer lock before validating that both processes committed.
- Cover representative file boundaries, historical evidence and continuation.
- Keep setup, action and assertions readable. Run cargo test --all-targets
  --locked and the affected integration tests.
