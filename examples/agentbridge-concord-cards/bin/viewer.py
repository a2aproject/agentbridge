#!/usr/bin/env python3
"""A live view of the card game, for an audience.

    viewer.py [--run DIR] [--port 8765]

Serves one page (viewer/index.html) and one JSON document, /api/state, built
from what the game leaves in the .run folder: each player's questions and the
dealer's answers, who opened the CONCORD run, the proposals and ratings the
players' Claudes wrote, and the final report. Nothing else is served, so the
dealer's folder stays unreachable, and the dealer's card is left out of the state
until the run has a result.

Read only: it never writes to .run, and it works while a game is running.
"""
import argparse
import json
import os
import re
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from cards import card_in  # noqa: E402

PAGE = os.path.join(HERE, "..", "viewer", "index.html")
ROLES = {"ace": "the suit specialist", "king": "the rank specialist", "queen": "the cross-checker"}
QUESTIONS = 3


def read_json(path):
    try:
        with open(path) as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def read_lines(path):
    try:
        with open(path) as f:
            return [line for line in f.read().splitlines() if line.strip()]
    except OSError:
        return []


def clock(text):
    """Seconds since midnight of 'HH:MM:SS'."""
    h, m, s = (int(part) for part in text.split(":"))
    return h * 3600 + m * 60 + s


def json_objects(text):
    """Every JSON object found in `text`, in order (Claude may write words around it)."""
    decoder, found, i = json.JSONDecoder(), [], 0
    while True:
        i = text.find("{", i)
        if i < 0:
            return found
        try:
            obj, end = decoder.raw_decode(text, i)
        except ValueError:
            i += 1
            continue
        if isinstance(obj, dict):
            found.append(obj)
        i = end


CALL = re.compile(r"===== (\d\d:\d\d:\d\d) (\S+) took ([\d.]+)s exit (-?\d+)\n"
                  r"flags:.*?\n--- prompt \(\d+ bytes\)\n(.*?)\n--- stdout\n(.*?)\n--- stderr",
                  re.DOTALL)


def claude_calls(path):
    """What a player's Claude was asked and answered, from the player's claude.log."""
    try:
        with open(path) as f:
            log = f.read()
    except OSError:
        return []
    calls = []
    for when, agent, took, code, prompt, out in CALL.findall(log):
        try:
            text = json.loads(out).get("result", "")
        except ValueError:
            text = out
        calls.append({"t": when, "agent": agent, "took": float(took), "exit": int(code),
                      "prompt": prompt, "result": text})
    return calls


def negotiation(players_calls):
    """The CONCORD exchange, as a list of events, from the players' Claude calls.

    A proposal is an answer holding a candidate; ratings are an answer holding
    scores. The first proposal of each player is its seed, the later ones are
    repairs, numbered in order (r1, r2, ...) as CONCORD ids them.

    Only what was sent counts. A reply CONCORD refuses (a missing field, say) is
    followed by a call whose prompt starts with "refused": nothing was sent, and
    the retry that follows is the message. A call that failed sent nothing either.
    """
    raw = []
    for agent, calls in players_calls.items():
        for order, call in enumerate(calls):
            retried = order + 1 < len(calls) and calls[order + 1]["prompt"].lstrip().lower().startswith("refused")
            if call["exit"] != 0 or retried:
                continue
            for obj in json_objects(call["result"]):
                if isinstance(obj.get("scores"), list):
                    raw.append((clock(call["t"]), agent, order, "ratings", obj))
                elif isinstance(obj.get("candidate"), str):
                    raw.append((clock(call["t"]), agent, order, "proposal", obj))
                else:
                    continue
                break
    raw.sort(key=lambda e: (e[0], e[2]))
    events, repair = [], 0
    for when, agent, _, kind, obj in raw:
        t = f"{when // 3600:02d}:{when % 3600 // 60:02d}:{when % 60:02d}"
        if kind == "ratings":
            scores = [{"id": s.get("id"), "raw": s["raw"], "reasoning": s.get("reasoning", "")}
                      for s in obj["scores"] if isinstance(s, dict) and isinstance(s.get("raw"), (int, float))]
            if scores:
                events.append({"t": t, "agent": agent, "type": "ratings", "scores": scores})
            continue
        if "raw_ideal" in obj or "raw_reject" in obj:
            ident, flavour = f"seed-{agent}", "seed"
        else:
            repair += 1
            ident, flavour = f"r{repair}-{agent}", "repair"
        events.append({"t": t, "agent": agent, "type": "proposal", "id": ident, "flavour": flavour,
                       "card": card_in(obj["candidate"]), "text": obj["candidate"],
                       "rationale": obj.get("rationale", ""), "self": obj.get("raw")})
    return events


def day_seconds(epoch):
    """Seconds since local midnight, with the fraction, to line up with claude.log's clock."""
    lt = time.localtime(epoch)
    return lt.tm_hour * 3600 + lt.tm_min * 60 + lt.tm_sec + (epoch % 1)


def stamp(seconds):
    whole = int(seconds)
    return f"{whole // 3600:02d}:{whole % 3600 // 60:02d}:{whole % 60:02d}"


