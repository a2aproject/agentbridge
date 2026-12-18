# Copyright AGNTCY Contributors (https://github.com/agntcy)
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/a2aproject/agentbridge"
  version "0.9.1"
  license "Apache-2.0"
  head "https://github.com/a2aproject/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.9.1/agentbridge-v0.9.1-aarch64-apple-darwin.tar.gz"
      sha256 "d8838a89b9a0b44f38f7f1f37ec83a7c078f0ccd82ca187f1a2c96f9370f1430"
    end

    on_intel do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.9.1/agentbridge-v0.9.1-x86_64-apple-darwin.tar.gz"
      sha256 "d0259932dcb000b075cb175aa9247a8c6a915f1e0c29c865fd4f9fcd588ffdba"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.9.1/agentbridge-v0.9.1-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "3741a25a3f9c2d016f1bad4825d45f246b8bc2e98bd5070a089d9f099e789131"
    end

    on_intel do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.9.1/agentbridge-v0.9.1-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "7089130620a80f28c7e8502e50cfacc4eaeb7db65e2824c0a22f533c5019b857"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
