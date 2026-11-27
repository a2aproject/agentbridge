# Shared environment for the DID-admission demos (collab-rust.md, a2a-grpc.md).
# Source this in EVERY terminal:  source docs/content/demos/demo-env.sh
#
# Member DIDs below are HKDF-derived from SLIM_HUMAN_SEED (salt
# "agentbridge-agent-derive") with the agent names avatar / claude-code / codex /
# copilot / cursor-agent / goose, so they are deterministic for this seed.
# Change the seed and they all change — read the new DIDs from the did= field
# of `agentbridge list --local` once the listeners are registered.

export AGENTBRIDGE_SLIM_AUTH=did                         # select DID-JWT admission
export SLIM_HUMAN_SEED="agentbridge-demo-human-root-secret"
export SLIM_HUMAN_DID="did:key:z6Mktry9gNhkPPxD6LAcVsuBqAD6DwsLemR6z1tXTGnNJjPZ"

export AGENTBRIDGE_STATE_DIR="${AGENTBRIDGE_STATE_DIR:-/tmp/agentbridge-did-demo}"
mkdir -p "$AGENTBRIDGE_STATE_DIR"
# Resolve to the real path (macOS /tmp is a symlink to /private/tmp) so every
# terminal and every tool sees the same directory name.
export AGENTBRIDGE_STATE_DIR="$(cd "$AGENTBRIDGE_STATE_DIR" && pwd -P)"
# Listeners record themselves here for `agentbridge list --local`; create it
# up front.
mkdir -p "$AGENTBRIDGE_STATE_DIR/agentbridge-local"
export SLIM_ENDPOINT="${SLIM_ENDPOINT:-127.0.0.1:47560}"

# One transport cert is fine for the demo — identity is the DID, not the TLS CN.
export SLIM_TLS_CERT="$AGENTBRIDGE_STATE_DIR/agentbridge-slim-mtls/client-avatar.crt"
export SLIM_TLS_KEY="$AGENTBRIDGE_STATE_DIR/agentbridge-slim-mtls/client-avatar.key"

# Allow-list = the DID of every member (moderator avatar + coding-agent CLIs).
export SLIM_MEMBER_DIDS="\
did:key:z6MknmUbkZWNbfHcaB4fu6jFf6NeiAohecPBSR5yhUAKXsQ1,\
did:key:z6MkovS7VbQrSTD1sRaJFEmvcdkYQZVJVMEmNdcd89F9rjdo,\
did:key:z6MkuF8ThPkeWRcPsWbMxEQegQZGb4hroMUJEYVUD93ZbnV2,\
did:key:z6MkgMj7Z2xGMraMAd9Z8spkhfvJML7Jpa3pv74b8Yiwysfs,\
did:key:z6Mksj57GisQ5BedQg8V1HdKmnkzrzQkVVAJXBCfRBkfnHq8,\
did:key:z6MkonzbxTTnSpF9TgqZTRmZ6iYzncVHRn7HoQqvgYfYjQQK"
