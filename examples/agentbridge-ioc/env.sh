# Source this in every terminal:  source env.sh
# It sets the SLIM endpoint, the certificates, DID authentication and the
# member DIDs for this example.

IOC_EXAMPLE="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)"
export IOC_EXAMPLE
IOC_ROOT="$(cd "$IOC_EXAMPLE/../.." && pwd)"

# DID authentication with the demo seed, the transport certificates and the
# SLIM endpoint come from the repository's demo environment (sourced here, so
# this works in bash and zsh). This example keeps its files in its own .tmp,
# where setup.sh puts the certificates.
export AGENTBRIDGE_TMP_DIR="$IOC_EXAMPLE/.tmp"
export SLIM_ENDPOINT="${SLIM_ENDPOINT:-127.0.0.1:47560}"
# shellcheck source=../../docs/content/demos/demo-env.sh
source "$IOC_ROOT/docs/content/demos/demo-env.sh"

# shadictl is not part of this repository: install it from
# https://github.com/agntcy/shadi, then it is taken from $SHADICTL, a local
# build or the PATH. agentbridge requires *a* sandbox that blocks network by
# default, not this one specifically.
SHADICTL="${SHADICTL:-$IOC_ROOT/target/debug/shadictl}"
if [[ ! -x "$SHADICTL" ]] && command -v shadictl >/dev/null 2>&1; then
  SHADICTL="$(command -v shadictl)"
fi

# The agents of this example, which the scripts take their list from. The
# initiator, `coordinator`, is not one of them.
MEMBERS=(microservices monolith pragmatist)

# The DIDs of the members, not those of the repository's demo. Each agent's DID
# is derived from the demo seed and its id, so the list is fixed:
# coordinator, microservices, monolith, pragmatist.
export SLIM_MEMBER_DIDS="did:key:z6MkhehSzV3KaYw7h1BJf9DwgfHwE8gQx9LUydQC7i4UnQMo,did:key:z6Mkmmqomz8xEiVYyVAEPSYkaH4saH5rPA7fqZrrTkhfqCDA,did:key:z6MkskLR2pT4aKJFUyY8EKxCpaQ4Za2euspCoTG226pAQi9s,did:key:z6MkmZXU1eXCRPXn26uGA34kc1rKetYTZaMn5kuZQmGA5mnM"

# agentbridge: a build of this repository is used when there is one.
if [[ -z "${AGENTBRIDGE:-}" ]]; then
  if [[ -x "$IOC_ROOT/target/debug/agentbridge" ]]; then
    AGENTBRIDGE="$IOC_ROOT/target/debug/agentbridge"
  else
    AGENTBRIDGE=agentbridge
  fi
fi
export AGENTBRIDGE SHADICTL

export PATH="$IOC_EXAMPLE/bin:$PATH"
