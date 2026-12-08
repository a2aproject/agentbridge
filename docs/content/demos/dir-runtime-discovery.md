# Demo: run a Directory agent skill as a discoverable agent

This walkthrough takes an agent skill stored in the
[AGNTCY Agent Directory](https://github.com/agntcy/dir) (DIR), turns it into a
running A2A agent with `agentbridge register --record`, and finds it again by
skill through runtime discovery: the registry of running workloads that
`dirctl daemon` keeps next to Directory's registry of records.

!!! warning "Does not run on a released binary yet"
    `--a2a-listen` listeners refuse to start without `--admission-policy` or
    `AGENTBRIDGE_MEMBER_HUMAN_DIDS` ([#82](https://github.com/agntcy/agentbridge/issues/82)),
    and `agentbridge delegate --human-key`, which sends the human binding the
    listener then requires ([#72](https://github.com/agntcy/agentbridge/issues/72)),
    isn't in a release yet. Until it is, build agentbridge from `main`
    (`cargo build -p agntcy-agentbridge-cli`) and put `target/debug` first on `PATH`.

It complements the [Agent Directory Discovery Demo](dir-group-discovery.md),
which publishes agent cards as Directory records and forms a group from them.
This demo keeps Directory for what is built once (the skill record) and
runtime discovery for what runs (the agent instance), so stopping an agent
removes it from discovery.

The agents use a stand-in harness, `fake-harness`
(`examples/agentbridge-container`), which answers without a model and prints
the skills it was given, so nothing here spends tokens.

## Record, agent, card and workload

Four things in this demo describe the same agent, and they are easy to mix
up. Every step below creates, reads or removes one of them.

| | What it is | Where it lives | How long it lasts |
| --- | --- | --- | --- |
| **DIR record** | An [OASF](https://schema.oasf.outshift.com) description of something built once. Here it is an agent skill: `code-review`, its `SKILL.md` and its OASF skill and domain classes. It is content-addressed by its CID and can be signed. It doesn't run and has no address. | The Directory node (`dirctl import`, `dirctl info`, `dirctl pull`) | Until it is deleted. A new version is a new record with a new CID. |
| **Agent** | The running `agentbridge register` process: a harness given the record's skills, serving A2A in a sandbox. It has a name (`code-review-fake-harness-isolated`) and a DID derived from that name. | Your machine, or a container | While the process runs |
| **A2A agent card** | The agent's description of itself in A2A's format: name, version, URL and transport. The record's OASF classes go into the card's `discovery` extension. | Served by the agent at `/.well-known/agent-card.json` | Built when the agent starts, gone when it stops |
| **Workload** | dir-runtime's entry for one running instance: whether it is a process or a container, its locators (where to reach it), its DID, the CID of the record it was built from, and the card that dir-runtime fetched from it. | dir-runtime, read with `dirctl runtime list` | From `--dir-announce` until the agent stops |

How they connect:

```text
DIR record  code-review (CID baeare…)              Directory: built once
    │
    │  register --record: resolve, pull, verify, write the skills into the harness
    ▼
agent  code-review-fake-harness-isolated           your machine: running
did:key:z6Mk…
    │                                │
    │ serves                         │ --dir-announce writes a descriptor:
    ▼                                ▼ PID, locators, DID, record CID
A2A card ──── fetched by dir-runtime ───▶ workload  code-review-…-<DID suffix>-<PID>
                                                    dir-runtime: while it runs
```

What follows from this:

- **You search records for things to run, and workloads for agents to talk
  to.** A record has no address, so you can't send it a task. A workload has
  locators. `dirctl search` finds records; `dirctl runtime list` finds
  workloads (step 4).
- **A2A is how you talk to the agent.** `agentbridge delegate` sends an A2A
  task to the URL the workload lists (step 5). The card is A2A's format and the
  record is OASF's. The two meet in the card's `discovery` extension, which
  carries the record's OASF classes. The card's own A2A `skills` list stays
  empty.
- **One record, many agents.** The same record run on two harnesses gives two
  agents, with two names, two DIDs, two cards and two workloads (step 6). Each
  workload points back to the record by its CID
  (`org.agntcy/agent-record`).
- **A restart is a new workload of the same agent.** The PID in the workload
  ID changes, but the name and the DID don't.
- **The record outlives the agent, and the card doesn't.** In the
  [Agent Directory Discovery Demo](dir-group-discovery.md), agent cards are
  pushed to Directory as records, so they stay listed after the agent
  stops. Here the card is never pushed. It exists only while the agent serves
  it, and stopping the agent removes its workload. You can't run an A2A-card
  record with `--record`: there is no skill in it to give a harness (step 10).
- **Each one answers a different trust question.** The record's signature
  says who published the skill (step 3). The DID says which agent you are
  talking to. The human binding says whose agent sent the task (step 5). For
  now, the workload is only what the agent says about itself (step 4).

## What this demo shows

- An agent built from a Directory record

    `register --record <ref>` pulls an
    agent-skill record from a Directory node, writes its skills into a harness that
    starts without your own configuration, and serves it over A2A inside a
    sandbox.

- Skills from the record and the command line, nothing else

    The card advertises the record's skills and domains plus `--skill` / `--domain` in
    its OASF `discovery` extension, checked against the OASF schema server
    before the listener starts. No skill is added automatically.

- Announced while it runs

    `--dir-announce` registers the running
    instance with runtime discovery and withdraws it when it stops.
    Containers are announced by their labels.

- Found by skill

    `dirctl runtime list --skill …` lists running agents,
    with the record each was built from.

- What fails, and how

    Invalid skills, unreachable servers, records that
    can't run, and sandbox settings, each stopping before the agent is served.

## Prerequisites

1. Install the released CLI ([install](../install.md)); `agentbridge` must be on `PATH`.

    This demo also sandboxes each listener with `shadictl`, from
    [shadi](https://github.com/agntcy/shadi) — install it from that repository's
    releases, it is not part of agentbridge. `agentbridge register` only requires *some*
    sandbox that blocks network by default, so `docker run --network=none` works
    too; the `--net-allow` grants below then become published ports.

2. Install dirctl 1.9.0 or later (dirctl daemon + dirctl runtime list)

    ```bash
    brew install dirctl
    git clone https://github.com/agntcy/dir.git ../dir   # for the sample skill in step 2
    ```

`dirctl runtime list`, its JSON output and process discovery in `dirctl daemon`
are all in Directory 1.9.0. To use a `dirctl` you built yourself, set `DIRCTL`
to its path before sourcing the environment below.

!!! note "Runtime discovery is local for now"
    The runtime discovery API is served by `dirctl daemon`, which runs Directory's
    API server together with dir-runtime on your machine. A Directory deployed
    on Kubernetes (such as the public one) doesn't run dir-runtime yet
    ([agntcy/dir#2309](https://github.com/agntcy/dir/issues/2309)), so `dirctl runtime list` against it answers
    `Unimplemented`. Everything below uses a local `dirctl daemon`.

!!! note "Keep dirctl outside /tmp"
    `shadictl`'s sandbox refuses to run programs through the `/tmp` symlink, so a
    `dirctl` there fails inside `shadictl` with `Operation not permitted`. Use
    a path under `$HOME`, Homebrew's, or `/private/tmp/…`.

## 1. Shared environment (every terminal)

```bash
source docs/content/demos/demo-env-runtime.sh
```

In fish, start a shell that inherits it with
`bash -c 'source docs/content/demos/demo-env-runtime.sh && exec fish'`, or use
[bass](https://github.com/edc/bass) (`bass source …`).

[`demo-env-runtime.sh`](demo-env-runtime.sh) sets:

- **DID auth** (`POLIS_AUTH=did`, `POLIS_HUMAN_SEED`), and
  `SLIM_MEMBER_DIDS` with the `avatar` DID `agentbridge delegate` signs as.
  It restricts SLIM sessions only.
- **The demo's human**: `DEMO_HUMAN_KEY`, an SSH Ed25519 key made for this
  demo on first use (`~/.config/agentbridge-demo/human_ed25519`, no
  passphrase), and `AGENTBRIDGE_MEMBER_HUMAN_DIDS`, its `did:key`. A listener runs a
  task only from an agent that a listed human has bound to themselves, and
  refuses to start with no human to admit and no `--admission-policy`.
  `delegate --human-key "$DEMO_HUMAN_KEY"` signs that binding for every task.
  The key stays outside what the sandbox grants, so no harness can read it.
  The script reads the DID with `agentbridge slim whoami`, so build agentbridge
  before sourcing it.
- **`AGENTBRIDGE_TMP_DIR`**, the demo's working state, as a real path: each run's
  harness configuration (`agentbridge-record/`), the registry of local
  listeners (`agentbridge-local/`) and the harnesses' work directory
  (`work/`). Agent terminals grant it to the sandbox with
  `--allow "$AGENTBRIDGE_TMP_DIR"`, and every terminal must use the same one.
- **`DIRCTL`** and **`AGENTBRIDGE_DIRCTL_BINARY`**: the `dirctl` you run and the one
  agentbridge runs inside the sandbox (the first `dirctl` on `PATH` unless you
  set `DIRCTL`); `DIRECTORY_CLIENT_SERVER_ADDRESS` points
  `dirctl` at the local daemon.
- **`PATH`** and **`AGENTBRIDGE_PROFILES_DIR`** for the stand-in harness and
  its profile.

It also creates, private to you, the paths the agent terminals grant to the
sandbox and a fresh install may not have yet (`~/.dir`, `~/.config/dirctl`,
`~/.agntcy/dir-runtime/workloads.d`): `shadictl` refuses a grant on a path
that doesn't exist.

`AGENTBRIDGE_DIRCTL_BINARY` picks the `dirctl` agentbridge runs inside the sandbox,
where another one can come first on `PATH`.

### Start a local Agent Directory node with runtime discovery

**Terminal D** (daemon):

```bash
source docs/content/demos/demo-env-runtime.sh
DIRECTORY_DAEMON_RUNTIME_ENABLED=true "$DIRCTL" daemon start
```

The daemon serves Directory on `localhost:8888` and discovers workloads in two
runtimes: Docker containers, and host processes that write a descriptor to
`~/.agntcy/dir-runtime/workloads.d`. If pushes fail with `403 Forbidden` on
macOS, see the
[port 5000 note](dir-group-discovery.md#start-a-local-agent-directory-node).

## 2. Import an agent skill into Directory

**Terminal C** (client):

The sample `code-review` skill from Directory's test data, imported with OASF 1.1.0
classes chosen by the static enricher (no LLM needed). 1.1.0 is the OASF
version agentbridge advertises, so the record's classes join the agent's card.

```bash
cat > "$AGENTBRIDGE_TMP_DIR/import-code-review.yaml" <<EOF
type: agent-skill
file_path: $PWD/../dir/tests/e2e/shared/testdata/code-review
schema_version: "1.1.0"
enricher:
  static:
    skills: [{ name: software_engineering/code_debugging/error_handling }]
    domains: [{ name: technology/software_engineering }]
EOF
"$DIRCTL" import --config "$AGENTBRIDGE_TMP_DIR/import-code-review.yaml"
"$DIRCTL" info code-review --output json
```

```text
=== Import Summary ===
Total records:   1
Imported:        1
Skipped:         0
Failed:          0
{
  "cid":  "baeareigguj5xuzfovhcms2zbgqi56daruq3niucq3iva4iyb7ltwdbu3w4",
  "annotations":  { "name": "code-review", "oasf-version": "1.1.0", "version": "1.0.0" },
  "schemaVersion":  "1.1.0",
  ...
}
```

## 3. Run the skill as an agent

**Terminal R** (record agent):

```bash
source docs/content/demos/demo-env-runtime.sh
shadictl --net-block \
  --net-allow 127.0.0.1:19960 --net-allow schema.oasf.outshift.com:443 \
  --net-allow localhost:8888 --read ~/.dir --read ~/.config/dirctl \
  --read "$AGENTBRIDGE_DIRCTL_BINARY" \
  --allow "$AGENTBRIDGE_TMP_DIR" --write ~/.agntcy/dir-runtime/workloads.d \
  -- agentbridge register --tool fake-harness-isolated \
     --a2a-listen 127.0.0.1:19960 --a2a-binding http+json \
     --record code-review --record-server localhost:8888 --dir-announce
```

```text
[agentbridge] running DIR record code-review 1.0.0 (baeareigguj5x…) from localhost:8888; signature: unsigned
[agentbridge] 'code-review' resolved to baeareigguj5x…; pass --record baeareigguj5x… to run exactly this record
[agentbridge] provisioned agent skill 'code-review' into …/agentbridge-record/Xp3kQ9ab/skills/code-review
Registered fake-harness-isolated adapter from profile (agent id: code-review-fake-harness-isolated, from the --record's name and the profile; dir: …)
Starting A2A HTTP+JSON listener on 127.0.0.1:19960 ...
[agentbridge] 'code-review-fake-harness-isolated' signs as did:key:z6Mk… (key derived from POLIS_HUMAN_SEED)
⚠️  Incoming A2A tasks on http://127.0.0.1:19960 (HTTP+JSON) are executed by the local 'code-review-fake-harness-isolated' CLI tool. …
[agentbridge] ready — A2A HTTP+JSON on http://127.0.0.1:19960
[agentbridge] announced to dir-runtime as code-review-fake-harness-isolated-<DID suffix>-21162 (…/workloads.d/code-review-fake-harness-isolated-<DID suffix>-21162.json)
[agentbridge] Press Ctrl-C to stop.
```

What happened before the listener started:

1. `dirctl info` resolved `code-review` to a CID on the Directory node,
   `dirctl pull` fetched the record, and `dirctl verify` checked its
   signature. An unsigned record runs, logged as unsigned; a signature that
   doesn't verify stops `register`. A valid signature only shows that
   *someone* signed the record, so it is logged as "identity not checked"
   unless you name the signer with `--record-oidc-issuer` and
   `--record-oidc-subject` (matched exactly): then only a record signed by
   that identity runs. The record `pull` returns must also be the CID's: its
   CID is recomputed and compared. A name resolves to the
   highest version; pin the CID it prints to run exactly that record.
2. Every agent skill in the record (its `core/language_model/agentskills`
   modules) was written into a fresh configuration directory for this run.
   The harness's profile points it there (`isolation` and `provision.skills`
   in `examples/agentbridge-container/profiles/fake-harness-isolated.json`), so it
   doesn't see your own skills or settings. The directory is removed when
   `register` stops by itself: on SIGTERM to `agentbridge`, or on an error.
   Ctrl-C at `shadictl` kills `agentbridge` outright (SIGKILL), which leaves
   the directory under `$AGENTBRIDGE_TMP_DIR/agentbridge-record`; stop it with
   `kill <agentbridge PID>` instead, or remove that run's directory after.
3. The card was built with the record's version, skills and domains, and
   checked against the OASF schema server.
4. `--dir-announce` wrote a process descriptor for runtime discovery, labelled
   with the record's CID (`org.agntcy/agent-record`).
5. The agent was named `code-review-fake-harness-isolated`: the record's name,
   then the profile, so the same record on two harnesses gets two names. The
   name is the agent's card and workload name, its SLIM name and what
   `delegate --to` takes, and the agent's DID is derived from it, so two
   records on one profile are two identities. `--name <NAME>` sets it
   instead (ASCII letters, digits, `-` and `_`); without `--record`, the
   agent is named after the profile.

The sandbox flags grant exactly that: the listener and the OASF server
(`--net-allow`), the Directory node and `dirctl`'s own files for `--record`
(`--net-allow localhost:8888 --read ~/.dir --read ~/.config/dirctl`), the
`dirctl` binary itself (`--read "$AGENTBRIDGE_DIRCTL_BINARY"`; on Linux, Landlock
only runs programs under a granted path, and `~/go/bin` isn't one), the
demo's working state (`--allow "$AGENTBRIDGE_TMP_DIR"`), and the descriptor
directory (`--write`).

## 4. Find it by skill

**Terminal C:**

```bash
"$DIRCTL" runtime list --skill "software_engineering/*"
```

```text
code-review-fake-harness-isolated-<DID suffix>-21162
  runtime:  process
  host:     my-laptop
  agent:    code-review-fake-harness-isolated 1.0.0
  locators: http://127.0.0.1:19960
  skills:   software_engineering/code_debugging/error_handling
  domains:  technology/software_engineering
  authors:  AGNTCY Contributors
  record:   baeareigguj5xuzfovhcms2zbgqi56daruq3niucq3iva4iyb7ltwdbu3w4

Workloads are listed as announced; nothing here is verified.
```

This is the workload, not the record. Each field comes from one of the
pieces [above](#record-agent-card-and-workload):

- The first line is the workload ID: for a process, the agent name, the end
  of its DID and its PID.
- `runtime`, `host` and `locators` come from the descriptor `--dir-announce`
  wrote: where this instance runs and how to reach it.
- `agent`, `skills` and `domains` come from the card dir-runtime fetched from
  the agent. `register` built the card from the record, so the version,
  skills and domains are the record's. `authors` is the record's author. The
  card itself names no owner yet.
- `record` is the CID of the record the agent was built from. It is the link
  back to Directory: `dirctl pull <CID>` fetches that record.
- `--output raw` prints only workload IDs; `--output json` prints the
  workloads as runtime discovery returns them, A2A card included. `--label`
  takes `key=regex`, so `org.agntcy/agent-record=.` keeps every workload
  built from a record:

```bash
"$DIRCTL" runtime list --label org.agntcy/agent-record=. --output raw
"$DIRCTL" runtime list --output json \
  | jq '.[0].services.a2a | {version, skills, extensions: .capabilities.extensions}'
```

The card's own A2A `skills` list is empty: OASF classes live only in the
`discovery` extension (`https://schema.oasf.outshift.com/1.1.0/objects/discovery`).

`agentbridge list` shows the same agent from agentbridge's side. It lists
running agents from two sources, merged: listeners on this host that aren't
announced (their leases), and every agent the dir-runtime at `--runtime`
(default `localhost:8888`) reports:

```bash
agentbridge list
agentbridge list --skill "software_engineering/*"   # only announced agents carry skills
```

```text
code-review-fake-harness-isolated  did=did:key:z6Mk…  http+json://127.0.0.1:19960  [runtime (localhost:8888)]
```

Each line says where the agent's record is: `local` for a listener on this
host that isn't announced (its lease), and `runtime (<addr>)` for an agent
that dir-runtime reported. An announced listener writes no lease, so it is
found only through dir-runtime, and `agentbridge list --local` (leases only)
never shows it. Runtime discovery is optional: with no daemon running,
`agentbridge list` lists the local listeners and ends with the following message:

```text
No dir-runtime is running at localhost:8888, so agents announced with --dir-announce aren't listed (start one with `dirctl daemon start`).
```

`agentbridge` runs `dirctl runtime list` itself, with the `dirctl` that
`AGENTBRIDGE_DIRCTL_BINARY` names, or else the first one on `PATH`; it needs 1.8.0 or
later, and with an older one it says so and lists only local listeners.

## 5. Send it a task

**Terminal C:**

```bash
agentbridge delegate --human-key "$DEMO_HUMAN_KEY" \
  --to code-review-fake-harness-isolated "Review: return a / b"
```

```text
[agentbridge] 'code-review-fake-harness-isolated' (did:key:z6Mk…) was found through dir-runtime localhost:8888: its DID and address are what it announced about itself, and nothing checks that the DID answers there yet (agntcy/shadi#504)
Delegating task … to 'code-review-fake-harness-isolated' (did=did:key:z6Mk…) via http+json://127.0.0.1:19960...
Response from 'code-review-fake-harness-isolated' (342ms):
[fake-harness] fake harness: no model was called
[fake-harness] received: Review: return a / b
[fake-harness] agent skill: code-review: Toolkit for performing structured code reviews. Covers identifying bugs, security issues, performance problems, and style violations. Use when asked to review code changes, pull requests, or individual files.
```

The harness answered with the skill it was given. The task carried a binding
`--human-key` signed: the demo human's signature that `avatar`, the agent
`delegate` signs as, is theirs, valid for five minutes. The listener admits it
because that human's DID is in `AGENTBRIDGE_MEMBER_HUMAN_DIDS`; without
`--human-key` (or `AGENTBRIDGE_HUMAN_KEY`) the task is refused. An encrypted key is
opened with `POLIS_SSH_PASSPHRASE`. The demo signs with the key because it is
a throwaway made for the demo; with a key you care about, give agents a
certificate instead ([Security](../security.md#identity-spoofing-and-provenance-ambiguity)).

`--to` takes an agent name
or DID: a name that isn't a listener on this host is looked up at the
dir-runtime (`--runtime`, default `localhost:8888`), which reports this
announced agent with its DID and locator. A DID is looked up in its
published DIR record first. Neither is verified: whatever dir-runtime reports
is what the agent says about itself, and the DIR record's signature and DID
aren't checked, so `delegate` marks both as unverified
([agentbridge#71](https://github.com/agntcy/agentbridge/issues/71)).

Press **Ctrl-C** in Terminal R: after the next scan, `dirctl runtime list` no
longer shows the agent. Ctrl-C reaches `shadictl`, which kills `agentbridge`
outright, so the descriptor is left behind until `dirctl daemon` sees the
process is gone and removes it, and the run's configuration directory under
`$AGENTBRIDGE_TMP_DIR/agentbridge-record` stays too. SIGTERM sent to `agentbridge`
itself (`kill <agentbridge PID>`) withdraws the announcement at once and
removes that directory.

## 6. With a real harness

The bundled profiles under `crates/agentbridge/profiles/` drive real coding
CLIs. For a record, prefer the isolated ones:

- `claude-code-isolated`, `codex-isolated`, `copilot-isolated`,
  `cursor-agent-isolated`, `goose-isolated`, `opencode-isolated`

    They run the same CLIs as their plain profiles with a fresh `HOME` and
    configuration directory per run, holding only the record's skills. The
    harness doesn't see your own skills (including user-level ones in
    `~/.agents/skills` or `~/.claude/skills`), settings, MCP servers or login.
    It starts from an empty environment too: only the basics (`PATH`, locale,
    terminal, user, temp, TLS trust and proxy settings) and the variables
    its profile names reach it: its tool's credentials (table below), plus
    the endpoint and model settings next to them (`ANTHROPIC_BASE_URL`,
    `ANTHROPIC_MODEL`, `OPENAI_BASE_URL`, …; the full list is `pass_env` in
    each profile). Not your other tokens, keys or agent sockets. Files the sandbox grants stay readable by absolute path.
    A fresh `HOME` keeps out your configuration, not the rest of the host,
    so every isolated profile refuses to run outside `shadictl`.

- `claude-code`, `codex`, `goose`, `opencode`, `copilot`, `cursor-agent`

    These work too, with a warning: the record's skills go into the working
    directory (`.claude/skills`, `.agents/skills`, `.goose/skills`,
    `.opencode/skills`, `.github/skills`, `.cursor/skills`; an existing skill
    of the same name is never replaced,
    and they are removed when `register` stops), and the harness also reads
    your own configuration and login. Whoever can send it a task can try to
    make it reveal or use them.

An isolated profile's fresh `HOME` also means the harness doesn't see your
login, so give it a credential it reads from its environment:

| Harness | Install | Credential | Model API |
| --- | --- | --- | --- |
| `claude-code-isolated` | [Claude Code](https://docs.anthropic.com/en/docs/claude-code) (`claude`) | `ANTHROPIC_API_KEY`, or `CLAUDE_CODE_OAUTH_TOKEN` from `claude setup-token` | `api.anthropic.com:443` |
| `codex-isolated` | [Codex CLI](https://github.com/openai/codex) (`codex`) | `CODEX_API_KEY` | `api.openai.com:443` |
| `copilot-isolated` | [GitHub Copilot CLI](https://github.com/github/copilot-cli) (`copilot`) | `COPILOT_GITHUB_TOKEN`: a fine-grained PAT with the Copilot Requests permission (classic PATs aren't accepted), or `gh auth token`'s OAuth token; `COPILOT_GH_HOST` for a `*.ghe.com` account | `api.github.com:443` and the Copilot API hosts, e.g. `api.githubcopilot.com:443`, `api.individual.githubcopilot.com:443`, `api.business.githubcopilot.com:443`, `api.enterprise.githubcopilot.com:443` |
| `cursor-agent-isolated` | [Cursor CLI](https://cursor.com/cli) (`cursor-agent`) | `CURSOR_API_KEY` from the Cursor dashboard (Integrations) | `api2.cursor.sh:443` and Cursor's other API hosts, e.g. `api3.cursor.sh:443`, `repo42.cursor.sh:443` |
| `goose-isolated` | [goose](https://goose-docs.ai/) (`brew install block-goose-cli`) | `GOOSE_PROVIDER` and `GOOSE_MODEL` (passed as `--provider` / `--model`) and that provider's key: one of `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` (with `OPENAI_HOST`, `OPENAI_BASE_PATH`), `GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, `GROQ_API_KEY` | The provider's API, e.g. `api.anthropic.com:443` |
| `opencode-isolated` | [opencode](https://opencode.ai) (`brew install opencode`) | The provider's key: one of `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GOOGLE_GENERATIVE_AI_API_KEY`, `OPENROUTER_API_KEY`, `GROQ_API_KEY`; the model via `OPENCODE_ARGS="--model anthropic/<model>"` | The provider's API, plus `models.dev:443` |

!!! warning "opencode doesn't run inside the shadictl sandbox yet"
    opencode 2.x starts a local server on a random port for every run, and
    `shadictl --net-block` only allows the ports it is given, so the task
    fails with `Failed to start server`. This applies to the plain `opencode`
    profile too. `opencode-isolated` provisions skills correctly; running it
    needs the sandbox to allow the harness its own loopback server
    ([shadi#496](https://github.com/agntcy/shadi/issues/496)).

**Terminal R**, claude-code-isolated:

```bash
source docs/content/demos/demo-env-runtime.sh
export ANTHROPIC_API_KEY=…            # or CLAUDE_CODE_OAUTH_TOKEN=…
shadictl --net-block \
  --net-allow 127.0.0.1:19970 --net-allow schema.oasf.outshift.com:443 \
  --net-allow localhost:8888 --net-allow api.anthropic.com:443 \
  --read ~/.dir --read ~/.config/dirctl --read "$AGENTBRIDGE_DIRCTL_BINARY" \
  --read ~/.local/bin --read ~/.local/share/claude \
  --allow "$AGENTBRIDGE_TMP_DIR" --write ~/.agntcy/dir-runtime/workloads.d \
  -- agentbridge register --tool claude-code-isolated \
     --command "$AGENTBRIDGE_TMP_DIR/work" \
     --a2a-listen 127.0.0.1:19970 --a2a-binding http+json \
     --record code-review --record-server localhost:8888 --dir-announce
```

**Terminal R**, codex-isolated:

```bash
source docs/content/demos/demo-env-runtime.sh
export CODEX_API_KEY=…
shadictl --net-block \
  --net-allow 127.0.0.1:19971 --net-allow schema.oasf.outshift.com:443 \
  --net-allow localhost:8888 --net-allow api.openai.com:443 \
  --read ~/.dir --read ~/.config/dirctl --read "$AGENTBRIDGE_DIRCTL_BINARY" \
  --allow "$AGENTBRIDGE_TMP_DIR" --write ~/.agntcy/dir-runtime/workloads.d \
  -- agentbridge register --tool codex-isolated \
     --command "$AGENTBRIDGE_TMP_DIR/work" \
     --a2a-listen 127.0.0.1:19971 --a2a-binding http+json \
     --record code-review --record-server localhost:8888 --dir-announce
```

**Terminal C:**

```bash
agentbridge delegate --human-key "$DEMO_HUMAN_KEY" \
  --to code-review-claude-code-isolated \
  "Review this function: def div(a, b): return a / b"
```

Both agents run the same record, so each is named after its harness:
`code-review-claude-code-isolated` and `code-review-codex-isolated`.

- `--command` is the harness's working directory: the files it may read and
  change for a task. Here it is an empty directory; point it at a checkout to
  review real code, and allow that path too.
- The extra sandbox access is the harness's own: its model API, and for
  claude its install under `~/.local` (Homebrew installs, like `codex`, are
  readable already).
- Without a credential, the task comes back with the harness's own error
  (`Not logged in · Please run /login`, or `401 Unauthorized`), which shows
  everything up to the model call works.

!!! warning "The harness can read its credential"
    Whatever credential you pass, the harness and the tools it runs can read
    it, and a task's reply goes back to whoever sent it. An isolated profile
    passes only its tool's credential variables; a plain profile still
    inherits agentbridge's whole environment. Use a key you can revoke,
    ideally with a spending limit.
    `SLIM_MEMBER_DIDS` limits who can send over SLIM, and
    `AGENTBRIDGE_MEMBER_HUMAN_DIDS` whose agents can send at all. Keeping the credential
    out of the harness is [agentbridge#97](https://github.com/agntcy/agentbridge/issues/97); shadi's own secrets (such as
    `POLIS_HUMAN_SEED`) are kept out of its environment by [shadi#487](https://github.com/agntcy/shadi/issues/487).

The sandbox also has to let the harness read its own installation:
`--read /opt/homebrew` for a Homebrew `copilot`, `--read ~/.local/bin --read
~/.local/share/cursor-agent` for `cursor-agent`. cursor-agent keeps
per-project state under its data directory only while that path is short, so
`cursor-agent-isolated` refuses a config root longer than 67 characters: keep
`$AGENTBRIDGE_TMP_DIR` short (the demo's `/private/tmp/agentbridge-runtime-demo` fits).

### Plain profiles and the keychain

The plain `copilot` and `cursor-agent` use your own login, which they keep in
the keychain or their own configuration. They run a `--record` as plain
profiles (above), and as agents from flags (step 7's command with
`--tool <name>`): the sandbox then has to allow the harness's configuration
and wherever its login is stored. For a login kept in the macOS keychain, that means
`--allow ~/Library/Keychains`, which exposes every keychain item, the
secret store's own included ([shadi#320](https://github.com/agntcy/shadi/issues/320)).

## 7. An agent from the command line

**Terminal F:**

```bash
source docs/content/demos/demo-env-runtime.sh
shadictl --net-block \
  --net-allow 127.0.0.1:19950 --net-allow schema.oasf.outshift.com:443 \
  --allow "$AGENTBRIDGE_TMP_DIR" --write ~/.agntcy/dir-runtime/workloads.d \
  -- agentbridge register --tool fake-harness \
     --a2a-listen 127.0.0.1:19950 --a2a-binding http+json \
     --skill software_engineering/code_debugging/error_handling \
     --domain technology/networking/network_security \
     --version 1.0.0 --dir-announce
```

**Terminal C:**

```bash
"$DIRCTL" runtime list --domain "technology/*"
```

For a gRPC or SLIM listener, which don't serve the card themselves, add a card
listener and allow its port: `--a2a-binding grpc --card-listen 127.0.0.1:19952`.

## 8. A group of running agents

Agents announced to runtime discovery can form a SLIM group like the
[Agent Directory Discovery Demo](dir-group-discovery.md) does with Directory
records: the `running:<skill>` member source finds them through
`dirctl runtime list` instead of a record search. This step uses that demo's
environment and SLIM setup, not `demo-env-runtime.sh`: in each terminal
`source docs/content/demos/demo-env-dir.sh` (it sets `SLIM_ENDPOINT` and the
mTLS material) and start the node with `agentbridge slim start-node`. That script
clears `SLIM_MEMBER_DIDS` and doesn't pick a `dirctl`, so after sourcing it, put
the moderator's DID (from `agentbridge slim whoami`, as that demo shows) in each agent's
`SLIM_MEMBER_DIDS`, and point `AGENTBRIDGE_DIRCTL_BINARY` at the `dirctl` from the
prerequisites. Then announce each agent with a skill and a SLIM endpoint:

```bash
source docs/content/demos/demo-env-dir.sh
export SLIM_MEMBER_DIDS="did:key:z6MkwE1Y6L4KLgaQMACssnKN9LSEGTJpgdJxATgvRJAgkF76"   # the moderator
# The human the listener admits, as in step 3: copy the value from a terminal
# that sourced demo-env-runtime.sh (`echo $AGENTBRIDGE_MEMBER_HUMAN_DIDS`).
export AGENTBRIDGE_MEMBER_HUMAN_DIDS='<the demo human did:key>'
shadictl --net-block \
  --net-allow "$SLIM_ENDPOINT" --net-allow schema.oasf.outshift.com:443 \
  --net-allow 127.0.0.1:19953 \
  --read "$AGENTBRIDGE_TMP_DIR" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" \
  --write ~/.agntcy/dir-runtime/workloads.d \
  -- agentbridge register --tool codex \
     --command "$(pwd)" --slim-endpoint "$SLIM_ENDPOINT" \
     --skill ai_ml_engineering/agent_orchestration/multi_agent_coordination \
     --card-listen 127.0.0.1:19953 --dir-announce
```

As in step 3, the listener refuses to start without a human to admit, which is
why `AGENTBRIDGE_MEMBER_HUMAN_DIDS` is set before `register`.
`--read "$AGENTBRIDGE_TMP_DIR"` keeps the mTLS material read-only for the harness;
only the lease directory is writable.

SLIM doesn't serve the agent card, so `--dir-announce` adds a card listener
for dir-runtime to read. The sandbox only allows listed ports, so give it a
fixed one (`--card-listen`, with the same `--net-allow`), a different port for
each agent.

Then the moderator resolves the group from running agents:

```bash
source docs/content/demos/demo-env-dir.sh
export AGENTBRIDGE_DIRCTL_BINARY="${DIRCTL:-$(command -v dirctl)}"
POLIS_AGENT_ID=avatar agentbridge slim group \
  --channel agntcy/agentbridge/runtime-room \
  --members "running:ai_ml_engineering/agent_orchestration/multi_agent_coordination" \
  --runtime localhost:8888
```

`running:` trusts what the agents say about themselves: any workload the
runtime reports with a matching skill gets its DID into the group's trust set.
Use it only on a runtime whose workloads you trust.

`slim group` then creates the channel, invites each resolved agent at the
listener its DID implies, and stays attached as moderator — as in that demo's
steps 5–6. Only agents that announced their DID (`--dir-announce`) become
members; containers don't carry one yet.

## 9. Containers

With `demo-env-runtime.sh` sourced, so the containers admit the demo human's
agents (`AGENTBRIDGE_MEMBER_HUMAN_DIDS`):

```bash
docker compose -f examples/agentbridge-container/compose.yaml up -d --build
"$DIRCTL" runtime list --runtime docker
docker compose -f examples/agentbridge-container/compose.yaml down
```

Each container runs `agentbridge register` behind its own deny-by-default
egress firewall, installed by the image's entrypoint, with the
discovery labels `org.agntcy/discover=true` and `org.agntcy/agent-type=a2a`.
The card is served on plain HTTP (`--card-listen`, port 8081) for discovery;
`--advertise-url` puts the published A2A port in the card. Delegating to a
container needs a certificate your machine trusts; see the
[example's README](https://github.com/agntcy/agentbridge/tree/main/examples/agentbridge-container).

## 10. What doesn't work, and how it fails

Each of these stops before any listener starts. Use the `shadictl` prefix from
step 3 unless noted.

| Case | Command | Result |
| --- | --- | --- |
| Invalid skill | `register … --skill software_engineering/not_a_skill` | `skills or domains are not in OASF 1.1.0: skills[0]: Unknown "name" value; no class is defined for not_a_skill.` |
| Domain without a skill | `register … --domain technology/software_engineering` | `--domain needs at least one --skill: the OASF discovery object requires skills` |
| OASF server blocked | Step 7 without `--net-allow schema.oasf.outshift.com:443` | `could not reach the OASF server …`, naming the `--net-allow` to add, or `--skip-oasf-validation` |
| No human to admit | Step 3 without `AGENTBRIDGE_MEMBER_HUMAN_DIDS` | `refusing to start: no --admission-policy and AGENTBRIDGE_MEMBER_HUMAN_DIDS is unset …` |
| Announce without a listener | `agentbridge register --tool fake-harness --dir-announce` | `--dir-announce needs an A2A listener: pass --slim-endpoint or --a2a-listen` |
| Unknown record | `register … --record no-such-skill …` | `could not find record 'no-such-skill' on localhost:8888: … no record found with name "no-such-skill"` |
| `dirctl` blocked by the sandbox | Step 3 without `--read ~/.dir --read ~/.config/dirctl` | `dirctl info code-review failed: panic: mkdir …/.dir: file exists`, with the flags to add |
| `dirctl` under `/tmp` | `AGENTBRIDGE_DIRCTL_BINARY=/tmp/dirctl …` | `could not run dirctl (/tmp/dirctl): Operation not permitted …` |
| A record without an agent skill | An A2A-card record (`dirctl import --type=a2a`) as `--record` | `record '…' has no agent skill (core/language_model/agentskills module); only agent-skill records can be run` |
| `$AGENTBRIDGE_TMP_DIR` not allowed | Step 3 without `--allow "$AGENTBRIDGE_TMP_DIR"` | `could not create …/agentbridge-record: Operation not permitted … Under shadictl, allow its parent with --allow` |
| A harness that isn't isolated | `register --tool claude-code … --record code-review …` | Starts, with `warning: profile 'claude-code' isn't isolated. The harness also reads your own configuration …`; the skill goes into `<workdir>/.claude/skills` |
| A harness with nowhere to put skills | A profile in `AGENTBRIDGE_PROFILES_DIR` without `provision.skills`, with `--record code-review` | `profile '…' can't run a DIR record: it has no provision.skills section, so there is nowhere to put the record's skills` |
| A record in another OASF version | A record imported with `schema_version: "1.0.0"` | Starts, but `warning: record … uses OASF 1.0.0, the card OASF 1.1.0; its skills and domains are not advertised` |

One failure comes from `delegate` instead, once the listener runs: without
`--human-key`, the task carries no binding and the listener asks for one until
`delegate` gives up with `AUTH_REQUIRED denied: exceeded 2 attempts`.

An agent without any skill (no `--skill`, no `--record`) starts, but its card
has no `discovery` extension, so `--skill` filters don't find it.

## Notes and limitations

- **Everything listed is a claim.** Runtime discovery shows what each workload
  announces; nothing verifies it yet. Card signatures will name the agent and
  its owner verifiably ([agentbridge#74](https://github.com/agntcy/agentbridge/issues/74)), and a challenge will show that a running
  instance holds its key ([agntcy/dir-runtime#94](https://github.com/agntcy/dir-runtime/issues/94)).
- **Isolated harnesses don't see your login.** A real harness started with
  `--record` gets a fresh configuration, so it needs a credential it can read
  (step 6).
- **Stale announcements clean themselves up.** Ctrl-C or SIGTERM to `shadictl`
  (or a crash) ends the agent without withdrawing its announcement; `dirctl daemon`
  removes the descriptor once the process is gone, and its `started_at`
  keeps a reused PID from reviving it.
- **One OASF version per card.** A record's classes join the card only when
  the record uses the card's OASF version (`--oasf-schema-version`, 1.1.0).

## Next steps

- `agentbridge list --live`: keep only running agents a trusted human vouches
  for and that answer a challenge for their DID ([agentbridge#66](https://github.com/agntcy/agentbridge/issues/66), [agentbridge#68](https://github.com/agntcy/agentbridge/issues/68)).
- Card signatures and a challenge before sending ([agentbridge#74](https://github.com/agntcy/agentbridge/issues/74), [agentbridge#68](https://github.com/agntcy/agentbridge/issues/68)).
