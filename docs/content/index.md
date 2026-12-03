# AgentBridge

**The A2A interconnect for agents across hosts.**

An agent that runs on your machine can reach an agent that runs on someone
else's: hand over an in-progress session, delegate one task, or put several
agents in a channel and let them converge on an answer without a human
relaying messages between them.

<div class="grid cards" markdown>

- **Bridge any agent**

    Anything that speaks A2A, or the simpler subprocess protocol, can be
    bridged. The built-in adapters target coding CLIs — Claude Code, Copilot,
    Codex, Cursor Agent — because that was the first use case, not because
    the mechanism knows what it is wrapping.

    [AgentBridge in depth](agentbridge.md)

- **Three ways to work together**

    Hand off a session, delegate a single task, or coordinate a group over
    multiple rounds.

    [Getting Started](getting_started.md)

- **Know who is on the other end**

    Peers are named by `did:key` and admitted against an allow-list; group
    messaging is end-to-end encrypted with MLS.

    [Security Notes](security.md)

- **Coordinate a group**

    The MAS runtime drives multi-round collaboration with epoch discipline —
    ASSEMBLY to gather proposals, CONVERGE to settle on one.

    [MAS Runtime](mas.md)

</div>

## Where this fits

AgentBridge connects agents between hosts. It does not confine what runs on a
host — [shadi](https://github.com/agntcy/shadi) does that, and `register`
refuses to expose a tool unless *some* sandbox is confining it, which Docker,
systemd, gVisor or Firejail satisfy just as well. Identity comes from
[polis](https://github.com/agntcy/polis).

Neither of those depends on AgentBridge, and AgentBridge depends on neither
shadi's sandbox nor any one transport.

## Where this came from

This repository was split out of [shadi](https://github.com/agntcy/shadi) and
carries its full history. Its crates are named `agntcy-agentbridge-*`.
Progress on the three-way split is tracked in
[agntcy/shadi#647](https://github.com/agntcy/shadi/issues/647).
