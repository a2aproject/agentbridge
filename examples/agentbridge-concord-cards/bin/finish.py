#!/usr/bin/env python3
"""Scores a finished game: compares the card the team settled on with the
dealer's. Run it outside the game, with access to the dealer's folder:

    finish.py <run directory>        (the .run folder)

Every player's node wrote its own report.json; they describe the same run, so
the first one found is used. Writes <run directory>/result.json and prints who won.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from cards import card_in  # noqa: E402

run_dir = sys.argv[1]
players = json.load(open(os.path.join(HERE, "frame.json")))["players"]
reports = {p: os.path.join(run_dir, p, "report.json")
           for p in players if os.path.exists(os.path.join(run_dir, p, "report.json"))}
if not reports:
    sys.exit("no player has written a report yet")
report = json.load(open(next(iter(reports.values()))))
secret = card_in(json.load(open(os.path.join(run_dir, "dealer", "secret.json")))["card"])

winner = report.get("winner") or {}
candidate = winner.get("candidate")
if not isinstance(candidate, str):
    candidate = json.dumps(candidate)
# BEST_EFFORT: the repair budget ran out before everyone was satisfied, and the run
# settled for the best candidate it found. The team still names that card.
agreed = report.get("outcome") == "SUCCESS"
guess = card_in(candidate) if report.get("outcome") in ("SUCCESS", "BEST_EFFORT") else None

result = {"guess": guess, "agreed": agreed, "secret": secret,
          "won": guess is not None and guess == secret,
          "outcome": report.get("outcome"), "reason": report.get("reason"),
          "rounds": report.get("rounds"), "candidate": candidate,
          "reports": sorted(reports)}
with open(os.path.join(run_dir, "result.json"), "w") as out:
    json.dump(result, out, indent=2)

if guess is None:
    print(f"The team did not agree on a card ({report.get('outcome')}). The dealer wins: it was the {secret}.")
else:
    how = "agreed on" if agreed else "did not fully agree, and settled for"
    if result["won"]:
        print(f"The team {how} the {guess}. It is the dealer's card: THE TEAM WINS!")
    else:
        print(f"The team {how} the {guess}, but the dealer holds the {secret}: THE DEALER WINS.")
