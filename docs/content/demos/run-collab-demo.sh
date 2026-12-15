#!/usr/bin/env bash
# Round-robin Rust collaboration (see collab-rust.md).
#
# Coding-agent CLIs (claude-code, copilot, codex, cursor-agent, goose) write a
# well-known Rust snippet. Each turn may add or change at most TWO lines of
# code — the orchestrator enforces the cap even if an agent dumps a whole file.
# The agent also chooses the next peer (NEXT <id> / DONE). Avatar starts the
# first hop; the finishing listener dispatches that A2A handoff itself.
# Override the set with COLLAB_AGENTS=goose,claude-code (comma-separated).
# Goose uses the operator's existing Goose config; this script does not set a
# model or provider. --net-allow includes cisco.com:443 and *.cisco.com:443. Extra
# HOST:PORT entries: COLLAB_NET_ALLOW=host1:443,host2:443.
#
# Problems (set PROBLEM=lru|fifo|both, default lru):
#   lru   — Lru<K, V> cache (many stubs; typically ~20 two-line hops)
#   fifo  — Fifo<T> queue
#
# Run from the repo root:  bash docs/content/demos/run-collab-demo.sh
# Same fifo/lru outcome over official A2A unicast (no SLIM node):
#   TRANSPORT=grpc PROBLEM=fifo bash docs/content/demos/run-collab-demo.sh
#   TRANSPORT=jsonrpc PROBLEM=fifo bash docs/content/demos/run-collab-demo.sh
# Against a remote SLIM node that takes a bearer token (no local node):
#   SLIM_ENDPOINT=node.example.com:443 SLIM_AUTH_TOKEN_FILE=~/.slimctl/token \
#     bash docs/content/demos/run-collab-demo.sh
set -uo pipefail
cd "$(dirname "$0")/../../.."   # repo root

source docs/content/demos/demo-bin.sh
[ -n "$SHADICTL" ] && [ -x "$SHADICTL" ] || {
  echo "shadictl not found: install a release (github.com/agntcy/shadi) or set SHADICTL=/path/to/shadictl" >&2
  exit 1
}
BIN="$(cd "$(dirname "$SHADICTL")" && pwd)/$(basename "$SHADICTL")"
APPLY=docs/content/demos/collab-apply.py
[ -f "$APPLY" ] || { echo "missing $APPLY"; exit 1; }

TRANSPORT="${TRANSPORT:-slim}"
unicast_transport() {
  case "$TRANSPORT" in
    grpc|jsonrpc|http+json) return 0 ;;
    *) return 1 ;;
  esac
}
if [ -z "${AGENTBRIDGE_TMP_DIR:-}" ]; then
  AGENTBRIDGE_TMP_DIR_RAW="$(mktemp -d /tmp/agentbridge-collab-demo.XXXXXX)"
  export AGENTBRIDGE_TMP_DIR="$(cd "$AGENTBRIDGE_TMP_DIR_RAW" && pwd -P)"
else
  mkdir -p "$AGENTBRIDGE_TMP_DIR"
  export AGENTBRIDGE_TMP_DIR="$(cd "$AGENTBRIDGE_TMP_DIR" && pwd -P)"
