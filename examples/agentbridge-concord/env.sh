# Source this in every terminal:  source env.sh
# It sets the SLIM endpoint, the certificates, DID authentication and the
# member DIDs for this example.

CONCORD_EXAMPLE="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)"
export CONCORD_EXAMPLE
CONCORD_ROOT="$(cd "$CONCORD_EXAMPLE/../.." && pwd)"

# The shared environment of the repository's demo scripts: DID authentication
# with the demo seed, the transport certificates, the SLIM endpoint and the
# sandbox launcher (shadictl is not part of this repository: it ships from
# agntcy/shadi, so take it from $SHADICTL or the PATH). This example keeps its
# files in its own .tmp, where setup.sh puts the certificates.
export SHADI_TMP_DIR="$CONCORD_EXAMPLE/.tmp"
export SLIM_ENDPOINT="${SLIM_ENDPOINT:-127.0.0.1:47560}"
# shellcheck source=../../scripts/agentbridge_env.sh
source "$CONCORD_ROOT/scripts/agentbridge_env.sh"

# The members of this example, not those of the repository's demo. Each
# agent's DID is derived from the demo seed and its id, so the list is fixed:
# coordinator, microservices, monolith, pragmatist.
export SLIM_MEMBER_DIDS="did:key:z6MkhehSzV3KaYw7h1BJf9DwgfHwE8gQx9LUydQC7i4UnQMo,did:key:z6Mkmmqomz8xEiVYyVAEPSYkaH4saH5rPA7fqZrrTkhfqCDA,did:key:z6MkskLR2pT4aKJFUyY8EKxCpaQ4Za2euspCoTG226pAQi9s,did:key:z6MkmZXU1eXCRPXn26uGA34kc1rKetYTZaMn5kuZQmGA5mnM"

# agentbridge: a build of this repository is used when there is one.
if [[ -z "${AGENTBRIDGE:-}" ]]; then
  if [[ -x "$CONCORD_ROOT/target/debug/agentbridge" ]]; then
    AGENTBRIDGE="$CONCORD_ROOT/target/debug/agentbridge"
  else
    AGENTBRIDGE=agentbridge
  fi
fi
export AGENTBRIDGE SHADICTL

export PATH="$CONCORD_EXAMPLE/bin:$PATH"
