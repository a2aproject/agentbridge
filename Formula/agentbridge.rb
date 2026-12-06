# Copyright AGNTCY Contributors (https://github.com/agntcy)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/agntcy/agentbridge"
  version "0.7.0"
  license "Apache-2.0"
  head "https://github.com/agntcy/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.7.0/agentbridge-v0.7.0-aarch64-apple-darwin.tar.gz"
      sha256 "f506671222c5d69f25eef2f6b203124d272af76f3c79b92670ea3c3a061c776e"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.7.0/agentbridge-v0.7.0-x86_64-apple-darwin.tar.gz"
      sha256 "77e9a8e3209fa4df3179ba006c537e3eb92476142d9cd262eb8ff7721889a167"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.7.0/agentbridge-v0.7.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "6e757aa7396595d46a3e812053d63e724a9389cdf39af1cf3d6df4d3b5d4cc91"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.7.0/agentbridge-v0.7.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "6e649f9ffd35d128a2a2cfb5fa1662ec897e5283ee5f06c4e8f004155ebf383d"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