def messages_between_agents(run_dir, players, events, state_players):
    """Every message between agents, oldest first.

    The A2A messages over SLIM point-to-point (questions, answers, DONE, the
    dealer's LAST or WAIT, the final check) are logged by each player in
    messages.jsonl. The CONCORD messages travel on the SLIM group; they are read
    from the players' Claude calls (`events`). For a game that left no
    messages.jsonl, the questions and answers are rebuilt from the transcripts.
    """
    found, logged = [], False
    for player in players:
        for line in read_lines(os.path.join(run_dir, player, "messages.jsonl")):
            try:
                m = json.loads(line)
            except ValueError:
                continue
            logged = True
            found.append({"ts": day_seconds(m["at"]), "from": m["from"], "to": m["to"],
                          "kind": m["kind"], "channel": m.get("channel", "a2a"), "text": m["text"]})
    if not logged:
        for player in state_players:
            for a in player["asked"]:
                at = a.get("at") or 0
                found.append({"ts": day_seconds(at) - 0.5, "from": player["id"], "to": "dealer",
                              "kind": "question", "channel": "a2a", "text": a["question"]})
                found.append({"ts": day_seconds(at), "from": "dealer", "to": player["id"],
                              "kind": "answer", "channel": "a2a", "text": a["answer"]})
    cards = {e["id"]: e["card"] for e in events if e["type"] == "proposal"}
    for e in events:
        if e["type"] == "proposal":
            text = f"proposes {e['card'] or 'a card'}" + ("" if e["flavour"] == "seed" else " (repair)")
        else:
            text = "rates " + ", ".join(f"{cards.get(sc['id']) or sc['id']}: {sc['raw']}" for sc in e["scores"])
        found.append({"ts": clock(e["t"]) + 0.5, "from": e["agent"], "to": "group",
                      "kind": e["type"], "channel": "group", "text": text})
    found.sort(key=lambda m: m["ts"])
    for m in found:
        m["t"] = stamp(m["ts"])
    return found[-300:]


def build_state(run_dir):
    frame = read_json(os.path.join(HERE, "frame.json")) or {"players": ["ace", "king", "queen"]}
    players = frame["players"]
    secret_path = os.path.join(run_dir, "dealer", "secret.json")
    if not os.path.isdir(os.path.join(run_dir, "dealer")):
        return {"phase": "waiting", "players": []}

    signals = read_json(os.path.join(run_dir, "dealer", "signals.json")) or {}
    done, initiator = signals.get("done", []), signals.get("last")
    state_players, calls = [], {}
    for player in players:
        folder = os.path.join(run_dir, player)
        asked = [json.loads(line) for line in read_lines(os.path.join(folder, "transcript.jsonl"))]
        calls[player] = claude_calls(os.path.join(folder, "claude.log"))
        final = read_lines(os.path.join(folder, "result.txt"))
        state_players.append({
            "id": player, "role": ROLES.get(player, ""), "total": QUESTIONS,
            "asked": [{"n": a["n"], "question": a["question"], "answer": a["answer"], "at": a.get("at")}
                      for a in asked],
            "done": player in done, "opens": player == initiator,
            "final": final[0] if final else None,
        })

    report = None
    for player in players:
        report = read_json(os.path.join(run_dir, player, "report.json"))
        if report:
            break

    events = negotiation(calls)
    cards = sorted({e["card"] for e in events if e["type"] == "proposal" and e["card"]})
    if report:
        phase = "reveal"
    elif len(done) == len(players):
        phase = "agreeing"
    elif any(p["asked"] for p in state_players):
        phase = "asking"
    else:
        phase = "dealt"

    messages = messages_between_agents(run_dir, players, events, state_players)
    state = {"phase": phase, "players": state_players, "initiator": initiator,
             "events": events, "cards": cards, "result": None, "messages": messages,
             "dealer": {"answered": sum(len(p["asked"]) for p in state_players),
                        "expected": QUESTIONS * len(players), "done": done, "last": initiator,
                        "card": None},
             "game": os.path.getmtime(secret_path) if os.path.exists(secret_path) else 0}
    if report:
        winner = report.get("winner") or {}
        text = winner.get("candidate")
        text = text if isinstance(text, str) else json.dumps(text)
        outcome = report.get("outcome")
        guess = card_in(text) if outcome in ("SUCCESS", "BEST_EFFORT") else None
        secret_doc = read_json(secret_path) or {}
        secret = card_in(secret_doc.get("card", ""))
        state["dealer"]["card"] = secret
        state["result"] = {
            "outcome": outcome, "agreed": outcome == "SUCCESS", "rounds": report.get("rounds"),
            "scores": {k: v / 1_000_000 for k, v in (report.get("scores") or {}).items()},
            "winner_id": winner.get("id"), "guess": guess, "text": text,
            # The dealer's card only leaves the server once the run has a result.
            "secret": secret, "won": guess is not None and guess == secret,
        }
    return state


def handler(run_dir):
    class Handler(BaseHTTPRequestHandler):
        def _send(self, code, body, kind):
            data = body if isinstance(body, bytes) else body.encode()
            self.send_response(code)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            path = self.path.split("?")[0]
            if path in ("/", "/index.html"):
                with open(PAGE, "rb") as f:
                    self._send(200, f.read(), "text/html; charset=utf-8")
            elif path == "/api/state":
                self._send(200, json.dumps(build_state(run_dir)), "application/json")
            else:
                self._send(404, "not found", "text/plain")

        def log_message(self, *args):
            pass

    return Handler


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[1])
    parser.add_argument("--run", default=os.path.join(HERE, "..", ".run"), help="the game's .run folder")
    parser.add_argument("--port", type=int, default=8765)
    args = parser.parse_args()
    server = ThreadingHTTPServer(("127.0.0.1", args.port), handler(os.path.abspath(args.run)))
    print(f"Viewer on http://127.0.0.1:{args.port}  (reading {os.path.abspath(args.run)}). Ctrl-C to stop.")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
