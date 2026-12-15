#!/usr/bin/env bash
# Opens the run and prints the report. Extra arguments go to
# `agentbridge coordinate` (for example --threshold 0.7, or --schema to
# choose among options: --schema "own service,module of the monolith").
#
# The initiator has no model and no agent behind it: the anchors come from
# this script, and a candidate is open text unless --schema says otherwise.
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh

mkdir -p .run
GOAL="We are adding a new notification-delivery capability to the product (a notification service): users can opt in to email / push / SMS notifications for events raised across several existing subsystems. Your team must develop it, and the team needs one decision on how to build it that everyone can live with."
REJECT="The capability ships in a form nobody can run well: users receive notifications they never opted into, or miss the ones they did, and the team that has to operate it is overloaded."
IDEAL="The capability is live: every user receives exactly the notifications they opted into, each subsystem raises its events without friction, and the team that operates it can sustain it."

export POLIS_AGENT_ID=coordinator
exec "$AGENTBRIDGE" coordinate --protocol concord --slim-endpoint "$SLIM_ENDPOINT" \
  --agents microservices,monolith,pragmatist \
  --reject "$REJECT" --ideal "$IDEAL" \
  --report "$IOC_EXAMPLE/.run/report.json" \
  --goal "$GOAL" "$@"
