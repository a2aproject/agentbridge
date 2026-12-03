# Getting Started

Build the CLI first — see [Install the CLI](install.md).

## 1. See it work with no infrastructure

The bundled demo runs every scenario against an in-process SLIM node. Nothing
to install, no node to start:

```bash
cargo run -p agentbridge_demo -- --scenario handoff
```

```text
===================================================
 SCENARIO 1: Context Handoff Chain
 claude-code -> copilot -> codex -> cursor-agent
===================================================

[claude-code] snapshotted context: id=ba84a635 msgs=2 files=1 artifacts=1

[transport] serialized -> 866 bytes
[transport] deserialized at destination

  [copilot] <- receiving handoff from 'claude-code': 2 messages, 1 files, 1 artifacts
  [codex] <- receiving handoff from 'claude-code': 2 messages, 1 files, 1 artifacts
  [cursor-agent] <- receiving handoff from 'claude-code': 2 messages, 1 files, 1 artifacts

[OK] Handoff chain complete: all 3 successors received the claude-code context.
```

That is the whole idea in one run: one agent's session state becomes a
`ContextPacket`, crosses a transport, and is injected into three others.

The other scenarios are `--scenario coordination`, `--scenario bridge`, or no
flag at all for all of them.

## 2. Find out who you are

```bash
agentbridge slim whoami
```

Prints this agent's SLIM name, role and DID. The DID is the portable name —
URLs are locators and can change.

## 3. Expose a local tool

`register` makes a local tool reachable by other agents. It **refuses to start
unless the process is already confined**, because every incoming task is
forwarded to that tool's subprocess:

```bash
docker run --network=none ... agentbridge register \
  --tool claude-code --a2a-listen "$SLIM_ENDPOINT"
```

Any sandbox satisfies the check — Docker, `unshare -n`, systemd with
`PrivateNetwork=`, gVisor, Firejail, or `shadictl --net-block`. AgentBridge
ships none of its own. See [Security Notes](security.md#what-a-task-can-do).

Check what is listening on this host:

```bash
agentbridge list --local
```

## 4. Delegate one task

```bash
agentbridge delegate --to did:key:z6Mk... "write the parser tests"
```

One task out, one result back. Name the peer by DID; pass `--a2a-url` only to
override *where* it is reached, never to say *who* it is.

## 5. Work as a group

Two long-running commands. Start the joiners **first** — `slim group` invites
as soon as it opens the channel:

```bash
# on each participant
agentbridge slim join --channel agntcy/agentbridge/my-room --timeout-seconds 60

# then, on the moderator
agentbridge slim group --channel agntcy/agentbridge/my-room \
  --invite agntcy/agentbridge/claude-code
```

A peer that joined this way registers under its own name, so `--invite` is
what reaches it. `--members skill:…` resolves candidates from the directory
instead, and invites each at the listener its DID implies.

For multi-round work toward one artifact:

```bash
agentbridge coordinate --goal "implement a JSON parser in Rust" \
  --agents claude-code,slim:reviewer --quorum 2 --output parser.rs
```

## Next steps

- [Secure Agent Group Demo](demos/did-agent-group.md) — a full run with DID admission.
- [CLI Reference](cli.md) — every command and flag.
- [AgentBridge in depth](agentbridge.md) — what happens underneath.
