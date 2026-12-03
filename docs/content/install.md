# Install the CLI

The released `agentbridge` archives, Homebrew formula and WinGet manifest are
still produced by [shadi](https://github.com/agntcy/shadi), which published
this CLI before the split — they install the same binary this repository
builds. Moving that pipeline here is tracked in
[#42](https://github.com/agntcy/agentbridge/issues/42).

## macOS

```bash
brew tap agntcy/shadi https://github.com/agntcy/shadi
brew install agntcy/shadi/agentbridge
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
a SHA-256 checksum and a Sigstore bundle.

shadi's `install.sh` installs `shadictl` only, so on Linux take the archive
from that release or build from source.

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
