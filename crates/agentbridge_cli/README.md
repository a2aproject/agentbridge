# agentbridge CLI

`agentbridge` is the command-line interface for the agentbridge general-purpose
agent interconnect. It registers agents (CLI coding tools like Claude Code,
Copilot, Codex, Cursor Agent, or any subprocess that speaks the agentbridge
JSON protocol) as live A2A services, lists them via DIR discovery, hands off
context between them, and coordinates them autonomously toward a shared goal.

## Install

```bash
cargo install agntcy-agentbridge-cli
```

From a checkout of this repository, `cargo install --path crates/agentbridge_cli`.

## Confinement is required

`register --slim-endpoint` and `register --a2a-listen` refuse to start unless
the kernel already confines this process's network. The check probes the
kernel rather than trusting an environment variable, so **any** sandbox
satisfies it:

```bash
docker run --network=none ... agentbridge register --tool claude-code ...
```

`unshare -n`, `bwrap --unshare-net`, a systemd unit with `PrivateNetwork=`,
gVisor, Firejail and `shadictl --net-block` all work equally. agentbridge
ships no sandbox of its own and depends on none.

The worked examples below use `shadictl`, the sandbox launcher from
[agntcy/shadi](https://github.com/agntcy/shadi), because it also grants the
specific paths a listener needs. Substitute your own sandbox freely.

## Commands

### `register` — start an adapter server

Wrap a CLI tool as an agentbridge adapter and keep it running as an A2A
service so remote callers can reach it over SLIMRPC and/or official A2A
unicast (gRPC, JSON-RPC, or HTTP+JSON).

> **Security:** `register --slim-endpoint` and `register --a2a-listen` refuse
> to start unless the kernel confines this process's network. The examples
> below use `shadictl`; whichever sandbox you use, `--read` the
> directory holding certificates (`$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls` for SLIM,
> `$AGENTBRIDGE_TMP_DIR/agentbridge-a2a-tls` for non-loopback unicast) so the listener can
> still read its own cert under the sandbox. On macOS, resolve
> `$AGENTBRIDGE_TMP_DIR` to its real path first (`cd "$AGENTBRIDGE_TMP_DIR" && pwd -P`) —
> `/tmp` is a symlink to `/private/tmp`, and Seatbelt's sandbox rules don't
> match a path reached through the symlink if the rule was generated for the
> canonicalized form. See [Environment variables](#environment-variables).
>
> Listeners record themselves in `$AGENTBRIDGE_TMP_DIR/agentbridge-local` for
> `list --local`; create it first (`mkdir -p "$AGENTBRIDGE_TMP_DIR/agentbridge-local"`)
> and grant only it (`--allow`), so the rest of `$AGENTBRIDGE_TMP_DIR` stays
> read-only.

```bash
# Wrap any subprocess that speaks the agentbridge JSON protocol
shadictl --net-block --net-allow 127.0.0.1:47357 --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" -- \
  agentbridge register \
  --tool generic-stdio \
  --command my-tool \
  --arg --agentbridge-mode \
  --slim-endpoint 127.0.0.1:47357

# Start a Claude Code adapter
shadictl --net-block --net-allow 127.0.0.1:47357 --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" -- \
  agentbridge register --tool claude-code --slim-endpoint 127.0.0.1:47357

# Start a Copilot adapter
shadictl --net-block --net-allow 127.0.0.1:47357 --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" -- \
  agentbridge register --tool copilot --slim-endpoint 127.0.0.1:47357

# Start a Codex adapter
shadictl --net-block --net-allow 127.0.0.1:47357 --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" -- \
  agentbridge register --tool codex --slim-endpoint 127.0.0.1:47357

# Goose / OpenCode use the operator's existing CLI config. Host
# GOOSE_PROVIDER / GOOSE_MODEL are passed as goose run --provider / --model.
# Host GOOSE_*, OPENAI_*, and *_API_KEY env vars are forwarded to goose.
shadictl --net-block --net-allow 127.0.0.1:47357 --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" -- \
  agentbridge register --tool goose --slim-endpoint 127.0.0.1:47357
shadictl --net-block --net-allow 127.0.0.1:47357 --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" -- \
  agentbridge register --tool opencode --slim-endpoint 127.0.0.1:47357

# Announce the agent to runtime discovery (dir-runtime) while it runs, so
# `agentbridge list` and `slim group --members running:<skill>` find it. The
# sandbox must be allowed to write dir-runtime's descriptor directory, and a
# SLIM listener serves no card, so --card-listen adds one for dir-runtime to read.
shadictl --net-block --net-allow 127.0.0.1:47357 --net-allow 127.0.0.1:19953 \
  --net-allow schema.oasf.outshift.com:443 \
  --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" \
  --write ~/.agntcy/dir-runtime/workloads.d -- \
  agentbridge register --tool claude-code --slim-endpoint 127.0.0.1:47357 \
  --skill software_engineering/code_generation \
  --card-listen 127.0.0.1:19953 --dir-announce

# Run an agent skill from a DIR record: pull it from a local dirctl daemon and
# give its agent skills to a harness started without your own configuration
# (claude-code-isolated / codex-isolated start the harness without your own
# configuration; plain claude-code / codex work too, with a warning, and get the
# skills in the work directory's .claude/skills or .agents/skills).
# The isolated harness doesn't see your login: pass a credential it reads
# (ANTHROPIC_API_KEY or CLAUDE_CODE_OAUTH_TOKEN for claude, CODEX_API_KEY for
# codex). Allow AGENTBRIDGE_TMP_DIR, which holds the run's config and the work dir,
# and claude's install under ~/.local. The harness keeps its temp files under
# the run's config, so the work dir may also be a repo it can only read
# (`--read` it and pass it as --command).
mkdir -p "$AGENTBRIDGE_TMP_DIR/work"
shadictl --net-block --net-allow 127.0.0.1:50051 --net-allow localhost:8888 \
  --net-allow schema.oasf.outshift.com:443 --net-allow api.anthropic.com:443 \
  --read ~/.dir --read ~/.config/dirctl --read ~/.local/bin --read ~/.local/share/claude \
  --allow "$AGENTBRIDGE_TMP_DIR" -- \
  agentbridge register --tool claude-code-isolated --command "$AGENTBRIDGE_TMP_DIR/work" \
    --record code-review:1.0.0 --record-server localhost:8888 \
    --a2a-listen 127.0.0.1:50051 --a2a-binding http+json
```

The agent is named `<record name>-<profile>`, here `code-review-claude-code-isolated`:
its card and workload name, its SLIM name, the name `delegate --to` takes, and,
with `POLIS_HUMAN_SEED`, the source of its DID. `--name <NAME>` sets it instead
(ASCII letters, digits, `-` and `_`, at most 64); without `--record` the agent
is named after `--tool`.

What the agent card advertises:

- `--skill <OASF skill>` (repeatable) and `--domain <OASF domain>` (repeatable,
  needs a skill) go into the card's OASF `discovery` extension. Nothing is
  advertised by default; an agent without a skill isn't found by skill.
- `--version <semver>` is the agent's version (default: agentbridge's).
- `--advertise-url <url>` is the address clients use for `--a2a-listen` when
  it differs from the listen address, e.g. a published container port.
  Announcing a wildcard listen address (`0.0.0.0`) with `--dir-announce` needs it.
- `--oasf-schema-url` and `--oasf-schema-version` (default
  `https://schema.oasf.outshift.com` 1.1.0) name the schema the skills and
  domains come from: the card's extension is
  `<url>/<version>/objects/discovery`, and that server checks them once at
  startup (plain http only on loopback). Consumers such as dir-runtime read the
  extension only for schema servers they accept, so a private schema is found
  only where it is accepted. In a sandbox that blocks the network, validation needs
  schema.oasf.outshift.com:443 allowed for the listener's lifetime (for shadictl,
  `--net-allow schema.oasf.outshift.com:443`);
  `--skip-oasf-validation` advertises them unchecked instead, which is also the
  way to test offline.

