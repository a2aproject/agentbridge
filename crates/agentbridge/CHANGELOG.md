# Changelog

## [Unreleased]

### Added

- Initial release.

### Changed

- The live A2A adapter moved to `agntcy-agentbridge-slim`.
- Drops the `agntcy-agentbridge-identity` and `agntcy-agentbridge-credential` dependencies. `withhold_secrets` also removes the names in `AGENTBRIDGE_WITHHELD_ENV`, and Agent Directory `dirctl` children get the same withholding. The parked-task limit is set with `with_max_parked_per_owner`.
