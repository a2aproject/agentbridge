# Demo: form a SLIM group by discovering running agents

This walkthrough forms a SLIM group where the **moderator** doesn't start out
knowing who's in it — it discovers members by capability (skill) among the
agents that are running, through runtime discovery (dir-runtime, the registry of
running workloads that `dirctl daemon` keeps next to the
[AGNTCY Agent Directory](https://github.com/agntcy/dir)), or names one it
already trusts.

This is a separate, additive demo from
[Secure Agent Group Demo](did-agent-group.md) — that one still works exactly
as written; nothing here changes it. `slim group`'s channel creation and
inviting, and `slim join`, are untouched by any of this.

## What this shows

- **Agents announced while they run** — `agentbridge register --dir-announce`
  writes a process descriptor (the agent's `did:key`, its SLIM and card
  locators, its skills) that the daemon reads, and withdraws it when the agent
  stops.
- **Discovery by skill** — `agentbridge list --skill <skill>` and
  `agentbridge slim group --members running:<skill>` resolve real `{name, did,
  slim_endpoint}` triples from `dirctl runtime list`, not raw CLI output.
- **The fully-manual technique** — `--members
  explicit:<name>=<did>[@<endpoint>]` names an agent directly, no discovery
  round-trip at all, as a peer to the discovery techniques.
- **Trust set resolved up front** — `--members` resolves every spec before the
  channel opens, and each resolved DID both joins the group's trust set and gets
  invited. Admission is fixed for the life of the moderator's node, so an agent
  announced later needs the group restarted.

## Prerequisites

```bash
# 1. Install the released CLI (docs/content/install.md); `agentbridge` must be on PATH
brew tap agntcy/agentbridge https://github.com/agntcy/agentbridge
brew install agntcy/agentbridge/agentbridge

# 2. Generate mTLS material for the SLIM transport (one CA + client/server certs)
export DEMO=/tmp/agentbridge-dir-demo
bash tools/generate_slim_mtls_certs.sh "$DEMO/agentbridge-slim-mtls"

# 3. Install dirctl 1.8.0 or later if you don't already have it
brew tap agntcy/dir https://github.com/agntcy/dir/ && brew install dirctl
```

### Start a local Agent Directory node

`dirctl daemon start` runs a complete local DIR node in one process — API
server, reconciler, SQLite database, and a local content store — with no
Docker, Postgres, or external OCI registry required. Runtime discovery is off
by default; turn it on for this demo:

```bash
DIRECTORY_DAEMON_RUNTIME_ENABLED=true dirctl daemon start --data-dir "$DEMO/dir"
dirctl daemon status --data-dir "$DEMO/dir"   # "Daemon is running"
```

!!! warning "Use a new `--data-dir`"
    A `~/.agntcy/dir/daemon.config.yaml` written by an older `dirctl` enables
    only the Docker adapter, so the daemon doesn't list agents announced from
    this host and `agentbridge list` finds none. A new data directory gets the
    current default, which enables both the Docker and the process adapter.

!!! warning "macOS: port 5000 conflicts with AirPlay Receiver"
    The daemon's embedded content store defaults to `localhost:5000` for its
    OCI-compatible registry, which on macOS is claimed by AirPlay Receiver by
    default — pushes fail with a `403 Forbidden` that has nothing to do with
    agentbridge or DIR permissions. Either turn off AirPlay Receiver (System
    Settings → General → AirDrop & Handoff), or point the daemon at a
    different port with a custom config:

    ```bash
    mkdir -p "$DEMO/dir"
    cp $(brew --prefix dirctl 2>/dev/null || echo .)/../share/dirctl/daemon.config.yaml \
      "$DEMO/dir/daemon.config.yaml" 2>/dev/null || \
    curl -s https://raw.githubusercontent.com/agntcy/dir/main/cli/cmd/daemon/daemon.config.yaml \
      -o "$DEMO/dir/daemon.config.yaml"
    sed -i '' 's/registry_address: "localhost:5555"/registry_address: "localhost:5556"/' "$DEMO/dir/daemon.config.yaml"
    DIRECTORY_DAEMON_RUNTIME_ENABLED=true dirctl daemon start --data-dir "$DEMO/dir"
    ```

Stop it later with `dirctl daemon stop --data-dir "$DEMO/dir"`.

## 1. Shared environment (every terminal)

```bash
source docs/content/demos/demo-env-dir.sh
```

Unlike [`demo-env.sh`](demo-env.sh), this **deliberately doesn't set
`SLIM_MEMBER_DIDS`** for the moderator — that's the whole point: the
moderator's trust set gets built from discovery, not a hand-written list. It
also creates the descriptor directory the agents write to.

## 2. Start the SLIM node

**Terminal M** (moderator):

```bash
source docs/content/demos/demo-env-dir.sh
agentbridge slim start-node
```

```text
started SLIM node on 127.0.0.1:47660
```

Leave this running for the rest of the demo.

## 3. Register two agents, announced to runtime discovery

A listener joins the group only if every member's DID is in its own
`SLIM_MEMBER_DIDS`, so each one lists the moderator and the other listener.
Until [#147](https://github.com/agntcy/agentbridge/issues/147) is fixed it
lists itself too, so both terminals take the same three DIDs. Get them with
`slim whoami`:

```bash
source docs/content/demos/demo-env-dir.sh
for a in avatar copilot codex; do POLIS_AGENT_ID=$a agentbridge slim whoami | grep did:; done
#   did:   did:key:z6Mkge1mWaseFtyda9j32yeG6smN6n2LXD6rnMXmvCG8vbWb
#   did:   did:key:z6Mkk7DPE4Y9bBPi2iJd5Suz191myajCA4Sv839g5aVMgQKA
#   did:   did:key:z6Mkvi7ZnDzbtn1FmXjA541WKTkDYe8kFcUQajvtagGuVcwu
```

**Terminal copilot** and **Terminal codex** — register a real listener and
announce it to the local daemon. `agentbridge register --slim-endpoint`
refuses to start unless it is already running under a sandbox that blocks
network by default. agentbridge implements none of its own — it probes for
one, so any confinement satisfies it, `docker run --network=none` included.
These blocks use [shadi](https://github.com/agntcy/shadi)'s `shadictl`, whose
policies are inherited by whatever CLI the adapter spawns; build it from that
repository, it is not part of agentbridge.

```bash
source docs/content/demos/demo-env-dir.sh
export SLIM_MEMBER_DIDS="did:key:z6Mkge1mWaseFtyda9j32yeG6smN6n2LXD6rnMXmvCG8vbWb,did:key:z6Mkk7DPE4Y9bBPi2iJd5Suz191myajCA4Sv839g5aVMgQKA,did:key:z6Mkvi7ZnDzbtn1FmXjA541WKTkDYe8kFcUQajvtagGuVcwu"
POLIS_AGENT_ID=copilot shadictl --net-block \
  --net-allow "$SLIM_ENDPOINT" --net-allow schema.oasf.outshift.com:443 \
  --net-allow 127.0.0.1:19953 \
  --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" \
  --write ~/.agntcy/dir-runtime/workloads.d -- \
  agentbridge register --tool copilot \
  --command "$(pwd)" --slim-endpoint "$SLIM_ENDPOINT" \
  --skill ai_ml_engineering/agent_orchestration/multi_agent_coordination \
  --card-listen 127.0.0.1:19953 --dir-announce
```

```text
Registered copilot adapter from profile (agent id: copilot, from the profile; dir: /path/to/agentbridge)
[agentbridge] serving the agent card on http://127.0.0.1:19953/.well-known/agent-card.json
Starting SLIM A2A listener on 127.0.0.1:47660 as agntcy/agentbridge/z6Mkk7DPE4Y9bBPi2iJd5Suz191myajCA4Sv839g5aVMgQKA-a2a ...
[agentbridge] 'copilot' signs as did:key:z6Mkk7DPE4Y9bBPi2iJd5Suz191myajCA4Sv839g5aVMgQKA (key derived from POLIS_HUMAN_SEED)
SLIM admission: closed (SLIM_MEMBER_DIDS allow-list, 3 DIDs)
[agentbridge] ready — listening on agntcy/agentbridge/z6Mkk7DPE4Y9bBPi2iJd5Suz191myajCA4Sv839g5aVMgQKA-a2a
[agentbridge] announced to dir-runtime as copilot-839g5aVMgQKA-25772 (/Users/you/.agntcy/dir-runtime/workloads.d/copilot-839g5aVMgQKA-25772.json)
[agentbridge] Press Ctrl-C to stop.
```

Repeat in **Terminal codex** with the same `SLIM_MEMBER_DIDS`, `--tool codex`,
`POLIS_AGENT_ID=codex` and its own card port (`19954` in both `--net-allow`
and `--card-listen`).

The sandbox needs what each flag does:

- `--dir-announce` writes the descriptor, so `--write
  ~/.agntcy/dir-runtime/workloads.d`.
- SLIM doesn't serve the agent card, so `--card-listen` adds a listener for
  the daemon to read it, on a fixed port the sandbox allows (`--net-allow`), a
  different one for each agent.
- `--skill` names an [OASF](https://github.com/agntcy/oasf) 1.1.0 class,
  checked against the OASF schema server before the listener starts (hence
  `--net-allow schema.oasf.outshift.com:443`). Both agents get
  `ai_ml_engineering/agent_orchestration/multi_agent_coordination`, which the
  next steps search for. An agent advertises only the skills it is given.
- `--allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local"` lets each listener write
  its lease there; the rest of `$AGENTBRIDGE_TMP_DIR` (the mTLS material) stays
  read-only. An announced agent is found through its descriptor instead of
  its lease.

## 4. Discover them with `agentbridge list`

**Any terminal:**

```bash
source docs/content/demos/demo-env-dir.sh
agentbridge list
```

```text
codex  did=did:key:z6Mkvi7ZnDzbtn1FmXjA541WKTkDYe8kFcUQajvtagGuVcwu  slim://127.0.0.1:47660  [runtime (localhost:8888)]
copilot  did=did:key:z6Mkk7DPE4Y9bBPi2iJd5Suz191myajCA4Sv839g5aVMgQKA  slim://127.0.0.1:47660  [runtime (localhost:8888)]
```

Both entries are what the daemon read from the agents' descriptors and cards,
not raw `dirctl` output. `--skill <class>` (repeatable) narrows the list to
agents with any of those skills:

```bash
agentbridge list --skill ai_ml_engineering/agent_orchestration/multi_agent_coordination
```

`--runtime <addr>` asks another daemon as well. Stopping an agent withdraws
its descriptor, so it drops out of the list.

`register --tool cursor-agent` works the same as copilot/codex.

## 5. Moderator: resolve the group's members from running agents

**Terminal M.** `slim group` resolves every `--members` spec first, folds the
resolved DIDs into this process's trust set, creates the channel, invites each
candidate, and then stays attached as moderator until interrupted. Until
[#146](https://github.com/agntcy/agentbridge/issues/146) is fixed, the
moderator's own DID has to be in its trust set too:

```bash
export SLIM_MEMBER_DIDS="did:key:z6Mkge1mWaseFtyda9j32yeG6smN6n2LXD6rnMXmvCG8vbWb"
POLIS_AGENT_ID=avatar agentbridge slim group \
  --channel agntcy/agentbridge/dir-room \
  --members "running:ai_ml_engineering/agent_orchestration/multi_agent_coordination" \
  --runtime "$DEMO_DIR_SERVER"
```

```text
Resolved 2 candidate member(s):
  codex  did=did:key:z6Mkvi7ZnDzbtn1FmXjA541WKTkDYe8kFcUQajvtagGuVcwu  slim://127.0.0.1:47660
  copilot  did=did:key:z6Mkk7DPE4Y9bBPi2iJd5Suz191myajCA4Sv839g5aVMgQKA  slim://127.0.0.1:47660
created channel agntcy/agentbridge/dir-room as moderator agntcy/agentbridge/avatar (did:key:z6Mkge1mWaseFtyda9j32yeG6smN6n2LXD6rnMXmvCG8vbWb)
agent agntcy/agentbridge/avatar
  auth:  did
  role:  moderator
  did:   did:key:z6Mkge1mWaseFtyda9j32yeG6smN6n2LXD6rnMXmvCG8vbWb
  human: <unset SLIM_HUMAN_DID>
invited agntcy/agentbridge/z6Mkvi7ZnDzbtn1FmXjA541WKTkDYe8kFcUQajvtagGuVcwu-a2a to agntcy/agentbridge/dir-room (moderator did:key:z6Mkge1mWaseFtyda9j32yeG6smN6n2LXD6rnMXmvCG8vbWb)
invited agntcy/agentbridge/z6Mkk7DPE4Y9bBPi2iJd5Suz191myajCA4Sv839g5aVMgQKA-a2a to agntcy/agentbridge/dir-room (moderator did:key:z6Mkge1mWaseFtyda9j32yeG6smN6n2LXD6rnMXmvCG8vbWb)
channel agntcy/agentbridge/dir-room is open with 2 invited member(s); interrupt to close it
```

The resolved candidates are the two agents from step 4, and each invite goes
to the listener the candidate's DID implies, `agntcy/agentbridge/<key>-a2a`.
If a listener's `SLIM_MEMBER_DIDS` leaves out the other one, the second invite
fails with `message send retries exhausted`.

`running:` trusts what the agents say about themselves: any workload the
daemon reports with a matching skill gets its DID into the group's trust set.
Use it only on a daemon whose workloads you trust.

## 6. The member-source techniques

`--members` accepts four interchangeable spec forms, and repeating the flag
combines them:

| Spec | Technique |
|---|---|
| `running:<skill>` | Discover running agents by capability — `dirctl runtime list --skill` under the hood, against `--runtime` |
| `skill:<skill>` | Search Directory records for a capability — `dirctl search --skill`, against `--dir-server` |
| `did:<did>` | Look up an already-known DID in Directory records — `dirctl search --author` |
| `explicit:<name>=<did>[@<endpoint>]` | Fully manual, no discovery round-trip |

`skill:` and `did:` read A2A card records stored in Directory; nothing in
agentbridge writes those, so use them for records published elsewhere.
`explicit:` is the way to trust a DID before its agent has announced anything,
since there is nothing yet for discovery to find:

```bash
--members "explicit:claude-code=did:key:z6MkqvW7AXh2QAnrqrnqxwhsp5vdott2dtAU9YFext9DMWD6"
```

## Notes and limitations

- **The channel mechanics are unchanged.** Creating, inviting and joining run
  the exact code paths [the other demo](did-agent-group.md) exercises; only how
  the member list is arrived at differs.
- **There is no live `invite-from`.** `shadictl`'s shell could re-resolve a
  member source inside a running session, but it could only invite DIDs the
  trust set already held — a newly-discovered agent was reported and skipped.
  `slim group` resolves once, at startup, so the remedy is the one that shell
  printed anyway: restart with a broader `--members` set.
- **Membership vs. admission.** Inviting a discovered agent into a *running*
  session (`Session::invite_and_wait`) is fully dynamic — no restart needed.
  *Admission* — whose DID is cryptographically allowed to even connect — is
  fixed for the life of the moderator's `App`; SLIM builds that JWKS once,
  with no live mutation API. `--members` resolves a deliberately broad trust
  superset up front for exactly this reason: an agent announced after the
  group started needs the group restarted.
- **Only agents that announced their DID become members.** Containers announced
  by their labels don't carry one yet, so `running:` skips them.
- **Real OASF skill names are required.** `register` validates `--skill`
  against a live OASF schema server — invented skill strings are rejected.
  Browse valid classes at
  [github.com/agntcy/oasf](https://github.com/agntcy/oasf/tree/main/schema/skills)
  if you adapt this demo to different capabilities.
- **`slim join` blocks** (listening for the moderator's invite) until invited
  or its `--timeout-seconds` elapses — give it a generous window, same as the
  other demo. `slim group` likewise stays in the foreground as moderator.
- **This demo hasn't been captured as a single scripted run** (unlike
  [`run-demo.sh`](run-demo.sh) for the other one). Steps 1–5 were run live
  against a local `dirctl daemon`.

## Next steps

- See the [Runtime Discovery Demo](dir-runtime-discovery.md) for running an
  agent skill from a Directory record as an agent and finding it by skill
  while it runs.
- See [AgentBridge](../agentbridge.md) for the full CLI coding-agent interconnect.
- See [Secure Agent Group Demo](did-agent-group.md) for the DID-identity and
  A2A-messaging half of this picture — unaffected by anything here.
- Look up exact `agentbridge` flags in the [CLI Reference](../cli.md).
