# Install the CLI

This repository builds, signs and publishes the `agentbridge` archives, the
Homebrew formula and the WinGet manifest.

## macOS

```bash
brew tap a2aproject/agentbridge https://github.com/a2aproject/agentbridge
brew install a2aproject/agentbridge/agentbridge
```

!!! note "Homebrew tap trust"

    Homebrew 7 does not load formulae from third-party taps until you trust
    them. Use the full `a2aproject/agentbridge/agentbridge` name: `brew install`
    then trusts that one formula for you. If you see an untrusted-tap error
    (for example after `brew install agentbridge` with the short name), trust
    the formula yourself:

    ```bash
    brew trust --formula a2aproject/agentbridge/agentbridge
    ```

    To trust the whole tap, run `brew trust --tap a2aproject/agentbridge`. To undo
    it, run `brew untrust` with the same arguments.

## Windows

Once the matching WinGet manifest has landed in the default source:

```powershell
winget install --id AGNTCY.agentbridge -e
winget upgrade --id AGNTCY.agentbridge -e
```

Or use the install script, which downloads the release archive for your
architecture (x64 or ARM64), verifies its SHA-256 checksum and installs
`agentbridge.exe` to `%LOCALAPPDATA%\Programs\agentbridge`:

```powershell
irm https://raw.githubusercontent.com/a2aproject/agentbridge/main/install.ps1 | iex
```

On ARM64 Windows the script installs the native build. Releases published
before that build existed carry only the `x86_64` archive, so the script falls
back to it, and ARM64 Windows runs it under emulation. Set
`AGENTBRIDGE_VERSION` to pin a version and `AGENTBRIDGE_INSTALL_DIR` to
change the install directory.

## Prebuilt archives

The `agntcy-agentbridge-cli` release tag carries archives for Linux (`x86_64`
and `aarch64`), macOS (`arm64`) and Windows (`x86_64` and `aarch64`), each
with a SHA-256 checksum, a Sigstore bundle and a build-provenance attestation.
Releases before the Windows `aarch64` build shipped only the `x86_64` Windows
archive.

On Linux and macOS, `install.sh` installs the archive for your platform. On
Windows, use `install.ps1` as above. There is no Intel macOS build, so build
from source there. Otherwise take the archive from the release.

## From source

You need:

- Rust, through [rustup](https://rustup.rs). `rust-toolchain.toml` pins the
  version, and rustup installs it on the first build.
- A C compiler (`clang` or `gcc`) and `cmake`. The `aws-lc-sys` crate needs
  both. Without `cmake`, the build stops with `Missing dependency: cmake`.
- `protobuf-compiler` (`protoc`).
- On Linux, `pkg-config` and `libssl-dev`. On macOS, `pkg-config`.

```bash
# macOS
brew install cmake protobuf pkg-config

# Debian and Ubuntu
sudo apt-get install -y build-essential clang cmake protobuf-compiler pkg-config libssl-dev
```

Then build:

```bash
git clone https://github.com/a2aproject/agentbridge
cd agentbridge
cargo build --release -p agntcy-agentbridge-cli
```

The binary lands at `target/release/agentbridge`.

## Confinement is required

`agentbridge register --slim-endpoint` or `--a2a-listen` refuses to start unless the process is
already confined, because exposing a local tool to remote peers is a
remote-code-execution surface. Any sandbox satisfies the check:

```bash
docker run --network=none ... agentbridge register ...
```

AgentBridge ships no sandbox of its own — see
[Security Notes](security.md).

## Next steps

- [Getting Started](getting_started.md) — bridge two agents.
- [CLI Reference](cli.md) — every command and flag.
