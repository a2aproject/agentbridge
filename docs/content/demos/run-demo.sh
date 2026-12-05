#!/usr/bin/env bash
# One-command DID agent-group demo (see did-agent-group.md).
#
# Orchestrates the whole flow so you don't have to hand-coordinate terminals:
#   moderator (avatar) starts a node, creates a channel, and invites claude-code /
#   codex / copilot / cursor-agent (each a DID derived from one human key) — this
#   shows off the DID/moderator role UX. Then all five members run
#   `slim a2a-collaborate` — an A2A operation backed by SLIM's group channel — to
#   broadcast an intro and collect everyone else's (a roll-call full mesh). Finally,
#   claude-code/codex/copilot/cursor-agent register as `agentbridge` adapters
#   backed by the real installed CLI binaries (DID-signed A2A, local leases for
#   `list --local`). The moderator chains a real task across them: cursor-agent
#   is pinged, codex reports real disk usage, copilot ranks real processes by
#   CPU, and claude-code synthesizes both into an operational report.
#
# Run from the repo root:  bash docs/content/demos/run-demo.sh
set -uo pipefail
cd "$(dirname "$0")/../../.."   # repo root

# Part 3 needs a sandbox that blocks network by default: `agentbridge register
# --slim-endpoint` refuses to start without one. shadictl is what this
# demo uses; it lives in github.com/agntcy/shadi, so take it from PATH (or
# $SHADICTL) and skip Part 3 when it isn't installed.
source docs/content/demos/demo-bin.sh

# Fresh, isolated run dir + endpoint; clear any stale shells holding the port.
# Resolve to the real path (macOS /tmp is a symlink to /private/tmp) so it
# matches exactly what the sandbox's --read/--write policy resolves to —
# Seatbelt's subpath rules don't match a path accessed through the /tmp
# symlink if the rule was generated for the canonicalized /private/tmp form.
AGENTBRIDGE_TMP_DIR_RAW="$(mktemp -d /tmp/agentbridge-did-demo.XXXXXX)"
export AGENTBRIDGE_TMP_DIR="$(cd "$AGENTBRIDGE_TMP_DIR_RAW" && pwd -P)"
export SLIM_ENDPOINT="127.0.0.1:47590"
lsof -t -a -c agentbridge -iTCP:"${SLIM_ENDPOINT##*:}" -sTCP:LISTEN 2>/dev/null | xargs kill 2>/dev/null; sleep 1
# shellcheck source=/dev/null
source docs/content/demos/demo-env.sh
bash tools/generate_slim_mtls_certs.sh "$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls" >/dev/null 2>&1 \
  || { echo "mTLS generation failed"; exit 1; }

CH="agntcy/agentbridge/dev-room"
LOG="$AGENTBRIDGE_TMP_DIR/logs"; mkdir -p "$LOG"
ALL_AGENTS=(avatar claude-code codex copilot cursor-agent)

step() { echo "[$(date +%H:%M:%S)] $*"; }

step "logs: $LOG"
step "watch live progress in another terminal:  bash docs/content/demos/watch-demo.sh"

# One SLIM node spans both parts below; only killed at the very end.
step "starting SLIM node..."
"$AB" slim start-node >"$LOG/node.log" 2>&1 &
NODE_PID=$!
sleep 2

# --- Part 1: DID/moderator role UX (create/invite/join) -------------------

step "Part 1: agents joining, moderator creating channel + inviting..."

# Four coding-agent CLIs wait for the moderator's invitation. `slim join` blocks
# until invited, so these start first — the moderator invites as soon as the
# channel opens, and a member that isn't listening yet misses its invite.
JOIN_PIDS=()
for a in claude-code codex copilot cursor-agent; do
  env SHADI_AGENT_ID="$a" "$AB" slim join --channel "$CH" --timeout-seconds 60 \
    >"$LOG/$a.log" 2>&1 &
  JOIN_PIDS+=($!)
done
sleep 3                                        # let every join subscribe first

# Moderator (avatar): create the channel and invite all four by name. A peer that
# joined with `slim join` registers under its own name, which is what --invite
# takes; --members would address each at the listener its DID implies instead.
INVITES=()
for a in claude-code codex copilot cursor-agent; do
  INVITES+=(--invite "agntcy/agentbridge/$a")
done
env SHADI_AGENT_ID=avatar "$AB" slim group --channel "$CH" "${INVITES[@]}" \
  >"$LOG/avatar.log" 2>&1 &
GROUP_PID=$!

sleep 8                                        # let the invites and MLS joins land
kill -INT "$GROUP_PID" 2>/dev/null; wait "$GROUP_PID" 2>/dev/null
for p in "${JOIN_PIDS[@]}"; do kill -INT "$p" 2>/dev/null; wait "$p" 2>/dev/null; done
step "Part 1 done."

