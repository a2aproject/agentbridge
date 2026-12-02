#!/usr/bin/env bash
# ./viewer.sh [--port 8765]
# A live view of the game for an audience: open http://127.0.0.1:8765 in a
# browser. Shows each player's questions and the dealer's answers, who opened the
# CONCORD run, the agents' proposals and ratings, and the reveal of the dealer's
# card. It only reads .run, and never shows the card before the run has a result.
# Needs no token and no sandbox; start it before or during a game.
set -euo pipefail
cd "$(dirname "$0")"
exec python3 bin/viewer.py --run .run "$@"
