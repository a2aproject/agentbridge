# Library Guide

The CLI is one consumer of `agntcy-agentbridge`. The crates are usable
directly when you want to bridge something the bundled adapters do not cover,
or embed coordination in your own binary.

## Bridging a new kind of agent

Two ways in, depending on how much control you want.

### The subprocess protocol

The quickest path: anything that can read and write JSON on stdio can be
bridged with no Rust at all, through `GenericStdioAdapter`.

```bash
agentbridge register --tool generic-stdio --command ./my-agent
```

The wire format is documented in
[AgentBridge in depth](agentbridge.md).

### The `CliAdapter` trait

For a native adapter, implement `CliAdapter`:

```rust
pub trait CliAdapter: Send + Sync {
    fn agent_id(&self) -> &AgentId;
    fn snapshot_context(&self) -> Result<ContextPacket, CliAdapterError>;
    fn inject_context(&self, ctx: &ContextPacket) -> Result<(), CliAdapterError>;
    fn execute_prompt(&self, prompt: &str) -> Result<String, CliAdapterError>;
    // ...plus a scoped variant of execute_prompt
}
```

- `snapshot_context` / `inject_context` are what **handoff** uses to move a
  session between tools.
- `execute_prompt` is what **delegate** and **coordinate** drive.
- The scoped variant keeps concurrent callers in separate harness sessions
  rather than interleaving turns in a shared one. The default implementation
  ignores the scope, which is right for an adapter that holds no session.

Nothing in the trait knows it is wrapping a coding tool.

## Context that moves between agents

`ContextPacket` is the unit of handoff, with `CodeContext`,
`ConversationMessage`, `FileSnapshot` and `ArtifactPayload` alongside it:

```rust
use agentbridge::{ContextPacket, CodeContext, ConversationMessage};
```

`handoff --save` writes one to disk and `--from-file` replays it, so a packet
is also a durable artefact, not only a wire message.

## Confinement

Before exposing anything remotely, check that the process is confined:

```rust
if !agentbridge::confinement::network_confined() {
    // refuse to start
}
```

This asks the kernel rather than the caller — see
[Security Notes](security.md#what-a-task-can-do). It is a small probe held in
this repository on purpose, so that requiring confinement does not mean
depending on one particular sandbox.

## Coordination

`agentbridge_mas` is re-exported as `agentbridge::agentbridge_mas`, with the
runtime, epoch discipline, engines and adapter traits behind
[ASSEMBLY and CONVERGE](assembly-converge.md). `LiveA2ATaskAdapter` dispatches
tasks over A2A; `LiveSlimMessagingAdapter` and `LiveSlimGroupSender` carry
group messaging with receipt acknowledgements.

## Discovery

- `dir_registry` — which `dirctl` binary to run (`AGENTBRIDGE_DIRCTL_BINARY`).
- `local_registry` — on-host leases, which is what `list --local` reads.
- `member_source` — resolve who belongs in a group, by skill, by DID, or from
  an explicit list.

## Telemetry

Spans come from the shared telemetry crate; see [Telemetry](telemetry.md).

## Next steps

- [Architecture](architecture.md) — how the crates depend on each other.
- [AgentBridge in depth](agentbridge.md) — the mechanism in full.
- [CLI Reference](cli.md) — the same capabilities from the command line.