Supported `--tool` values: `generic-stdio`, `claude-code`, `copilot`, `codex`,
`cursor-agent`, `goose`, `opencode`, and `claude-code-isolated` / `codex-isolated` /
`copilot-isolated` / `cursor-agent-isolated` / `goose-isolated` / `opencode-isolated`
(the same harnesses started with a fresh
`HOME` and configuration per run, so they read none of your own skills or
settings, for `--record`). They only run in a sandbox that blocks the network, and
`opencode-isolated` can't run in `shadictl` yet (shadi#496).

Four of them turn off the harness's own approvals, which a fresh `HOME` has
none saved for and a headless run can't ask: `codex-isolated` passes
`--dangerously-bypass-approvals-and-sandbox`, `copilot-isolated` passes
`--allow-all-tools --allow-all-paths`, `cursor-agent-isolated` passes `--force
--trust --sandbox disabled`, and `opencode-isolated` passes `--auto`. Codex's
and Cursor's flags also turn off the harness's own sandbox, so the sandbox is
the only one left. Within the paths the sandbox grants, a task, or a skill from
the `--record` it runs, can then do anything the harness can, with nothing
asking first.

What it may touch is only what you grant, so give `--read` where it should
only read: a reviewer needs `--read <repo>`, while `--allow <repo>` lets it
change the repo. A read grant only adds access. It doesn't take back a write
from a wider grant, such as the read and write every `shadictl` profile gives
the directory it starts in (`shadictl` warns when a `--read` path stays
writable). So start the sandbox outside the repo and not above it, and pass the
repo as `--command`:

