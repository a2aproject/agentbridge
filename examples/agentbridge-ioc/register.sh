#!/usr/bin/env bash
# ./register.sh concord|accord <agent id>
#
# Starts one agent of the protocol, under the sandbox: a member of the CONCORD
# group, or an ACCORD specialist that serves the requests of an initiator.
# <agent id> is one of the members of env.sh. Extra arguments go to
# `agentbridge register` (for example --verbose).
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh
USAGE="usage: register.sh concord|accord $(IFS='|'; echo "${MEMBERS[*]}")"
PROTOCOL="${1:?$USAGE}"
ID="${2:?$USAGE}"

[[ " ${MEMBERS[*]} " == *" $ID "* ]] || { echo "$USAGE" >&2; exit 1; }
EXTRA=("${@:3}")
case "$PROTOCOL" in
  concord)
    SANDBOX_ARGS=()
    # The other members of the group, and the initiator.
    PEERS=""
    for member in "${MEMBERS[@]}" coordinator; do
      [[ "$member" == "$ID" ]] || PEERS="${PEERS:+$PEERS,}$member"
    done
    PROTOCOL_ARGS=(--peer-agent-ids "$PEERS")
    ;;
  accord)
    PROTOCOL_ARGS=()
    # The listener's lease, where the initiator looks it up. Every specialist
    # can write the others' too (see the README).
    SANDBOX_ARGS=(--allow "$AGENTBRIDGE_TMP_DIR/agentbridge-local")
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
# The sandbox runs the installed binary, not the symlink on the PATH
# (~/.local/bin/claude points into ~/.local/share/claude/versions).
IOC_CLAUDE="$(python3 -I -c 'import os, shutil; print(os.path.realpath(shutil.which("claude")))')"
export IOC_CLAUDE
export AGENTBRIDGE_PROFILES_DIR="$IOC_EXAMPLE/profiles"
# Each agent writes only its own Claude sessions and log.
export CLAUDE_CONFIG_DIR="$IOC_EXAMPLE/.run/claude-config/$ID"
CLAUDE_LOG="$IOC_EXAMPLE/.run/claude-$ID.log"
mkdir -p "$CLAUDE_CONFIG_DIR"
touch "$CLAUDE_LOG"

export POLIS_AGENT_ID="$ID"
cd "agents/$ID"
exec "$SHADICTL" \
  --allow . --allow "$CLAUDE_CONFIG_DIR" --allow "$CLAUDE_LOG" ${SANDBOX_ARGS[@]+"${SANDBOX_ARGS[@]}"} \
  --read "$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/ca.crt" \
  --read "$SLIM_TLS_CERT" --read "$SLIM_TLS_KEY" --read "$AGENTBRIDGE_PROFILES_DIR" --read "$IOC_EXAMPLE/bin" \
  --read "$(dirname "$IOC_CLAUDE")" --allow /tmp \
  --net-block --net-allow api.anthropic.com:443 --net-allow "$SLIM_ENDPOINT" -- \
  "$AGENTBRIDGE" register --protocol "$PROTOCOL" --tool "$ID" --command "$PWD" \
  --slim-endpoint "$SLIM_ENDPOINT" ${PROTOCOL_ARGS[@]+"${PROTOCOL_ARGS[@]}"} ${EXTRA[@]+"${EXTRA[@]}"}
