# Ideas from related projects

| Project | Feature | How it applies to Context MCP |
| --- | --- | --- |
| [Basic Memory](https://docs.basicmemory.com/reference/mcp-tools-reference) | Explicit project IDs, stable references, and Markdown notes. | Context MCP uses stable page references and keeps revisions available in the history. |
| [LLM by Simon Willison](https://llm.datasette.io/en/stable/logging.html) | SQLite FTS5 search and content-addressed fragments. | Measure how much evidence is duplicated. If duplication is significant, store identical excerpts once by hash and retain each reference's origin, line range, and purpose. |
| [MCP memory server](https://github.com/modelcontextprotocol/servers/blob/main/src/memory/README.md) | Searchable observations, entities, and relationships. | Explicit links could express relationships between investigations, such as “same cause.” An agent could follow a diagnosis to another project's record using that project's ID. |
