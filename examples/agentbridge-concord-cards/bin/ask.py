#!/usr/bin/env python3
"""One player's whole game. Run it as `ask.py <agent id>` from the player's
working directory (.run/<id>), under the player's sandbox.

1. The player's Claude writes a yes/no question, the player sends it to the
   dealer over A2A on SLIM (`agentbridge delegate`), and writes down the answer.
   Three times, each question knowing the earlier answers. What the player
   learned goes to knowledge.md, which its CONCORD node reads in the final run.
2. The player tells the dealer it is done (`DONE <id>`). The dealer answers
   `LAST` to the player that completes the set and `WAIT` to the others. The
   others ask `STATUS` until the dealer says `ALL`: nobody starts the CONCORD
   run before the last answer is in.
3. Everyone then waits a few seconds (PAUSE, 5 by default), so that a viewer
   can show the answers and the nodes can connect. The last player opens the
   CONCORD run, as a participant. The others join it as members. Either way the
   node runs here, in this sandbox, and writes report.json.
4. The player tells the dealer which card the team settled on and asks whether it
   won, and prints the reply.

Every message between agents travels over A2A on SLIM: the questions, `DONE`,
the CONCORD run and the final check.
"""
import json
import os
import re
import subprocess
import sys
import time

from cards import card_in

agent = sys.argv[1]
questions = int(os.environ.get("QUESTIONS", "3"))
agentbridge = os.environ.get("AGENTBRIDGE", "agentbridge")
# The dealer is addressed by the local alias that `register --tool dealer` leaves.
dealer = os.environ.get("DEALER", "dealer")
# The wrapper that runs Claude Code (it logs what it was given and answered).
claude = os.environ.get("CLAUDE", "claude-logged")
endpoint = os.environ.get("SLIM_ENDPOINT", "127.0.0.1:47561")
HEAD_START = 2.0  # seconds the members get to connect before the last player opens the run
with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "frame.json")) as f:
    frame = json.load(f)
# Claude only has to write a sentence: no tool is needed.
no_tools = "Bash,Read,Write,Edit,Glob,Grep,WebFetch,WebSearch,Task,NotebookEdit"


def log_message(sender, to, kind, text, channel="a2a"):
    """Append one message between agents to messages.jsonl, for the live viewer.

    `to` is an agent id or "group" (the SLIM group the CONCORD run uses)."""
    with open("messages.jsonl", "a") as out:
        out.write(json.dumps({"at": time.time(), "from": sender, "to": to, "kind": kind,
                              "channel": channel, "text": text}) + "\n")


def say(message):
    print(f"[{agent}] {message}", flush=True)


def ask_claude(prompt):
    done = subprocess.run(
        [claude, "--print", "--output-format", "json",
         "--disallowedTools", no_tools, "--", prompt],
        capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=300,
    )
    if done.returncode != 0:
        raise SystemExit(f"claude failed: {done.stderr.strip() or done.stdout.strip()}")
    return json.loads(done.stdout)["result"].strip()


def dealer_text(output):
    """What the dealer said: the lines after `Response from 'dealer' (...ms):`
    that `delegate` prints, without its own header."""
    lines = output.strip().splitlines()
    for i, line in enumerate(lines):
        if line.startswith("Response from"):
            return "\n".join(lines[i + 1:]).strip()
    return output.strip()


def send_to_dealer(text, kind, patience=300):
    """The dealer's reply to `text`, retrying while the dealer is not up yet.
    `kind` names the message in messages.jsonl: question, done or claim. A
    status poll is not logged: it would only fill the log."""
    logged = kind != "status"
    if logged:
        log_message(agent, dealer, kind, text)
    deadline = time.time() + patience
    while True:
        done = subprocess.run(
            [agentbridge, "delegate", "--to", dealer, "--agent-id", agent, text],
            capture_output=True, text=True, stdin=subprocess.DEVNULL,
        )
        reply = dealer_text(done.stdout) if done.returncode == 0 else ""
        if reply:
            if logged:
                log_message(dealer, agent, {"question": "answer", "done": "role", "claim": "verdict"}[kind], reply)
            return reply
        problem = (done.stderr.strip().splitlines() or ["no output"])[-1][:160]
        if time.time() > deadline:
            raise SystemExit(f"the dealer did not answer: {problem}")
        say(f"waiting for the dealer... ({problem})")
        time.sleep(5)


def one_line(text):
    for line in text.splitlines():
        line = line.strip().strip('"').strip()
        if line:
            return line[:240]
    return ""


def short_answer(reply):
    found = re.search(r"\b(yes|no|can't say|cannot say)\b", reply, re.IGNORECASE)
    return found.group(1).capitalize() if found else reply[:80]


