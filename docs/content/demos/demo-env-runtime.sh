# Shared environment for the runtime discovery demo
# (docs/content/demos/dir-runtime-discovery.md). Source this in EVERY terminal.
export AGENTBRIDGE_SLIM_AUTH=did                         # select DID-JWT admission
export SLIM_HUMAN_SEED="agentbridge-runtime-demo-human-root-secret"
# The only DID the demo agents accept tasks from over SLIM: the "avatar" agent
# derived from the seed above (what `agentbridge delegate` signs as). It isn't
# an allowlist for `--a2a-listen` listeners, which accept any DID that proves
# itself unless AGENTBRIDGE_MEMBER_HUMAN_DIDS is set. Re-derive
# with `/slim whoami` if you change the seed.
export SLIM_MEMBER_DIDS="did:key:z6MkfiLKrAqoQmjGJ5zy1wwf41r4qWjwe2p5du3JYXyAxyfv"

# The demo's working state: each run's harness configuration
# (agentbridge-record/), the registry of local listeners (agentbridge-local/)
# and the harnesses' work directory (work/).
export AGENTBRIDGE_STATE_DIR="${AGENTBRIDGE_STATE_DIR:-/tmp/agentbridge-runtime-demo}"
mkdir -p "$AGENTBRIDGE_STATE_DIR/work"
# The real path (macOS /tmp is a symlink to /private/tmp).
export AGENTBRIDGE_STATE_DIR="$(cd "$AGENTBRIDGE_STATE_DIR" && pwd -P)"

# dirctl with runtime discovery, for you and for agentbridge
export DIRCTL="${DIRCTL:-$HOME/go/bin/dirctl-dev}"
export AGENTBRIDGE_DIRCTL_BINARY="$DIRCTL"
export DIRECTORY_CLIENT_SERVER_ADDRESS=localhost:8888

# dirctl's state directories, which a fresh install may not have yet. Private,
# as they hold dirctl's state and tokens.
(umask 077 && mkdir -p "$HOME/.dir" "$HOME/.config/dirctl" "$HOME/.agntcy/dir-runtime/workloads.d")

# The stand-in harness and its profile
export PATH="$PWD/target/debug:$PWD/examples/agentbridge-container:$PATH"
export AGENTBRIDGE_PROFILES_DIR="$PWD/examples/agentbridge-container/profiles"
