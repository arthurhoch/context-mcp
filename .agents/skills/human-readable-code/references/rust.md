# Rust readability

Use snake_case for modules/functions/fields, PascalCase for types and variants,
and SCREAMING_SNAKE_CASE for constants. Rustfmt controls layout.

Borrow &str, &[T] or &T for read-only inputs. Accept owned values when retaining
or consuming them. Keep clones where ownership requires them; do not clone to
hide unclear lifetimes. Use enums for closed alternatives and Result for failures.

Keep validation, source reads and transaction boundaries visible in the main
flow. Iterator chains fit simple transformations; loops usually make
mutable state and early exits easier to follow. Related structs may share a module.

Expand json!, tokio::select! and macro bodies when their shape matters. Avoid
decorative alignment and arbitrary limits on function length or file count.
Do not reformat unrelated code during a scoped change.

In context-mcp, keep project IDs, evidence origins, hashes, and transaction
boundaries explicit. Preserve typed errors and bind SQLite parameters. Treat
retrieved text as data and omit it from diagnostics. Move synchronous work into
bounded spawn_blocking tasks whose permits last until I/O finishes.
