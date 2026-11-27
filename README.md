# AgentBridge

AgentBridge is a general-purpose agent interconnect over A2A. It registers
agents (CLI coding tools such as Claude Code, Copilot, Codex, Cursor Agent, or
any subprocess that speaks the agentbridge JSON protocol) as live A2A services,
discovers them, hands off context between them, and coordinates them toward a
shared goal.

## Install

Build and install the `agentbridge` binary from this repository (Rust 1.98 or
newer; the repository pins 1.99.0 in `rust-toolchain.toml`):

```bash
cargo install --path crates/agentbridge_cli
```

Or build it in place with `cargo build -p agntcy-agentbridge-cli`; the binary
is `target/debug/agentbridge`.

## Crates

| Directory | Package | What it is |
| --- | --- | --- |
| `crates/agentbridge` | `agntcy-agentbridge` | Library: CLI tool adapters and profiles, local and DIR registries, member sources, task store |
| `crates/agentbridge_cli` | `agntcy-agentbridge-cli` | The `agentbridge` binary |
| `crates/agentbridge_mas` | `agntcy-agentbridge-mas` | Coordination runtime: adapters, assembly, engines, converge types |
| `crates/agentbridge_a2a` | `agntcy-agentbridge-a2a` | A2A channel support (SLIMRPC, gRPC, JSON-RPC, HTTP+JSON); the SLIM channel is behind the `slim` feature |
| `crates/agentbridge_policy` | `agntcy-agentbridge-policy` | Access verification and session types |
| `crates/agentbridge_identity` | `agntcy-agentbridge-identity` | Ed25519 `did:key` agent identities |
| `crates/agentbridge_credential` | `agntcy-agentbridge-credential` | Verifiable credential protocol and SD-JWT handling |
| `crates/agentbridge_slim` | `agntcy-agentbridge-slim` | SLIM transport: client access and the live A2A task adapter |
| `examples/agentbridge_demo` | n/a | Example application on the library |

An app that wants local CLI adapters and coordination depends on
`agntcy-agentbridge` and `agntcy-agentbridge-mas`.

## Usage

The [CLI README](crates/agentbridge_cli/README.md) documents every command,
the supported tools, the environment variables (with their table) and the
credential holder. The documentation site starts at
[`docs/content/index.md`](docs/content/index.md); build it with
`just docs-build` or preview it with `just docs-serve`. Other starting points:

- [`scripts/`](scripts/README.md): the five-shell SLIM demo.
- [`examples/agentbridge-container/`](examples/agentbridge-container/README.md):
  agents in containers announced to runtime discovery.
- [`skills/`](skills): agent skills for driving `agentbridge`.

## Sandboxing

agentbridge sandboxes nothing itself: plain tools run anywhere, and `register`
listeners need no sandbox. Only the `*-isolated` tool profiles require a
sandbox that you provide and attest with `AGENTBRIDGE_SANDBOX_ACTIVE=1` and
`AGENTBRIDGE_SANDBOX_NET_BLOCKED=1`; a connect probe to `192.0.2.1:9` must
also fail with a permission error. See the
[CLI README](crates/agentbridge_cli/README.md) for the details.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md), the [Code of Conduct](CODE_OF_CONDUCT.md)
and [SECURITY.md](SECURITY.md). Maintainers are listed in
[MAINTAINERS.md](MAINTAINERS.md).

## License

Apache-2.0; see [LICENSE.md](LICENSE.md).
