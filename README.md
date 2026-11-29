# context-mcp

Servidor MCP em Rust para recuperar investigações entre chats. Busque
pelo erro, sintoma ou nome de arquivo, abra a evidência e continue a partir
do último resultado confirmado. Codex e Cursor podem abrir processos próprios
sobre o mesmo catálogo e a mesma base SQLite em disco local.

Para compartilhar a memória entre computadores, rode o binário na VPS
[atrás do proxy com certificado do Certbot](docs/proxy.md). O modo stdio
continua disponível.

Para carregar regras de negócio e coordenar tarefas entre Codex e Cursor,
use os [hooks de projeto](docs/agentes.md). Para levar preferências,
aprendizados e padrões de engenharia para qualquer repositório, configure
a [memória pessoal privada e os hooks de usuário](docs/memoria-pessoal.md).

## Demo em macOS ou Linux

No diretório do repositório, com Rust via rustup e um compilador C local para
o SQLite embutido:

```sh
cargo build --locked
bin="$PWD/target/debug/context-mcp"
demo="$(mktemp -d)/context-demo"
"$bin" demo "$demo"
"$bin" --config "$demo/catalog.toml" validate
"$bin" --config "$demo/catalog.toml" index pw-fixture
"$bin" --config "$demo/catalog.toml" index geral
"$bin" --config "$demo/catalog.toml" index pw-utilitarios
```

A demo cria três projetos e uma investigação fictícia. O comando `demo`
exige um destino novo, gera `$demo/investigacao.md` e imprime seu
`investigation_id`. O binário serve em stdio com
`"$bin" --config "$demo/catalog.toml" serve`. O cliente normalmente inicia
esse processo por conta própria.

### Exportar para Markdown

Substitua `UUID-DO-JSON-DA-DEMO` pelo `investigation_id` que a demo imprimiu.
Para outras investigações, copie esse ID de `search_context` ou `record_context`.

```sh
investigacao="UUID-DO-JSON-DA-DEMO"
"$bin" --config "$demo/catalog.toml" export pw-fixture "$investigacao" > "$demo/exportacao.md"
```

O relatório traz a linha do tempo, as versões, os recortes históricos e
seus hashes SHA-256. A exportação usa os dados registrados no SQLite e
funciona com as fontes originais indisponíveis.

### Codex

Com as variáveis do bloco acima, registre o servidor quando quiser conectá-lo
ao seu cliente. Abra um chat novo no projeto para usar a conexão.
[Documentação do Codex](https://developers.openai.com/codex/mcp)

```sh
codex mcp add context-mcp -- "$bin" --config "$demo/catalog.toml" serve
codex mcp list
```

### Cursor

Inclua a entrada em `.cursor/mcp.json` no projeto, preservando as entradas já
existentes. Substitua os dois caminhos pelos valores de `$bin` e
`$demo/catalog.toml`. Em Windows, use o binário `.exe` e escape as barras
invertidas nos valores JSON. [Documentação do Cursor](https://cursor.com/docs/mcp)

```json
{
  "mcpServers": {
    "context-mcp": {
      "command": "/caminho/absoluto/context-mcp/target/debug/context-mcp",
      "args": ["--config", "/caminho/absoluto/context-demo/catalog.toml", "serve"]
    }
  }
}
```

### Pergunta para um chat novo

> No projeto `pw-fixture`, já tivemos o erro PW-MOEDA-042 no EnviarMoedas.ps1?
> Abra a evidência e diga o que foi verificado.

A busca devolve a correção verificada e o diagnóstico. Ao abrir a referência
da correção, o agente vê o trecho de `EnviarMoedas.ps1:4–6`, o log fictício
`simulacao-002.log:2–4` e a tentativa descartada de aumentar o timeout.
A fixture registra que fornecer um `RecipientId` fictício fez a simulação
aceitá-lo. A simulação é uma fixture de texto e a demo não executa PowerShell.

No mesmo projeto, busque por `PADRAO-REGISTRO-001` para encontrar a convenção
de logs do projeto geral e por `PW-LOG-017` para encontrar o diagnóstico
do projeto relacionado `pw-utilitarios`. Abra cada referência com o
`project_id` do resultado.

Para conferir esse fluxo sem instalar um cliente, rode o teste que inicia o
binário real e imprime as referências e os recortes.

```sh
cargo test --locked --test stdio demo_resolves_an_error_to_cause_and_verification_in_two_calls -- --nocapture
```

## Configuração, memória e operação

- [Catálogo, contexto compartilhado, exportação, backup e restauração](docs/operacao.md)
- [Quatro ferramentas MCP, schemas e exemplos JSON](docs/mcp.md)
- [Skill de uso e trecho de AGENTS.md para projetos consumidores](docs/skills.md)
- [Ideias de projetos semelhantes](docs/referencias.md)
- [Git, CI e releases](docs/pipeline.md)

O desenvolvimento usa a toolchain em `rust-toolchain.toml` e as verificações de
[AGENTS.md](AGENTS.md). SQLite com FTS5, os recortes e o transporte são locais.
O índice é lexical. A memória captura os registros enviados explicitamente
pelas ferramentas MCP.