fi
export SLIM_ENDPOINT="${SLIM_ENDPOINT:-127.0.0.1:47591}"
A2A_BASE_PORT="${A2A_BASE_PORT:-50151}"
remote_slim() {
  ! unicast_transport || return 1
  case "${SLIM_ENDPOINT%:*}" in
    127.0.0.1|localhost|"[::1]") return 1 ;;
    *) return 0 ;;
  esac
}
# demo-env.sh points the client at the local node's certificates.
USER_TLS_CERT="${SLIM_TLS_CERT:-}"
USER_TLS_KEY="${SLIM_TLS_KEY:-}"
# shellcheck source=/dev/null
source docs/content/demos/demo-env.sh
HUMAN_DIR=""
NODE_PID=""
REGISTER_PIDS=()
# Stop the listeners before removing the key they sign with; runs on Ctrl-C
# and SIGTERM too.
cleanup() {
  local p
  for p in "${REGISTER_PIDS[@]:-}"; do
    [ -n "$p" ] || continue
    kill -INT "$p" 2>/dev/null
    wait "$p" 2>/dev/null
  done
  REGISTER_PIDS=()
  if [ -n "$NODE_PID" ]; then
    kill "$NODE_PID" 2>/dev/null
    wait "$NODE_PID" 2>/dev/null
    NODE_PID=""
  fi
  [ -z "$HUMAN_DIR" ] || rm -rf "$HUMAN_DIR"
}
trap cleanup EXIT
if unicast_transport; then
  # clap register --slim-endpoint reads SLIM_ENDPOINT. Unicast-only must not dual-listen.
  unset SLIM_ENDPOINT
  # The unicast listeners admit only this run's human (demo_human,
  # demo-bin.sh). `delegate` signs avatar's binding with its key, and the
  # listeners sign theirs for the HANDOFF they forward to the peer named in
  # NEXT, so their sandbox can read the key's directory too: fine for a
  # throwaway key only.
  demo_human || { rm -rf "${HUMAN_DIR:-}"; exit 1; }
  export AGENTBRIDGE_HUMAN_KEY="$HUMAN_KEY"
elif remote_slim; then
  export SLIM_TLS_CERT="$USER_TLS_CERT" SLIM_TLS_KEY="$USER_TLS_KEY"
  if [ -z "${SLIM_AUTH_TOKEN_FILE:-}" ] && [ -z "$SLIM_TLS_CERT" ]; then
    echo "remote SLIM node $SLIM_ENDPOINT: set SLIM_AUTH_TOKEN_FILE (or SLIM_TLS_CERT/SLIM_TLS_KEY)"
    exit 1
  fi
else
  bash tools/generate_slim_mtls_certs.sh "$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls" >/dev/null 2>&1 \
    || { echo "mTLS generation failed"; exit 1; }
fi

LOG="$AGENTBRIDGE_TMP_DIR/logs"; mkdir -p "$LOG"
WS="$AGENTBRIDGE_TMP_DIR/workspace"; mkdir -p "$WS"
if [ -n "${COLLAB_AGENTS:-}" ]; then
  IFS=',' read -r -a AGENTS <<<"$COLLAB_AGENTS"
else
  AGENTS=(claude-code copilot codex cursor-agent goose)
fi
PROBLEM="${PROBLEM:-lru}"
MAX_CYCLES="${MAX_CYCLES:-8}"

step() { echo "[$(date +%H:%M:%S)] $*"; }
strip() { sed 's/\x1b\[[0-9;]*m//g'; }

step "logs: $LOG"
step "watch live:  bash docs/content/demos/watch-collab-demo.sh"
step "transport: $TRANSPORT"

if remote_slim; then
  step "remote SLIM node: $SLIM_ENDPOINT"
elif ! unicast_transport; then
  step "starting SLIM node..."
  "$AB" slim start-node >"$LOG/node.log" 2>&1 &
  NODE_PID=$!
  sleep 2
fi

step "registering ${#AGENTS[@]} agentbridge adapters..."
# Copilot/Codex inherit TMPDIR; pin it to the writable demo tree.
export TMPDIR="$AGENTBRIDGE_TMP_DIR"
# HOME stays read-only. These CLI state dirs need write for token refresh
# and app-server sockets (cursor chats, Codex ~/.codex, Claude keychain).
CURSOR_HOME="$HOME/.cursor"
CODEX_HOME_DIR="$HOME/.codex"
CLAUDE_HOME="$HOME/.claude"
GOOSE_CONFIG="$HOME/.config/goose"
GOOSE_SHARE="$HOME/.local/share/goose"
GOOSE_STATE="$HOME/.local/state/goose"
KEYCHAINS="$HOME/Library/Keychains"
mkdir -p "$CURSOR_HOME/projects" "$CURSOR_HOME/chats" "$CODEX_HOME_DIR" "$CLAUDE_HOME" \
  "$GOOSE_CONFIG" "$GOOSE_SHARE" "$GOOSE_STATE"
