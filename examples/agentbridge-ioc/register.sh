#!/usr/bin/env bash
# ./register.sh concord|accord|both <agent id>
#
# Starts one agent of the protocol, under the sandbox: a member of the CONCORD
# group, an ACCORD specialist that serves the requests of an initiator, or both
# in one process (ACCORD first, then CONCORD; it ends when the CONCORD run
# does). <agent id> is microservices, monolith or pragmatist. Extra arguments
# go to `agentbridge register` (for example --verbose).
set -euo pipefail
USAGE="usage: register.sh concord|accord|both microservices|monolith|pragmatist"
PROTOCOL="${1:?$USAGE}"
ID="${2:?$USAGE}"
cd "$(dirname "$0")"
source ./env.sh

[[ -d "agents/$ID" ]] || { echo "$USAGE" >&2; exit 1; }
EXTRA=("${@:3}")
case "$PROTOCOL" in
  concord|both)
    # The other members of the group, and the initiator.
    PEERS=""
    for member in microservices monolith pragmatist coordinator; do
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
mkdir -p .run
export AGENTBRIDGE_PROFILES_DIR="$IOC_EXAMPLE/profiles"
# Each agent keeps its Claude sessions in its own configuration directory.
export CLAUDE_CONFIG_DIR="$IOC_EXAMPLE/.run/claude-config/$ID"
mkdir -p "$CLAUDE_CONFIG_DIR"
# An ACCORD specialist writes a lease here, which the initiator finds it by.
mkdir -p "$AGENTBRIDGE_TMP_DIR/agentbridge-local"

export POLIS_AGENT_ID="$ID"
cd "agents/$ID"
exec "$SHADICTL" \
  --allow . --allow "$IOC_EXAMPLE/.run" --allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local" \
  --read "$IOC_EXAMPLE/.tmp" --read "$AGENTBRIDGE_PROFILES_DIR" --read "$IOC_EXAMPLE/bin" \
  --allow /tmp --allow /private/tmp \
  --net-block --net-allow api.anthropic.com:443 --net-allow "$SLIM_ENDPOINT" -- \
  "$AGENTBRIDGE" register --protocol "$PROTOCOL" --name "$ID" --tool "$ID" --command "$PWD" \
  --slim-endpoint "$SLIM_ENDPOINT" ${PROTOCOL_ARGS[@]+"${PROTOCOL_ARGS[@]}"} ${EXTRA[@]+"${EXTRA[@]}"}
