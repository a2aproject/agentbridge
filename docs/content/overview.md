# Overview

Every agent runs somewhere. AgentBridge is how one reaches another that runs
somewhere else.

## The problem

Agents operate in isolation. Switch from one coding assistant to another and
the conversation history, the open files and the accumulated context are gone.
There is no standard way to hand an in-progress session to a different tool,
to ask one agent to produce an artifact another one needs, or to have several
agents propose solutions and settle on one without a human carrying messages
back and forth.

That is a transport and coordination problem, not a model problem.

## The approach

A2A for task delegation, a pluggable transport underneath it (SLIMRPC or
standard gRPC), DID identity for naming peers, DIR for discovery, and a
coordination runtime for multi-round work.

Nothing in that stack is specific to a kind of agent. The built-in adapters
wrap CLI coding tools because that was the motivating case, but the
`CliAdapter` trait does not know what it is wrapping, and the simpler
subprocess protocol lets anything that can read and write JSON participate.

## Three interaction models

| Model | Shape | Use it when |
| --- | --- | --- |
| **Handoff** | One agent's context moves to another | Switching tools mid-task |
| **Delegate** | One task out, one result back | Another agent is better at this step |
| **Coordinate** | Several agents, several rounds | Proposals need to converge on an answer |

Handoff and delegate are point-to-point. Coordinate runs on the MAS runtime —
see [MAS Runtime](mas.md) and
[ASSEMBLY and CONVERGE](assembly-converge.md).

## What AgentBridge does not do

- **It does not confine anything.** Exposing a local tool to remote peers is a
  remote-code-execution surface, so `register` refuses to start unless the
  process is already confined — but the confinement is someone else's:
  [shadi](https://github.com/agntcy/shadi), Docker, systemd, gVisor, Firejail.
- **It does not mint identities.** Agent DIDs come from
  [polis](https://github.com/a2aproject/polis).

## Next steps

- [Architecture](architecture.md) — the crates and how they stack.
- [Install the CLI](install.md) — getting the `agentbridge` binary.
- [Getting Started](getting_started.md) — a first bridge between two agents.
