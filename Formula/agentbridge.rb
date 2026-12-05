# Copyright AGNTCY Contributors (https://github.com/agntcy)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/agntcy/agentbridge"
  version "0.6.0"
  license "Apache-2.0"
  head "https://github.com/agntcy/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.6.0/agentbridge-v0.6.0-aarch64-apple-darwin.tar.gz"
      sha256 "9278ec22dc60aaf13e486e4b5ef72bd4e36bc5efe35ab6934e8933dc22d1e47c"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.6.0/agentbridge-v0.6.0-x86_64-apple-darwin.tar.gz"
      sha256 "830354c3a97225206beda767ac7179550d2f45c159967787359d76a8bf4f6329"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.6.0/agentbridge-v0.6.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "7042f1da2c11336cfde90dc7d88072a9f8d269c50abf51b13286c7fa57c14670"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.6.0/agentbridge-v0.6.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "a214989b63424706704ee74aa208c3518b103dbfc64945144df170a1e3feeb13"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