export AGENTBRIDGE_A2A_FORWARD=1
export AGENTBRIDGE_A2A_PEERS="${AGENTS[*]}"
AGENTBRIDGE_A2A_PEERS="${AGENTBRIDGE_A2A_PEERS// /,}"

# SLIM or per-agent gRPC listen ports, plus cisco.com (and subdomains) on 443.
# Without --watch-policy the kernel enforces ports, so 443 opens to any host.
# COLLAB_NET_ALLOW adds more HOST:PORT entries.
NET_ALLOW_FLAGS=(
  --net-allow cisco.com:443
  --net-allow "*.cisco.com:443"
)
A2A_LISTEN_ADDRS=()
if unicast_transport; then
  i=0
  for _a in "${AGENTS[@]}"; do
    A2A_LISTEN_ADDRS+=("127.0.0.1:$((A2A_BASE_PORT + i))")
    i=$((i + 1))
  done
  for listen in "${A2A_LISTEN_ADDRS[@]}"; do
    NET_ALLOW_FLAGS+=(--net-allow "$listen")
  done
else
  NET_ALLOW_FLAGS+=(--net-allow "$SLIM_ENDPOINT")
fi
if [ -n "${COLLAB_NET_ALLOW:-}" ]; then
  IFS=',' read -r -a EXTRA_NET <<<"$COLLAB_NET_ALLOW"
  for dest in "${EXTRA_NET[@]}"; do
    dest="${dest#"${dest%%[![:space:]]*}"}"
    dest="${dest%"${dest##*[![:space:]]}"}"
    [ -n "$dest" ] || continue
    NET_ALLOW_FLAGS+=(--net-allow "$dest")
  done
fi

EXTRA_READ=()
if [ -n "$HUMAN_DIR" ]; then
  EXTRA_READ+=(--read "$HUMAN_DIR")
fi
if [ -n "${AGENTBRIDGE_PROFILES_DIR:-}" ]; then
  EXTRA_READ+=(--read "$AGENTBRIDGE_PROFILES_DIR" --read "$PWD")
fi
if [ -n "${SLIM_AUTH_TOKEN_FILE:-}" ]; then
  EXTRA_READ+=(--read "$(dirname "$SLIM_AUTH_TOKEN_FILE")")
fi

i=0
for a in "${AGENTS[@]}"; do
  register_args=(register --tool "$a" --command "$WS")
  if unicast_transport; then
    register_args+=(--a2a-listen "${A2A_LISTEN_ADDRS[$i]}" --a2a-binding "$TRANSPORT")
  else
    register_args+=(--slim-endpoint "$SLIM_ENDPOINT")
  fi
  register_env=(
    POLIS_AGENT_ID="$a"
    TMPDIR="$AGENTBRIDGE_TMP_DIR"
    AGENTBRIDGE_A2A_FORWARD=1
    AGENTBRIDGE_A2A_PEERS="$AGENTBRIDGE_A2A_PEERS"
    PYTHONDONTWRITEBYTECODE=1
  )
  if [ -n "${AGENTBRIDGE_PROFILES_DIR:-}" ]; then
    register_env+=(AGENTBRIDGE_PROFILES_DIR="$AGENTBRIDGE_PROFILES_DIR")
  fi
  if [ -n "$HUMAN_DIR" ]; then
    register_env+=(AGENTBRIDGE_HUMAN_KEY="$HUMAN_KEY")
  fi
  env "${register_env[@]}" \
    "$BIN" --net-block "${NET_ALLOW_FLAGS[@]}" \
    --read "$AGENTBRIDGE_TMP_DIR" --write "$AGENTBRIDGE_TMP_DIR" \
    --read "$HOME" \
    --write "$CURSOR_HOME" --write "$CODEX_HOME_DIR" --write "$CLAUDE_HOME" \
    --write "$GOOSE_CONFIG" --write "$GOOSE_SHARE" --write "$GOOSE_STATE" \
    --write "$KEYCHAINS" --read /opt/homebrew --read /usr \
    --read "$(dirname "$AB")" --read "$(dirname "$BIN")" "${EXTRA_READ[@]}" -- \
    "$AB" "${register_args[@]}" \
    >"$LOG/$a-agent.log" 2>&1 &
  REGISTER_PIDS+=($!)
  i=$((i + 1))
done
# Leases appear after each listener binds; a fixed 3s sleep often lists none.
LEASE_MARK="slim://"
case "$TRANSPORT" in
  grpc) LEASE_MARK="grpc://" ;;
  jsonrpc) LEASE_MARK="jsonrpc://" ;;
  http+json) LEASE_MARK="http+json://" ;;
