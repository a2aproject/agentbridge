# Resolves the released binaries the demos run (docs/content/install.md).
# Override with AGENTBRIDGE=/path/to/agentbridge and SHADICTL=/path/to/shadictl.
AB="${AGENTBRIDGE:-$(command -v agentbridge || true)}"
SHADICTL="${SHADICTL:-$(command -v shadictl || true)}"
[ -n "$AB" ] && [ -x "$AB" ] || {
  echo "agentbridge not found: install a release (docs/content/install.md) or set AGENTBRIDGE=/path/to/agentbridge" >&2
  exit 1
}
AB="$(cd "$(dirname "$AB")" && pwd)/$(basename "$AB")"

# demo_human: make this run's human, a throwaway SSH Ed25519 key in its own
# directory (HUMAN_DIR, HUMAN_KEY), and export its did:key as
# AGENTBRIDGE_MEMBER_HUMAN_DIDS. A unicast listener (--a2a-listen) runs a task
# only from an agent a listed human has bound, and refuses to start with no
# human to admit; `delegate` and a listener's own sends sign that binding with
# AGENTBRIDGE_HUMAN_KEY. It unsets AGENTBRIDGE_HUMAN_BINDING and SLIM_HUMAN_DID
# for the rest of the run: an inherited certificate would otherwise bind a
# sender to a human this run doesn't admit. Remove HUMAN_DIR when the run
# ends; set a trap right after calling it. A throwaway key
# may sit where a harness can read it; a real one belongs off the agents' host
# (docs/content/security.md).
demo_human() {
  command -v ssh-keygen >/dev/null || { echo "ssh-keygen is required" >&2; return 1; }
  HUMAN_DIR="$(mktemp -d /tmp/agentbridge-demo-human.XXXXXX)" || return 1
  HUMAN_DIR="$(cd "$HUMAN_DIR" && pwd -P)"
  HUMAN_KEY="$HUMAN_DIR/human_ed25519"
  ssh-keygen -q -t ed25519 -N '' -C agentbridge-demo -f "$HUMAN_KEY" || return 1
  unset AGENTBRIDGE_HUMAN_BINDING SLIM_HUMAN_DID
  AGENTBRIDGE_MEMBER_HUMAN_DIDS="$(AGENTBRIDGE_HUMAN_KEY="$HUMAN_KEY" "$AB" slim whoami | awk '/human:/ {print $2}')"
  case "$AGENTBRIDGE_MEMBER_HUMAN_DIDS" in
    did:key:*) export AGENTBRIDGE_MEMBER_HUMAN_DIDS ;;
    *) echo "could not read the demo human's DID with '$AB slim whoami'" >&2; return 1 ;;
  esac
}
