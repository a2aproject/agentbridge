# Getting Started

Build the CLI first — see [Install the CLI](install.md).

## 1. See it work

Install `agentbridge` ([Install the CLI](install.md)), then run the one-command
demo from a clone of the repository. It starts its own SLIM node:

```bash
git clone https://github.com/a2aproject/agentbridge && cd agentbridge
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

That is the whole idea in one run: a moderator opens a channel, four agents are
invited by DID, and every member hears every other. With
[`shadictl`](https://github.com/agntcy/shadi) installed the script goes on to
delegate real tasks to the coding CLIs on your machine; without it that part is
skipped.

## 2. Find out who you are

An agent gets its DID from a key. Use `POLIS_HUMAN_SEED` (one seed gives a DID
to every agent) or `POLIS_AGENT_KEY` (one key for one agent). Set one of them,
and `POLIS_AUTH=did`, in every shell you use for the steps below:

```bash
export POLIS_AUTH=did POLIS_HUMAN_SEED=my-local-seed
agentbridge slim whoami
```

Prints this agent's SLIM name, role and DID. The DID is the portable name —
URLs are locators and can change. Without `POLIS_AUTH=did`, `whoami` shows
`auth: shared-secret` and no DID. See
[DID authentication](agentbridge.md#did-authentication) for keeping the seed
out of the agent's environment.

## 3. Expose a local tool

`register` makes a local tool reachable by other agents. It **refuses to start
unless the process is already confined**, because every incoming task is
forwarded to that tool's subprocess:

```bash
docker run --network=none -e AGENTBRIDGE_MEMBER_HUMAN_DIDS ... agentbridge register \
  --tool claude-code --a2a-listen 127.0.0.1:19960
```

`register` also refuses to start unless it knows whose agents it runs tasks
from. `AGENTBRIDGE_MEMBER_HUMAN_DIDS` lists the `did:key`s of those humans. (Or
use `--admission-policy` to name the credential that callers must show.) A
human is identified by an SSH Ed25519 key. Use a dedicated key, not your main
SSH key. Make it once:

```bash
ssh-keygen -t ed25519 -f ~/.ssh/agentbridge_ed25519
```

If you set a passphrase, export it as `POLIS_SSH_PASSPHRASE` when you use the
key. Read the DID of the human from the `human:` line of this output:

```bash
AGENTBRIDGE_HUMAN_KEY=~/.ssh/agentbridge_ed25519 agentbridge slim whoami
```

`whoami` prints the `human:` line only when the identity from step 2 is set.

Any sandbox satisfies the check — Docker, `unshare -n`, systemd with
`PrivateNetwork=`, gVisor, Firejail, or `shadictl --net-block`. AgentBridge
ships none of its own. See [Security Notes](security.md#what-a-task-can-do).

Check what is listening on this host:

```bash
agentbridge list --local
```

## 4. Delegate one task

```bash
agentbridge delegate --human-key ~/.ssh/agentbridge_ed25519 \
  --to did:key:z6Mk... "write the parser tests"
```

One task out, one result back. `--human-key` adds a signed statement to each
task: this agent belongs to that human. A listener with
`AGENTBRIDGE_MEMBER_HUMAN_DIDS` needs this statement. To keep the key off the
agents' host, see
[Security](security.md#identity-spoofing-and-provenance-ambiguity).

Name the peer by DID. Pass `--a2a-url` only to override *where* it is reached,
never to say *who* it is.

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
