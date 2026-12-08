#!/usr/bin/env bash
# One-time setup: the mTLS certificates SLIM and the agents use.
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh

if [[ -f "$SLIM_TLS_CERT" && -f "$SLIM_TLS_KEY" ]]; then
  echo "Certificates are already in $AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls"
else
  bash "$IOC_ROOT/tools/generate_slim_mtls_certs.sh" "$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls"
fi
mkdir -p "$IOC_EXAMPLE/.run"
echo "Ready. Next: ./start-node.sh in a terminal of its own."
