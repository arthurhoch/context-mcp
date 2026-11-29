# Git e pipeline

O repositório usa `main` e o remoto
`https://github.com/arthurhoch/context-mcp.git`. Os workflows seguem o padrão
do checkout local de `db-mcp`, revisão
`197833f72f8c2579dd0752ea014e260c7244a6c6`. Os arquivos de pipeline do
checkout estavam limpos. O aviso de licença do material adaptado acompanha
o repositório. [Licença do db-mcp](../.agents/skills/LICENSE.db-mcp)

- **CI.** Formatação, Clippy, testes e empacotamento para Linux, macOS e
  Windows em x64 e arm64. Os testes do context-mcp usam SQLite temporário e
  cobrem stdio, HTTP, HTTPS e os contratos dos hooks.
- **Segurança.** Cargo Audit, actionlint, CodeQL, revisão de dependências em
  PRs e atualizações do Dependabot. As actions de terceiros são fixadas por
  SHA. A exceção de manutenção do `chrono` está em
  [audit.toml](../.cargo/audit.toml).
- **Release.** O tag `vX.Y.Z` deve corresponder ao `Cargo.toml`. A pipeline
  valida os pacotes, gera checksums e atesta os artefatos antes da publicação
  no GitHub. Os bundles MCPB iniciam o binário em stdio.
- **MCP Registry.** Usa OIDC do GitHub e valida o checksum e a atestação do
  manifesto publicado antes do registro.

A configuração versionável fica em [workflows](../.github/workflows).
Os testes e a demo usam catálogos fictícios. Os pacotes incluem exemplos de
configuração e hooks, com a demo gerada em um diretório temporário na CI.
