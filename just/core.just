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

[group('docs')]
[doc('Build the MkDocs site into site/ (strict: warnings fail the build).')]
docs-build:
  cd docs/mkdocs && mkdocs build --strict --site-dir ../../site

[group('docs')]
[doc('Serve the MkDocs site locally with live reload.')]
docs-serve:
  cd docs/mkdocs && mkdocs serve

[group('docs')]
[doc('Run all documentation checks: spelling, Markdown and links.')]
docs-lint: docs-lint-spelling docs-lint-markdown docs-lint-links

[group('docs')]
[doc('Spell-check the repository with typos (config: typos.toml).')]
docs-lint-spelling:
  typos

[group('docs')]
[doc('Lint the MkDocs Markdown with markdownlint-cli2 (config: .markdownlint-cli2.jsonc).')]
docs-lint-markdown:
  npx --yes markdownlint-cli2 --config .markdownlint-cli2.jsonc

[group('docs')]
[doc('Check links with lychee (config: lychee.toml).')]
docs-lint-links:
  lychee --config lychee.toml --include-fragments 'docs/content/**/*.md' 'crates/*/README.md' 'examples/**/README.md' '*.md'
