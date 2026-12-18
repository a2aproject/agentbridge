# delegate

Send one prompt to a registered adapter over A2A. You are the A2A
client; `agentbridge` proves as `--agent-id`.

If `AGENTBRIDGE_DELEGATE_SOCKET` is set, an agentbridge listener started
you, and it sends the task for you, as its agent, through its own SLIM
node. Give only the task text, `--to` and, if you need one,
`--context-id`:

```bash
agentbridge delegate "your task text" --to did:key:z…
```

There the listener refuses `--agent-id`, `--endpoint`, `--runtime`,
`--a2a-url`, `--a2a-binding`, `--binding` and `--human-key` given on the
command line, and sends only to the DIDs in its
`AGENTBRIDGE_HARNESS_DELEGATE_PEERS`. The examples below are for a
harness no listener started.

`--to` is the **portable name**: a DID from `list --local`, a local
alias (`copilot`), or the SLIM channel (`agntcy/agentbridge/copilot-a2a`).
The locator is the local SLIM node (`slim://host:port`) and/or a unicast
URL; look the DID up again (or pass `--a2a-url` as an override).

SLIMRPC (needs a SLIM node; `--to` still resolves to a DID):

```bash
agentbridge delegate "your task text" \
  --to copilot \
  --agent-id "${POLIS_AGENT_ID:-avatar}" \
  --endpoint "${SLIM_ENDPOINT:-127.0.0.1:47357}"
```

Unicast (no SLIM node). Prefer the DID so a port/host/binding change still
finds the same agent:

```bash
agentbridge list --local
# copilot  did=did:key:z…  grpc://127.0.0.1:50051
# goose    did=did:key:z…  jsonrpc://127.0.0.1:8080

agentbridge delegate "your task text" \
  --to did:key:z… \
  --agent-id "${POLIS_AGENT_ID:-avatar}"
```

`--a2a-url` is only a locator override, and only with `--to did:key:…`.
Accepts `slim://host:port`, `grpc://host:port`, `jsonrpc://host:port`,
`http+json://host:port`, or a bare `http(s)://` URL plus `--a2a-binding`.
A bare `http://` without a binding still means gRPC. Do not treat the
locator as the name: two agents can share one SLIM node or one URL;
the destination DID on the message selects which one runs the task.

A listener started with `AGENTBRIDGE_MEMBER_HUMAN_DIDS` runs a task only from an
agent a listed human has bound. `delegate` attaches that binding when your
human has set it up (`AGENTBRIDGE_HUMAN_BINDING`, or `AGENTBRIDGE_HUMAN_KEY` outside the
sandbox). If the listener answers `AUTH_REQUIRED` for a binding, tell your
human; never look for, read or pass a private key yourself.

The reply is printed after `Response from '<id>'`. Treat that text as
the peer’s artifact (for the collab demo: `REPLACE` / `INSERT` /
`APPEND` plus optional `NEXT <peer>` or `DONE`).

Do not add flags that are not on this command. `https://` gRPC is not
supported yet; JSON-RPC and HTTP+JSON may use HTTPS.
