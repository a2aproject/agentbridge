# AgentBridge

[![CI](https://github.com/a2aproject/agentbridge/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/a2aproject/agentbridge/actions/workflows/ci.yml)
[![Docs](https://github.com/a2aproject/agentbridge/actions/workflows/docs-pages.yml/badge.svg?branch=main)](https://github.com/a2aproject/agentbridge/actions/workflows/docs-pages.yml)
[![Crates](https://github.com/a2aproject/agentbridge/actions/workflows/release-rust.yml/badge.svg?branch=main)](https://github.com/a2aproject/agentbridge/actions/workflows/release-rust.yml)
[![codecov](https://codecov.io/gh/a2aproject/agentbridge/branch/main/graph/badge.svg)](https://codecov.io/gh/a2aproject/agentbridge)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/a2aproject/agentbridge/badge)](https://scorecard.dev/viewer/?uri=github.com/a2aproject/agentbridge)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/17381/badge)](https://www.bestpractices.dev/projects/17381)

**AgentBridge** is the agent interconnect over A2A. It wraps a CLI coding
agent — Claude Code, Copilot, Codex, Cursor Agent, Goose, opencode, or any
stdio command — as a DID-signed A2A listener, and lets agents on this host
and on other hosts delegate, hand off, and coordinate work.

A2A is the wire protocol: SLIMRPC, gRPC, JSON-RPC, or HTTP+JSON. SLIM carries
it between hosts, with authenticated peers and group encryption. AgentBridge
adds the adapter layer that turns a terminal coding agent into a peer on that
network, and the coordination runtime that drives multi-round work across
several of them.

## Why this repo

For teams that already run coding agents in a terminal and want them to reach
each other — on the same machine or across a network — over a protocol rather
than ad-hoc pipes.

- Expose a local coding agent as an addressable, identity-verified A2A peer.
- Delegate a single task to an agent that is not on this host.
- Hand off accumulated context from one agent to another.
- Run autonomous multi-round coordination across a group of agents.
- Discover peers through the Agent Directory, or just list what is local.

## What you get

`agentbridge` is the CLI:

| Command | What it does |
| --- | --- |
| `register` | Wrap a CLI tool as a DID-signed A2A listener and start it. |
| `list` | Show adapters in the Agent Directory, or on this machine. |
| `delegate` | Send one task to a remote adapter over A2A/SLIM. |
| `handoff` | Move context from one CLI tool to another. |
| `coordinate` | Run autonomous multi-round coordination toward a goal. |
| `request-invite` | Ask a channel's owner for admission to the channel. |
| `slim` | Run a native SLIM node and drive its controller API. |
| `dir` | Log in to, pull from, search and verify records in the Agent Directory. |

The crates behind it:

- [`agntcy-agentbridge`](crates/agentbridge) — the bridge itself: CLI
  adapters, the A2A listener, the task store, and the local and Agent
  Directory registries.
- [`agntcy-agentbridge-mas`](crates/agentbridge_mas/README.md) — the
  coordination runtime: epochs, event discipline, finalization, the ASSEMBLY
  and CONVERGE phases, and the class engines.
- [`agntcy-agentbridge-a2a`](crates/agentbridge_a2a) — A2A channels over
  SLIMRPC, gRPC, JSON-RPC and HTTP+JSON, including secure group messaging.
- [`agntcy-agentbridge-transport-slim`](crates/agentbridge_transport_slim) —
  SLIM transport integration and the stdio bridge.

Identity, secrets, credentials and telemetry come from the published
`agntcy-polis-*` crates ([polis](https://github.com/a2aproject/polis)).

## Install the CLI

This repository builds, signs and publishes the `agentbridge` archives, the
Homebrew formula and the WinGet manifest.

On macOS:

```bash
brew tap a2aproject/agentbridge https://github.com/a2aproject/agentbridge
brew install a2aproject/agentbridge/agentbridge
```

Homebrew 7 does not load formulae from third-party taps until you trust them.
Use the full `a2aproject/agentbridge/agentbridge` name: `brew install` then trusts
that one formula for you. If you see an untrusted-tap error (for example after
`brew install agentbridge` with the short name), run
`brew trust --formula a2aproject/agentbridge/agentbridge`. To trust the whole tap,
run `brew trust --tap a2aproject/agentbridge`.

On Windows, once the matching WinGet manifest has landed in the default source:

```powershell
winget install --id AGNTCY.agentbridge -e
winget upgrade --id AGNTCY.agentbridge -e
```

The formula installs the signed archive from the published `agntcy-agentbridge-cli`
release, which also carries prebuilt archives for Linux (`x86_64` and `aarch64`), macOS
(`arm64`) and Windows (`x86_64` and `aarch64`), each with a SHA-256
checksum, a Sigstore bundle and a build-provenance attestation. Releases before
the Windows `aarch64` build shipped only the `x86_64` Windows archive.
`install.sh` installs the archive for your platform on Linux and macOS, and
`install.ps1` does the same on Windows, including native ARM64.
There is no Intel macOS build: use `cargo install agntcy-agentbridge-cli` there.

For unreleased changes or any other host, build from source with
`cargo build --release -p agntcy-agentbridge-cli`; the binary lands at
`target/release/agentbridge`. The build needs `cmake`, a C compiler and
`protobuf-compiler`, plus `pkg-config` (and `libssl-dev` on Linux). See
[Install the CLI](https://github.com/a2aproject/agentbridge/blob/main/docs/content/install.md#from-source)
for the commands.

## Quick start

With the released `agentbridge` on your `PATH`, run the one-command demo from a
clone of this repository:

```bash
git clone https://github.com/a2aproject/agentbridge && cd agentbridge
bash docs/content/demos/run-demo.sh
```

It starts a local SLIM node, forms a group of five DID-identified members and
has them exchange an A2A roll call. With `shadictl` installed it then
delegates real tasks to the claude-code, codex, copilot and cursor-agent CLIs
on your machine, so those must be installed and signed in. See the
[walkthrough](docs/content/demos/did-agent-group.md).

## Learn more

- [AgentBridge](docs/content/agentbridge.md) — the interconnect in depth.
- [CLI reference](docs/content/cli.md) — every command and flag.
- [SLIM and A2A](docs/content/slim_a2a.md) — the transport and channel model.
- [ASSEMBLY and CONVERGE](docs/content/assembly-converge.md) — the two group
  phases of the coordination runtime.
- [Architecture](docs/content/architecture.md) — the system model.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), and [SECURITY.md](SECURITY.md).

## License

See [LICENSE.md](LICENSE.md).
