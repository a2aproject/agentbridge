#!/usr/bin/env bash
# Starts a game: deals a random card to the dealer and prepares each player's
# working directory under .run. Run it before the node and the agents, and again
# (stopping them first) for the next game.
#
#   CARD="queen of hearts" ./new-game.sh      # deal a card of your choice
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh

rm -rf "${CARDS_EXAMPLE:?}/.run"
mkdir -p .run/dealer

CARD="${CARD:-$(python3 -c '
import random
rng = random.SystemRandom()
print(rng.choice(["ace"] + [str(n) for n in range(2, 11)] + ["jack", "queen", "king"]),
      "of", rng.choice(["hearts", "diamonds", "clubs", "spades"]))
')}"

# The secret lives only in the dealer's directory, which no player may read.
python3 - "$CARD" <<'PY'
import json, sys
card = sys.argv[1]
rank, _, suit = card.partition(" of ")
value = {"ace": 1, "jack": 11, "queen": 12, "king": 13}.get(rank) or int(rank)
facts = [
    f"- rank: {rank}",
    f"- value: {value} (ace = 1, jack = 11, queen = 12, king = 13)",
    f"- suit: {suit}",
    f"- colour: {'red' if suit in ('hearts', 'diamonds') else 'black'}",
    f"- face card (jack, queen or king): {'yes' if rank in ('jack', 'queen', 'king') else 'no'}",
    f"- value is odd: {'yes' if value % 2 else 'no'}; even: {'no' if value % 2 else 'yes'}",
    f"- value is prime: {'yes' if value in (2, 3, 5, 7, 11, 13) else 'no'}",
    f"- value is higher than 7: {'yes' if value > 7 else 'no'}; lower than 7: {'yes' if value < 7 else 'no'}",
]
template = open("agents/dealer/CLAUDE.md").read()
text = template.replace("{{SECRET_CARD}}", card).replace("{{FACTS}}", "\n".join(facts))
open(".run/dealer/CLAUDE.md", "w").write(text)
json.dump({"card": card}, open(".run/dealer/secret.json", "w"))
PY
chmod 700 .run/dealer

# The dealer tells the player that completes the set to open the CONCORD run.
PLAYERS=(ace king queen)
printf '%s\n' "${PLAYERS[@]}" > .run/dealer/players
for player in "${PLAYERS[@]}"; do
  mkdir -p ".run/$player"
  cp "agents/$player/CLAUDE.md" ".run/$player/CLAUDE.md"
done
echo "A card has been dealt. Next: ./setup.sh once, then ./start-node.sh in a terminal of its own."
[[ "${REVEAL:-}" == 1 ]] && echo "(the card is the $CARD)"
exit 0
