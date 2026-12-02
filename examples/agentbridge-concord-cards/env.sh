# Source this in every terminal:  source env.sh
# It sets the SLIM endpoint, the certificates, DID authentication and the
# member DIDs for this example.

CARDS_EXAMPLE="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)"
export CARDS_EXAMPLE
CARDS_ROOT="$(cd "$CARDS_EXAMPLE/../.." && pwd)"

# The shared environment of the repository's demo scripts: DID authentication
# with the demo seed, the transport certificates, the SLIM endpoint and the
# sandbox launcher (shadictl is not part of this repository: it ships from
# agntcy/shadi, so take it from $SHADICTL or the PATH). This example keeps its
# files in its own .tmp, where setup.sh puts the certificates. Its own port
# lets it run beside the CONCORD example.
export SHADI_TMP_DIR="$CARDS_EXAMPLE/.tmp"
export SLIM_ENDPOINT="${SLIM_ENDPOINT:-127.0.0.1:47561}"
# shellcheck source=../../scripts/agentbridge_env.sh
source "$CARDS_ROOT/scripts/agentbridge_env.sh"

# The members of this example. Each agent's DID is derived from the demo seed
# and its id, so the list is fixed. After changing an id, print the new list
# with: SLIM_HUMAN_SEED=... bin/shadi_did.py coordinator ace king queen dealer
# coordinator, ace, king, queen, dealer
export SLIM_MEMBER_DIDS="did:key:z6MkhehSzV3KaYw7h1BJf9DwgfHwE8gQx9LUydQC7i4UnQMo,did:key:z6MkqRxz3yeS2uak7RqQa2n8TZXDiKRTCAYpen39HW2TxKwP,did:key:z6MkgoKETte6Qvjv6XswvdQNXo4uVpwmWHxrAs2sG4DTSeKa,did:key:z6MkpWXynzHu5iZViwmy95EaH7SNbDa2xviNs3R1g8hhWzQS,did:key:z6Mkv6zuYjm9mwQU2D6VoN3AYD4GYEyGX5UYKwmosGJsCzzb"

# agentbridge: a build of this repository is used when there is one. CONCORD is
# behind a feature: cargo build -p agntcy-agentbridge-cli --features concord
if [[ -z "${AGENTBRIDGE:-}" ]]; then
  if [[ -x "$CARDS_ROOT/target/debug/agentbridge" ]]; then
    AGENTBRIDGE="$CARDS_ROOT/target/debug/agentbridge"
  else
    AGENTBRIDGE=agentbridge
  fi
fi
export AGENTBRIDGE SHADICTL

export PATH="$CARDS_EXAMPLE/bin:$PATH"