```bash
# <repo> is outside $AGENTBRIDGE_TMP_DIR, so neither the start-directory grant nor
# --allow "$AGENTBRIDGE_TMP_DIR" covers it. `...` is the tool's --net-allow and
# --read paths and --record, as in the claude-code-isolated example above.
cd "$AGENTBRIDGE_TMP_DIR" && shadictl --net-block --read <repo> --allow "$AGENTBRIDGE_TMP_DIR" ... -- \
  agentbridge register --tool copilot-isolated --command <repo> ...
```

### `list` — discover registered adapters

```bash
# Running agents: this host's listeners and every agent a dir-runtime
# (--runtime, default localhost:8888) reports, each labelled with its source
agentbridge list
agentbridge list --skill ai_ml_engineering/agent_orchestration/multi_agent_coordination

# List listeners this machine started with register --slim-endpoint / --a2a-listen
agentbridge list --local
```

### `handoff` — transfer context from one tool to another

Snapshot the current session from a source tool and inject it into a destination
tool. Bare names (`claude-code`, `copilot`, …) open local adapters (JSON
protocol / native CLI). `slim:<id>` is A2A over SLIM: the process proves as
`POLIS_AGENT_ID` and `SendMessage`s to the peer. When `POLIS_AGENT_ID`
matches `--from slim:<id>`, that agent is the A2A client — snapshot stays
local so it does not call its own listener.

```bash
# Native tools (same specs as coordinate)
agentbridge handoff --from claude-code --to copilot

# Finishing agent hands off as an A2A client (collab demo)
POLIS_AGENT_ID=claude-code agentbridge handoff \
  --from slim:claude-code --to slim:copilot --slim-endpoint 127.0.0.1:47591

# Basic handoff using subprocess commands directly
agentbridge handoff \
    --from ./my-source-tool \
    --to ./my-dest-tool

# Save the captured ContextPacket for recovery
agentbridge handoff \
    --from ./my-source-tool \
    --to ./my-dest-tool \
    --save /tmp/context.json

# Resume from a previously saved ContextPacket
agentbridge handoff \
    --from-file /tmp/context.json \
    --to ./my-dest-tool
```

### `delegate` — send a single task to a remote adapter

Dispatch one prompt to a remote agentbridge adapter over A2A and print
the response. `--to` is a DID (`did:key:…`) or a local alias from
`list --local`. The URL is a locator: `delegate` looks it up from the
current lease (or DIR). `--a2a-url` overrides the locator only and must
be paired with `--to did:key:…`. Locator URIs (`jsonrpc://host:port`)
carry the binding; a bare `http://` still means gRPC unless
`--a2a-binding` is set. `https://` gRPC client TLS is not wired yet.
A listener with `AGENTBRIDGE_MEMBER_HUMAN_DIDS` also needs a human binding:
`--human-key` signs one from an OpenSSH Ed25519 key, and `--binding`
attaches a certificate issued earlier, which wins when both are given and
fails the send if it names another agent. Without either flag,
`AGENTBRIDGE_HUMAN_BINDING`, else `AGENTBRIDGE_HUMAN_KEY`, is used. Whoever can
read the human key can bind any agent to you, so on an agent host prefer a
certificate and a dedicated key (see `docs/content/security.md`).

```bash
agentbridge delegate "write unit tests for src/parser.rs" \
  --to did:key:z6Mk… \
  --agent-id avatar

# Constrained unicast without a SLIM node (loopback plaintext)
shadictl --net-block --net-allow 127.0.0.1:50051 -- \
  agentbridge register --tool copilot --a2a-listen 127.0.0.1:50051
# JSON-RPC / HTTP+JSON: add --a2a-binding jsonrpc or --a2a-binding http+json

agentbridge list --local
agentbridge delegate "write unit tests for src/parser.rs" \
  --to did:key:z6Mk… \
  --agent-id avatar
```

