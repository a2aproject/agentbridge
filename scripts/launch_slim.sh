#!/usr/bin/env bash
# Copyright AGNTCY Contributors (https://github.com/agntcy)
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
: "${AGENTBRIDGE_TMP_DIR:="${SHADI_TMP_DIR:-${ROOT_DIR}/.tmp}"}"
: "${SLIM_ENDPOINT:="127.0.0.1:47357"}"
export AGENTBRIDGE_TMP_DIR SLIM_ENDPOINT

cd "${ROOT_DIR}"

# The repo-local default differs from the binary's (~/.agntcy/agentbridge),
# so name the directory to generate into instead of a bare "not found".
CERT_DIR="${AGENTBRIDGE_TMP_DIR}/agentbridge-slim-mtls"
[[ "${CERT_DIR}" == /* ]] || CERT_DIR="${ROOT_DIR}/${CERT_DIR}"
if [[ -z "${SLIM_SERVER_TLS_CERT:-}" && ! -f "${CERT_DIR}/server.crt" ]]; then
  echo "ERROR: server cert not found at ${CERT_DIR}/server.crt" >&2
  echo "Run: bash tools/generate_slim_mtls_certs.sh \"${CERT_DIR}\"" >&2
  exit 1
fi

exec cargo run -p agntcy-agentbridge-cli -- slim start-node
