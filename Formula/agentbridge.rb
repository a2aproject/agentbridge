# Copyright AGNTCY Contributors (https://github.com/agntcy)
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/a2aproject/agentbridge"
  version "0.9.0"
  license "Apache-2.0"
  head "https://github.com/a2aproject/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.9.0/agentbridge-v0.9.0-aarch64-apple-darwin.tar.gz"
      sha256 "ef87aa27e2aadbacef5c12ad50d8de48fb5feecad12f74d49ed9a9f317a8666d"
    end

    on_intel do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.9.0/agentbridge-v0.9.0-x86_64-apple-darwin.tar.gz"
      sha256 "8ea2a50669c2e18eec50881a9bce21861298fbb628c4c0de1f558b7ffcd0f0b8"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.9.0/agentbridge-v0.9.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "8c13add078b9c9dac9a5d40f2189511851764848b1fb0bf87708c0d0100cf6dc"
    end

    on_intel do
      url "https://github.com/a2aproject/agentbridge/releases/download/agntcy-agentbridge-cli-v0.9.0/agentbridge-v0.9.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "663b7c3aaab82d7cca3c79f11830fbd1523c9e30240f25922b868136561282ed"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
