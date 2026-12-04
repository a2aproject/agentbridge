#!/usr/bin/env bash
# Shared environment for all agentbridge demo scripts.
# Sourced by each shell script. Uses DID admission (same contract as
# docs/content/demos/demo-env.sh). Shared secrets are not accepted by
# register / delegate / coordinate.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export AGENTBRIDGE_TMP_DIR="${AGENTBRIDGE_TMP_DIR:-${ROOT_DIR}/.tmp}"
mkdir -p "${AGENTBRIDGE_TMP_DIR}"
export SLIM_ENDPOINT="${SLIM_ENDPOINT:-127.0.0.1:47357}"

# shellcheck source=../docs/content/demos/demo-env.sh
source "${ROOT_DIR}/docs/content/demos/demo-env.sh"

export LOG_DIR="${ROOT_DIR}/.tmp/agentbridge-logs"
mkdir -p "${LOG_DIR}"

# shadictl ships from agntcy/shadi, not this repository. Take it from the
# environment, else a local build, else PATH. agentbridge requires *a* sandbox
# that blocks network by default, not this one specifically — see
# agentbridge::confinement.
SHADICTL="${SHADICTL:-${ROOT_DIR}/target/debug/shadictl}"
if [[ ! -x "${SHADICTL}" ]] && command -v shadictl >/dev/null 2>&1; then
  SHADICTL="$(command -v shadictl)"
fi
