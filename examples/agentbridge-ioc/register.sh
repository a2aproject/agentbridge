#!/usr/bin/env bash
# ./register.sh <agent id> <the other members, comma-separated>
#
# Starts one member of the group, under the sandbox. Extra arguments go to
# `agentbridge register` (for example --verbose).
set -euo pipefail
ID="${1:?usage: register.sh <agent id> <peer,peer,...>}"
PEERS="${2:?usage: register.sh <agent id> <peer,peer,...>}"
cd "$(dirname "$0")"
source ./env.sh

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
  --allow . --allow "$CLAUDE_CONFIG_DIR" --allow "$CLAUDE_LOG" \
  --read "$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/ca.crt" \
  --read "$SLIM_TLS_CERT" --read "$SLIM_TLS_KEY" --read "$AGENTBRIDGE_PROFILES_DIR" --read "$IOC_EXAMPLE/bin" \
  --read "$(dirname "$IOC_CLAUDE")" --allow /tmp \
  --net-block --net-allow api.anthropic.com:443 --net-allow "$SLIM_ENDPOINT" -- \
  "$AGENTBRIDGE" register --protocol concord --tool "$ID" --command "$PWD" \
  --slim-endpoint "$SLIM_ENDPOINT" --peer-agent-ids "$PEERS" "${@:3}"