### `coordinate` — autonomous multi-round coordination

Default `--pattern development` is CONVERGE on `DevelopmentEngine` until a
winning code artifact is produced. `--pattern preference|cascade|resource`
uses the scalar paper CONVERGE driver. `--assembly` asks the team to model
the problem first and infer the class. The group protocol is documented in
[ASSEMBLY and CONVERGE](../../docs/content/assembly-converge.md).

```bash
# Local agents (in-process subprocess adapters)
agentbridge coordinate \
  --goal "implement a JSON parser in Rust" \
  --agents claude-code,copilot,codex,cursor-agent \
  --quorum 3 \
  --max-rounds 5 \
  --output result.rs

# Remote agents over SLIM A2A (register each in a separate terminal first)
agentbridge coordinate \
  --goal "implement a JSON parser in Rust" \
  --agents slim:copilot,slim:codex \
  --quorum 1 \
  --max-rounds 2 \
  --output result.rs \
  --slim-endpoint 127.0.0.1:47357

# Require explicit human approval before accepting the result
agentbridge coordinate \
  --goal "refactor auth module" \
  --agents claude-code,copilot \
  --quorum 2 \
  --require-human
```

**Agent spec formats for `--agents`:**

| Format | Meaning |
|--------|---------|
| `claude-code` | Local Claude Code adapter |
| `copilot` | Local Copilot CLI adapter |
| `codex` | Local Codex CLI adapter |
| `cursor-agent` | Local Cursor Agent adapter |
| `goose` | Local Goose CLI adapter (uses `~/.config/goose`) |
| `opencode` | Local OpenCode CLI adapter (uses `~/.config/opencode`) |
| `generic-stdio:<cmd>` | Local subprocess adapter |
| `slim:<agent-id>` | Remote adapter over SLIM (uses `--slim-endpoint`) |
| `slim:<agent-id>@<host:port>` | Remote adapter at explicit endpoint |

## Subprocess protocol

Any process can participate in a handoff if it reads JSON from stdin and writes
JSON to stdout:

```
stdin:   {"cmd":"snapshot"}
stdout:  {"ok":true,"data":{... ContextPacket JSON ...}}

stdin:   {"cmd":"inject","context":{... ContextPacket JSON ...}}
stdout:  {"ok":true}

stdin:   {"cmd":"execute","prompt":"write a parser"}
stdout:  {"ok":true,"data":"fn parse(...) { ... }"}
```

## Environment variables

The `AGENTBRIDGE_*` variables below used to be `SHADI_*` (`AGENTBRIDGE_TMP_DIR`
was `SHADI_TMP_DIR`, and so on). The old names are still read, with a warning,
for one more release. If both are set to different values, agentbridge refuses
to start. `POLIS_AGENT_ID`, `POLIS_AUTH` and the other identity variables
belong to polis and keep their names for now.

