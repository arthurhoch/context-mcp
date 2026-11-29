# Releases

Context MCP releases include native archives and MCP bundles for Linux, macOS,
and Windows on x64 and ARM64. The archive includes the executable, documentation,
and sample catalogs. An MCPB-compatible client can launch the bundle over
stdio using a catalog TOML you select.

The release workflow validates the version tag, tests the packages, and publishes
`SHA256SUMS`, GitHub build attestations, and a `server.json` manifest with a
checksum for each bundle. The final job verifies and publishes the manifest to
the [MCP Registry](https://registry.modelcontextprotocol.io/?q=io.github.arthurhoch%2Fcontext-mcp).

## Verify a download

Download the archive or bundle and `SHA256SUMS` from the
[same release](https://github.com/arthurhoch/context-mcp/releases).
For example, verify the Linux x64 archive from version 0.2.0.

```sh
asset=context-mcp-linux-x64.tar.gz
grep "  ${asset}$" SHA256SUMS | sha256sum --check -
gh attestation verify "$asset" --repo arthurhoch/context-mcp \
  --source-ref refs/tags/v0.2.0 \
  --signer-workflow arthurhoch/context-mcp/.github/workflows/release.yaml
```

On macOS, use `shasum -a 256 --check` in place of `sha256sum --check`.
On Windows, use PowerShell `Get-FileHash -Algorithm SHA256 <file>` and compare
the hash to the corresponding line in `SHA256SUMS`.

## Upgrade to 0.2.0

Update the server and the client hook binaries. For self-hosted personal memory,
forward `/personal-memory` alongside the existing MCP and agent context routes.
The server migrates the device token database on startup. Existing active tokens
retain catalog access. Follow the [personal memory guide](memoria-pessoal.md) to
create a profile and issue tokens that can access it.
