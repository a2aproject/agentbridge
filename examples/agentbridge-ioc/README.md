# CONCORD and ACCORD between coding agents

Three coding agents and an initiator reach one decision with CONCORD, over A2A
Collaborate on a SLIM node. Each agent is a real `claude` (Claude Code) running
under the `shadictl` sandbox, and holds its own copy of the negotiation: there
is no central orchestrator. A run takes about two minutes.

The task is the "Coding Agent Team" example of the CONCORD tutorials
(https://ioc-project.github.io/cognition-protocols/tutorials/agentbridge/): a
team is adding a notification-delivery capability and needs one decision on how
to build it that everyone can live with. Three specialists see it differently:

| Agent | Role |
|---|---|
| `microservices` | Wants it as its own deployable service, with its own datastore and release cadence |
| `monolith` | Wants it to add no operational burden: ideally a module of the existing application |
| `pragmatist` | Owns on-call load and cost, and has no architectural preference |

The three use the words "service", "deployment" and "outage" in different
senses, and the negotiation has to bring that out. The roles are in
`agents/<id>/CLAUDE.md`.

The initiator opens the run and takes no part in it. It has no model and no
agent behind it: the frame of the run is on its command line, the two anchors
(the worst and the best outcome, as states) and the task, with the default
satisfaction threshold and open text as the shape of a candidate. The agents
then propose, rate each other's proposals, and repair the weakest one, until a
proposal that every agent rates above the threshold is found, or the budget of
repairs is spent.

The same three agents also run **ACCORD**, the other IoC protocol: an initiator
asks the specialists, one phase at a time, what they mean by the words of the
task and what must hold for it to be done, and locks one Intent Contract. It is
described [at the end](#the-same-agents-with-accord). The rest of this page is
CONCORD.

## What is in this directory

| | |
|---|---|
| `setup.sh` | One-time setup: the mTLS certificates |
| `env.sh` | The environment of every terminal: it builds on the repository's `scripts/agentbridge_env.sh` (endpoint, certificates, DID authentication, `shadictl`) and sets this example's member DIDs |
| `start-node.sh` | The SLIM node |
| `register.sh <protocol> <id>` | One agent of `concord`, `accord` or `both`, under the sandbox |
| `coordinate.sh <protocol>` | The initiator of `concord`, `accord` or `both`: runs it and prints the result. It runs no model and needs no sandbox |
| `agents/<id>/CLAUDE.md` | The role of each specialist |
| `profiles/` | One agentbridge profile per specialist, for Claude Code |
| `bin/claude-logged` | Runs `claude` and records what it was given and what it answered |

Generated files go to `.tmp/` (certificates) and `.run/` (logs, reports, Claude
sessions). Both are ignored by git.

## Prerequisites

- macOS or Linux, with a sandbox `shadictl` can apply (Seatbelt or Landlock).
- `shadictl`, the sandbox the scripts run each agent under. It is not built
  from this repository: it comes from
  [agntcy/shadi](https://github.com/agntcy/shadi), and has to be on your
  `PATH`. On macOS:

  ```sh
  brew tap agntcy/shadi https://github.com/agntcy/shadi
  brew install agntcy/shadi/shadictl
  ```

  On Linux: `curl -fsSL https://agntcy.github.io/shadi/install.sh | bash`.
  Other options are in the
  [shadi README](https://github.com/agntcy/shadi#install-the-cli).
- Rust, to build `agentbridge` from this repository. The protocols are behind
  features, so they need to be switched on:

  ```sh
  cargo build -p agntcy-agentbridge-cli --features concord,accord
  ```

  The scripts use `target/debug/agentbridge` when it exists, and the one on
  your `PATH` otherwise. Set `AGENTBRIDGE` or `SHADICTL` to use other
  binaries.
- `openssl` and `python3`.
- Claude Code (`claude`) installed. The sandbox cannot read the login in your
  keychain, so each agent needs a token in its environment: run
  `claude setup-token`, or use an API key. Export **one** of these in each
  terminal where you start a specialist (the initiator needs none):

  ```sh
  export CLAUDE_CODE_OAUTH_TOKEN=...     # or ANTHROPIC_API_KEY=...
  ```

  Type it in the terminal and do not write it to a file. `unset` it when you
  are done.

## Setup

From this directory, once:

```sh
./setup.sh
```

It creates the certificates SLIM and the agents use, in `.tmp/`. SLIM and the
agents authenticate with mutual TLS, and agentbridge refuses to connect
without it, even on loopback.

In every terminal below, start with `source env.sh`. The scripts do it
themselves, but `source env.sh` also lets you run the tools by hand.

## Run it

Use five terminals, all in this directory.

**1. The SLIM node:**

```sh
./start-node.sh
```

**2 to 4. The specialists**, one per terminal, each with the token exported.
The script tells each one who the other members of the group are, the initiator
included:

```sh
./register.sh concord microservices
./register.sh concord monolith
./register.sh concord pragmatist
```

Each prints a warning (what the other agents write is read by a local tool, so
join only groups you trust), then:

```
Joined the CONCORD group as microservices; waiting for a run. Press Ctrl-C to stop.
```

Wait for all three.

**5. The initiator**, which needs no token:

```sh
./coordinate.sh concord
```

## What you should see

The initiator prints the frame it was given, and opens the run:

```
Frame of the run:
  x_reject:  The capability ships in a form nobody can run well: ...
  x_ideal:   The capability is live: every user receives exactly the notifications they opted into, ...
  schema:    {"description":"one option, in plain words","type":"string"}
Opening a CONCORD run as coordinator among microservices, monolith, pragmatist. The members must already be running.
```

Then every agent prints a line per event (`started`, `joined`, `sent`,
`recorded`, `repair owed`, `outcome`, `ended`), and each prints its report as
JSON when the run ends. In a successful run:

- every agent reports the same `outcome` (`SUCCESS`) and the same `winner`;
- the specialists' reports show `"status": "confirmed"`, with `rounds`, the
  `scores` and an empty `mismatches`;
- the initiator's report shows `"status": "unverified"` and no scores: it
  takes no part, so it cannot recompute the result and trusts the agent that
  reported it. It is also written to `.run/report.json`.

If the budget of repairs is spent first, the outcome is `BEST_EFFORT` and the
winner is the best proposal found. If an agent does not answer in time, the run
is `ABORTED` and the initiator exits with an error.

## Read what the agents said

Every Claude call is recorded in `.run/claude-<agent>.log`: the flags, the full
prompt, Claude's JSON reply and how long it took. The logs grow across runs, so
delete them (`rm -f .run/claude-*.log`) before a run to keep one run per file.
Look at:

- **The first call of an agent**, which holds the description of how a run goes,
  the initiator's message and the task. Its reply carries the agent's anchors
  and its own proposal, with the rationale and reasoning.
- **A score call**, where the agent reads the other agents' messages exactly as
  they arrived and rates each proposal with reasons.
- **A repair call**, which goes to the least satisfied agent, with the ratings
  of the incumbent and the proposals already in the run. Different agents repair
  in different rounds.
- **The flags of the later calls.** An agent's calls after the first carry
  `--resume <session id>`, always the same one within a run: the agent keeps one
  conversation per run, so it remembers what it said and what it read.

## The same agents with ACCORD

ACCORD needs no group and no negotiation: the initiator is the centre of a
star, and calls each specialist on its own. It takes the task and the **key
terms**, words the specialists may read differently, and goes through these
phases, each a question to every specialist:

| Phase | What the specialists are asked |
|---|---|
| `convene` | Who they are: roles, capabilities, what they can reach |
| `frame` (twice) | What the task is, as statements: objectives, constraints, what must be known |
| `ground` | What each key term means to them, with its unit |
| `clarify` | Only for definitions that are close but not the same: to say what each means, and in what context |
| `verify` | How each objective would be checked |

The three specialists here use "service", "deployment" and "outage" in
different senses (see their vocabulary in `agents/<id>/CLAUDE.md`). The
definitions are far apart, so `ground` already flags the terms and `clarify` is
not needed; it is asked only when two definitions are close enough to be
mistaken for one. The initiator has no model: the key terms come from
`coordinate.sh accord`, and the checks from the objectives the specialists
state. It stops at the lock and prints the contract. It does not hand out work.

Use the same terminals as above, with the SLIM node, and **only one protocol at
a time**: both register an agent under the same SLIM name. Stop the CONCORD
members first.

**2 to 4. The specialists**, one per terminal, each with the token exported:

```sh
./register.sh accord microservices
./register.sh accord monolith
./register.sh accord pragmatist
```

Each prints a warning (what an initiator sends is read by a local tool), then
`ready — listening on agntcy/agentbridge/<id>-a2a`. They answer any other
prompt as usual. Wait for all three.

**5. The initiator**, which needs no token:

```sh
./coordinate.sh accord
```

It prints one line per round, then the contract. This is a real run, with the
acceptance checks shortened:

```
[accord] convene → microservices, monolith, pragmatist
[accord] frame_0 → microservices, monolith, pragmatist
[accord] frame_1 → microservices, monolith, pragmatist
[accord] ground → microservices, monolith, pragmatist
[accord] verify → microservices, monolith, pragmatist

ACCORD locked the Intent Contract in 5 rounds.
Roster: microservices, monolith, pragmatist
Problem frame: 18 atoms, 0 confirmed by more than one specialist
Glossary: service (flagged)
Glossary: deployment (flagged)
Glossary: outage (flagged)
Acceptance checks: 2
  [pragmatist] Inventory of new alert sources, dashboards, runbooks ... (for: Build notification delivery as a standalone service ...)
  [microservices] Partition drill: timeouts, breaker trips ... (for: Deliver user opt-in email/push/SMS notifications ...)
Flagged items:
  - fragile_frame: all 18 atoms are unverified singletons
  - ambiguous_term: service
  - ambiguous_term: deployment
  - ambiguous_term: outage
```

The text differs on every run. The whole contract is written to
`.run/accord-report.json`, with each specialist's definition of each term:

- **The glossary** is the point of this example. Each term is `flagged`, and
  the report keeps what each specialist meant by it: "service" is a standalone
  container for `microservices`, a module in one codebase for `monolith`, and a
  managed vendor primitive for `pragmatist`. The same holds for "deployment"
  and "outage". The contract says the specialists do not mean the same thing,
  and does not pick one.
- **The frame** has no atom that two specialists stated alike. Each wrote the
  task in its own words, so every atom is a singleton and the contract flags a
  `fragile_frame`. The roles pull the three apart, so this is the expected
  result here.
- **The acceptance checks** answer the `objective` atoms. They are the
  specialists' own, and the contract keeps who proposed each one. A run can end
  with one or several.
- **An `uncovered_atom`** flag appears when a specialist states, as an atom
  of type `required-knowledge`, something the task needs and nobody holds
  (here, the notification volume per channel). The contract keeps it as an open
  question instead of dropping it.
- A specialist that answers in a way the protocol refuses is asked once more;
  you see that as `Asking again.`. If it fails twice, the run ends with the
  library's reason.

On the specialists' terminals, each request and reply is one line, the first
of its text, and `--verbose` (after the agent id) shows it in full.

Every Claude call of a specialist is recorded in `.run/claude-<agent>.log`, as
for CONCORD. A request starts with the guidance for its phase, then the
request as the initiator wrote it, and the reply is JSON.

## ACCORD, then CONCORD on the same task

`--protocol both` runs the two one after the other, on the same agents and
without restarting them. ACCORD first aligns the three specialists on what the
words of the task mean and what must hold; CONCORD then looks for one decision,
with the Intent Contract ACCORD locked as part of the problem.

Each agent runs once, as both: an ACCORD specialist, and a member of the CONCORD
group, which waits for its run. Use the same node and the same three terminals
as above, with the token exported:

```sh
./register.sh both microservices
./register.sh both monolith
./register.sh both pragmatist
```

Then the initiator, which needs no token:

```sh
./coordinate.sh both
```

It runs ACCORD, prints the contract, and as soon as it is locked opens the
CONCORD run. The contract is added to the task as it is, as JSON, under the
line `Agreed in ACCORD:`, so every agent reads the agreed definitions of
"service", "deployment" and "outage", and the checks, when it proposes and
rates. If ACCORD does not lock, nothing more is run.

Two things to know:

- The agents **end when the CONCORD run ends**, so each start of the three
  agents allows one run of `both`. To run it again, start them again.
- To run only ACCORD with them, use `./coordinate.sh accord`; the agents then
  stay up until you stop them. Use `./coordinate.sh concord` only when you do not
  need ACCORD first: the CONCORD half is waiting, and it needs no contract.

`.run/both-report.json` holds the two reports, as `accord` and `concord`.