def write_knowledge(history):
    lines = ["# What the dealer told you", ""]
    lines += [f"{i}. {q}  ->  {a}" for i, (q, a) in enumerate(history, 1)]
    lines += ["", "This is all you know about the card."]
    with open("knowledge.md", "w") as out:
        out.write("\n".join(lines) + "\n")


history = []
for number in range(1, questions + 1):
    asked = "\n".join(f"{i}. {q} -> {a}" for i, (q, a) in enumerate(history, 1)) or "(none yet)"
    question = one_line(ask_claude(
        "You play a guessing game as part of a team. The dealer holds one card of a "
        "standard 52-card deck (no jokers) and answers only yes or no. You and your "
        f"teammates each ask {questions} questions, separately: you will not see their "
        "answers, so make yours count. Later the team must agree on the card by "
        "comparing what each of you learned.\n\n"
        f"Your questions so far:\n{asked}\n\n"
        f"Ask question {number} of {questions}: one yes/no question about the card, in "
        "your own style. Reply with the question only, nothing else."
    ))
    if not question:
        raise SystemExit("claude wrote no question")
    say(f"question {number}: {question}")
    answer = short_answer(send_to_dealer(question, "question"))
    say(f"  dealer: {answer}")
    history.append((question, answer))
    write_knowledge(history)
    with open("transcript.jsonl", "a") as out:
        out.write(json.dumps({"agent": agent, "n": number, "question": question,
                              "answer": answer, "at": time.time()}) + "\n")

say("done asking; telling the dealer")
role = send_to_dealer(f"DONE {agent}", "done").split()[0].strip(".:!").upper()
if role not in ("LAST", "WAIT"):
    raise SystemExit(f"the dealer did not understand DONE: {role}")
pause = float(os.environ.get("PAUSE", "5"))
if role == "WAIT":
    say("waiting for the other players to finish asking")
    give_up = time.time() + 300
    while not send_to_dealer("STATUS", "status").upper().startswith("ALL"):
        if time.time() > give_up:
            say("the others did not finish in time: going on without them")
            break
        time.sleep(1)
say(f"every player has asked: the CONCORD run starts in {pause:g} s")
time.sleep(pause)
if role == "LAST":
    # The others start their nodes now, too: give them a moment to connect, so
    # that the run opens on a group that is already there.
    time.sleep(HEAD_START)


def run_concord(initiator):
    """Open the run (the last player) or join it (the others), and wait for its
    end. The node's own output is passed on with the player's name in front."""
    players = frame["players"]
    here = os.getcwd()
    if initiator:
        say("every player has asked: opening the CONCORD run")
        log_message(agent, "group", "init", "opens the CONCORD run", channel="group")
        command = [
            agentbridge, "coordinate", "--protocol", "concord", "--as", agent,
            "--tool", agent, "--command", here, "--slim-endpoint", endpoint,
            "--participants", ",".join(players), "--reject", frame["reject"],
            "--ideal", frame["ideal"], "--schema", json.dumps(frame["schema"]),
            "--threshold", frame["threshold"], "--goal", frame["goal"],
            "--report", "report.json",
        ]
    else:
        say("another player opens the run: joining it")
        log_message(agent, "group", "join", "joins the CONCORD group", channel="group")
        command = [
            agentbridge, "register", "--protocol", "concord", "--tool", agent,
            "--command", here, "--slim-endpoint", endpoint,
            "--peer-agent-ids", ",".join(p for p in players if p != agent),
            "--report", "report.json",
        ]
    node = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True)
    for line in node.stdout:
        print(f"[{agent}] {line.rstrip()}", flush=True)
    return node.wait()


status = run_concord(role == "LAST")
if not os.path.exists("report.json"):
    say(f"the run left no report (exit {status})")
    sys.exit(1)
report = json.load(open("report.json"))
winner = report.get("winner") or {}
candidate = winner.get("candidate")
if not isinstance(candidate, str):
    candidate = json.dumps(candidate)
agreed = report.get("outcome") == "SUCCESS"
# BEST_EFFORT: the repair budget ran out before everyone was satisfied, and the run
# settled for the best candidate it found. The team still names that card.
card = card_in(candidate) if report.get("outcome") in ("SUCCESS", "BEST_EFFORT") else None
with open("outcome.json", "w") as out:
    json.dump({"card": card, "outcome": report.get("outcome")}, out)
if not card:
    say(f"the team did not settle on a card ({report.get('outcome')})")
    sys.exit(0)

if agreed:
    claim = f"Our team agreed that the card is the {card}."
else:
    claim = f"Our team did not fully agree and settled for the {card} as its best candidate."
reply = send_to_dealer(f"{claim} Did we win?", "claim")
say(f"final check: {reply}")
with open("result.txt", "w") as out:
    out.write(reply + "\n")
