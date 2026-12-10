#!/bin/sh
# Copyright AGNTCY Contributors (https://github.com/agntcy)
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0
#
# Run agentbridge register for the fake harness behind a deny-by-default
# egress firewall installed by this script.
#
# The A2A listener is HTTP+JSON on A2A_PORT. It binds 0.0.0.0, which
# agentbridge only allows over TLS, so a self-signed certificate is created
# when none is mounted. The agent card is also served over plain HTTP on
# CARD_PORT, which runtime discovery reads (the container's discovery labels
# are set by docker run / compose). Extra arguments are passed to register,
# e.g. --skill / --domain / --version, and --advertise-url with the published
# A2A port, so the card names an address clients can reach. Set the OASF
# server with OASF_SCHEMA_URL rather than --oasf-schema-url, so the sandbox
# allows it.
set -eu

A2A_PORT="${A2A_PORT:-8443}"
CARD_PORT="${CARD_PORT:-8081}"
TLS_DIR="${TLS_DIR:-$HOME/tls}"
# The OASF server that validates skills and domains, which the sandbox must
# reach: host[:port] from the URL, with the scheme's default port.
OASF_SCHEMA_URL="${OASF_SCHEMA_URL:-https://schema.oasf.outshift.com}"
oasf_authority="${OASF_SCHEMA_URL#*://}"
oasf_authority="${oasf_authority%%/*}"
case "$OASF_SCHEMA_URL" in http://*) oasf_port=80 ;; *) oasf_port=443 ;; esac
case "$oasf_authority" in
  \[*\]:*) ;;                                       # [v6]:port
  \[*\]) oasf_authority="$oasf_authority:$oasf_port" ;;  # [v6]: its colons aren't a port
  *:*) ;;                                           # host:port
  *) oasf_authority="$oasf_authority:$oasf_port" ;;
esac

# agentbridge refuses to serve a remote-reachable listener unless the kernel
# confines its network (agentbridge::confinement). It asks by connecting to
# documentation addresses on the discard port and reading the errno, so the
# rules below must make that attempt fail with EACCES.
#
# REJECT, not DROP. A dropped packet makes connect() time out, and a timeout
# is indistinguishable from a reachable-but-quiet peer, so the gate reads it
# as an open network. `icmp-admin-prohibited` is ICMP code 13, which Linux
# maps to EACCES — the one answer only a local policy can produce.
#
# Both families, because a probe that finds no IPv6 address to source from
# answers EADDRNOTAVAIL, which is only weak evidence: the gate then wants the
# routing table to show nothing but loopback, and this container has a default
# route by design. So IPv6 must be present and rejecting too.
install_egress_firewall() {
  for ipt in iptables ip6tables; do
    prohibited=icmp-admin-prohibited
    [ "$ipt" = ip6tables ] && prohibited=icmp6-adm-prohibited

    "$ipt" -P OUTPUT DROP
    "$ipt" -F OUTPUT
    "$ipt" -A OUTPUT -o lo -j ACCEPT
    "$ipt" -A OUTPUT -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
    # Resolving the OASF and Directory hosts.
    "$ipt" -A OUTPUT -p udp --dport 53 -j ACCEPT
    "$ipt" -A OUTPUT -p tcp --dport 53 -j ACCEPT
    # The demo's own destinations: OASF schema validation and the Directory,
    # both TLS. The probes are on the discard port, so this does not reach them.
    "$ipt" -A OUTPUT -p tcp --dport "${oasf_authority##*:}" -j ACCEPT
    [ -n "${EGRESS_ALLOW_PORTS:-}" ] && for port in $EGRESS_ALLOW_PORTS; do
      "$ipt" -A OUTPUT -p tcp --dport "$port" -j ACCEPT
    done
    # Everything else is refused on policy, which is what the gate looks for.
    "$ipt" -A OUTPUT -j REJECT --reject-with "$prohibited"
  done
}

if [ "$(id -u)" = 0 ]; then
  install_egress_firewall
  # Drop to the unprivileged user, dropping NET_ADMIN with it so the harness
  # cannot undo the rules it runs behind.
  exec setpriv --reuid=10001 --regid=10001 --init-groups --inh-caps=-all \
    "$0" "$@"
fi

if [ -z "${A2A_TLS_CERT:-}" ]; then
  mkdir -p "$TLS_DIR"
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 7 -subj "/CN=${HOSTNAME:-agentbridge}" \
    -keyout "$TLS_DIR/key.pem" -out "$TLS_DIR/cert.pem" >/dev/null 2>&1
  export A2A_TLS_CERT="$TLS_DIR/cert.pem" A2A_TLS_KEY="$TLS_DIR/key.pem"
fi

exec agentbridge register --tool fake-harness \
  --a2a-listen "0.0.0.0:${A2A_PORT}" --a2a-binding http+json \
  --card-listen "0.0.0.0:${CARD_PORT}" --oasf-schema-url "$OASF_SCHEMA_URL" "$@"
