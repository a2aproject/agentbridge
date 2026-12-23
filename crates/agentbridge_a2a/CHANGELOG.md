# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.4](https://github.com/a2aproject/agentbridge/compare/agntcy-agentbridge-a2a-v0.6.3...agntcy-agentbridge-a2a-v0.6.4) - 2026-12-23

### Other

- updated the following local packages: agntcy-agentbridge-transport-slim

## [0.6.3](https://github.com/a2aproject/agentbridge/compare/agntcy-agentbridge-a2a-v0.6.2...agntcy-agentbridge-a2a-v0.6.3) - 2026-12-18

### Other

- *(deps)* build on SLIM 3.6 and the a2a-rs 0.5 release ([#242](https://github.com/a2aproject/agentbridge/pull/242))

## [0.6.2](https://github.com/a2aproject/agentbridge/compare/agntcy-agentbridge-a2a-v0.6.1...agntcy-agentbridge-a2a-v0.6.2) - 2026-12-16

### Added

- concord protocol integration ([#193](https://github.com/a2aproject/agentbridge/pull/193))

## [0.6.1](https://github.com/a2aproject/agentbridge/compare/agntcy-agentbridge-a2a-v0.6.0...agntcy-agentbridge-a2a-v0.6.1) - 2026-12-11

### Added

- *(agentbridge)* let a listener send tasks for the harness it started ([#190](https://github.com/a2aproject/agentbridge/pull/190))

### Other

- move the repo's identity from AGNTCY to the A2A project ([#181](https://github.com/a2aproject/agentbridge/pull/181))
- org rename ([#172](https://github.com/a2aproject/agentbridge/pull/172))

## [0.6.0](https://github.com/a2aproject/agentbridge/compare/agntcy-agentbridge-a2a-v0.5.2...agntcy-agentbridge-a2a-v0.6.0) - 2026-12-06

### Added

- [**breaking**] adopt polis 0.6 and read its POLIS_ variables ([#142](https://github.com/a2aproject/agentbridge/pull/142))
- *(slim)* [**breaking**] name the default SLIM namespace agentbridge, not shadi ([#137](https://github.com/a2aproject/agentbridge/pull/137))

## [0.5.2](https://github.com/a2aproject/agentbridge/compare/agntcy-agentbridge-a2a-v0.5.1...agntcy-agentbridge-a2a-v0.5.2) - 2026-12-05

### Other

- describe what the sandbox must allow, not which sandbox to run ([#123](https://github.com/a2aproject/agentbridge/pull/123))

## [0.5.1](https://github.com/a2aproject/agentbridge/compare/agntcy-agentbridge-a2a-v0.5.0...agntcy-agentbridge-a2a-v0.5.1) - 2026-12-04

### Fixed

- *(deps)* require agntcy-polis-secrets 0.5.2 ([#116](https://github.com/a2aproject/agentbridge/pull/116))

## [0.5.0](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.4.0...agntcy-shadi-a2a-v0.5.0) - 2026-11-30

### Added

- [**breaking**] admit previously unknown `did:key` callers to a credential-gated SLIM listener ([#621](https://github.com/agntcy/shadi/pull/621))
- *(agentbridge)* wire the OID4VP holder and verifier ([#524](https://github.com/agntcy/shadi/pull/524))
- *(agentbridge)* find running agents through dir-runtime ([#490](https://github.com/agntcy/shadi/pull/490))

### Other

- Fix trace context propagation ([#582](https://github.com/agntcy/shadi/pull/582))
- *(deps)* build on SLIM 3.5.1 and the a2a-rs 0.4 release ([#614](https://github.com/agntcy/shadi/pull/614))

## [0.4.0](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.3.0...agntcy-shadi-a2a-v0.4.0) - 2026-10-16

### Added

- *(identity)* [**breaking**] sign channel-manager create and delete requests ([#471](https://github.com/agntcy/shadi/pull/471))

### Other

- *(deps)* move to SLIM 3.4.3, the A2A 0.4.2 set and rustls 0.23.46 ([#498](https://github.com/agntcy/shadi/pull/498))
- *(deps)* move to SLIM 3.4.1 and a2a-slimrpc 0.3.3 ([#489](https://github.com/agntcy/shadi/pull/489))
- *(deps)* [**breaking**] move to SLIM 3.2.1, a2a-slimrpc 0.3 and OpenTelemetry 0.33 ([#465](https://github.com/agntcy/shadi/pull/465))
- *(deps)* move to SLIM 3.1 ([#443](https://github.com/agntcy/shadi/pull/443))

## [0.3.0](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.2.0...agntcy-shadi-a2a-v0.3.0) - 2026-10-09

### Added

- *(slim)* [**breaking**] move to SLIM 3.0.1 and the 0.4 A2A SDK ([#423](https://github.com/agntcy/shadi/pull/423))
- *(a2a)* capture A2A prompts and replies in traces only on opt-in ([#411](https://github.com/agntcy/shadi/pull/411))
- *(a2a)* carry W3C trace context in A2A message metadata ([#406](https://github.com/agntcy/shadi/pull/406))
- *(agentbridge)* pass every outbound A2A message through one egress check ([#402](https://github.com/agntcy/shadi/pull/402))
- *(a2a)* let verifiers check each request, and the live adapter take a policy ([#405](https://github.com/agntcy/shadi/pull/405))

## [0.2.0](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.1.6...agntcy-shadi-a2a-v0.2.0) - 2026-09-30

### Fixed

- *(deps)* pin agntcy-slim-persistence and unblock releases ([#339](https://github.com/agntcy/shadi/pull/339))

## [0.1.6](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.1.5...agntcy-shadi-a2a-v0.1.6) - 2026-09-09

### Added

- *(a2a)* add pluggable unicast bindings beside SLIM ([#233](https://github.com/agntcy/shadi/pull/233))

## [0.1.5](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.1.4...agntcy-shadi-a2a-v0.1.5) - 2026-09-03

### Other

- *(deps)* update github actions ([#188](https://github.com/agntcy/shadi/pull/188))

## [0.1.4](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.1.3...agntcy-shadi-a2a-v0.1.4) - 2026-08-26

### Added

- *(slim)* move to SLIM 2.3 ([#175](https://github.com/agntcy/shadi/pull/175))

## [0.1.3](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.1.2...agntcy-shadi-a2a-v0.1.3) - 2026-08-20

### Other

- updated the following local packages: agntcy-shadi-agent-secrets

## [0.1.2](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.1.1...agntcy-shadi-a2a-v0.1.2) - 2026-07-27

### Added

- *(slim)* DID agent-group demo + A2A Collaborate group messaging ([#96](https://github.com/agntcy/shadi/pull/96))
- *(identity)* DID identity & admission building blocks for SLIM v2 ([#94](https://github.com/agntcy/shadi/pull/94))
- *(slim)* [**breaking**] migrate SHADI onto SLIM v2 ([#91](https://github.com/agntcy/shadi/pull/91))

### Fixed

- *(slim)* adopt #1869 MLS fix; drop require_header_mac workaround ([#93](https://github.com/agntcy/shadi/pull/93))

## [0.1.1](https://github.com/agntcy/shadi/compare/agntcy-shadi-a2a-v0.1.0...agntcy-shadi-a2a-v0.1.1) - 2026-04-20

### Other

- adopt official A2A SDK and enable release-plz publish ([#67](https://github.com/agntcy/shadi/pull/67))

### Changed

- migrate the SHADI A2A wrapper to the official `a2aproject/a2a-rs` SDK

## [0.1.0] - 2026-04-07

### Added

- *(a2a)* initial A2A channel support over SLIMRPC ([#55](https://github.com/agntcy/shadi/issues/55))
