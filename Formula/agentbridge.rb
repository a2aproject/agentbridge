# Copyright AGNTCY Contributors (https://github.com/agntcy)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/agntcy/agentbridge"
  version "0.5.0"
  license "Apache-2.0"
  head "https://github.com/agntcy/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.0/agentbridge-v0.5.0-aarch64-apple-darwin.tar.gz"
      sha256 "0e5f87d9290c4ad567edbcf2d54182b1490c61d8a98e4bf1f715f337c0f6929e"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.0/agentbridge-v0.5.0-x86_64-apple-darwin.tar.gz"
      sha256 "ddea232f71cf421430f9e4b2a7884f203e526b606ad25d248cc82b77ded9887e"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.0/agentbridge-v0.5.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "fd050e864217392c5b46a4255884800129aeac930ed3f198dffcd4d9fc7d5b7c"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.0/agentbridge-v0.5.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "158c23fbf5965681957c9e6f31f859a6d0966e5405d6ebf5cf01ffcc7682f6b4"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