esac
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
  env POLIS_AGENT_ID=avatar "$AB" list --local >"$LOG/list-local.log" 2>&1 || true
  n=$(grep -c "$LEASE_MARK" "$LOG/list-local.log" 2>/dev/null || true)
  [ "${n:-0}" -ge "${#AGENTS[@]}" ] && break
  sleep 1
done
step "local listeners:"
strip <"$LOG/list-local.log" | sed 's/^/  /'

write_lru_scaffold() {
  local dir="$1"
  local src_root="docs/content/demos/scaffolds/collab_lru"
  mkdir -p "$dir/src"
  cp "$src_root/Cargo.toml" "$dir/Cargo.toml"
  cp "$src_root/src/lib.rs" "$dir/src/lib.rs"
}

write_fifo_scaffold() {
  local dir="$1"
  mkdir -p "$dir/src"
  cat >"$dir/Cargo.toml" <<'EOF'
[package]
name = "collab_fifo"
version = "0.1.0"
edition = "2021"
EOF
  cat >"$dir/src/lib.rs" <<'EOF'
/// First-in, first-out queue.
pub struct Fifo<T> {
    items: Vec<T>,
}

impl<T> Fifo<T> {
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn push(&mut self, _item: T) {}

    pub fn pop(&mut self) -> Option<T> {
        None
    }

    pub fn len(&self) -> usize {
        0
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_new() {
        let mut q: Fifo<i32> = Fifo::new();
        assert!(q.is_empty());
        assert_eq!(q.len(), 0);
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn push_pop_order() {
        let mut q = Fifo::new();
        q.push(1);
        q.push(2);
        q.push(3);
        assert_eq!(q.len(), 3);
        assert_eq!(q.pop(), Some(1));
        assert_eq!(q.pop(), Some(2));
        assert_eq!(q.pop(), Some(3));
        assert!(q.is_empty());
    }
}
EOF
}

extract_response() {
  strip | sed -n '/^Response from/,$p' | tail -n +2
}

numbered_src() {
  nl -ba -w2 -s'| ' "$1"
}

run_tests() {
  local dir="$1"
  ( cd "$dir" && cargo test --offline -- --nocapture ) >"$2" 2>&1
}

fallback_next() {
  local current="$1"
  local i
  for i in "${!AGENTS[@]}"; do
    if [ "${AGENTS[$i]}" = "$current" ]; then
      echo "${AGENTS[$(( (i + 1) % ${#AGENTS[@]} ))]}"
      return
    fi
  done
  echo "${AGENTS[0]}"
}

valid_peer() {
  local name="$1"
  local a
  for a in "${AGENTS[@]}"; do
    [ "$a" = "$name" ] && return 0
  done
  return 1
}

build_prompt() {
  local goal="$1" src="$2" testlog="$3" agent="$4" hop="$5" last_share="${6:-}"
  local peers="${AGENTS[*]}"
  peers="${peers// /, }"
  cat <<EOF
You are ${agent} on hop ${hop} of a token-passing collaboration.
Peers: ${peers}.
You are both an A2A server (this prompt arrived over A2A) and an A2A client
(after your edit, this listener sends NEXT to the peer you name).

GOAL: ${goal}

HARD RULE: you may output AT MOST TWO lines of Rust. A third line of code is discarded.
Only REPLACE a stub method body (None, 0, false, empty Vec, empty put, or empty push).
Never REPLACE a pub fn / pub struct signature, a doc comment, or any test.
Never emit a second copy of an existing function.
Do not finish get or put in one hop if more than two lines are needed.
Do not rewrite the file. Do not explain. No markdown fences.

Reply with EXACTLY one of these shapes, then one routing line:

REPLACE <1-based-line-number>
<one line of rust>
<optional second line of rust>
NEXT <peer-id>

INSERT <1-based-line-number>
<one line of rust>
<optional second line of rust>
NEXT <peer-id>

APPEND
<one line of rust>
<optional second line of rust>
NEXT <peer-id>

NEXT must be one of ${peers} and must not be you.
Pick the peer best placed to finish the remaining stubs or failing tests.
If you believe cargo test will pass after your edit, write DONE instead of NEXT.
NEXT and DONE are routing, not Rust — they are not applied to the file.

Current src/lib.rs:
$(numbered_src "$src")

Last cargo test:
$(tail -n 40 "$testlog")
EOF
  if [ -n "$last_share" ] && [ -f "$last_share" ]; then
    printf '\nLast peer shared (their A2A turn):\n'
    cat "$last_share"
  fi
}

run_problem() {
  local name="$1" goal="$2"
  local dir="$WS/$name"
  local src="$dir/src/lib.rs"
  local testlog="$LOG/$name-test.log"
  local transcript="$LOG/$name-turns.log"
  : >"$transcript"

  step "problem $name — scaffolding at $dir"
  mkdir -p "$dir"
  case "$name" in
    lru) write_lru_scaffold "$dir" ;;
    fifo) write_fifo_scaffold "$dir" ;;
    *) echo "unknown problem $name"; return 1 ;;
  esac

  run_tests "$dir" "$testlog" || true
  if grep -q "test result: ok" "$testlog"; then
    step "problem $name already passes (unexpected); skipping"
    return 0
  fi

  local max_hops=$((MAX_CYCLES * ${#AGENTS[@]}))
  local hop=0
  local agent="${AGENTS[0]}"
  local last_share=""
  while [ "$hop" -lt "$max_hops" ]; do
    hop=$((hop + 1))
    local turn_id="$name-h${hop}-${agent}"
    local prompt_file="$LOG/${turn_id}.prompt"
    local raw_file="$LOG/${turn_id}.raw"
    local apply_note="$LOG/${turn_id}.apply"
    local before="$LOG/${turn_id}.before.rs"
    cp "$src" "$before"
    build_prompt "$goal" "$src" "$testlog" "$agent" "$hop" "$last_share" >"$prompt_file"

    step "problem $name — hop $hop / $max_hops → $agent (max 2 lines; agent picks next)"
    local delegated=0
    env POLIS_AGENT_ID=avatar "$AB" delegate "$(cat "$prompt_file")" \
      --to "$agent" --agent-id avatar ${SLIM_ENDPOINT:+--endpoint "$SLIM_ENDPOINT"} \
      >"$raw_file" 2>&1 || delegated=$?
    extract_response <"$raw_file" >"$LOG/${turn_id}.reply"

    # A harness that fails fails its task: delegate exits non-zero and says why.
    if [ "$delegated" -ne 0 ]; then
      echo "--- $turn_id ---" >>"$transcript"
      echo "DELEGATE FAILED" >>"$transcript"
      strip <"$raw_file" >>"$transcript"
      echo >>"$transcript"
      step "  $agent: delegate failed (see $raw_file)"
      agent="$(fallback_next "$agent")"
      continue
    fi

    python3 "$APPLY" "$src" <"$LOG/${turn_id}.reply" >"$src.next" 2>"$apply_note" || {
      echo "apply failed" >"$apply_note"
      cp "$src" "$src.next"
    }
    mv "$src.next" "$src"
    echo "--- $turn_id ---" >>"$transcript"
    echo "apply: $(cat "$apply_note")" >>"$transcript"
    if ! cmp -s "$before" "$src"; then
      echo "diff:" >>"$transcript"
      diff -u "$before" "$src" | sed 's/^/  /' >>"$transcript" || true
    else
      echo "file unchanged" >>"$transcript"
    fi

    local chosen
    chosen="$(python3 "$APPLY" --next <"$LOG/${turn_id}.reply" || true)"
    local next=""
    local route="fallback"
    if [ "$chosen" = "DONE" ]; then
      route="DONE"
    elif valid_peer "$chosen" && [ "$chosen" != "$agent" ]; then
      next="$chosen"
      route="chose"
    fi
    if [ -z "$next" ]; then
      next="$(fallback_next "$agent")"
      [ "$route" = "DONE" ] || route="fallback"
    fi
    if [ "$route" = "chose" ]; then
      echo "next: $next (chose; reply=$chosen; listener shared turn over A2A)" >>"$transcript"
    else
      echo "next: $next ($route${chosen:+; reply=$chosen}; no A2A share)" >>"$transcript"
    fi
    last_share="$LOG/${turn_id}.reply"
    echo >>"$transcript"
    step "  $agent: $(cat "$apply_note"); next $next ($route)"

    run_tests "$dir" "$testlog" || true
    if grep -q "test result: ok" "$testlog"; then
      step "problem $name SOLVED after hop $hop ($agent)"
      echo "SOLVED $name after $turn_id" >>"$transcript"
      return 0
    fi

    # NEXT was already A2A-dispatched by the finishing listener (see
    # AGENTBRIDGE_A2A_FORWARD). Avatar only follows that choice for the
    # next coding delegate after apply/test.
    agent="$next"
  done
  step "problem $name — not solved after $max_hops hops"
  echo "UNSOLVED $name after $max_hops hops" >>"$transcript"
  return 1
}

GOALS_LRU="Implement Lru<K, V> so every unit test passes. items[0] is LRU; the last element is MRU. Scan the Vec only — no HashMap, BTreeMap, HashSet, BTreeSet, VecDeque, or LinkedList. get and put need more than two lines; leave remaining stubs for the next peer."
GOALS_FIFO="Implement Fifo<T> (new/push/pop/len/is_empty) as a real FIFO so every unit test passes."

STATUS=0
case "$PROBLEM" in
  lru) run_problem lru "$GOALS_LRU" || STATUS=1 ;;
  fifo) run_problem fifo "$GOALS_FIFO" || STATUS=1 ;;
  both)
    run_problem lru "$GOALS_LRU" || STATUS=1
    run_problem fifo "$GOALS_FIFO" || STATUS=1
    ;;
  *) echo "PROBLEM must be lru, fifo, or both"; STATUS=2 ;;
esac

cleanup

echo
echo "================ local listeners ================"
strip <"$LOG/list-local.log"
for name in lru fifo; do
  [ -f "$LOG/$name-turns.log" ] || continue
  echo
  echo "================ $name turns ================"
  cat "$LOG/$name-turns.log"
  echo
  echo "================ $name src/lib.rs (final) ================"
  [ -f "$WS/$name/src/lib.rs" ] && cat "$WS/$name/src/lib.rs"
  echo
  echo "================ $name cargo test (last) ================"
  if [ -f "$LOG/$name-test.log" ]; then
    strip <"$LOG/$name-test.log" | tail -n 20
  fi
done
echo
echo "logs: $LOG"
exit "$STATUS"
