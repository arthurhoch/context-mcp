# Releases

Context MCP releases include native archives and MCP bundles for Linux, macOS,
and Windows on x64 and ARM64. The archive includes the executable, documentation,
and sample catalogs. An MCPB-compatible client can launch the bundle over
stdio using a catalog TOML you select.

The release workflow validates the version tag, tests the packages, and publishes
`SHA256SUMS`, GitHub build attestations, and a `server.json` manifest with a
checksum for each bundle. The MCP Registry workflow verifies and publishes the
manifest after the release.

## Use a package from `main`

After a successful [CI run](https://github.com/arthurhoch/context-mcp/actions/workflows/ci.yaml?query=branch%3Amain),
download the artifact for your operating system and CPU. For a Linux VPS,
use `context-mcp-linux-x64` for `x86_64` or `context-mcp-linux-arm64` for
`aarch64`, as reported by `uname -m`.
For example, download the x64 artifact with the run ID from the Actions URL.

```sh
gh run download RUN_ID --repo arthurhoch/context-mcp --name context-mcp-linux-x64
tar -xzf context-mcp-linux-x64.tar.gz
```

The CI builds these binaries in release mode. Artifacts are available for
14 days. Follow the [VPS setup guide](proxy.md) to configure the server.

## Verify a download

Download the archive or bundle and `SHA256SUMS` from the
[same release](https://github.com/arthurhoch/context-mcp/releases).
For example, verify the Linux x64 archive from version 0.3.0.

```sh
asset=context-mcp-linux-x64.tar.gz
grep "  ${asset}$" SHA256SUMS | sha256sum --check -
gh attestation verify "$asset" --repo arthurhoch/context-mcp \
  --source-ref refs/tags/v0.3.0 \
  --signer-workflow arthurhoch/context-mcp/.github/workflows/release.yaml
```

On macOS, use `shasum -a 256 --check` in place of `sha256sum --check`.
On Windows, use PowerShell `Get-FileHash -Algorithm SHA256 <file>` and compare
the hash to the corresponding line in `SHA256SUMS`.

## Upgrade to 0.3.0

Back up the project database with your current binary before replacing it.
The new server migrates SQLite schema versions 1–3 to version 4 on startup.
Keep the pre-upgrade backup if you need to return to an earlier binary.

Update the server and any installed client hook binaries. Use the existing
catalog and tokens. To enable the browser wiki, start the server with `--wiki`
and forward `/wiki/` and its subpaths through the reverse proxy.
[VPS setup](proxy.md) · [Backup and restore](operacao.md#backup-and-restore)

## Upgrade to 0.2.0

Update the server and the client hook binaries. For self-hosted personal memory,
forward `/personal-memory` alongside the existing MCP and agent context routes.
The server migrates the device token database on startup. Existing active tokens
retain catalog access. Follow the [personal memory guide](memoria-pessoal.md) to
create a profile and issue tokens that can access it.
