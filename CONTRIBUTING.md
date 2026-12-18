# How to contribute

We'd love to accept your patches and contributions to this project. No
contribution is too small, and all contributions are valued.

## Development setup

### Prerequisites

To work on the code, you need:

- [Rust](https://www.rust-lang.org/tools/install). `rust-toolchain.toml` pins
  the toolchain, and `rustup` installs it on first use.
- [just](https://github.com/casey/just), the task runner behind the recipes
  below.

For the documentation you also need [MkDocs](https://www.mkdocs.org/) with the
[Material theme](https://squidfunk.github.io/mkdocs-material/).

### Build, test and lint

From the repo root:

- `just build` builds the workspace.
- `just test` runs the test suite.
- `just lint` runs Clippy across all targets and features.

Run `just --list` to see every recipe.

## Working with documentation

The published site is MkDocs content under `docs/content/`. From the repo
root:

- `just docs-serve` previews the site with live reload.
- `just docs-lint` runs the documentation quality checks: spelling via
  [`typos`](https://github.com/crate-ci/typos), Markdown via
  [`markdownlint-cli2`](https://github.com/DavidAnson/markdownlint-cli2),
  and links via [`lychee`](https://github.com/lycheeverse/lychee).

Install `typos` with `brew install typos-cli` or `cargo install typos-cli`,
and `lychee` with `brew install lychee` or `cargo install lychee`.
Markdown linting uses `npx` (Node.js 22+ preferred). Project-specific
names live in `typos.toml`; Markdown rule exceptions live in
`.markdownlint-cli2.jsonc`; link-check settings live in `lychee.toml`.
CI runs the same checks on pull requests and `main` pushes that touch
docs, Markdown, or the lint configs.

## Contribution process

### Issues

For any issue, there are three ways to contribute:

1. **Open the issue.** If you believe you have found a bug in AgentBridge,
   report it in the [issue tracker][issues]. Fill in the template as well as
   you can. The two most useful things are a description of the behavior you
   see and a simple test case that reproduces it. See
   [How to create a Minimal, Complete, and Verifiable example][mcve].
2. **Help triage it.** Add supporting details, such as a test case that
   demonstrates the bug, suggest how to address it, or check that it is
   tagged correctly.
3. **Help resolve it.** Show that the reported behavior is not a problem
   after all, or open a pull request that fixes it.

Anybody can take part in any stage. Please keep discussion focused, helpful
and professional, and follow the [Code of Conduct](CODE_OF_CONDUCT.md).

[issues]: https://github.com/a2aproject/agentbridge/issues
[mcve]: https://stackoverflow.com/help/mcve

### Asking for help

If you have read the documentation and still have questions, [open a
discussion][discussions]. In return, we ask that you send a documentation pull
request that helps others avoid the problem you ran into.

[discussions]: https://github.com/a2aproject/agentbridge/discussions/new

### Code reviews

All submissions, including submissions by project members, require review. We
use GitHub pull requests for this purpose. Consult
[GitHub Help](https://help.github.com/articles/about-pull-requests/) for more
information on using pull requests.

Even tiny pull requests, such as a one-character typo fix, are appreciated.
Before making a large change, open an issue first to ask for feedback and
guidance. This makes it more likely that your pull request is merged.

### Workflow

You may follow these steps to contribute:

1. **Fork the official repository.** This creates a copy in your own account.
2. **Sync the branches.** Make sure your fork has the latest changes from the
   official repository.
3. **Work on a feature branch in your fork.** This is where you make your
   changes.
4. **Test your changes.** Run `just test` and `just lint`. For documentation
   changes, run `just docs-lint` and preview the site with `just docs-serve`.
5. **Commit your updates.** Use [conventional commits](#conventional-commits)
   and [sign off](#developers-certificate-of-origin) each commit.
6. **Submit a pull request** from your fork's feature branch to the official
   repository's `main` branch.
7. **Resolve any feedback.** Work with reviewers to address comments and
   requested changes. Once the pull request is open, do not rebase or squash
   it. When it lands, the commits may be squashed into one commit per logical
   change.

Be patient. It may take some time for your pull request to be reviewed and
merged.

### Conventional commits

We follow the [Conventional Commits](https://www.conventionalcommits.org/)
specification for commit messages and pull request titles. `release-plz` reads
them to decide the next version and to write the changelog.

- Start with a type and an optional scope, such as `fix(slim): resolve node TLS
  paths at runtime` or `docs: update installation guide`.
- Write a short description in the imperative mood, with no period at the end.
- Mark a breaking change with `!` after the type or scope, such as
  `feat(cli)!: retire --dir-publish`, or with a `BREAKING CHANGE:` footer.
- Explain what changed and why in the body, wrapped at about 72 columns.
- Reference issues at the end of the body, for example `Fixes #1337`.

Keep changes grouped logically within commits. If you have "checkpoint"
commits that do not represent a single logical change, squash them before you
open the pull request.

### Developer's Certificate of Origin

To improve tracking of who did what, we use a "sign-off" procedure. The
sign-off is a line at the end of the commit message that certifies you wrote
the change or otherwise have the right to pass it on as open source work. We
use the Developer Certificate of Origin (see
<https://developercertificate.org/>). A `dco.yml` workflow checks every pull
request, and a commit without a sign-off is not accepted. The format is:

```text
Signed-off-by: Random J Developer <random@developer.example.org>
```

Use `git commit -s` to add it for you. To add a sign-off to a commit you have
already made, amend it:

```bash
git commit --amend --signoff
```

## Reviewing pull requests

Any community member is welcome to review any pull request.

Reviews and feedback must be helpful and aimed at improving the contribution,
not at blocking it. If you think a pull request should not land, explain why,
and be open to changing your mind. Reviews that are dismissive or disrespectful
of the contributor or other reviewers are against the Code of Conduct.

Focus first on the most important questions:

1. Does this change make sense for AgentBridge?
2. Does it make AgentBridge better, even if only a little?
3. Are there clear bugs or larger problems?
4. Is the commit message readable and correct? If it contains a breaking
   change, is that clear?

Only an incremental improvement is needed to land a pull request. It does not
need to be perfect, only better than the status quo. Request changes, do not
demand them, and mark nits clearly, for example
`Nit: change foo() to bar(). Not blocking.`

If a pull request looks abandoned, ask the contributor first whether they plan
to continue. If you take the work over, credit the original contributor by
keeping their name in the commit log or with an `Author:` tag.

## Releasing crates

Rust crate releases are driven by `.github/workflows/release-rust.yml` using
`release-plz`, on every push to `main`.

- `release-pr` opens a pull request that bumps versions and writes the
  changelog. Merging that pull request starts a release.
- `release` then publishes the bumped crates to crates.io and tags them.
  Publication uses crates.io Trusted Publishing: the job exchanges its GitHub
  OIDC token for a short-lived registry token, so no `CARGO_REGISTRY_TOKEN` is
  stored in this repository. Each crate name needs a trusted-publisher entry
  on crates.io naming this repository and workflow.
- Five crates publish from here: `agntcy-agentbridge`, `agntcy-agentbridge-cli`,
  `agntcy-agentbridge-mas`, `agntcy-agentbridge-a2a` and
  `agntcy-agentbridge-transport-slim`.
- Only `agntcy-agentbridge-cli` gets a GitHub release. It carries the signed
  `agentbridge` archives for Linux and Windows (`x86_64` and `aarch64`) and
  macOS (`aarch64`). `release-rust.yml` builds each target; once every target has
  built, the `sign-release-binaries` job signs and attests each archive on an
  x64 runner (cosign has no Windows arm64 build) and uploads it. If any target
  fails, nothing is uploaded. `.github/workflows/agentbridge-binaries.yml`
  dry-runs the same builds on pull requests.
  Publishing that release also updates the Homebrew formula and the WinGet
  manifest (`homebrew-formula.yml`, `winget-manifests.yml`). The library crates
  publish to crates.io only. See [Install the CLI](docs/content/install.md).

## Community

- **Discord:** Join the [A2A Discord server](https://discord.gg/a2aprotocol)
  for chat and questions.
- **GitHub Discussions:** Use [AgentBridge Discussions][discussions] for
  longer-form conversations.
- **Issues:** Report bugs or suggest improvements via
  [GitHub Issues][issues].
