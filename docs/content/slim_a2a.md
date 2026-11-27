# SLIM and A2A

[A2A](https://a2a-protocol.org/) is the conversation protocol (tasks,
messages, streaming). AgentBridge's wrapper (`agentbridge_a2a`) sits in front of the
official Rust SDK from
[`a2aproject/a2a-rs`](https://github.com/a2aproject/a2a-rs) and keeps the
same DID-proof verifier on every binding.

Official A2A bindings in this tree:

| Binding | When to use | Identity |
|---|---|---|
| **gRPC** (`lf.a2a.v1.A2aService` via `a2a-grpc`) | Constrained unicast without a SLIM node. Address the peer by DID (`delegate --to did:key:…`); the current locator is looked up from the local lease or DIR. `--a2a-url` is a locator override only. | Application DID on the message (`did:key` proof, plus `a2a-dst-did` for the recipient). Loopback may be plaintext HTTP; any other bind needs TLS 1.3 from `A2A_TLS_CERT` / `A2A_TLS_KEY` (not `SLIM_TLS_*`). |
| **JSON-RPC** | Same DID addressing over `jsonrpc://` (HTTP JSON-RPC). | Same DID proof. HTTPS clients are wired (reqwest). |
| **HTTP+JSON** | Same DID addressing over `http+json://` (REST). | Same DID proof. HTTPS clients are wired (reqwest). |
| **SLIMRPC** | Mesh, mTLS to a SLIM node, MLS in groups. `register --slim-endpoint`. Locator is `slim://host:port` (the channel path is not an address). | Same DID proof on the message, plus SLIM node auth. |

Collaborate is an A2A group API (roster `{agent_id, did, url}`). On
gRPC / JSON-RPC / HTTP+JSON it fans out unicast `SendMessage` and tags
replies with `a2a-src-did`. SLIM may keep native multicast. MLS,
`/slim create|invite|join`, and SLIM names are SLIM-binding-only — they
are not reimplemented on the HTTP bindings.

Constrained unicast without a SLIM node: the
[A2A unicast demo](demos/a2a-grpc.md) (`delegate --to did:key:…`, locator
move, dest-DID reject, fifo `cargo test`;
[sample run](demos/a2a-grpc-sample.md)). Paid-CLI token-passing on the
same bindings: `TRANSPORT=grpc|jsonrpc|http+json` on the
[round-robin Rust demo](demos/collab-rust.md).

## Point-to-point: `delegate` and `coordinate`

For one-to-one A2A requests, `agentbridge delegate` sends a single task to a
registered listener (over SLIMRPC or official unicast) and prints the reply;
`agentbridge coordinate --agents slim:<id>,…` and `handoff --from/--to slim:<id>`
reach the same listeners. A listener is started with `agentbridge register`.
See the
[CLI README](https://github.com/agntcy/agentbridge/blob/main/crates/agentbridge_cli/README.md)
for exact flags and examples.

This is also the transport [agentbridge](index.md) uses to let CLI
coding agents (Claude Code, Codex, Copilot, Cursor Agent, and others) delegate
tasks to each other one-on-one.

## Group messaging: Collaborate

Collaborate is the group API of `agentbridge_a2a` (`A2AGroupChannel`, a library
API). On SLIM it broadcasts one
A2A `Message` to every other member of a SLIM group channel and streams back
everyone else's messages, with each reply tagged by sender
(`metadata["slim-src"]`). Every member both sends its own message and listens
for everyone else's in the same call, so the mesh is a genuine many-to-many:
every agent reaches every other agent directly, not just moderator to members.

gRPC Collaborate is the same API with unicast fan-out (`A2AGroupChannel::grpc`).

Collaborate assumes the group channel already exists and its members
have already subscribed.

## Identity and admission

Every member authenticates with its own `did:key` rather than a shared
secret. In the reference demos, every agent's DID is HKDF-derived from one
human root key (`SLIM_HUMAN_SEED`), so the group can tell which human every
agent belongs to. Admission is enforced by DID allow-list
(`SLIM_MEMBER_DIDS`): a listener admits only DIDs on the list, so a
non-member DID is dropped. The settings, including open admission with
`AGENTBRIDGE_SLIM_ADMISSION=open`, are in the
[CLI README](https://github.com/agntcy/agentbridge/blob/main/crates/agentbridge_cli/README.md#environment-variables).

For a worked example with DID admission and real task delegation, see the
[round-robin Rust demo](demos/collab-rust.md).

## Intended security properties

1. SLIM session setup verifies agent identity (DID/VC), not a shared secret.
2. Group admission is enforced against an explicit per-agent DID allow-list.
3. MLS provides content confidentiality between group members.
4. Secrets are accessed only after verification succeeds.

## Next steps

- Walk through a full multi-agent example in the [Round-robin Rust Demo](demos/collab-rust.md).
- See how agentbridge uses this transport to interconnect agents — coding CLIs today, any A2A-speaking agent in general — in [AgentBridge](index.md).
- Look up exact flags in the [CLI README](https://github.com/agntcy/agentbridge/blob/main/crates/agentbridge_cli/README.md).
