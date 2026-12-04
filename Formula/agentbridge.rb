# Copyright AGNTCY Contributors (https://github.com/agntcy)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/agntcy/agentbridge"
  version "0.5.1"
  license "Apache-2.0"
  head "https://github.com/agntcy/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.1/agentbridge-v0.5.1-aarch64-apple-darwin.tar.gz"
      sha256 "58fe408f943010728c0ac789009ea659e516d69f2576b5901d9769a2c37d3c76"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.1/agentbridge-v0.5.1-x86_64-apple-darwin.tar.gz"
      sha256 "dffa571a24a75be8fd4a5b750875236a16d601803348ad01122e8b9df0179bb8"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.1/agentbridge-v0.5.1-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "13be1bef74f8cd7568f67dc30e38622320533446a346c7d3c77613d2e102dae7"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.5.1/agentbridge-v0.5.1-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "ac24449766fe03e5d02aba05c2487e707fe5b12fbe954fce77d5302334e83ee0"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
