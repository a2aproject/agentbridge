# Shared environment for the Agent Directory discovery demo
# (docs/content/demos/dir-group-discovery.md). Source this in EVERY terminal:
#   source docs/content/demos/demo-env-dir.sh
#
# Unlike demo-env.sh (docs/content/demos/did-agent-group.md), this file
# deliberately does NOT set SLIM_MEMBER_DIDS for the moderator — the whole
# point of this demo is that `agentbridge slim group --members` resolves the
# group's trust set from runtime discovery instead of a hand-written
# allow-list. Each *member* terminal still needs the moderator's own DID in
# its own SLIM_MEMBER_DIDS to admit the moderator's invite — export it
# per-terminal as shown in the demo.
#
# All DIDs below are HKDF-derived from POLIS_HUMAN_SEED (salt
# "shadi-agent-derive") with the agent names avatar / copilot / codex /
# claude-code, so they are deterministic for this seed. Re-derive with
# `agentbridge slim whoami` per agent if you change the seed.

export POLIS_AUTH=did                         # select DID-JWT admission
export POLIS_HUMAN_SEED="agentbridge-dir-demo-human-root-secret"

export AGENTBRIDGE_TMP_DIR="${AGENTBRIDGE_TMP_DIR:-/tmp/agentbridge-dir-demo}"
mkdir -p "$AGENTBRIDGE_TMP_DIR"
# Resolve to the real path (macOS /tmp is a symlink to /private/tmp) so it
# matches exactly what shadictl's sandbox --read/--write policy resolves to —
# Seatbelt's subpath rules don't match a path accessed through the /tmp
# symlink if the rule was generated for the canonicalized /private/tmp form.
export AGENTBRIDGE_TMP_DIR="$(cd "$AGENTBRIDGE_TMP_DIR" && pwd -P)"
# Listeners record themselves here for `agentbridge list --local`. Agent
# terminals grant only this directory to the sandbox (--allow), so create it
# up front: inside the sandbox its parent is read-only.
mkdir -p "$AGENTBRIDGE_TMP_DIR/agentbridge-local"
export SLIM_ENDPOINT="${SLIM_ENDPOINT:-127.0.0.1:47660}"

# One transport cert is fine for the demo — identity is the DID, not the TLS CN.
export SLIM_TLS_CERT="$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/client-avatar.crt"
export SLIM_TLS_KEY="$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls/client-avatar.key"

# The local `dirctl daemon` instance every dirctl/agentbridge/shadictl call
# in this demo talks to (see the Prerequisites section for how to start it).
export DEMO_DIR_SERVER=127.0.0.1:8888

# Where announced agents write their descriptor for the daemon's runtime
# discovery. Agent terminals grant it to the sandbox (--write): shadictl
# refuses a path that doesn't exist, which a fresh install may not have yet.
# Private, as the daemon reads it.
(umask 077 && mkdir -p "$HOME/.agntcy/dir-runtime/workloads.d")

unset SLIM_MEMBER_DIDS
