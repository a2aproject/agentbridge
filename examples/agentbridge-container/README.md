# Announcing agentbridge agents to runtime discovery

Run agentbridge agents as host processes and as Docker containers, and find them by OASF skill through runtime discovery (dir-runtime, embedded in `dirctl daemon`). The agents use a fake harness (`fake-harness`) that answers without a model, so nothing here spends tokens.

| File | What it is |
| --- | --- |
| `fake-harness` | The stand-in harness: prints the prompt, the agent's name and its skills |
| `profiles/fake-harness.json` | The agentbridge profile that runs it (`--tool fake-harness`) |
| `profiles/fake-harness-isolated.json` | The same, with a fresh configuration per run for `register --record` (`--tool fake-harness-isolated`) |
| `Dockerfile`, `entrypoint.sh` | An image with `agentbridge` and the fake harness, behind a deny-by-default egress firewall |
| `compose.yaml` | Two containerised agents with Docker discovery labels |

## How an agent is found

1. `agentbridge register` serves its A2A card, which lists its OASF skills and domains in the OASF `discovery` extension (`<schema URL>/<version>/objects/discovery`). Skills and domains are checked against the OASF server first.
2. Runtime discovery learns the workload exists:
   - **Host process:** `--dir-announce` writes a descriptor to `~/.agntcy/dir-runtime/workloads.d` and deletes it when `register` stops.
   - **Container:** the `org.agntcy/discover=true` and `org.agntcy/agent-type=a2a` labels.
3. dir-runtime fetches `/.well-known/agent-card.json` from the workload's HTTP endpoints. SLIM and gRPC don't serve it, so `register` adds a card listener (`--card-listen`; with `--dir-announce` a free loopback port is used by default).
4. `dirctl runtime list --skill …` lists the workloads whose card carries the skill.

## Prerequisites

