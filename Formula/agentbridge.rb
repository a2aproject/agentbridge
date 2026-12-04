# Copyright AGNTCY Contributors (https://github.com/agntcy)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/agntcy/agentbridge"
  version "0.5.2"
  license "Apache-2.0"
  head "https://github.com/agntcy/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.2/agentbridge-v0.5.2-aarch64-apple-darwin.tar.gz"
      sha256 "f765e5e4740976bdb1f0621b1f6ce05cb868341c0aab8fb20938905afc8e5e04"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.2/agentbridge-v0.5.2-x86_64-apple-darwin.tar.gz"
      sha256 "3edf815bdfcd70a051e711164be4138c35e5f684c0b31611202bd04597959f42"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.2/agentbridge-v0.5.2-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "9b8c346f5e8a2e3902835dacc26605c76e1e906c2e680e88b395f5060033372e"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.2/agentbridge-v0.5.2-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "198148636340549e10f4c34c0d1732488c3f4a6b7b32eb6f173092963b977660"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
