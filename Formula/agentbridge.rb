# Copyright AGNTCY Contributors (https://github.com/agntcy)
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/a2aproject/agentbridge"
  version "0.8.2"
  license "Apache-2.0"
  head "https://github.com/a2aproject/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.2/agentbridge-v0.8.2-aarch64-apple-darwin.tar.gz"
      sha256 "3efbc064f313112b7f8c0d7cfb2ad3e678c57d537725920123f4aca58b15e3b5"
    end

    on_intel do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.2/agentbridge-v0.8.2-x86_64-apple-darwin.tar.gz"
      sha256 "d2bf29a4aac43df37a7991e6c3a813acd64154fc8f7f6ee5889992e3b686a7e8"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.2/agentbridge-v0.8.2-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "23fa0851f05dd9e085d6725095b0633926dc542a9e8b12e643fc03a5cd6ecbb6"
    end

    on_intel do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.2/agentbridge-v0.8.2-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "53ee9e2f0209f244c8997451d0136bfd02accf135535ffb926fb02c3444db122"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
