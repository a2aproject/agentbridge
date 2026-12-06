# Demo: form a SLIM group by discovering members in the Agent Directory

This walkthrough forms a SLIM group where the **moderator** doesn't start out
knowing who's in it — it discovers members by capability (skill) or by an
already-known DID via the [AGNTCY Agent Directory](https://github.com/agntcy/dir)
(DIR), and can pull a newly-discovered agent into an already-running group
later, without ever losing the option to add someone by hand.

This is a separate, additive demo from
[Secure Agent Group Demo](did-agent-group.md) — that one still works exactly
as written; nothing here changes it. `slim group`'s channel creation and
inviting, and `slim join`, are untouched by any of this.

## What this shows

- **Real, connectable AgentCards in DIR** — `agentbridge register --dir-publish`
  publishes a real A2A `AgentCard` (real skills, real SLIM endpoint) wrapped in
  DIR's `integration/a2a` OASF module, with the agent's `did:key` as the
  record's `authors` entry — not a disconnected placeholder record.
- **Discovery by skill** — `agentbridge list --published` and `agentbridge slim
  group --members skill:<skill>` resolve real `{name, did,
  slim_endpoint}` triples from a Directory search, not raw CLI output.
- **Discovery by already-known DID** — `--members did:<did>` resolves an
  agent's current name/endpoint from Directory when the moderator already
  trusts a specific DID but not necessarily anything else about it.
- **The fully-manual technique, formalized** — `--members
  explicit:<name>=<did>[@<endpoint>]` names an agent directly, no Directory
  round-trip at all, as a peer to the two discovery techniques above.
- **Trust set resolved up front** — `--members` resolves every spec before the
  channel opens, and each resolved DID both joins the group's trust set and gets
  invited. Admission is fixed for the life of the moderator's node, so a member
  discovered later needs the group restarted with a broader `--members` set.

## Prerequisites

```bash
# 1. Install the released CLI (docs/content/install.md); `agentbridge` must be on PATH
brew tap agntcy/agentbridge https://github.com/agntcy/agentbridge
brew install agntcy/agentbridge/agentbridge

# 2. Generate mTLS material for the SLIM transport (one CA + client/server certs)
export DEMO=/tmp/agentbridge-dir-demo
bash tools/generate_slim_mtls_certs.sh "$DEMO/agentbridge-slim-mtls"

# 3. Install dirctl if you don't already have it
brew tap agntcy/dir https://github.com/agntcy/dir/ && brew install dirctl
```

### Start a local Agent Directory node

`dirctl daemon start` runs a complete local DIR node in one process — API
server, reconciler, SQLite database, and a local content store — with no
Docker, Postgres, or external OCI registry required:

```bash
dirctl daemon start
dirctl daemon status   # "Daemon is running"
```

!!! warning "macOS: port 5000 conflicts with AirPlay Receiver"
    The daemon's embedded content store defaults to `localhost:5000` for its
    OCI-compatible registry, which on macOS is claimed by AirPlay Receiver by
    default — pushes fail with a `403 Forbidden` that has nothing to do with
    agentbridge or DIR permissions. Either turn off AirPlay Receiver (System
    Settings → General → AirDrop & Handoff), or point the daemon at a
    different port with a custom config:

    ```bash
    cp $(brew --prefix dirctl 2>/dev/null || echo .)/../share/dirctl/daemon.config.yaml \
      ~/.agntcy/dir/daemon.config.yaml 2>/dev/null || \
    curl -s https://raw.githubusercontent.com/agntcy/dir/main/cli/cmd/daemon/daemon.config.yaml \
      -o ~/.agntcy/dir/daemon.config.yaml
    sed -i '' 's/registry_address: "localhost:5555"/registry_address: "localhost:5556"/' ~/.agntcy/dir/daemon.config.yaml
    dirctl daemon start --config ~/.agntcy/dir/daemon.config.yaml
    ```

Stop it later with `dirctl daemon stop`.

## 1. Shared environment (every terminal)

```bash
source docs/content/demos/demo-env-dir.sh
```

Unlike [`demo-env.sh`](demo-env.sh), this **deliberately doesn't set
`SLIM_MEMBER_DIDS`** for the moderator — that's the whole point: the
moderator's trust set gets built from Directory discovery, not a
hand-written list.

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

## 3. Register two agents, publishing real AgentCards to DIR

Each agent terminal needs the moderator's DID in its own `SLIM_MEMBER_DIDS`
(to admit the moderator's future invite) — get it once with `slim whoami`:

```bash
source docs/content/demos/demo-env-dir.sh
SHADI_AGENT_ID=avatar agentbridge slim whoami | grep did:
#   did:   did:key:z6MkwE1Y6L4KLgaQMACssnKN9LSEGTJpgdJxATgvRJAgkF76
```

**Terminal copilot** and **Terminal codex** — register a real listener and
publish its AgentCard to the local DIR node. `agentbridge register
--slim-endpoint` refuses to start unless it is already running under a sandbox
that blocks network by default. agentbridge implements none of its own — it
probes for one, so any confinement satisfies it, `docker run --network=none`
included. These blocks use [shadi](https://github.com/agntcy/shadi)'s `shadictl`,
whose policies are inherited by whatever CLI the adapter spawns; build it from
that repository, it is not part of agentbridge.

```bash
source docs/content/demos/demo-env-dir.sh
export SLIM_MEMBER_DIDS="did:key:z6MkwE1Y6L4KLgaQMACssnKN9LSEGTJpgdJxATgvRJAgkF76"
SHADI_AGENT_ID=copilot shadictl --net-block \
  --net-allow "$SLIM_ENDPOINT" --net-allow "$DEMO_DIR_SERVER" \
  --net-allow schema.oasf.outshift.com:443 \
  --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" -- \
  agentbridge register --tool copilot \
  --command "$(pwd)" --slim-endpoint "$SLIM_ENDPOINT" \
  --skill ai_ml_engineering/agent_orchestration/multi_agent_coordination \
  --dir-publish --dir-server "$DEMO_DIR_SERVER"
```

```text
Registered Copilot adapter (agent id: copilot)
Starting SLIM A2A listener on 127.0.0.1:47660 as agntcy/agentbridge/copilot-a2a ...
Publishing AgentCard for 'copilot' to 127.0.0.1:8888...
Published. CID: baeareiccmurazht4fdrmlcl3optjab7qvybnejojjappzfgjhmgqx6dd5u
[agentbridge] ready — listening on agntcy/agentbridge/copilot-a2a
```

`--allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local"` lets each listener write its
lease there for `agentbridge list --local`; the rest of `$AGENTBRIDGE_TMP_DIR` (the
mTLS material) stays read-only.

Repeat in **Terminal codex** with `--tool codex`. An agent advertises only the
skills it is given: `--skill` names an [OASF](https://github.com/agntcy/oasf)
1.1.0 class, checked against the OASF schema server before the listener starts
(hence `--net-allow schema.oasf.outshift.com:443`), and the record
`--dir-publish` pushes carries it. Here both get
`ai_ml_engineering/agent_orchestration/multi_agent_coordination`, which step 5
searches for.

## 4. Discover them with `agentbridge list --published`

**Any terminal:**

```bash
source docs/content/demos/demo-env-dir.sh
agentbridge list --published --dir-server "$DEMO_DIR_SERVER"
```

```text
Searching Agent Directory (127.0.0.1:8888) for published A2A agents...

codex     did=did:key:z6MkjFJX8CHfgsZKWpS2FfQz38KyzHkf2mDo1vKJ9rMfSUvg  slim://127.0.0.1:47660
copilot   did=did:key:z6MkfGB4nkEoDvT6KgdPbobdXqnWh5K8jQSy3Ho5Ga6CdJFb  slim://127.0.0.1:47660
```

Both entries are real, resolved from Directory records `agentbridge list`
pulled and parsed — not raw `dirctl` stdout.

`--published` shows every A2A agent in the Directory (records with an
`integration/a2a` module); `--skill <class>` (repeatable) narrows it to agents
with any of those skills:

```bash
agentbridge list --published --dir-server "$DEMO_DIR_SERVER" \
  --skill ai_ml_engineering/agent_orchestration/multi_agent_coordination
```

Without `--published`, `agentbridge list` lists *running* agents instead: this
host's listeners, and agents announced to runtime discovery (see
[Runtime Discovery Demo](dir-runtime-discovery.md)).

Listeners on this host (no DIR) are listed the same way after
`register --slim-endpoint`:

```bash
agentbridge list --local
```

`register --tool cursor-agent` works the same as copilot/codex.

## 5. Moderator: create a group by discovering its members

**Terminal M.** `slim group` resolves every `--members` spec first, folds the
resolved DIDs into this process's trust set, creates the channel, invites each
candidate, and then stays attached as moderator until interrupted:

```bash
SHADI_AGENT_ID=avatar agentbridge slim group \
  --channel agntcy/agentbridge/dir-room \
  --members "skill:ai_ml_engineering/agent_orchestration/multi_agent_coordination" \
  --dir-server "$DEMO_DIR_SERVER"
```

```text
Resolved 2 candidate member(s):
  codex     did=did:key:z6MkjFJX8CHfgsZKWpS2FfQz38KyzHkf2mDo1vKJ9rMfSUvg  slim://127.0.0.1:47660
  copilot   did=did:key:z6MkfGB4nkEoDvT6KgdPbobdXqnWh5K8jQSy3Ho5Ga6CdJFb  slim://127.0.0.1:47660
created channel agntcy/agentbridge/dir-room as moderator agntcy/agentbridge/avatar (did:key:z6MkwE1Y6L4KLgaQMACssnKN9LSEGTJpgdJxATgvRJAgkF76)
agent agntcy/agentbridge/avatar
  auth:  did
  role:  moderator
  did:   did:key:z6MkwE1Y6L4KLgaQMACssnKN9LSEGTJpgdJxATgvRJAgkF76
  human: did:key:z6MkhVTmZLk7g6zRXm8DF2u2Y5b2WCkC75n16xuoJDN1X4Bp
invited agntcy/agentbridge/copilot-a2a to agntcy/agentbridge/dir-room (moderator did:key:z6MkwE1Y…)
invited agntcy/agentbridge/codex-a2a to agntcy/agentbridge/dir-room (moderator did:key:z6MkwE1Y…)
channel agntcy/agentbridge/dir-room is open with 2 invited member(s); interrupt to close it
```

In `shadictl` this was `slim create-group`, which only built the trust set and
then handed off into the interactive shell to do the inviting. There is no shell
here, so `slim group` does both and stays in the foreground instead.

## 6. Two ways to be invited

A resolved `--members` candidate is invited **at the listener its DID implies** —
the `agntcy/agentbridge/<tool>-a2a` adapter step 4 registered, which is already running
and needs no further action. That is why the invites above name `copilot-a2a`
rather than `copilot`.

A peer that instead joins by hand registers under **its own** name:

```bash
SHADI_AGENT_ID=copilot agentbridge slim join \
  --channel agntcy/agentbridge/dir-room --timeout-seconds 120
```

That name is not derivable from a DID, so the moderator has to be told it
literally — which is what `--invite` is for, and it combines freely with
`--members`:

```bash
SHADI_AGENT_ID=avatar agentbridge slim group \
  --channel agntcy/agentbridge/dir-room \
  --members "skill:ai_ml_engineering/agent_orchestration/multi_agent_coordination" \
  --invite agntcy/agentbridge/copilot \
  --dir-server "$DEMO_DIR_SERVER"
```

Since `slim group` invites as soon as the channel opens, start any `slim join`
peers **before** it, or they will not be listening when their invitation arrives.

## 7. Growing the group: a member discovered later

Register one *more* matching adapter after the group already exists:

**Terminal claude-code** (opened now, after step 5):

```bash
source docs/content/demos/demo-env-dir.sh
export SLIM_MEMBER_DIDS="did:key:z6MkwE1Y6L4KLgaQMACssnKN9LSEGTJpgdJxATgvRJAgkF76"
SHADI_AGENT_ID=claude-code shadictl --net-block \
  --net-allow "$SLIM_ENDPOINT" --net-allow "$DEMO_DIR_SERVER" \
  --net-allow schema.oasf.outshift.com:443 \
  --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" -- \
  agentbridge register --tool claude-code \
  --command "$(pwd)" --slim-endpoint "$SLIM_ENDPOINT" \
  --skill ai_ml_engineering/agent_orchestration/multi_agent_coordination \
  --dir-publish --dir-server "$DEMO_DIR_SERVER"
```

`claude-code` now matches the same skill search — but its DID was never in the
running group's trust set, and **admission cannot be widened live**: SLIM builds
the moderator's JWKS once when its node starts, with no mutation API. So the
group has to be restarted to admit it. Interrupt `slim group` and run it again;
the same `--members skill:` spec now resolves all three.

The fix is to include the DID in the trust superset up front. `did:<did>` cannot
do that before the agent has published anything — there is nothing for a
Directory search to find — but `explicit:` can, since it names a DID directly
with no Directory round trip:

```bash
SHADI_AGENT_ID=avatar agentbridge slim group \
  --channel agntcy/agentbridge/dir-room \
  --members "skill:ai_ml_engineering/agent_orchestration/multi_agent_coordination" \
  --members "explicit:claude-code=did:key:z6MkkYR1mqCHqEutWUM6bKoqPsPj2diDu8ykXk3cZMGxeQV9" \
  --dir-server "$DEMO_DIR_SERVER"
```

That puts the DID in the trust superset immediately, before `claude-code` exists
in the Directory at all — so when it later registers and its listener comes up,
a restart admits it without the moderator having to learn anything new.

## 8. The other member-source techniques

`--members` accepts three interchangeable spec forms, freely combinable in one
invocation:

| Spec | Technique |
|---|---|
| `skill:<skill>` | Discover by capability — `dirctl search --skill` under the hood |
| `did:<did>` | Discover by an already-known DID — `dirctl search --author` |
| `explicit:<name>=<did>[@<endpoint>]` | Fully manual, no Directory round-trip |

```bash
SHADI_AGENT_ID=avatar agentbridge slim group \
  --channel agntcy/agentbridge/multi-source-room \
  --members "skill:ai_ml_engineering/agent_orchestration/multi_agent_coordination" \
  --members "did:did:key:z6MkkYR1mqCHqEutWUM6bKoqPsPj2diDu8ykXk3cZMGxeQV9" \
  --members "explicit:trusted-bot=did:key:z6Mk...@10.0.0.5:47560" \
  --dir-server "$DEMO_DIR_SERVER"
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
  superset up front for exactly this reason.
- **Real OASF skill names are required.** `dirctl push` validates records
  against a live OASF schema server — invented skill strings are rejected.
  Browse valid classes at
  [github.com/agntcy/oasf](https://github.com/agntcy/oasf/tree/main/schema/skills)
  if you adapt this demo to different capabilities.
- **`slim join` blocks** (listening for the moderator's invite) until invited
  or its `--timeout-seconds` elapses — give it a generous window, same as the
  other demo. `slim group` likewise stays in the foreground as moderator.
- **This demo hasn't been captured as a single scripted run** (unlike
  [`run-demo.sh`](run-demo.sh) for the other one) — the discovery and
  resolution steps were verified live against a real local `dirctl daemon`
  under the previous `shadictl` commands; the invite and join handshakes
  follow the same manual, multi-terminal choreography the other demo
  documents and recommends generous timeouts for.

## Next steps

- Read the design rationale in the plan this demo exercises, or see
  [AgentBridge](../agentbridge.md) for the full CLI coding-agent interconnect.
- See [Secure Agent Group Demo](did-agent-group.md) for the DID-identity and
  A2A-messaging half of this picture — unaffected by anything here.
- Look up exact `agentbridge` flags in the [CLI Reference](../cli.md).
