[group('core')]
[doc('Build the Rust workspace.')]
build:
  cargo build

[group('core')]
[doc('Compatibility alias for Windows users; runs the shared build recipe.')]
windows-build: build

[group('core')]
[doc('Compatibility alias for Windows users; runs the shared test recipe.')]
windows-test: test

[group('core')]
[doc('Run the Rust workspace test suite.')]
test:
  cargo test --workspace

[group('core')]
[doc('Run Clippy across all targets and features.')]
lint:
  cargo clippy --all-targets --all-features

[group('core')]
[doc('Remove Cargo build artifacts.')]
clean:
  cargo clean

[group('core')]
[doc('Drop build artifacts untouched for DAYS (default 30), including the fuzz workspaces.')]
sweep days='30':
  cargo sweep --recursive --time {{days}} .

[group('core')]
[doc('Drop build artifacts left behind by toolchains that are no longer installed.')]
sweep-stale:
  cargo sweep --recursive --installed .
