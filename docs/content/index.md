---
title: AgentBridge
hide:
  - navigation
  - toc
---

<div class="agentbridge-hero" markdown>

<div class="agentbridge-hero__title">

<svg class="agentbridge-hero__mark" viewBox="0 10 240 72" role="img" aria-label="A stone bridge like the Pont Neuf: a long deck whose parapet rises gently to the centre, and five round arches over the water" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">
  <path fill="currentColor" fill-opacity="0.1" stroke="none" fill-rule="evenodd" d="M6 28 L120 22 L234 28 V70 H6 Z M14 70 V52.6 A18 18 0 0 1 50 52.6 V70 Z M58 70 V50.3 A18 18 0 0 1 94 50.3 V70 Z M102 70 V48.0 A18 18 0 0 1 138 48.0 V70 Z M146 70 V50.3 A18 18 0 0 1 182 50.3 V70 Z M190 70 V52.6 A18 18 0 0 1 226 52.6 V70 Z"/>
  <path d="M14 70 V52.6 A18 18 0 0 1 50 52.6 V70 M58 70 V50.3 A18 18 0 0 1 94 50.3 V70 M102 70 V48.0 A18 18 0 0 1 138 48.0 V70 M146 70 V50.3 A18 18 0 0 1 182 50.3 V70 M190 70 V52.6 A18 18 0 0 1 226 52.6 V70" stroke-width="2.5"/>
  <path d="M4 28 L120 22 L236 28" stroke-width="3"/>
  <path d="M6 20 L120 14 L234 20 M6 20 V70 M234 20 V70" stroke-width="2.5"/>
  <path d="M6 70 H234" stroke-width="3"/>
  <path d="M12 76 H228" stroke-width="1.5" stroke-dasharray="14 7"/>
  <path d="M24 80 H216" stroke-width="1.5" stroke-dasharray="10 9"/>
</svg>

<h1>AgentBridge</h1>

</div>

<p class="agentbridge-hero__tagline">The A2A interconnect for agents across hosts</p>

<p class="agentbridge-hero__lede">
An agent on your machine can reach an agent on someone else's. Hand over a
session, delegate a task, or let a group of agents settle on one answer,
with no human relaying messages between them.
</p>

[Get started](getting_started.md){ .md-button .md-button--primary }
[Read the overview](overview.md){ .md-button }
[View on GitHub](https://github.com/agntcy/agentbridge){ .md-button }

</div>

## See it work

<div class="agentbridge-sample" markdown>

The bundled demo runs every scenario against an in-process SLIM node. There is
nothing to install and no node to start. This one hands a session along a
chain of four agents:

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

The [full walkthrough](getting_started.md) goes on to expose a local tool,
delegate one task and work as a group.

</div>

## What AgentBridge gives you

<div class="grid cards" markdown>

- **Bridge any agent**

    Anything that speaks A2A, or the simpler subprocess protocol, can be
    bridged. The built-in adapters target coding CLIs (Claude Code, Copilot,
    Codex, Cursor Agent) because that was the first use case, not because
    the mechanism knows what it is wrapping.

    [AgentBridge in depth](agentbridge.md)

- **Three ways to work together**

    Hand off a session, delegate a single task, or coordinate a group over
    multiple rounds.

    [Getting Started](getting_started.md)

- **Know who is on the other end**

    Peers are named by `did:key` and admitted against an allow-list. Group
    messaging is end-to-end encrypted with MLS.

    [Security Notes](security.md)

- **Coordinate a group**

    The MAS runtime drives multi-round collaboration with epoch discipline:
    ASSEMBLY to gather proposals, CONVERGE to settle on one.

    [MAS Runtime](mas.md)

</div>

## Where it fits

AgentBridge connects agents between hosts. It does not confine what runs on a
host, and it does not issue identities.

```mermaid
graph BT
  polis["<b>polis</b><br/>who an agent is,<br/>what it may prove"]
  shadi["<b>shadi</b><br/>confines what runs<br/>on a host"]
  bridge["<b>AgentBridge</b><br/>connects agents<br/>across hosts"]

  shadi --> polis
  bridge --> polis
```

[shadi](https://github.com/agntcy/shadi) confines what runs on a host.
`register` refuses to expose a tool unless *some* sandbox is confining it, and
Docker, systemd, gVisor or Firejail satisfy that just as well. Identity comes
from [polis](https://github.com/agntcy/polis). Neither of those depends on
AgentBridge, and AgentBridge depends on neither shadi's sandbox nor any one
transport.

## Status

!!! note "Where this came from"

    This repository was split out of [shadi](https://github.com/agntcy/shadi)
    and carries its full history. Its crates are named `agntcy-agentbridge-*`.
    Progress on the three-way split is tracked in
    [agntcy/shadi#647](https://github.com/agntcy/shadi/issues/647).

## Where to go next

<div class="grid cards" markdown>

- **New here**

    Read the [Overview](overview.md), then
    [install the CLI](install.md) and follow
    [Getting Started](getting_started.md).

- **Integrating**

    Start with the [Library Guide](api_integration.md) and the
    [Architecture](architecture.md) page.

- **Reviewing security**

    Read the [Security Notes](security.md) for how peers are admitted and what
    a task can do.

- **Contributing**

    Join the [community](community.md) and read
    [CONTRIBUTING.md](https://github.com/agntcy/agentbridge/blob/main/CONTRIBUTING.md).

</div>
