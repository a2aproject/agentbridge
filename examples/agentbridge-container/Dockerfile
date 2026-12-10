# Copyright AGNTCY Contributors (https://github.com/agntcy)
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0
#
# agentbridge with a fake harness (no model), for trying runtime discovery
# with containers. Build from the repository root:
#
#   docker build -f examples/agentbridge-container/Dockerfile -t agentbridge-fake .
#
# Base images are pinned by digest, and Renovate doesn't update this file:
# keep the rust tag in step with rust-toolchain.toml.

FROM rust:1.99.0-bookworm@sha256:114c7a4425406451c2866b6aafe69fe29b1b298832db1277d411ac73c82d04d6 AS build
WORKDIR /src
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake clang protobuf-compiler \
 && rm -rf /var/lib/apt/lists/*
COPY . .
# The container confines its own network, so no sandbox binary is built in.
# See entrypoint.sh for why the rule rejects rather than drops.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release -p agntcy-agentbridge-cli \
 && cp target/release/agentbridge /usr/local/bin/

FROM debian:bookworm-slim@sha256:7c7b2c966bc9ee8cedfeef67e0e279108992c77681fa595db4a9d65c06ccc587
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates openssl python3 iptables \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/agentbridge /usr/local/bin/
COPY examples/agentbridge-container/fake-harness examples/agentbridge-container/entrypoint.sh /usr/local/bin/
COPY examples/agentbridge-container/profiles /opt/agentbridge/profiles
ENV AGENTBRIDGE_PROFILES_DIR=/opt/agentbridge/profiles
# The entrypoint starts as root to install the firewall, then drops to this
# user with setpriv before exec'ing agentbridge — the harness never runs
# privileged, and without NET_ADMIN it cannot undo the rules.
# The local lease lives in AGENTBRIDGE_TMP_DIR, so `docker exec <container>
# agentbridge list --local` shows the agent and its DID.
RUN useradd --create-home --uid 10001 agent \
 && mkdir /home/agent/work /home/agent/tmp && chown agent: /home/agent/work /home/agent/tmp
ENV AGENTBRIDGE_TMP_DIR=/home/agent/tmp HOME=/home/agent
WORKDIR /home/agent/work
EXPOSE 8443 8081
ENTRYPOINT ["entrypoint.sh"]