| Variable | Default | Purpose |
|----------|---------|---------|
| `SLIM_ENDPOINT` | `127.0.0.1:47357` | SLIM node address |
| `POLIS_AGENT_ID` | `avatar` | Agent identity for SLIM/DIR |
| `POLIS_AUTH` | — | Must be `did` — see below |
| `POLIS_HUMAN_SEED` | — | Human root secret DID keys are derived from |
| `POLIS_AGENT_KEY` | — | One agent's Ed25519 signing key (base64, 32 bytes), used instead of deriving it from `POLIS_HUMAN_SEED`. Set only one of the two. Usually injected from the secret store: `shadictl --inject-keychain agent_keys/<name>/private=POLIS_AGENT_KEY` |
| `SLIM_MEMBER_DIDS` | — | Comma-separated `did:key` allow-list; the agent's own DID is added to it. In a group every participant must list every other member, the moderator included |
| `AGENTBRIDGE_MEMBER_HUMAN_DIDS` | — | Comma-separated human `did:key` allow-list: a listener runs a task only from an agent one of them has bound. A listener needs it or `--admission-policy` to start |
| `AGENTBRIDGE_HUMAN_KEY` | — | The human's OpenSSH Ed25519 private key; every send signs a short-lived binding with it. Withheld from harnesses |
| `AGENTBRIDGE_HUMAN_BINDING` | — | A binding certificate issued for one agent (agntcy/shadi#354), attached as it is; wins over `AGENTBRIDGE_HUMAN_KEY` for that agent |
| `AGENTBRIDGE_HUMAN_BINDING_STRICT` | off | `1` or `true`: a `AGENTBRIDGE_HUMAN_BINDING` certificate for another agent than the sender is an error instead of being skipped with a warning |
| `POLIS_SSH_PASSPHRASE` | — | Passphrase of an encrypted `AGENTBRIDGE_HUMAN_KEY` |
| `AGENTBRIDGE_AUTH_REQUIRED_POLICY` | `reprove` | `reprove` / `ask` / `deny` when a remote task parks |
| `AGENTBRIDGE_TMP_DIR` | system temp dir; for the SLIM mTLS material see [`slim start-node`](../../docs/content/cli.md#slim-start-node) | Root for listener leases (`agentbridge-local`), `record` config roots (`agentbridge-record`), A2A TLS (`agentbridge-a2a-tls`) and SLIM mTLS (`agentbridge-slim-mtls`) material |
| `SLIM_TLS_CERT` / `SLIM_TLS_KEY` | `$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/client[-<agent>].{crt,key}`, only without `SLIM_AUTH_TOKEN_FILE` | SLIM mTLS client certificate paths (not used for gRPC). Set them together |
| `SLIM_TLS_CA` | `$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/ca.crt`, only without `SLIM_AUTH_TOKEN_FILE` | CA certificate for SLIM server verification |
| `SLIM_SERVER_TLS_CERT` / `SLIM_SERVER_TLS_KEY` | `$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/server.{crt,key}` when both are unset | Server certificate paths for `slim start-node` and `slim a2a-echo-peer --start-local-node`. Set them together; when they are set, `SLIM_SERVER_TLS_CA` is required too |
| `SLIM_SERVER_TLS_CA` | `$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/ca.crt`; required when `SLIM_SERVER_TLS_CERT` / `SLIM_SERVER_TLS_KEY` are set | Client CA used by `slim start-node` and `slim a2a-echo-peer --start-local-node`. Set on its own, it overrides only the client CA |
| `SLIM_AUTH_TOKEN_FILE` | — | Bearer token file sent on the SLIM connection (e.g. from `slimctl login`). Without `SLIM_TLS_CA`, the node is checked against the system roots |
| `A2A_TLS_CERT` / `A2A_TLS_KEY` | `$AGENTBRIDGE_TMP_DIR/agentbridge-a2a-tls/server.{crt,key}` | TLS 1.3 for non-loopback `--a2a-listen`. Do not reuse `SLIM_TLS_*`. Verify with `openssl x509 -text -noout`. |

> ⚠️ **Security:** `register`, `delegate`, and `coordinate` (for `slim:` agent
> specs) authenticate to the SLIM mesh via DID/keys only — set
> `POLIS_AUTH=did`, `POLIS_HUMAN_SEED`, and `SLIM_MEMBER_DIDS` (see
> [`docs/content/demos/demo-env.sh`](../../docs/content/demos/demo-env.sh)). Shared secrets are
> not supported: a `register` listener forwards incoming A2A tasks to the local
> CLI tool, so admission must be cryptographic, not a symmetric secret compiled
> into every demo script.
>
> That decides *who* may send a task. It doesn't constrain *what* the task can
> do once it runs, so `register --slim-endpoint` and `register --a2a-listen`
> separately refuse to start unless the kernel confines this process's
> network — for example `shadictl --net-block --net-allow <listen-addr> --`
> or `docker run --network=none`. Kernel sandboxes
> (Seatbelt/Landlock/AppContainer, namespaces) are inherited by child
> processes, so this confines whatever CLI tool the adapter spawns with no
> sandboxing code in agentbridge itself. The CLI can reach only the listed ports: give it its API
> endpoint as `--net-allow api.example.com:443` (port 443 to any host), or add
> `--watch-policy` to enforce host names.

## Live SLIM demo

See [scripts/agentbridge_shell*.sh](../../scripts/) (DID admission, sandbox,
`list --local`), the one-command walkthrough in
[docs/content/demos/did-agent-group.md](../../docs/content/demos/did-agent-group.md),
or the two-lines-per-turn coding loop in
[docs/content/demos/collab-rust.md](../../docs/content/demos/collab-rust.md).
A harness should load
[skills/agentbridge](../../skills/agentbridge/SKILL.md) and call these
commands rather than a new per-CLI adapter.
