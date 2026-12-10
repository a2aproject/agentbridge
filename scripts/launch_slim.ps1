# Copyright AGNTCY Contributors (https://github.com/agntcy)
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0

$ErrorActionPreference = 'Stop'

$rootDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

if (-not $env:AGENTBRIDGE_TMP_DIR) {
	$env:AGENTBRIDGE_TMP_DIR = if ($env:SHADI_TMP_DIR) { $env:SHADI_TMP_DIR } else { Join-Path $rootDir '.tmp' }
}
if (-not $env:SLIM_ENDPOINT) {
	$env:SLIM_ENDPOINT = '127.0.0.1:47357'
}

Set-Location $rootDir

# The repo-local default differs from the binary's (~/.agntcy/agentbridge),
# so name the directory to generate into instead of a bare "not found".
$certDir = [System.IO.Path]::Combine($rootDir, $env:AGENTBRIDGE_TMP_DIR, 'agentbridge-slim-mtls')
if (-not $env:SLIM_SERVER_TLS_CERT -and -not (Test-Path -LiteralPath (Join-Path $certDir 'server.crt') -PathType Leaf)) {
	Write-Error "server cert not found at $(Join-Path $certDir 'server.crt'). Run: bash tools/generate_slim_mtls_certs.sh `"$certDir`""
}
cargo run -p agntcy-agentbridge-cli -- slim start-node