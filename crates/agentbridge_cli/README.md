# agentbridge CLI

`agentbridge` is the command-line interface for the agentbridge general-purpose
agent interconnect. It registers agents (CLI coding tools like Claude Code,
Copilot, Codex, Cursor Agent, or any subprocess that speaks the agentbridge
JSON protocol) as live A2A services, lists them via DIR discovery, hands off
context between them, and coordinates them autonomously toward a shared goal.

## Install

```bash
cargo install --path crates/agentbridge_cli
```

## Commands

### `register` — start an adapter server

Wrap a CLI tool as an agentbridge adapter and keep it running as an A2A
service so remote callers can reach it over SLIMRPC and/or official A2A
unicast (gRPC, JSON-RPC, or HTTP+JSON).

> **Security:** a `register` listener forwards incoming A2A tasks to the local
> CLI tool, which runs with the listener's own privileges. `register` does not
> sandbox it. To confine what a task can do, start `register` under a sandbox
> your platform provides (Seatbelt, Landlock, AppContainer); the sandbox is
> inherited by the tool the adapter spawns. Who may send a task is decided by
> the admission settings under [Environment variables](#environment-variables),
> not by the sandbox. The `*-isolated` tools are the exception: they turn off
> the harness's own approvals and refuse to start unless a sandbox is attested
> (see [Supported tools](#supported-tools)).
>
> If you do sandbox it, the listener still needs to read the directory holding
> its certificates (`$AGENTBRIDGE_STATE_DIR/agentbridge-slim-mtls` for SLIM,
> `$AGENTBRIDGE_STATE_DIR/agentbridge-a2a-tls` for non-loopback unicast), and to
> write `$AGENTBRIDGE_STATE_DIR/agentbridge-local`, where it records itself for
> `list --local` (create it first). Grant only that directory for writing, so the
> rest of `$AGENTBRIDGE_STATE_DIR` stays read-only. On macOS, resolve
> `$AGENTBRIDGE_STATE_DIR` to its real path first (`cd "$AGENTBRIDGE_STATE_DIR" && pwd -P`):
> `/tmp` is a symlink to `/private/tmp`, and Seatbelt rules don't match a path
> reached through the symlink.

```bash
# Wrap any subprocess that speaks the agentbridge JSON protocol
agentbridge register \
  --tool generic-stdio \
  --command my-tool \
  --arg --agentbridge-mode \
  --slim-endpoint 127.0.0.1:47357

# Start a Claude Code adapter
agentbridge register --tool claude-code --slim-endpoint 127.0.0.1:47357

# Start a Copilot adapter
agentbridge register --tool copilot --slim-endpoint 127.0.0.1:47357

# Start a Codex adapter
agentbridge register --tool codex --slim-endpoint 127.0.0.1:47357

# Goose / OpenCode use the operator's existing CLI config. Host
# GOOSE_PROVIDER / GOOSE_MODEL are passed as goose run --provider / --model.
# Host GOOSE_*, OPENAI_*, and *_API_KEY env vars are forwarded to goose.
agentbridge register --tool goose --slim-endpoint 127.0.0.1:47357
agentbridge register --tool opencode --slim-endpoint 127.0.0.1:47357

# Publish an OASF record to the Agent Directory after registering
# (a record needs at least one OASF skill)
agentbridge register --tool claude-code \
  --skill software_engineering/code_generation --dir-publish

# Run an agent skill from a DIR record: pull it from a local dirctl daemon and
# give its agent skills to a harness started without your own configuration
# (claude-code-isolated / codex-isolated start the harness without your own
# configuration; plain claude-code / codex work too, with a warning, and get the
# skills in the work directory's .claude/skills or .agents/skills).
# The isolated harness doesn't see your login: pass a credential it reads
# (ANTHROPIC_API_KEY or CLAUDE_CODE_OAUTH_TOKEN for claude, CODEX_API_KEY for
# codex). The harness keeps its temp files under the run's config, so the work
# dir may also be a repo it can only read (grant it read-only and pass it as
# --command). Run this under a sandbox that sets the two attestation variables,
# see "Supported tools".
mkdir -p "$AGENTBRIDGE_STATE_DIR/work"
agentbridge register --tool claude-code-isolated --command "$AGENTBRIDGE_STATE_DIR/work" \
  --record code-review:1.0.0 --record-server localhost:8888 \
  --a2a-listen 127.0.0.1:50051 --a2a-binding http+json
```

The agent is named `<record name>-<profile>`, here `code-review-claude-code-isolated`:
its card and workload name, its SLIM name, the name `delegate --to` takes, and,
with `SLIM_HUMAN_SEED`, the source of its DID. `--name <NAME>` sets it instead
(ASCII letters, digits, `-` and `_`, at most 64); without `--record` the agent
is named after `--tool`.

What the agent card advertises:

- `--skill <OASF skill>` (repeatable) and `--domain <OASF domain>` (repeatable,
  needs a skill) go into the card's OASF `discovery` extension. Nothing is
  advertised by default; an agent without a skill isn't found by skill.
- `--version <semver>` is the agent's version (default: agentbridge's).
- `--advertise-url <url>` is the address clients use for `--a2a-listen` when
  it differs from the listen address, e.g. a published container port.
  Publishing a wildcard listen address (`0.0.0.0`) to DIR needs it.
- `--oasf-schema-url` and `--oasf-schema-version` (default
  `https://schema.oasf.outshift.com` 1.1.0) name the schema the skills and
  domains come from: the card's extension is
  `<url>/<version>/objects/discovery`, and that server checks them once at
  startup (plain http only on loopback). Consumers such as dir-runtime read the
  extension only for schema servers they accept, so a private schema is found
  only where it is accepted. Under a network-blocking sandbox, validation needs
  `schema.oasf.outshift.com:443` allowed for the listener's lifetime;
  `--skip-oasf-validation` advertises them unchecked instead, which is also the
  way to test offline.

#### Supported tools

`--tool` takes `generic-stdio`, `claude-code`, `copilot`, `codex`,
`cursor-agent`, `goose`, `opencode`, and `claude-code-isolated` / `codex-isolated` /
`copilot-isolated` / `cursor-agent-isolated` / `goose-isolated` / `opencode-isolated`
(the same harnesses started with a fresh `HOME` and configuration per run, so
they read none of your own skills or settings, for `--record`). A profile of
your own can be added as `{name}.json` in `AGENTBRIDGE_PROFILES_DIR`.

Four of the isolated tools turn off the harness's own approvals, which a fresh
`HOME` has none saved for and a headless run can't ask: `codex-isolated` passes
`--dangerously-bypass-approvals-and-sandbox`, `copilot-isolated` passes
`--allow-all-tools --allow-all-paths`, `cursor-agent-isolated` passes `--force
--trust --sandbox disabled`, and `opencode-isolated` passes `--auto`. Codex's
and Cursor's flags also turn off the harness's own sandbox, so the sandbox you
run `agentbridge` under is the only one left. Within the paths it grants, a
task, or a skill from the `--record` it runs, can then do anything the harness
can, with nothing asking first.

For that reason every isolated tool refuses to run unless the process is under a
sandbox that blocks the network by default. `agentbridge` believes it when
`AGENTBRIDGE_SANDBOX_ACTIVE=1` and `AGENTBRIDGE_SANDBOX_NET_BLOCKED=1` are set
(by the launcher) **and** a probe connection to `192.0.2.1:9` fails with a
permission error. Setting the two variables without a sandbox does not pass.

What a sandboxed task may touch is only what you grant, so give read access
where it should only read: a reviewer needs the repo readable, while a writable
grant lets it change the repo. Start the sandbox outside the repo and not above
it, and pass the repo as `--command`.

### `list` — discover registered adapters

```bash
# Running agents: this host's listeners and every agent a dir-runtime
# (--runtime, default localhost:8888) reports, each labelled with its source
agentbridge list
agentbridge list --skill ai_ml_engineering/agent_orchestration/multi_agent_coordination

# Published A2A agents: DIR records pushed by register --dir-publish
agentbridge list --published --dir-server 127.0.0.1:8888

# List listeners this machine started with register --slim-endpoint / --a2a-listen
agentbridge list --local
```

### `handoff` — transfer context from one tool to another

Snapshot the current session from a source tool and inject it into a destination
tool. Bare names (`claude-code`, `copilot`, …) open local adapters (JSON
protocol / native CLI). `slim:<id>` is A2A over SLIM: the process proves as
`AGENTBRIDGE_AGENT_ID` and `SendMessage`s to the peer. When `AGENTBRIDGE_AGENT_ID`
matches `--from slim:<id>`, that agent is the A2A client — snapshot stays
local so it does not call its own listener.

```bash
# Native tools (same specs as coordinate)
agentbridge handoff --from claude-code --to copilot

# Finishing agent hands off as an A2A client (collab demo)
AGENTBRIDGE_AGENT_ID=claude-code agentbridge handoff \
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

```bash
agentbridge delegate "write unit tests for src/parser.rs" \
  --to did:key:z6Mk… \
  --agent-id avatar

# Unicast without a SLIM node (loopback plaintext)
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

## Credentials

With `register --admission-policy <file>` (or `AGENTBRIDGE_ADMISSION_POLICY`), a
caller must present a credential the policy accepts. In the other direction,
when a peer you send to asks for a credential, the CLI doesn't hold any: it
forwards the challenge to a credential holder over the Unix socket named by
`AGENTBRIDGE_PRESENTER_SOCKET` (Unix only). Without it the send is refused with
a message saying no holder is configured.

The holder is a process of yours that keeps the credentials and answers one
JSON line per connection: the request is
`{"peer_did": "...", "challenge": "<challenge JSON>"}`, the reply
`{"vp_token": "..."}` or `{"error": "..."}` (each line at most 64 KiB, 10 s
timeout). The `agentbridge_credential` crate provides `bridge::serve_one` and
`present` for writing one. The socket path is withheld from the tools the CLI
spawns.

## Environment variables

| Variable | Default | Purpose |
|----------|---------|---------|
| `SLIM_ENDPOINT` | `127.0.0.1:47357` | SLIM node address |
| `AGENTBRIDGE_AGENT_ID` | `avatar` | Agent identity for SLIM/DIR |
| `AGENTBRIDGE_SLIM_AUTH` | — | Must be `did` — see below |
| `SLIM_HUMAN_SEED` | — | Human root secret DID keys are derived from |
| `SLIM_MEMBER_DIDS` | — | Comma-separated `did:key` allow-list (closed admission, the default) |
| `AGENTBRIDGE_SLIM_ADMISSION` | unset (closed) | `open` admits any `did:key` that proves its key. Then a listener needs `--admission-policy` or `AGENTBRIDGE_MEMBER_HUMAN_DIDS`, and can't also set `SLIM_MEMBER_DIDS` |
| `AGENTBRIDGE_MEMBER_HUMAN_DIDS` | — | Comma-separated human DIDs whose agents a listener admits; set, every message must carry a binding from a listed human |
| `AGENTBRIDGE_ADMISSION_POLICY` | — | Same as `register --admission-policy` |
| `AGENTBRIDGE_PRESENTER_SOCKET` | — | Unix socket of the credential holder, see [Credentials](#credentials) |
| `AGENTBRIDGE_WITHHELD_ENV` | — | Comma-separated names removed from the environment of every tool and `dirctl` child agentbridge starts, in addition to the built-in list |
| `AGENTBRIDGE_AUTH_REQUIRED_POLICY` | `reprove` | `reprove` / `ask` / `deny` when a remote task parks |
| `SLIM_TLS_CERT` / `SLIM_TLS_KEY` | — | SLIM mTLS client certificate paths (not used for gRPC) |
| `SLIM_TLS_CA` | — | CA certificate for SLIM server verification |
| `SLIM_AUTH_TOKEN_FILE` | — | Bearer token file sent on the SLIM connection. Without `SLIM_TLS_CA`, the node is checked against the system roots |
| `A2A_TLS_CERT` / `A2A_TLS_KEY` | `$AGENTBRIDGE_STATE_DIR/agentbridge-a2a-tls/server.{crt,key}` | TLS 1.3 for non-loopback `--a2a-listen`. Do not reuse `SLIM_TLS_*`. Verify with `openssl x509 -text -noout`. |
| `AGENTBRIDGE_STATE_DIR` | system temp dir | Where listeners keep certificates, local leases and isolated-run work directories |
| `AGENTBRIDGE_PROFILES_DIR` | — | Directory of `{name}.json` tool profiles that override or add to the bundled ones |
| `AGENTBRIDGE_DIRCTL_BINARY` | `dirctl` | The `dirctl` executable used for `--record` |
| `AGENTBRIDGE_SANDBOX_ACTIVE`, `AGENTBRIDGE_SANDBOX_NET_BLOCKED` | — | Set to `1` by a sandbox launcher to attest it, see [Supported tools](#supported-tools) |
| `OASF_SCHEMA_URL`, `OASF_SCHEMA_VERSION` | see `register --help` | Same as the `--oasf-schema-*` flags |
| `DISCOVERY_RUNTIME_PROCESS_DIR` | see `register --help` | dir-runtime's descriptor directory for `--dir-announce` |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | — | Export traces over OTLP |
| `AGENTBRIDGE_OTEL_FILE` | — | Write traces as JSON lines to this file |

> ⚠️ **Security:** `register`, `delegate`, and `coordinate` (for `slim:` agent
> specs) authenticate to the SLIM mesh via DID/keys only — set
> `AGENTBRIDGE_SLIM_AUTH=did`, `SLIM_HUMAN_SEED`, and `SLIM_MEMBER_DIDS`. Shared
> secrets are not supported: a `register` listener forwards incoming A2A tasks
> to the local CLI tool, so admission must be cryptographic, not a symmetric
> secret compiled into every demo script.
>
> That decides *who* may send a task. It doesn't constrain *what* the task can
> do once it runs. For that, run `register` under a sandbox that blocks the
> network by default and allows only the listener's own address and the tool's
> API endpoint (for example `api.example.com:443`); see the note under
> [`register`](#register--start-an-adapter-server).

## Live SLIM demo

See [scripts/agentbridge_shell*.sh](../../scripts/) (DID admission, `list --local`)
or the two-lines-per-turn coding loop in
[docs/content/demos/collab-rust.md](../../docs/content/demos/collab-rust.md).
A harness should load
[skills/agentbridge](../../skills/agentbridge/SKILL.md) and call these
commands rather than a new per-CLI adapter.
