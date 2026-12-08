#!/usr/bin/env bash
# Copyright AGNTCY Contributors (https://github.com/agntcy)
# SPDX-License-Identifier: Apache-2.0
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
: "${AGENTBRIDGE_TMP_DIR:="${SHADI_TMP_DIR:-${ROOT_DIR}/.tmp}"}"
: "${SLIM_ENDPOINT:="127.0.0.1:47357"}"
export AGENTBRIDGE_TMP_DIR SLIM_ENDPOINT

cd "${ROOT_DIR}"
exec cargo run -p agntcy-agentbridge-cli -- slim start-node
