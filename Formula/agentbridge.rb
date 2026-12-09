# Copyright AGNTCY Contributors (https://github.com/agntcy)
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/a2aproject/agentbridge"
  version "0.8.1"
  license "Apache-2.0"
  head "https://github.com/a2aproject/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.1/agentbridge-v0.8.1-aarch64-apple-darwin.tar.gz"
      sha256 "4865a1e9ba47c4509aba7191de738c68ab0fbbd0d63c2c18ff3dd48f56680181"
    end

    on_intel do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.1/agentbridge-v0.8.1-x86_64-apple-darwin.tar.gz"
      sha256 "1f18bab10a3329205f572accd705637bc507397e569d2c8edce4c2489337b574"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.1/agentbridge-v0.8.1-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "71f7bc684d47345111e174fef4655d5bdf9ee800497ae985a4f2d84c74592e5a"
    end

    on_intel do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.1/agentbridge-v0.8.1-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "42bafe53009b798295a7772f314bfc6923bb9e17098f9f361c70e4dba17e436f"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
