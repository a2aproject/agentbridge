# Shared environment for the runtime discovery demo
# (docs/content/demos/dir-runtime-discovery.md). Source this in EVERY terminal.
export SHADI_SLIM_AUTH=did                         # select DID-JWT admission
export SLIM_HUMAN_SEED="agentbridge-runtime-demo-human-root-secret"
# The only DID the demo agents accept tasks from over SLIM: the "avatar" agent
# derived from the seed above (what `agentbridge delegate` signs as). It isn't
# an allowlist for `--a2a-listen` listeners, which need --admission-policy or
# AGENTBRIDGE_MEMBER_HUMAN_DIDS to start. Re-derive with `agentbridge slim whoami` if
# you change the seed.
export SLIM_MEMBER_DIDS="did:key:z6Mkf19ViBaFJEbgVNY9oWqED71Wnr4kYLQiwvYbtEnEGHJC"

# The demo's working state: each run's harness configuration
# (agentbridge-record/), the registry of local listeners (agentbridge-local/)
# and the harnesses' work directory (work/). Agent terminals grant it to the
# sandbox with --allow "$AGENTBRIDGE_TMP_DIR".
export AGENTBRIDGE_TMP_DIR="${AGENTBRIDGE_TMP_DIR:-/tmp/agentbridge-runtime-demo}"
mkdir -p "$AGENTBRIDGE_TMP_DIR/work"
# The real path: the sandbox's rules don't match paths through the /tmp symlink.
export AGENTBRIDGE_TMP_DIR="$(cd "$AGENTBRIDGE_TMP_DIR" && pwd -P)"

# dirctl with runtime discovery, for you and for agentbridge inside the sandbox
export DIRCTL="${DIRCTL:-$HOME/go/bin/dirctl-dev}"
export AGENTBRIDGE_DIRCTL_BINARY="$DIRCTL"
export DIRECTORY_CLIENT_SERVER_ADDRESS=localhost:8888

# What the agent terminals grant to the sandbox (--read ~/.dir
# --read ~/.config/dirctl, --write .../workloads.d): shadictl refuses a path
# that doesn't exist, which a fresh install may not have yet. Private, as
# they hold dirctl's state and tokens.
(umask 077 && mkdir -p "$HOME/.dir" "$HOME/.config/dirctl" "$HOME/.agntcy/dir-runtime/workloads.d")

# The stand-in harness and its profile
export PATH="$PWD/examples/agentbridge-container:$PATH"
export AGENTBRIDGE_PROFILES_DIR="$PWD/examples/agentbridge-container/profiles"
