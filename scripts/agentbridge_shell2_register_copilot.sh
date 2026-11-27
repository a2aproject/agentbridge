#!/usr/bin/env bash
# Shell 2 — Register Copilot as a SLIM A2A service (DID admission).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=agentbridge_env.sh
source "${SCRIPT_DIR}/agentbridge_env.sh"

ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
LOG_FILE="${LOG_DIR}/copilot.log"
: > "${LOG_FILE}"

if ! command -v agentbridge &>/dev/null; then
  echo "ERROR: 'agentbridge' not found. Run: cargo build -p agntcy-agentbridge-cli"
  exit 1
fi
if ! command -v copilot &>/dev/null; then
  echo "ERROR: 'copilot' CLI not found in PATH."
  exit 1
fi

echo "Registering Copilot on ${SLIM_ENDPOINT} as agntcy/agentbridge/copilot-a2a ..."
echo "Log: ${LOG_FILE}"

cd "${ROOT_DIR}"
export AGENTBRIDGE_AGENT_ID=copilot
exec agentbridge register \
  --tool copilot \
  --slim-endpoint "${SLIM_ENDPOINT}" \
  2>&1 | tee "${LOG_FILE}"
