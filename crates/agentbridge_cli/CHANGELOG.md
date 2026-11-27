# Changelog

## [Unreleased]

### Added

- Initial release.

### Changed

- Uses `agntcy-agentbridge-slim` for the live A2A adapter and the SLIM helpers.
- The listener's parked-task store uses the nonce store's per-DID limit. Agent Directory child processes no longer receive the withheld secrets.
