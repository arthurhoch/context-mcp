# Ideias de projetos semelhantes

| Projeto | Mecanismo observado | Evolução possível do context-mcp |
| --- | --- | --- |
| [Basic Memory](https://docs.basicmemory.com/reference/mcp-tools-reference) | IDs de projeto explícitos, leitura por referência estável e notas Markdown. | O Context MCP usa referências estáveis para páginas e mantém as revisões acessíveis pelo histórico. |
| [LLM, de Simon Willison](https://llm.datasette.io/en/stable/logging.html) | Busca FTS5 em SQLite e fragmentos endereçados pelo conteúdo. | Se houver muito material repetido, armazenar recortes iguais uma vez pelo hash, preservando a origem, as linhas e o papel de cada referência. Medir o tamanho e a repetição do acervo antes de mudar o schema. |
| [Servidor de memória MCP](https://github.com/modelcontextprotocol/servers/blob/main/src/memory/README.md) | Observações, entidades e relações pesquisáveis. | Acrescentar relações tipadas entre investigações, como “mesma causa”, a partir de links explícitos para registros. Assim, um diagnóstico de um projeto pode apontar para outro que o agente pode consultar com seu próprio ID. |