# --- Part 2: roll call over A2A's Collaborate op (SLIM group channel underneath) ---

step "Part 2: roll call — every member broadcasting via slim a2a-collaborate..."
sleep 1
COLLAB_PIDS=()
for a in "${ALL_AGENTS[@]}"; do
  others=""
  for p in "${ALL_AGENTS[@]}"; do
    [ "$p" != "$a" ] && others="${others:+$others,}$p"
  done
  env SHADI_AGENT_ID="$a" "$AB" slim a2a-collaborate --agent-id "$a" --peer-agent-ids "$others" \
    --message "Hi, I am $a — reporting in" --timeout-seconds 15 >"$LOG/$a-collaborate.log" 2>&1 &
  COLLAB_PIDS+=($!)
done
for p in "${COLLAB_PIDS[@]}"; do wait "$p"; done
step "Part 2 done."

# --- Part 3: chain a real task across the real coding-agent CLIs (agentbridge) ---
# claude-code, codex, copilot, and cursor-agent register as live A2A/SLIM
# adapters. The same DID identity from Part 1 carries over (SHADI_SLIM_AUTH=did).
# Outbound A2A text is DID-signed; unsigned inbound parks as AUTH_REQUIRED.
# `list --local` reads the leases those listeners write under $AGENTBRIDGE_TMP_DIR.
# codex checks real disk usage, copilot ranks real processes by CPU, and
# claude-code is given both real outputs and asked to synthesize a report — each
# step depends on the previous agent's real result, not a canned reply.
# Each wrapped CLI must be installed and signed in on this machine, and the
# sandbox must let it reach its own API. Defaults cover claude-code
# (api.anthropic.com) and codex (chatgpt.com); for another account type or CLI
# add hosts with DEMO_NET_ALLOW="host:443,host:443" and directories with
# DEMO_WRITE="/path,/path". A delegate that fails with no output usually means
# a missing grant. The script continues regardless.

RAN_PART3=0
if [ -z "$SHADICTL" ]; then
  step "Part 3 skipped: no shadictl on PATH. agentbridge register --slim-endpoint"
  step "  needs a sandbox that blocks network by default; install shadictl from"
  step "  github.com/agntcy/shadi, or point \$SHADICTL at it."
