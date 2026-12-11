#!/usr/bin/env bash
# ./register.sh concord|accord|both <agent id>
#
# Starts one agent of the protocol, under the sandbox: a member of the CONCORD
# group, an ACCORD specialist that serves the requests of an initiator, or both
# in one process (ACCORD first, then CONCORD; it ends when the CONCORD run
# does). <agent id> is one of the members of env.sh. Extra arguments go to
# `agentbridge register` (for example --verbose).
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh
USAGE="usage: register.sh concord|accord|both $(IFS='|'; echo "${MEMBERS[*]}")"
PROTOCOL="${1:?$USAGE}"
ID="${2:?$USAGE}"

[[ " ${MEMBERS[*]} " == *" $ID "* ]] || { echo "$USAGE" >&2; exit 1; }
EXTRA=("${@:3}")
case "$PROTOCOL" in
  concord|both)
    # The other members of the group, and the initiator.
    PEERS=""
    for member in "${MEMBERS[@]}" coordinator; do
      [[ "$member" == "$ID" ]] || PEERS="${PEERS:+$PEERS,}$member"
    done
    PROTOCOL_ARGS=(--peer-agent-ids "$PEERS")
    ;;
  accord)
    PROTOCOL_ARGS=()
    ;;
  *)
    echo "$USAGE" >&2
    exit 1
    ;;
esac

if [[ -z "${ANTHROPIC_API_KEY:-}" && -z "${CLAUDE_CODE_OAUTH_TOKEN:-}" && -z "${ANTHROPIC_AUTH_TOKEN:-}" ]]; then
  echo "Set ANTHROPIC_API_KEY, CLAUDE_CODE_OAUTH_TOKEN or ANTHROPIC_AUTH_TOKEN first." >&2
  exit 1
fi
if [[ ! -x "$SHADICTL" ]]; then
  echo "shadictl not found: install it (see the README) or set SHADICTL." >&2
  exit 1
fi
if ! command -v claude >/dev/null 2>&1; then
  echo "claude not found on PATH: install Claude Code first." >&2
  exit 1
fi
mkdir -p .run
export AGENTBRIDGE_PROFILES_DIR="$IOC_EXAMPLE/profiles"
# Each agent keeps its Claude sessions in its own configuration directory.
export CLAUDE_CONFIG_DIR="$IOC_EXAMPLE/.run/claude-config/$ID"
mkdir -p "$CLAUDE_CONFIG_DIR"

export POLIS_AGENT_ID="$ID"
cd "agents/$ID"
exec "$SHADICTL" \
  --allow . --allow "$IOC_EXAMPLE/.run" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" \
  --read "$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/ca.crt" \
  --read "$SLIM_TLS_CERT" --read "$SLIM_TLS_KEY" --read "$AGENTBRIDGE_PROFILES_DIR" --read "$IOC_EXAMPLE/bin" \
  --allow /tmp --allow /private/tmp \
  --net-block --net-allow api.anthropic.com:443 --net-allow "$SLIM_ENDPOINT" -- \
  "$AGENTBRIDGE" register --protocol "$PROTOCOL" --tool "$ID" --command "$PWD" \
  --slim-endpoint "$SLIM_ENDPOINT" ${PROTOCOL_ARGS[@]+"${PROTOCOL_ARGS[@]}"} ${EXTRA[@]+"${EXTRA[@]}"}
