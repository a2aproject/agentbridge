---
title: AgentBridge
hide:
  - navigation
  - toc
---

<div class="agentbridge-hero" markdown>

<div class="agentbridge-hero__title">

<svg class="agentbridge-hero__mark" viewBox="0 10 240 64" role="img" aria-label="A classical stone bridge: a long deck whose parapet rises gently to the centre, carried on three thick-set round arches over the water" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">
  <path fill="currentColor" fill-opacity="0.1" stroke="none" fill-rule="evenodd" d="M6 28 L120 22 L234 28 V61.6 H6 Z M27 61.6 V57.63 A24 24 0 0 1 75 57.63 V61.6 Z M96 61.6 V54.0 A24 24 0 0 1 144 54.0 V61.6 Z M165 61.6 V57.63 A24 24 0 0 1 213 57.63 V61.6 Z"/>
  <path d="M27 61.6 V57.63 A24 24 0 0 1 75 57.63 V61.6 M96 61.6 V54.0 A24 24 0 0 1 144 54.0 V61.6 M165 61.6 V57.63 A24 24 0 0 1 213 57.63 V61.6" stroke-width="2.5"/>
  <path d="M4 28 L120 22 L236 28" stroke-width="3"/>
  <path d="M6 20 L120 14 L234 20 M6 20 V61.6 M234 20 V61.6" stroke-width="2.5"/>
  <path d="M6 61.6 H234" stroke-width="3"/>
  <path d="M12 67.6 H228" stroke-width="1.5" stroke-dasharray="14 7"/>
  <path d="M24 71.6 H216" stroke-width="1.5" stroke-dasharray="10 9"/>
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
[View on GitHub](https://github.com/a2aproject/agentbridge){ .md-button }

</div>

## See it work

<div class="agentbridge-sample" markdown>

One command starts a local SLIM node, forms a group of five DID-identified
members and has them exchange an A2A roll call:

```bash
bash docs/content/demos/run-demo.sh
```

```text
[18:18:52] starting SLIM node...
[18:18:54] Part 1: agents joining, moderator creating channel + inviting...
[18:19:06] Part 1 done.
[18:19:06] Part 2: roll call — every member broadcasting via slim a2a-collaborate...
[18:19:24] Part 2 done.

================ MODERATOR (avatar) ================
created channel agntcy/agentbridge/dev-room as moderator agntcy/agentbridge/avatar (did:key:z6Mkix7t…) — human did:key:z6MkhVTm…
invited agntcy/agentbridge/claude-code to agntcy/agentbridge/dev-room (moderator did:key:z6Mkix7t…)
invited agntcy/agentbridge/codex to agntcy/agentbridge/dev-room (moderator did:key:z6Mkix7t…)
invited agntcy/agentbridge/copilot to agntcy/agentbridge/dev-room (moderator did:key:z6Mkix7t…)
invited agntcy/agentbridge/cursor-agent to agntcy/agentbridge/dev-room (moderator did:key:z6Mkix7t…)
broadcast "Hi, I am avatar — reporting in" to 4 peer(s); received:
  Hi, I am cursor-agent — reporting in
  Hi, I am codex — reporting in
  Hi, I am claude-code — reporting in
  Hi, I am copilot — reporting in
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
from [polis](https://github.com/a2aproject/polis). Neither of those depends on
AgentBridge, and AgentBridge depends on neither shadi's sandbox nor any one
transport.

## Status

!!! note "Where this came from"

    This repository was split out of [shadi](https://github.com/agntcy/shadi)
    and carries its full history. Its crates are named `agntcy-agentbridge-*`.
    The split into shadi, polis and AgentBridge is complete
    ([agntcy/shadi#647](https://github.com/agntcy/shadi/issues/647)). The
    identity variables, proof formats and `service.namespace` attribute are
    polis's, and polis 0.6 renamed them to `POLIS_*`, `POLIS-*` and `polis`.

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
    [CONTRIBUTING.md](https://github.com/a2aproject/agentbridge/blob/main/CONTRIBUTING.md).

</div>
