# CLI Reference

```text
agentbridge <COMMAND>

  register        Register and start a CLI tool adapter
  list            List running agents (on this machine or in dir-runtime)
  handoff         Hand off context from one CLI tool to another
  delegate        Delegate a single task to a remote agentbridge adapter over A2A/SLIM
  request-invite  Ask a channel's owner over A2A to let someone into the channel
  coordinate      Run autonomous multi-round coordination toward a programming goal
  slim            Native SLIM helpers and the A2A-over-SLIMRPC surface
  dir             Log in to, pull from, search and verify records in the Agent Directory
```

## `agentbridge register`

Exposes a local tool as an A2A service. **It refuses to start unconfined** —
see [Security Notes](security.md#what-a-task-can-do).

```bash
docker run --network=none ... agentbridge register \
  --tool claude-code --a2a-listen "$SLIM_ENDPOINT"
```

| Flag | Meaning |
| --- | --- |
| `--tool <TOOL>` | `generic-stdio`, or a bundled profile: `claude-code`, `copilot`, `codex`, `cursor-agent`, `goose`, `opencode` |
| `--name <NAME>` | The agent's name — its card, its SLIM name (`agntcy/agentbridge/<NAME>-a2a`), what `delegate --to` reaches, and with `POLIS_HUMAN_SEED` its DID. ASCII letters, digits, `-`, `_`; max 64 |
| `--command <COMMAND>` | Subprocess command (required for `generic-stdio`) |
| `--arg <ARG>` | Extra arguments forwarded to the subprocess |
| `--slim-endpoint <ADDR>` | Start a SLIM A2A listener. DID auth only — shared secrets are not supported |
| `--slim-advertise <ADDR>` | Address to advertise when callers reach this agent elsewhere (a published container port, an ingress host). Must carry a port; never changes where the listener attaches |
| `--a2a-listen <HOST:PORT>` | Official A2A unicast listener. Loopback may be plaintext; any other bind requires `A2A_TLS_CERT` / `A2A_TLS_KEY` (TLS 1.3) |
| `--a2a-binding <B>` | `grpc` (default), `jsonrpc`, or `http+json` |
| `--admission-policy <FILE>` | Callers must present a credential it accepts |
| `--dir-announce` | Announce the agent to runtime discovery (dir-runtime) while it runs. Needs a listener |
| `--verbose` | Print full request/response text rather than a one-line preview |

Each distinct `--name` is its own identity, which is what lets one host run
several agents that peers can tell apart.

A listener also needs a gate on who may send it tasks. `--slim-endpoint` under
the default closed admission is gated by the `SLIM_MEMBER_DIDS` allow-list.
`--a2a-listen`, and SLIM under open admission (`AGENTBRIDGE_SLIM_ADMISSION=open`),
refuse to start unless `--admission-policy` or `AGENTBRIDGE_MEMBER_HUMAN_DIDS` is set.

## `agentbridge list`

```bash
agentbridge list --local
agentbridge list --skill code-generation
```

| Flag | Meaning |
| --- | --- |
| `--local` | Listeners started on this host |
| `--skill <OASF_SKILL>` | Only agents with this skill (repeatable). Listeners that aren't announced carry no skills and are left out |
| `--runtime <ADDR>` | dir-runtime to ask for running agents (default `localhost:8888`) |

## `agentbridge handoff`

Moves one agent's context to another.

```bash
agentbridge handoff --from claude-code --to copilot --save ctx.json
```

`--from` and `--to` take the same specs as `coordinate`: a native tool name,
`generic-stdio:<cmd>`, `slim:<id>`, or a bare command. `--from-file` replays a
saved `ContextPacket` instead of snapshotting a live source.

!!! note "The snapshot is a summary"

    It is an LLM session summary this cycle, not a true session export.

## `agentbridge delegate`

One task out, one result back.

```bash
agentbridge delegate --to did:key:z6Mk... "write the parser tests"
```

| Flag | Meaning |
| --- | --- |
| `--to <TO>` | Agent DID, or a local alias from `list --local`. **The DID is the portable name; URLs are locators and can change** |
| `--agent-id <ID>` | Your local agent ID (`POLIS_AGENT_ID`, default `avatar`) |
| `--endpoint <ADDR>` | SLIM node (`SLIM_ENDPOINT`, default `127.0.0.1:47357`) |
| `--a2a-url <URL>` | Locator override. Does **not** identify the peer — still pass `--to did:key:…` |
| `--context-id <ID>` | A2A context to send in. Tasks in one context continue a single harness session on the peer. Omitted, it derives one from `IOC_SESSION_ID`, `CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID` or `CODEX_SESSION_ID`; pass empty for an independent task |
| `--human-key <PATH>` | Your OpenSSH Ed25519 private key. Each task carries a binding it signs for your agent DID, valid for five minutes, which a listener with `AGENTBRIDGE_MEMBER_HUMAN_DIDS` requires. An encrypted key is opened with `POLIS_SSH_PASSPHRASE` |
| `--binding <PATH>` | A binding certificate issued for your agent DID elsewhere (agntcy/shadi#354), attached to each task as it is. When it names your agent it is used instead of `--human-key`. The send fails if it has expired, doesn't verify, or names another agent |

Without either flag, `delegate` uses `AGENTBRIDGE_HUMAN_BINDING`, else
`AGENTBRIDGE_HUMAN_KEY`: a flag on the command line always wins over the
environment.

A listener started with `AGENTBRIDGE_MEMBER_HUMAN_DIDS` runs a task only from an
agent bound to one of those humans. `POLIS_HUMAN_SEED` or `POLIS_AGENT_KEY`
still provides the agent's own DID; `--human-key` / `AGENTBRIDGE_HUMAN_KEY` is
separate and supplies the human key that signs the binding, or
`--binding` / `AGENTBRIDGE_HUMAN_BINDING` a certificate it signed earlier.
`agentbridge slim whoami` prints the human DID of that certificate or key —
check that it matches an entry in an existing listener's
`AGENTBRIDGE_MEMBER_HUMAN_DIDS` (an unlisted human DID is rejected, not parked as
`AUTH_REQUIRED`), or update that allow-list. A certificate names one agent:
run `whoami` with the agent ID you send as (`POLIS_AGENT_ID=avatar`, the
`delegate` default; `whoami` otherwise uses `agent`). With
`AGENTBRIDGE_HUMAN_BINDING` or `AGENTBRIDGE_HUMAN_KEY` set, every command that sends a
task (`delegate`, `handoff`, `request-invite`, `coordinate`, and a
listener's own sends) attaches the binding. A command sending as another
agent than the certificate names, such as `coordinate` (`coordinator`),
signs with `AGENTBRIDGE_HUMAN_KEY` instead, or sends unbound when it isn't set,
and logs a warning once. Set `AGENTBRIDGE_HUMAN_BINDING_STRICT=1` to make such a
certificate an error instead. `--binding` is always strict: a certificate you
name on the command line must be for the agent you send as. These
commands pick the certificate or key again for every task they send, so a
reissued certificate is used from the next one. `coordinate` checks the
certificate or key once before a run with `slim:` agents, so one it can't use
stops the run before it starts.

!!! warning "The human key can enrol any agent"
    Whoever can read the human key can sign a binding for any agent DID, and
    every listener that lists that human admits it. Harnesses don't get
    `AGENTBRIDGE_HUMAN_KEY` or `POLIS_SSH_PASSPHRASE`, but a harness running as
    the same OS user can still read the key file. On a host where agents run,
    prefer a certificate (`AGENTBRIDGE_HUMAN_BINDING`) and keep the key
    elsewhere, use a dedicated key rather than your main SSH key, and see
    [Security](security.md#identity-spoofing-and-provenance-ambiguity).
    Making send-time signing with the key opt-in is
    [agentbridge#161](https://github.com/a2aproject/agentbridge/issues/161).

## `agentbridge coordinate`

Several agents, several rounds, converging on one artifact.

```bash
agentbridge coordinate --goal "implement a JSON parser in Rust" \
  --agents claude-code,slim:reviewer --quorum 2 --output parser.rs
```

| Flag | Meaning |
| --- | --- |
| `--goal <GOAL>` | What to achieve |
| `--agents <SPECS>` | Comma-separated: `claude-code`, `goose`, `claude-code:/path`, `generic-stdio:<cmd>`, `slim:<id>`, `slim:<id>@<host:port>` |
| `--quorum <N>` | Endorsements the winner needs (default 2). A round without them repeats; the last round takes the most-endorsed artifact |
| `--max-rounds <N>` | Rounds before force-finalising (default 5) |
| `--pattern <P>` | CONVERGE class: `development` (default, propose/vote for code), `preference`, `cascade`, `resource` |
| `--assembly` | Run ASSEMBLY first and infer the CONVERGE class from replies |
| `--require-human` | Require explicit approval before accepting the result |
| `--session <ID>` | Scopes the coordinator's SLIM name so concurrent runs don't collide |
| `--report <PATH>` | Machine-readable JSON run report |

See [ASSEMBLY and CONVERGE](assembly-converge.md).

## IoC protocols: `--protocol concord`, `accord` and `both`

`register` and `coordinate` take `--protocol` to run one of the
[IoC](https://github.com/ioc-project/cognition-protocols) group protocols
instead of the default behaviour. Each is behind a cargo feature that the
default build leaves out (`cargo build --features concord,accord`), and `--protocol`
takes one value: `concord`, `accord`, or `both`, which runs ACCORD and then
CONCORD (see below). The protocol's guidance comes from its library; agentbridge
only carries the messages.

| | CONCORD | ACCORD |
| --- | --- | --- |
| What it does | Peers negotiate one outcome every participant rates above a threshold | An initiator aligns specialists on one model and locks an Intent Contract |
| Transport | A2A Collaborate group (broadcast) | Point-to-point A2A, one task per turn |
| Member | `register --protocol concord`, the tool is the model | `register --protocol accord`, still serves ordinary prompts |
| Initiator | `coordinate --protocol concord`, no model of its own | `coordinate --protocol accord`, no model of its own |

```bash
# CONCORD
agentbridge register --protocol concord --name microservices --tool claude-code \
  --command "$PWD" --slim-endpoint "$SLIM_ENDPOINT" --peer-agent-ids coordinator,monolith
agentbridge coordinate --protocol concord --agents slim:microservices,slim:monolith \
  --reject "no decision is made" --ideal "one decision everyone can live with" \
  --goal "decide how to build notification delivery"

# ACCORD
agentbridge register --protocol accord --name microservices --tool claude-code \
  --command "$PWD" --slim-endpoint "$SLIM_ENDPOINT"
agentbridge coordinate --protocol accord --agents slim:microservices,slim:monolith \
  --key-terms latency --report contract.json --goal "choose an architecture"
```

| Flag | Meaning |
| --- | --- |
| `register --name <ID>` | The agent's name; with `concord` it is its id in the group |
| `register --peer-agent-ids <IDS>` | The other members, the initiator included (`concord` only) |
| `coordinate --agents <SPECS>` | The members: `slim:<name>` specs like the basic `coordinate`. `concord` also takes plain ids (`a,b`) and needs at least two |
| `coordinate --reject`, `--ideal` | The worst and the best outcome, as states (`concord`, required) |
| `coordinate --key-terms <TERMS>` | The terms the specialists must define because they may read them differently (`accord`, required) |
| `coordinate --report <PATH>` | JSON report of the run (`accord`: contract, glossary, acceptance checks, flagged items) |

`--schema` says what a candidate is in CONCORD: `default` or `open` for open
text (the default), a list of options (`a,b,c`), or a JSON Schema inline or in
a file. `--threshold`, `--budget`, `--timeout` and `--retries` are CONCORD's.

How ACCORD runs:

- A specialist recognises an ACCORD request by its content and answers it as
  the protocol's guidance says; any other prompt is served as usual.
- The initiator walks the phases (convene, frame, ground, clarify when
  definitions differ, verify) and stops at the lock. It reports the contract;
  it does not send an execution request.
- The acceptance checks come from the frame's `objective` atoms. Without
  `required_knowledge` the run flags `coverage_untested`.
- Requests travel as agentbridge's signed A2A tasks, without the ACCORD media
  type on the wire for now. A specialist has no reply timeout, as in the
  coordination patterns.

`--protocol both` runs ACCORD and then CONCORD on the same task, and needs a
build with both features:

```bash
agentbridge register --protocol both --name microservices --tool claude-code \
  --command "$PWD" --slim-endpoint "$SLIM_ENDPOINT" --peer-agent-ids coordinator,monolith
agentbridge coordinate --protocol both --agents slim:microservices,slim:monolith \
  --key-terms service --reject "no decision is made" --ideal "one decision everyone can live with" \
  --report both.json --goal "decide how to build notification delivery"
```

- `register --protocol both` is an ACCORD specialist and a CONCORD member in one
  process. It takes the flags of both (`--slim-endpoint`, `--peer-agent-ids`),
  and ends when the CONCORD run does. The CONCORD member joins under
  `agntcy/agentbridge/<name>-concord`, apart from the specialist's listener.
- `coordinate --protocol both` runs ACCORD with the `slim:<name>` specs in
  `--agents` and the `--key-terms`. When it has locked a contract, it opens a
  CONCORD run among the same agents with the anchors, and adds the contract to
  the problem as JSON after the line `Agreed in ACCORD:`. If ACCORD does not lock,
  CONCORD is not run. `--report` holds the report of each as `accord` and
  `concord`.

A runnable example of each is in `examples/agentbridge-ioc`.

## `agentbridge request-invite`

Asks a channel's owner to admit someone.

```bash
agentbridge request-invite --owner agntcy/agentbridge/owner \
  --channel agntcy/agentbridge/my-room \
  --invitee-name agntcy/agentbridge/planner --invitee-did did:key:z6Mk...
```

`--owner-did` is sealed into the signed request so it cannot be redirected to
a different agent. No discovery for it exists yet — the caller must already
know it.

## `agentbridge dir`

Wraps `dirctl`, which must be on the `PATH` (`brew tap agntcy/dir && brew install dirctl`).

```bash
agentbridge dir login
agentbridge dir pull acme/reviewer:v1.0.0
agentbridge dir verify bafkrei... --oidc-issuer https://token.actions.githubusercontent.com
```

| Command | Meaning |
| --- | --- |
| `login` | Authenticate with the Agent Directory and keep the token in the secret store |
| `pull <REF>` | Fetch an OASF record and cache it in `~/.agentbridge/records/` |
| `info <REF>` | Summarise a record |
| `search --skill <SKILL>` | Search records by OASF skill |
| `verify <CID>` | Verify a record's Sigstore signature |

The token is `--gh-token` (or `DIRECTORY_CLIENT_GITHUB_TOKEN`), else the secret
store key `--token-key` (default `dir/gh_token`), else `dirctl`'s own cached
login. `--server-addr` defaults to `prod.gateway.ads.outshift.io:443`.

The `dirctl` it runs is the one on the `PATH`, or the one `AGENTBRIDGE_DIRCTL_BINARY`
names (`SHADI_DIRCTL_BINARY` still works). `register --record`, `list` and the
member lookups use the same variable.

## `agentbridge slim`

```text
  start-node       Run a native SLIM node in the foreground with mTLS defaults
  a2a-echo-peer    Serve one task-backed A2A request over SLIMRPC
  a2a-send         Send a unary or streaming A2A request over SLIMRPC
  a2a-collaborate  Collaborate with a group of A2A peers over SLIMRPC
  group            Create a channel, invite its members, and stay attached as moderator
  join             Join a channel and wait for the moderator's invitation
  whoami           Print this agent's SLIM name, role and DID
  controller       Drive a SLIM node's controller API
```

### `slim start-node`

The node reads its server certificate, private key and client CA from
`SLIM_SERVER_TLS_CERT`, `SLIM_SERVER_TLS_KEY` and `SLIM_SERVER_TLS_CA`.
An empty variable counts as unset. Set the certificate and key together;
when they are set, `SLIM_SERVER_TLS_CA` is required too, because it decides
which client certificates the node admits. `SLIM_SERVER_TLS_CA` on its own
overrides only the client CA. With none set, the node uses `server.crt`,
`server.key` and `ca.crt` under `$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/`.
An unset or empty `AGENTBRIDGE_TMP_DIR` defaults to `~/.agntcy/agentbridge`,
so the bundle is `~/.agntcy/agentbridge/agentbridge-slim-mtls/`: the same directory
clients use, and where `tools/generate_slim_mtls_certs.sh` writes by default.
A missing-file error includes the resolved path.
`slim a2a-echo-peer --start-local-node` starts its node the same way;
without `--start-local-node` the echo peer reads none of these variables.

### `slim group`

Long-running: it creates the channel, invites, and stays attached as
moderator.

```bash
agentbridge slim group --channel agntcy/agentbridge/my-room \
  --members running:code-generation \
  --invite agntcy/agentbridge/claude-code
```

| Flag | Meaning |
| --- | --- |
| `--channel <NAME>` | Channel to create and moderate |
| `--members <SPEC>` | Repeatable: `skill:<skill>`, `running:<skill>`, `did:<did>`, `explicit:<name>=<did>[@<endpoint>]` |
| `--invite <SLIM_NAME>` | A name to invite literally, repeatable |
| `--runtime <ADDR>` | dir-runtime for `running:` specs |
| `--limit <N>` | Max results per resolved member source (default 20) |

!!! important "`--members` and `--invite` address peers differently"

    A resolved `--members` candidate is invited **at the listener its DID
    implies**. A peer that ran `slim join` registers under **its own name**,
    which only `--invite` can express. Use `--invite` for joiners.

### `slim join`

Blocks until the moderator invites it.

```bash
agentbridge slim join --channel agntcy/agentbridge/my-room --timeout-seconds 60
```

Without `--timeout-seconds` it waits indefinitely. Start joiners **before**
`slim group`, which invites as soon as it opens the channel.

## Next steps

- [Getting Started](getting_started.md) — these commands in order.
- [AgentBridge in depth](agentbridge.md) — what each one does underneath.
- [Secure Agent Group Demo](demos/did-agent-group.md) — a full run.
