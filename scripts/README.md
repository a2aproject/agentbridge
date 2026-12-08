# Launcher Scripts

## Quickstart

Start the SLIM message bus:

```bash
./scripts/launch_slim.sh
```

On Windows PowerShell:

```powershell
.\scripts\launch_slim.ps1
```

## Environment variables

These scripts default to local paths and can be overridden per terminal.

### Shared
- AGENTBRIDGE_TMP_DIR: Base directory for per-agent data (default: `<repo>/.tmp`, set by `agentbridge_env.sh` and `launch_slim.sh` / `.ps1`; both launchers also accept the legacy `SHADI_TMP_DIR`). This differs from the binaries' own default, `~/.agntcy/agentbridge`, so commands run outside these scripts (for example `agentbridge register` from a project directory) must export the same `AGENTBRIDGE_TMP_DIR` to find the node's certificates.
- POLIS_AGENT_ID: Agent-specific suffix used for isolation.
- POLIS_SECRET_BACKEND: Secret store backend (`onepassword` or `keychain`, default: `keychain`).
- POLIS_OP_VAULT: 1Password vault name (default: `shadi`). Only used when backend is `onepassword`.
- POLIS_OP_ACCOUNT: 1Password account for multi-account setups. Only used when backend is `onepassword`.
- SLIM_TLS_CERT: Client cert. The agentbridge_shell*.sh scripts always use ${AGENTBRIDGE_TMP_DIR}/agentbridge-slim-mtls/client-avatar.crt (exported by `docs/content/demos/demo-env.sh`, which `agentbridge_env.sh` sources), whatever was set before.
- SLIM_TLS_KEY: Client key. The agentbridge_shell*.sh scripts always use ${AGENTBRIDGE_TMP_DIR}/agentbridge-slim-mtls/client-avatar.key (same source).
- SLIM_TLS_CA: CA cert (default: ${AGENTBRIDGE_TMP_DIR}/agentbridge-slim-mtls/ca.crt).

### SLIM node
- SLIM_ENDPOINT: Host:port for the node (default: 127.0.0.1:47357).

Generate the node's certificates into the launcher's directory, not the
generator's own default: `bash tools/generate_slim_mtls_certs.sh "<repo>/.tmp/agentbridge-slim-mtls"`
(or run the generator with the same `AGENTBRIDGE_TMP_DIR` exported). The
launchers stop with this command when `server.crt` is missing.

## Example per-terminal env

Terminal 1 (SLIM):

```bash
export AGENTBRIDGE_TMP_DIR="./.tmp"
export SLIM_ENDPOINT="127.0.0.1:47357"
./scripts/launch_slim.sh
```

Windows PowerShell:

```powershell
$env:AGENTBRIDGE_TMP_DIR = "./.tmp"
$env:SLIM_ENDPOINT = "127.0.0.1:47357"
.\scripts\launch_slim.ps1
```

## Using 1Password as the secret backend

To store and retrieve all secrets via a 1Password vault instead of the OS
keychain, export `POLIS_SECRET_BACKEND` before running the scripts:

```bash
export POLIS_SECRET_BACKEND=onepassword
export POLIS_OP_VAULT=shadi          # optional, default: shadi
```

The `op` CLI (1Password CLI v2) must be installed and authenticated. For CI,
set `OP_SERVICE_ACCOUNT_TOKEN`. Then run the scripts as usual; the launchers
route secrets through 1Password automatically.

The PowerShell launchers support the same environment variables and also pre-read
1Password secrets before entering the sandbox so Windows Hello / app prompts do
not deadlock once the sandbox is active.
