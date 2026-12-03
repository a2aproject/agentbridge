# Install the CLI

This repository builds, signs and publishes the `agentbridge` archives, the
Homebrew formula and the WinGet manifest. The 0.4.0 assets the formula points
at are still hosted on [shadi](https://github.com/agntcy/shadi), which
published this CLI before the split; the next `agntcy-agentbridge-cli` release
moves them here.

## macOS

```bash
brew tap agntcy/agentbridge https://github.com/agntcy/agentbridge
brew install agntcy/agentbridge/agentbridge
```

## Windows

Once the matching WinGet manifest has landed in the default source:

```powershell
winget install --id AGNTCY.agentbridge -e
winget upgrade --id AGNTCY.agentbridge -e
```

## Prebuilt archives

The `agntcy-agentbridge-cli` release tag carries archives for Linux (`x86_64`
and `aarch64`), macOS (`arm64` and `x86_64`) and Windows (`x86_64`), each with
a SHA-256 checksum, a Sigstore bundle and a build-provenance attestation.

There is no install script: on Linux take the archive from the release or
build from source.

## From source

```bash
git clone https://github.com/agntcy/agentbridge
cd agentbridge
cargo build --release -p agntcy-agentbridge-cli
```

The binary lands at `target/release/agentbridge`.

## Confinement is required

`agentbridge register --slim-endpoint` refuses to start unless the process is
already confined, because exposing a local tool to remote peers is a
remote-code-execution surface. Any sandbox satisfies the check:

```bash
docker run --network=none ... agentbridge register ...
```

AgentBridge ships no sandbox of its own — see
[Security Notes](security.md).

## Next steps

- [Getting Started](getting_started.md) — bridge two agents.
- [CLI Reference](cli.md) — every command and flag.
