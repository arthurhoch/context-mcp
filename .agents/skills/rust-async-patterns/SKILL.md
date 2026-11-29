---
name: rust-async-patterns
description: Handle Tokio concurrency and synchronous filesystem and SQLite work in context-mcp. Use when changing admission, writes or server lifecycles.
---

# Async execution

Adapted from wshobson/agents. Source revision and license are recorded in
../manifest.json and LICENSE.upstream.

- Bound blocking SQLite and filesystem calls with an owned semaphore permit.
  Move the permit into spawn_blocking so it lasts through I/O if a client leaves.
- Keep write transactions short. Capture source excerpts before taking the
  writer lock and check idempotency again inside the transaction.
- Keep the last committed index visible during a rebuild and reject a rebuild
  if a different process published a newer generation during its scan.
- Put durable decisions and keys in SQLite. A process-local mutex cannot
  coordinate sessions in other MCP clients.
- Use SQLite's bounded busy timeout. A missing response after a write may mean
  the transaction committed. Retrying requires the same key and content.
- Keep synchronous locks out of await points. Acquire fresh SQLite connections
  for storage operations so the next call can see cross-process commits.
