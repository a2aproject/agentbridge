#!/usr/bin/env bash
# ./register-dealer.sh
# Starts the dealer: a Claude that knows the card and answers the players'
# questions over A2A on SLIM, under the sandbox. Extra arguments go to
# `agentbridge register` (for example --verbose).
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh

if [[ -z "${ANTHROPIC_API_KEY:-}" && -z "${CLAUDE_CODE_OAUTH_TOKEN:-}" && -z "${ANTHROPIC_AUTH_TOKEN:-}" ]]; then
  echo "Set ANTHROPIC_API_KEY, CLAUDE_CODE_OAUTH_TOKEN or ANTHROPIC_AUTH_TOKEN first." >&2
  exit 1
fi
[[ -d .run/dealer ]] || { echo "Run ./new-game.sh first." >&2; exit 1; }
export AGENTBRIDGE_PROFILES_DIR="${AGENTBRIDGE_PROFILES_DIR:-$CARDS_EXAMPLE/profiles}"
export CLAUDE_CONFIG_DIR="$CARDS_EXAMPLE/.run/dealer/claude-config"
mkdir -p "$CLAUDE_CONFIG_DIR" "$SHADI_TMP_DIR/agentbridge-local"

export SHADI_AGENT_ID=dealer
cd .run/dealer
exec "$SHADICTL" \
  --allow . --allow "$SHADI_TMP_DIR/agentbridge-local" \
  --read "$SHADI_TMP_DIR" --read "$AGENTBRIDGE_PROFILES_DIR" --read "$CARDS_EXAMPLE/bin" \
  --allow /tmp --allow /private/tmp \
  --net-block --net-allow api.anthropic.com:443 --net-allow "$SLIM_ENDPOINT" -- \
  "$AGENTBRIDGE" register --tool dealer --command "$PWD" \
  --slim-endpoint "$SLIM_ENDPOINT" "$@"