- `dirctl` with runtime discovery that lists host processes and filters by agent (agntcy/dir#2352, #2353 and #2366), started with runtime discovery on:

  ```sh
  DIRECTORY_DAEMON_RUNTIME_ENABLED=true dirctl daemon start
  export DIRECTORY_CLIENT_SERVER_ADDRESS=localhost:8888
  ```

- `agentbridge` built from this repository (`cargo build -p agntcy-agentbridge-cli`).
- For the host-side run below, a sandbox that blocks network by default — the
  listeners refuse to start unconfined. `shadictl` is one, built from
  [agntcy/shadi](https://github.com/agntcy/shadi); it is no longer in this
  workspace. The container route needs none: it confines itself.
- DID auth for the listener. Any seed works for trying this out; the member list must name at least one DID:

  ```sh
  export POLIS_AUTH=did POLIS_HUMAN_SEED=demo-human-seed \
         SLIM_MEMBER_DIDS=did:key:z6MkrhcocVRv9BLgeheEArx536VjSoRFz1x91djJhkmviwUs
  ```

- A human whose agents the listener admits: it refuses to start without one.
  Make an SSH Ed25519 key for trying this out, outside anything the sandbox
  grants, and list its DID. `delegate --human-key` signs with it:

  ```sh
  export PATH="$PWD/target/debug:$PATH"
  export DEMO_HUMAN_KEY="${DEMO_HUMAN_KEY:-$HOME/.config/agentbridge-demo/human_ed25519}"
  if [ ! -f "$DEMO_HUMAN_KEY" ]; then
    (umask 077 && mkdir -p "$(dirname "$DEMO_HUMAN_KEY")" \
      && ssh-keygen -q -t ed25519 -N '' -C agentbridge-demo-human -f "$DEMO_HUMAN_KEY")
  fi
  unset AGENTBRIDGE_MEMBER_HUMAN_DIDS
  AGENTBRIDGE_MEMBER_HUMAN_DIDS="$(
    AGENTBRIDGE_HUMAN_BINDING='' SLIM_HUMAN_DID='' AGENTBRIDGE_HUMAN_KEY="$DEMO_HUMAN_KEY" \
      "$PWD/target/debug/agentbridge" slim whoami |
      awk '$1 == "human:" && $2 ~ /^did:key:/ {print $2}'
  )"
  export AGENTBRIDGE_MEMBER_HUMAN_DIDS="${AGENTBRIDGE_MEMBER_HUMAN_DIDS:?could not read the demo human DID}"
  ```

## A host process

```sh
export AGENTBRIDGE_PROFILES_DIR=$PWD/examples/agentbridge-container/profiles
export PATH=$PWD/target/debug:$PWD/examples/agentbridge-container:$PATH   # agentbridge, shadictl, fake-harness
export FAKE_HARNESS_SKILLS=software_engineering/code_debugging/error_handling   # what fake-harness prints

(umask 077 && mkdir -p ~/.agntcy/dir-runtime/workloads.d)   # shadictl refuses a grant that isn't there

shadictl --net-block \
  --net-allow 127.0.0.1:19950 --net-allow schema.oasf.outshift.com:443 \
  --write ~/.agntcy/dir-runtime/workloads.d \
  -- agentbridge register --tool fake-harness \
     --a2a-listen 127.0.0.1:19950 --a2a-binding http+json \
     --skill software_engineering/code_debugging/error_handling \
     --domain technology/networking/network_security \
     --version 1.0.0 \
     --dir-announce
```

The sandbox needs write access to the descriptor directory (`--write`) and outbound access to the OASF server for validation (or pass `--skip-oasf-validation`). For a gRPC or SLIM binding, also allow the card listener's address and pass it with `--card-listen`, e.g. `--card-listen 127.0.0.1:19952`.

In another terminal:

```sh
dirctl runtime list
dirctl runtime list --skill "software_engineering/*" --runtime process
dirctl runtime list --domain "technology/*" --output json
```

SIGTERM sent to `agentbridge` itself withdraws the announcement at once; the agent disappears from the list. Ctrl-C reaches `shadictl` instead, which kills `agentbridge` (it runs in its own session) with SIGKILL, so the descriptor stays behind until dir-runtime notices the PID is gone and drops it.

## An agent from a DIR agent skill

`register --record` pulls an agent-skill record from a DIR node and gives its skills to the harness, which starts with a fresh configuration (`isolation` and `provision.skills` in `fake-harness-isolated.json`; the fake harness lists what it was given). An isolated profile only runs with `--record`, which creates that configuration; the examples without it use the plain `fake-harness`. The record's version, skills and domains go into the card, and its CID onto the workload as `org.agntcy/agent-record`.

Import a skill with OASF 1.1.0 classes (the card's version; a record in another version keeps only the flags' skills). The sample skill is in Directory's test data; from the root of this repository:

```sh
git clone --depth 1 https://github.com/agntcy/dir.git ../dir   # if it isn't there yet
cat > /tmp/import-code-review.yaml <<EOF
type: agent-skill
file_path: $PWD/../dir/tests/e2e/shared/testdata/code-review
schema_version: "1.1.0"
enricher:
  static:
    skills: [{ name: software_engineering/code_debugging/error_handling }]
    domains: [{ name: technology/software_engineering }]
EOF
dirctl import --config /tmp/import-code-review.yaml
```

Run it. Inside the sandbox, `dirctl` needs the DIR node, read access to its own state, and its binary granted: on Linux, Landlock lets the sandbox run only programs from the system directories and the ones you grant, so a `dirctl` under `~/go/bin` doesn't start otherwise. `AGENTBRIDGE_DIRCTL_BINARY` picks that `dirctl`, also when the sandbox's `PATH` would find another; it is the real path, since the sandbox matches real paths, not symlinks. The fresh configuration goes under `$AGENTBRIDGE_TMP_DIR`, which the sandbox must let it write. `shadictl` refuses a grant on a path that doesn't exist, so create the ones a fresh install may not have yet, privately:

```sh
(umask 077 && mkdir -p ~/.dir ~/.config/dirctl ~/.agntcy/dir-runtime/workloads.d)
mkdir -p /tmp/agentbridge-example
export AGENTBRIDGE_TMP_DIR="$(cd /tmp/agentbridge-example && pwd -P)"   # the real path: /tmp is a symlink on macOS
export AGENTBRIDGE_DIRCTL_BINARY="$(realpath "$(command -v dirctl)")"
shadictl --net-block \
  --net-allow 127.0.0.1:19960 --net-allow schema.oasf.outshift.com:443 \
  --net-allow localhost:8888 --read ~/.dir --read ~/.config/dirctl \
  --read "$AGENTBRIDGE_DIRCTL_BINARY" \
  --allow "$AGENTBRIDGE_TMP_DIR" --write ~/.agntcy/dir-runtime/workloads.d \
  -- agentbridge register --tool fake-harness-isolated \
     --a2a-listen 127.0.0.1:19960 --a2a-binding http+json \
     --record code-review --record-server localhost:8888 --dir-announce
```

`register` keeps running. In another terminal, with the same `PATH` and
`AGENTBRIDGE_PROFILES_DIR`, the same agent identity (`POLIS_AUTH`,
`POLIS_HUMAN_SEED`) and the demo human's key:

```sh
export POLIS_AUTH=did POLIS_HUMAN_SEED=demo-human-seed
export DEMO_HUMAN_KEY="${DEMO_HUMAN_KEY:-$HOME/.config/agentbridge-demo/human_ed25519}"
dirctl runtime list --label org.agntcy/agent-record=.
agentbridge delegate --human-key "$DEMO_HUMAN_KEY" --to code-review-fake-harness-isolated "Review: return a / b"   # answers with the code-review skill
```

## Containers

```sh
### How the container satisfies the confinement gate

`agentbridge register` refuses to serve a remote-reachable listener unless the
kernel confines its network, and it checks by connecting to documentation
addresses on the discard port and reading the errno. The entrypoint therefore
installs an `OUTPUT` policy that rejects everything except DNS, the OASF and
Directory TLS port, and anything in `EGRESS_ALLOW_PORTS`, then drops to an
unprivileged user before starting the agent.

Two details matter if you adapt this:

- The final rule **rejects** with `icmp-admin-prohibited` rather than dropping.
  A dropped packet makes `connect()` time out, and the gate reads a timeout as
  an open network. ICMP code 13 maps to `EACCES`, which only a local policy
  produces.
- Rules are installed for **both** address families. A container with no IPv6
  address answers `EADDRNOTAVAIL`, which the gate accepts only when the routing
  table shows nothing but loopback — and these containers need a default route.
  `compose.yaml` therefore puts them on an `enable_ipv6` network; if your daemon
  has no IPv6 support the agents will refuse to start with a confinement error.

This needs `NET_ADMIN`, which `compose.yaml` grants. The capability is dropped
with the privileges, so the harness cannot undo the rules it runs behind.

```sh
docker build -f examples/agentbridge-container/Dockerfile -t agentbridge-fake .
docker compose -f examples/agentbridge-container/compose.yaml up -d
```

Each container runs `agentbridge register` behind its own deny-by-default egress firewall, with the A2A listener on HTTP+JSON over a self-signed certificate (port 8443) and the card on plain HTTP (port 8081), both published to the host. `--advertise-url` puts the published A2A port in the card (`https://127.0.0.1:18443`), since the listen address `0.0.0.0:8443` isn't reachable from the host. `dirctl daemon` discovers the containers by their labels and reads their cards from the published ports:

```sh
dirctl runtime list --runtime docker
dirctl runtime list --skill "language_processing/*"
dirctl runtime list --name fake-harness --output json
docker compose -f examples/agentbridge-container/compose.yaml down   # they disappear
```

Discovery only needs the card, which is plain HTTP. Sending a container a task goes to its A2A listener, whose self-signed certificate the caller won't trust. To delegate to a container, give it a certificate your machine trusts, e.g. with [mkcert](https://github.com/FiloSottile/mkcert), and mount it:

```sh
mkcert -install && mkcert -cert-file /tmp/agent.pem -key-file /tmp/agent-key.pem localhost 127.0.0.1
docker run … -v /tmp/agent.pem:/tls/cert.pem:ro -v /tmp/agent-key.pem:/tls/key.pem:ro \
  -e A2A_TLS_CERT=/tls/cert.pem -e A2A_TLS_KEY=/tls/key.pem agentbridge-fake …
docker exec <container> agentbridge list --local   # prints the agent's DID
agentbridge delegate --human-key "$DEMO_HUMAN_KEY" --to <that DID> --a2a-url https://127.0.0.1:38443 --a2a-binding http+json "…"
```

The container runs as uid 10001 and must be able to read the key. Docker Desktop handles that; on Linux, mount a copy owned by that user (`cp /tmp/agent-key.pem /tmp/agent-key-10001.pem && sudo chown 10001 /tmp/agent-key-10001.pem`, still mode 0600) instead of making the key world-readable.

To run one container by hand, pass the labels and any `register` flags:

```sh
docker run -d --name my-agent -p 127.0.0.1:38443:8443 -p 127.0.0.1:38081:8081 \
  --label org.agntcy/discover=true --label org.agntcy/agent-type=a2a \
  -e POLIS_AUTH=did -e POLIS_HUMAN_SEED=demo-human-seed \
  -e SLIM_MEMBER_DIDS=did:key:z6MkrhcocVRv9BLgeheEArx536VjSoRFz1x91djJhkmviwUs \
  -e AGENTBRIDGE_MEMBER_HUMAN_DIDS \
  -e FAKE_HARNESS_SKILLS=software_engineering/code_generation \
  agentbridge-fake --skill software_engineering/code_generation \
  --advertise-url https://127.0.0.1:38443
```

## Using another OASF schema

`--oasf-schema-url` names the schema the skills and domains come from: the card's extension is `<url>/<version>/objects/discovery`, and that server checks them. `dirctl daemon` reads the extension only for schema servers it accepts, so add it there, and to the listing:

```sh
shadictl --net-block --net-allow 127.0.0.1:19950 --net-allow localhost:8080 … \
  -- agentbridge register … --oasf-schema-url http://localhost:8080
DIRECTORY_DAEMON_RUNTIME_OASF_SCHEMA_URLS=https://schema.oasf.outshift.com,http://localhost:8080 dirctl daemon start
dirctl runtime list --oasf-schema-url https://schema.oasf.outshift.com --oasf-schema-url http://localhost:8080 --skill …
```

The firewall must let the server through, and a plain-http one is accepted only on loopback, so a container needs an https server: set `OASF_SCHEMA_URL`, which the entrypoint passes to `register` and opens in the firewall. For a server on a non-standard port, add it to `EGRESS_ALLOW_PORTS` (space-separated).

```sh
docker run … -e OASF_SCHEMA_URL=https://oasf.example.internal agentbridge-fake …
```

To try the public schema's classes offline, pass `--skip-oasf-validation` rather than running a copy of it: a copy is another schema, and the card would name it.

## Notes

- Everything listed is a claim made by whoever started the workload; nothing is verified yet (agntcy/dir-runtime#94).
- Without `--record` the card names no author, so `dirctl runtime list --author` finds no such agent; with `--record` the author is the record's. An author of the agent itself comes with card signatures (#482).
- Skill names are OASF 1.1.0 classes. An agent advertises the skills it is given with `--skill`, plus a `--record`'s skills when the record uses the card's OASF version; without either it has no `discovery` extension and isn't found by skill.
- The card carries no DID yet; a container's agent DID is in its local lease, which `docker exec <container> agentbridge list --local` prints.