else
RAN_PART3=1
step "Part 3: registering claude-code/codex/copilot/cursor-agent as real agentbridge adapters..."
mkdir -p "$HOME/.cursor/projects" "$HOME/.cursor/chats" "$HOME/.codex" "$HOME/.claude" "$HOME/.copilot"
GRANTS=()
for h in api.anthropic.com:443 chatgpt.com:443 ${DEMO_NET_ALLOW//,/ }; do GRANTS+=(--net-allow "$h"); done
for d in ${DEMO_WRITE//,/ }; do GRANTS+=(--write "$d"); done
REGISTER_PIDS=()
for a in claude-code codex copilot cursor-agent; do
  # register --slim-endpoint refuses to start unless it's running under a
  # sandbox with network blocked by default — Seatbelt/Landlock/AppContainer
  # policies are inherited by child processes, so wrapping it in a sandbox is
  # enough to confine whatever CLI tool the adapter spawns to run a task.
  env SHADI_AGENT_ID="$a" TMPDIR="$AGENTBRIDGE_TMP_DIR" "$SHADICTL" --net-block --net-allow "$SLIM_ENDPOINT" \
    --write "$AGENTBRIDGE_TMP_DIR" \
    --read "$HOME" \
    --write "$HOME/.cursor" --write "$HOME/.codex" --write "$HOME/.claude" \
    --write "$HOME/.copilot" "${GRANTS[@]}" \
    --write "$HOME/Library/Keychains" --read /opt/homebrew -- \
    "$AB" register --tool "$a" --command "$(pwd)" --slim-endpoint "$SLIM_ENDPOINT" \
    >"$LOG/$a-agent.log" 2>&1 &
  REGISTER_PIDS+=($!)
done
# Leases appear after each listener binds; a fixed 3s sleep often lists none.
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
  env SHADI_AGENT_ID=avatar "$AB" list --local >"$LOG/list-local.log" 2>&1 || true
  n=$(grep -c 'slim://' "$LOG/list-local.log" 2>/dev/null || true)
  [ "${n:-0}" -ge 4 ] && break
  sleep 1
done

if [ "${n:-0}" -lt 4 ]; then
  FAILED=1
  step "Part 3 FAILED: ${n:-0} of 4 listeners came up. Last line of each agent log:"
  for a in claude-code codex copilot cursor-agent; do
    echo "  $a: $(sed 's/\x1b\[[0-9;]*m//g' "$LOG/$a-agent.log" | tail -n 1)"
  done
fi

step "Part 3: listing local listeners (agentbridge list --local)..."
env SHADI_AGENT_ID=avatar "$AB" list --local >"$LOG/list-local.log" 2>&1

step "Part 3: pinging cursor-agent (real CLI call)..."
env SHADI_AGENT_ID=avatar "$AB" delegate \
  "Reply with exactly the single word: PONG" \
  --to cursor-agent --agent-id avatar --endpoint "$SLIM_ENDPOINT" \
  >"$LOG/cursor-agent-delegate.log" 2>&1

step "Part 3: delegating a disk-usage check to codex (real CLI call, can take ~30s)..."
env SHADI_AGENT_ID=avatar "$AB" delegate \
  "Run a disk usage check on this machine (e.g. df -h) and report the real output. Return only the command output, no commentary." \
  --to codex --agent-id avatar --endpoint "$SLIM_ENDPOINT" >"$LOG/codex-delegate.log" 2>&1
DISK_REPORT=$(sed 's/\x1b\[[0-9;]*m//g' "$LOG/codex-delegate.log" | sed -n '/^Response from/,$p' | tail -n +2)

step "Part 3: delegating a top-CPU-processes check to copilot (real CLI call, can take ~30s)..."
env SHADI_AGENT_ID=avatar "$AB" delegate \
  "Rank the top 10 processes on this machine by CPU usage (e.g. ps aux sorted by %CPU) and report the real output. Return only the command output, no commentary." \
  --to copilot --agent-id avatar --endpoint "$SLIM_ENDPOINT" >"$LOG/copilot-delegate.log" 2>&1
CPU_REPORT=$(sed 's/\x1b\[[0-9;]*m//g' "$LOG/copilot-delegate.log" | sed -n '/^Response from/,$p' | tail -n +2)

step "Part 3: delegating report synthesis to claude-code (real CLI call, can take ~30s)..."
REPORT_PROMPT="You are given two real system-health snippets gathered by other agents on this machine. Write a short operational report (a few sentences plus key numbers) summarizing disk usage and CPU load, and flag anything that looks concerning.

=== Disk usage (from codex) ===
$DISK_REPORT

=== Top CPU processes (from copilot) ===
$CPU_REPORT"
env SHADI_AGENT_ID=avatar "$AB" delegate "$REPORT_PROMPT" --to claude-code \
  --agent-id avatar --endpoint "$SLIM_ENDPOINT" >"$LOG/claude-code-delegate.log" 2>&1
step "Part 3 done."

for p in "${REGISTER_PIDS[@]}"; do kill -INT "$p" 2>/dev/null; wait "$p" 2>/dev/null; done
fi

# Every process this script spawned is already tracked and reaped above (JOIN_PIDS,
# GROUP_PID, COLLAB_PIDS, REGISTER_PIDS, NODE_PID) — deliberately NOT using a blanket
# `pkill -f agentbridge` here, since that would also kill any
# other run-demo.sh instance running concurrently on this machine.
kill "$NODE_PID" 2>/dev/null
wait "$NODE_PID" 2>/dev/null

strip() { sed 's/\x1b\[[0-9;]*m//g'; }
echo
echo "================ MODERATOR (avatar) ================"
strip <"$LOG/avatar.log" | grep -iE "created channel|invited|role:|did:|human:"
strip <"$LOG/avatar-collaborate.log" | grep -iE "^broadcast|^  "
for a in claude-code codex copilot cursor-agent; do
  echo "================ $a ================"
  strip <"$LOG/$a.log" | grep -iE "joined|role:|did:|human:"
  strip <"$LOG/$a-collaborate.log" | grep -iE "^broadcast|^  "
done
if [ "$RAN_PART3" = 1 ]; then
echo
echo "================ agentbridge: local listeners ================"
strip <"$LOG/list-local.log"
echo
echo "================ agentbridge: chained real task delegation ================"
echo "-- cursor-agent: ping --"
strip <"$LOG/cursor-agent-delegate.log" | sed -n '/^Response from/,$p'
echo
echo "-- codex: disk usage --"
strip <"$LOG/codex-delegate.log" | sed -n '/^Response from/,$p'
echo
echo "-- copilot: top CPU processes --"
strip <"$LOG/copilot-delegate.log" | sed -n '/^Response from/,$p'
echo
echo "-- claude-code: synthesized report --"
strip <"$LOG/claude-code-delegate.log" | sed -n '/^Response from/,$p'
fi
echo
echo "logs: $LOG"
exit "${FAILED:-0}"
