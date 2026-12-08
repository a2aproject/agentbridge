# Copyright AGNTCY Contributors (https://github.com/agntcy)
# SPDX-License-Identifier: Apache-2.0

class Agentbridge < Formula
  desc "CLI binary for the agentbridge general-purpose agent interconnect."
  homepage "https://github.com/agntcy/agentbridge"
  version "0.8.0"
  license "Apache-2.0"
  head "https://github.com/agntcy/agentbridge.git", branch: "main"

  on_macos do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.0/agentbridge-v0.8.0-aarch64-apple-darwin.tar.gz"
      sha256 "8b779dbdada8f7a0e94193431aa4fbd9c712c6ece057c963611017be28141513"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.0/agentbridge-v0.8.0-x86_64-apple-darwin.tar.gz"
      sha256 "64aac29f302660cc1d54fabe8500509151a393f87a03f958991005af2bb4038b"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.0/agentbridge-v0.8.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "6bf8d69bb6bff0476f73728beabef54012f870a221086dc176b7a56ceb8abe42"
    end

    on_intel do
      url "https://github.com/agntcy/agentbridge/releases/download/agntcy-agentbridge-cli-v0.8.0/agentbridge-v0.8.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "5f582703f7011f8ccae267e05ed9dec8e57a1fae6829ccf9352bdcaff85dae84"
    end
  end

  def install
    bin.install "agentbridge"
  end

  test do
    assert_match "agentbridge", shell_output("#{bin}/agentbridge --help")
  end
end
