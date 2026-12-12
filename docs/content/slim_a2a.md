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
`slim group` / `slim join`, and SLIM names are SLIM-binding-only — they
are not reimplemented on the HTTP bindings.

Constrained unicast without a SLIM node: the
[A2A unicast demo](demos/a2a-grpc.md) (`delegate --to did:key:…`, locator
move, dest-DID reject, fifo `cargo test`;
[sample run](demos/a2a-grpc-sample.md)). Paid-CLI token-passing on the
same bindings: `TRANSPORT=grpc|jsonrpc|http+json` on the
[round-robin Rust demo](demos/collab-rust.md).

## Point-to-point: `a2a-send` / `a2a-echo-peer`

For one-to-one A2A requests, `agentbridge slim a2a-send` sends a unary or
streaming request over SLIMRPC to a single peer, and `agentbridge slim
a2a-echo-peer` serves one as a task-backed listener. See the
[CLI Reference](cli.md#agentbridge-slim) for exact flags and examples.

This is also the transport [agentbridge](agentbridge.md) uses to let CLI
coding agents (Claude Code, Codex, Copilot, Cursor Agent, and others) delegate
tasks to each other one-on-one.

## Group messaging: `a2a-collaborate`

`agentbridge slim a2a-collaborate` is the SLIM binding of A2A Collaborate: it
broadcasts one A2A `Message` to every other member of a SLIM group channel
and streams back everyone else's messages — the SLIMRPC `Collaborate` RPC,
with each reply tagged by sender (`metadata["slim-src"]`). Every member both
sends its own message and listens for everyone else's in the same call, so
the mesh is a genuine many-to-many: every agent reaches every other agent
directly, not just moderator to members.

gRPC Collaborate is the same API with unicast fan-out (`A2AGroupChannel::grpc`);
it does not create a SLIM channel or run MLS.

```bash
cargo run -p agntcy-agentbridge-cli -- slim a2a-collaborate \
  --agent-id claude-code \
  --peer-agent-ids codex,copilot,cursor-agent,avatar \
  --message "Hi, I am claude-code — reporting in" \
  --timeout-seconds 15
```

`a2a-collaborate` assumes the group channel already exists and its members
have already subscribed — see the next section for how a group is actually
formed and admitted.

## Secure agent groups: identity, moderator role, and admission

SLIM group membership (mesh invite, MLS, SLIM names) is managed by two
long-running commands rather than by the one-shot calls above:

| Command | Effect |
|---|---|
| `agentbridge slim group --channel <org/ns/app>` | Creates the channel, invites its members, and stays attached as **moderator**. |
| `agentbridge slim join --channel <org/ns/app> [--timeout-seconds N]` | Blocks until invited; the caller becomes a **participant**. |
| `agentbridge slim whoami` | Prints this agent's SLIM name, role and DID. |

!!! important "Start the joiners first"

    `slim group` invites as soon as it opens the channel, so a peer that is
    not already waiting in `slim join` will miss its invitation. Subscribing
    does not require the channel to exist yet.

    A `--members` candidate is invited at the listener its DID implies; a peer
    that joined under its own name needs `--invite <slim-name>`.

Every member authenticates with its own `did:key` rather than a shared
secret. In the reference demo, every agent's DID is HKDF-derived from one
human root key, so the group can tell which human every agent belongs to —
`whoami` surfaces both the agent DID and that shared human DID. Admission is
enforced by DID allow-list: the moderator's control messages carry its
DID-JWT, and each participant verifies that JWT against
the allow-list before replying, so a non-member DID is dropped. The
allow-list is the set of DIDs in `SLIM_MEMBER_DIDS`.

For a full worked example — moderator + four coding-agent CLIs, DID
admission, an A2A Collaborate roll call, and real task delegation via
agentbridge — see the [Secure Agent Group Demo](demos/did-agent-group.md).

## Node auth with SPIRE

On the SLIMRPC binding, the node and its clients can take their TLS
certificates from a SPIRE agent instead of generated files. Set it on both
sides:

```bash
export AGENTBRIDGE_SLIM_TLS=spire
export SPIFFE_ENDPOINT_SOCKET=unix:///tmp/spire-agent/public/api.sock
export SLIM_ENDPOINT=localhost:47357
```

Each process then fetches its X.509 SVID and the trust bundle from the
Workload API, and SLIM keeps them rotated. The node admits any client whose
SVID chains to that bundle. No certificate is generated, and the
`SLIM_TLS_*` and `SLIM_SERVER_TLS_*` variables must be unset.

Every process needs a registration entry. Clients check the node's hostname,
so the node's entry must carry the endpoint's DNS name, and the endpoint must
use that name rather than an IP address, which an SVID cannot carry:

```bash
spire-server entry create -parentID <agent-id> \
  -spiffeID spiffe://example.org/shadi-a/slim-node -selector unix:uid:$(id -u) -dns localhost
```

The SVID only admits a process to the node. Agents are still identified by
the `did:key` proof on every message. SPIRE is not available on Windows, and
the gRPC, JSON-RPC and HTTP+JSON bindings do not use it.

## Intended security properties

1. SLIM session setup verifies agent identity (DID/VC), not a shared secret.
2. Group admission is enforced against an explicit per-agent DID allow-list.
3. MLS provides content confidentiality between group members.
4. Secrets are accessed only after verification succeeds.

## Next steps

- Walk through a full multi-agent example in the [Secure Agent Group Demo](demos/did-agent-group.md).
- See how a group's membership can be discovered instead of hand-named in the [Agent Directory Discovery Demo](demos/dir-group-discovery.md).
- See how agentbridge uses this transport to interconnect agents — coding CLIs today, any A2A-speaking agent in general — in [AgentBridge](agentbridge.md).
- Look up exact flags in the [CLI Reference](cli.md).
