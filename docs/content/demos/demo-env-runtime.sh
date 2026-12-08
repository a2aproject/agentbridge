# Shared environment for the runtime discovery demo
# (docs/content/demos/dir-runtime-discovery.md). Source this in EVERY terminal.
export POLIS_AUTH=did                         # select DID-JWT admission
export POLIS_HUMAN_SEED="agentbridge-runtime-demo-human-root-secret"
# The only DID the demo agents accept tasks from over SLIM: the "avatar" agent
# derived from the seed above (what `agentbridge delegate` signs as). Re-derive
# with `agentbridge slim whoami` if you change the seed.
export SLIM_MEMBER_DIDS="did:key:z6Mkf19ViBaFJEbgVNY9oWqED71Wnr4kYLQiwvYbtEnEGHJC"

# The demo's human: an SSH Ed25519 key made for this demo only, kept outside
# what the agent terminals grant to the sandbox, so no harness can read it.
# `delegate --human-key` signs a binding with it for every task, and the
# listeners admit only agents bound to it (AGENTBRIDGE_MEMBER_HUMAN_DIDS): a listener
# refuses to start with no human DID to admit and no --admission-policy.
export DEMO_HUMAN_KEY="${DEMO_HUMAN_KEY:-$HOME/.config/agentbridge-demo/human_ed25519}"
if [ ! -f "$DEMO_HUMAN_KEY" ]; then
  (umask 077 && mkdir -p "$(dirname "$DEMO_HUMAN_KEY")" \
    && ssh-keygen -q -t ed25519 -N '' -C agentbridge-demo-human -f "$DEMO_HUMAN_KEY")
fi

# The demo's working state: each run's harness configuration
# (agentbridge-record/), the registry of local listeners (agentbridge-local/)
# and the harnesses' work directory (work/). Agent terminals grant it to the
# sandbox with --allow "$AGENTBRIDGE_TMP_DIR".
# Set when a step below fails; the last line then makes `source` fail, so
# `source … && exec fish` doesn't open a shell set up only partly.
demo_env_failed=
AGENTBRIDGE_TMP_DIR="${AGENTBRIDGE_TMP_DIR:-/tmp/agentbridge-runtime-demo}"
# The real path: the sandbox's rules don't match paths through the /tmp symlink.
if mkdir -p "$AGENTBRIDGE_TMP_DIR/work" && demo_state_dir="$(cd "$AGENTBRIDGE_TMP_DIR" && pwd -P)"; then
  export AGENTBRIDGE_TMP_DIR="$demo_state_dir"
else
  echo "demo-env-runtime.sh: cannot use AGENTBRIDGE_TMP_DIR=$AGENTBRIDGE_TMP_DIR as a directory" >&2
  demo_env_failed=1
fi
unset demo_state_dir

# dirctl 1.9.0 or later, for you and for agentbridge inside the sandbox. The
# real path, as for AGENTBRIDGE_TMP_DIR: a Homebrew dirctl is a symlink.
DIRCTL="${DIRCTL:-$(command -v dirctl || true)}"
if [ -f "$DIRCTL" ] && [ -x "$DIRCTL" ]; then
  DIRCTL="$(realpath "$DIRCTL" 2>/dev/null || printf '%s' "$DIRCTL")"
  export DIRCTL
  export AGENTBRIDGE_DIRCTL_BINARY="$DIRCTL"
else
  unset DIRCTL AGENTBRIDGE_DIRCTL_BINARY
  echo "demo-env-runtime.sh: install dirctl 1.9.0+ (or set DIRCTL to one), then source this again" >&2
  demo_env_failed=1
fi
export DIRECTORY_CLIENT_SERVER_ADDRESS=localhost:8888

# What the agent terminals grant to the sandbox (--read ~/.dir
# --read ~/.config/dirctl, --write .../workloads.d): shadictl refuses a path
# that doesn't exist, which a fresh install may not have yet. Private, as
# they hold dirctl's state and tokens.
(umask 077 && mkdir -p "$HOME/.dir" "$HOME/.config/dirctl" "$HOME/.agntcy/dir-runtime/workloads.d")

# The stand-in harness and its profile
export PATH="$PWD/examples/agentbridge-container:$PATH"
export AGENTBRIDGE_PROFILES_DIR="$PWD/examples/agentbridge-container/profiles"

# The demo human's DID, from its key, with the agentbridge on PATH (or
# AGENTBRIDGE). A certificate in AGENTBRIDGE_HUMAN_BINDING would win over the
# key, and SLIM_HUMAN_DID would answer for a build without the key, so both are
# cleared for this lookup.
unset AGENTBRIDGE_MEMBER_HUMAN_DIDS
demo_agentbridge="${AGENTBRIDGE:-$(command -v agentbridge || true)}"
if [ -z "$demo_agentbridge" ] || [ ! -x "$demo_agentbridge" ]; then
  echo "demo-env-runtime.sh: install agentbridge (docs/content/install.md) or set AGENTBRIDGE to one, then source this again" >&2
  demo_env_failed=1
# whoami's own status is checked before its output is parsed.
elif ! demo_identity="$(AGENTBRIDGE_HUMAN_BINDING='' SLIM_HUMAN_DID='' AGENTBRIDGE_HUMAN_KEY="$DEMO_HUMAN_KEY" \
    "$demo_agentbridge" slim whoami)"; then
  echo "demo-env-runtime.sh: could not read the human DID of $DEMO_HUMAN_KEY (see the error above)" >&2
  demo_env_failed=1
else
  AGENTBRIDGE_MEMBER_HUMAN_DIDS="$(printf '%s\n' "$demo_identity" | awk '$1 == "human:" && $2 ~ /^did:key:/ {print $2}')"
  case "$AGENTBRIDGE_MEMBER_HUMAN_DIDS" in
    did:key:*) export AGENTBRIDGE_MEMBER_HUMAN_DIDS ;;
    *) unset AGENTBRIDGE_MEMBER_HUMAN_DIDS
       echo "demo-env-runtime.sh: whoami printed no human DID for $DEMO_HUMAN_KEY" >&2
       demo_env_failed=1 ;;
  esac
fi
unset demo_identity demo_agentbridge

# The status of `source`: non-zero when a step above failed.
[ -z "$demo_env_failed" ]
