# Como trabalhar neste projeto

- Responda em português. Ao citar uma regra de negócio, inclua o ID e a versão.
- Use o `project_id` declarado em `.context-mcp.toml`. Antes de alterar uma
  regra de negócio, confira o contexto publicado pelo hook. No Cursor, leia
  `.cursor/rules/context-mcp.generated.mdc` se ele ainda não estiver no contexto.
- Consulte `search_context` para investigar antecedentes. Abra as referências
  relevantes com `open_reference` e confira a origem e a versão.
- Se duas regras publicadas divergirem ou se a consulta estiver indisponível,
  informe isso antes de alterar o comportamento. Rode os testes do fluxo afetado.
- Quando houver um ticket, use `[task:ID-DO-TICKET]` no início do prompt para
  que sessões diferentes usem a mesma reserva. Após o trabalho, registre uma
  descoberta nova com `record_context` para preservar a decisão e a evidência.
