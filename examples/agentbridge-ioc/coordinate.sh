#!/usr/bin/env bash
# ./coordinate.sh concord   opens a CONCORD run and prints the report
# ./coordinate.sh accord    runs ACCORD and prints the locked Intent Contract
# ./coordinate.sh both      runs ACCORD, then CONCORD with its contract as context
#
# Extra arguments go to `agentbridge coordinate` (for example --threshold 0.7,
# or --schema "own service,module of the monolith" to choose among options, with
# concord).
#
# The initiator has no model and no agent behind it. For concord, the anchors
# come from this script, and a candidate is open text unless --schema says
# otherwise. For accord, the key terms come from this script. For both, the
# flags of the two.
set -euo pipefail
USAGE="usage: coordinate.sh concord|accord|both [coordinate arguments]"
PROTOCOL="${1:?$USAGE}"
cd "$(dirname "$0")"
source ./env.sh

mkdir -p .run
TASK="We are adding a new notification-delivery capability to the product (a notification service): users can opt in to email / push / SMS notifications for events raised across several existing subsystems. Your team must develop it"

export POLIS_AGENT_ID=coordinator
case "$PROTOCOL" in
  concord)
    REJECT="The capability ships in a form nobody can run well: users receive notifications they never opted into, or miss the ones they did, and the team that has to operate it is overloaded."
    IDEAL="The capability is live: every user receives exactly the notifications they opted into, each subsystem raises its events without friction, and the team that operates it can sustain it."
    exec "$AGENTBRIDGE" coordinate --protocol concord --slim-endpoint "$SLIM_ENDPOINT" \
      --agents microservices,monolith,pragmatist \
      --reject "$REJECT" --ideal "$IDEAL" \
      --report "$IOC_EXAMPLE/.run/report.json" \
      --goal "$TASK, and the team needs one decision on how to build it that everyone can live with." "${@:2}"
    ;;
  accord)
    exec "$AGENTBRIDGE" coordinate --protocol accord --slim-endpoint "$SLIM_ENDPOINT" \
      --agents slim:microservices,slim:monolith,slim:pragmatist \
      --key-terms service,deployment,outage \
      --report "$IOC_EXAMPLE/.run/accord-report.json" \
      --goal "$TASK, and the team needs one shared understanding of what has to be built and how it will be checked." "${@:2}"
    ;;
  both)
    REJECT="The capability ships in a form nobody can run well: users receive notifications they never opted into, or miss the ones they did, and the team that has to operate it is overloaded."
    IDEAL="The capability is live: every user receives exactly the notifications they opted into, each subsystem raises its events without friction, and the team that operates it can sustain it."
    exec "$AGENTBRIDGE" coordinate --protocol both --slim-endpoint "$SLIM_ENDPOINT" \
      --agents slim:microservices,slim:monolith,slim:pragmatist \
      --key-terms service,deployment,outage \
      --reject "$REJECT" --ideal "$IDEAL" \
      --report "$IOC_EXAMPLE/.run/both-report.json" \
      --goal "$TASK, and the team needs first one shared understanding of what has to be built, and then one decision on how to build it that everyone can live with." "${@:2}"
    ;;
  *)
    echo "$USAGE" >&2
    exit 1
    ;;
esac
