#!/usr/bin/env bash
# ./play.sh [<player> ...]      (default: ace king queen)
# Runs the whole game for each player, in parallel (see bin/ask.py): three
# questions to the dealer, written by that player's Claude; DONE; the CONCORD
# run, opened by the last player to finish and joined by the others; the final
# check with the dealer. Everything between agents is A2A on SLIM.
# PAUSE=<seconds> (default 5) is the pause between the last answer and the start
# of the CONCORD run, so that a viewer can show the answers first.
# Needs the token exported, like the dealer.
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh

PLAYERS=("$@")
[[ ${#PLAYERS[@]} -gt 0 ]] || PLAYERS=(ace king queen)

if [[ -z "${ANTHROPIC_API_KEY:-}" && -z "${CLAUDE_CODE_OAUTH_TOKEN:-}" && -z "${ANTHROPIC_AUTH_TOKEN:-}" ]]; then
  echo "Set ANTHROPIC_API_KEY, CLAUDE_CODE_OAUTH_TOKEN or ANTHROPIC_AUTH_TOKEN first." >&2
  exit 1
fi
export AGENTBRIDGE_PROFILES_DIR="${AGENTBRIDGE_PROFILES_DIR:-$CARDS_EXAMPLE/profiles}"

ask() {
  local id="$1"
  [[ -d ".run/$id" ]] || { echo "Run ./new-game.sh first." >&2; return 1; }
  # Its own sandbox, like its CONCORD member's: it reads the player's directory
  # and nothing of the dealer's.
  ( cd ".run/$id" && SHADI_AGENT_ID="$id" CLAUDE_CONFIG_DIR="$CARDS_EXAMPLE/.run/$id/claude-config" \
    exec "$SHADICTL" \
      --allow . \
      --read "$SHADI_TMP_DIR" --read "$AGENTBRIDGE_PROFILES_DIR" --read "$CARDS_EXAMPLE/bin" \
      --allow /tmp --allow /private/tmp \
      --net-block --net-allow api.anthropic.com:443 --net-allow "$SLIM_ENDPOINT" -- \
      python3 "$CARDS_EXAMPLE/bin/ask.py" "$id" )
}

pids=()
for id in "${PLAYERS[@]}"; do
  ask "$id" &
  pids+=("$!")
done
status=0
for pid in "${pids[@]}"; do wait "$pid" || status=1; done
exit "$status"
