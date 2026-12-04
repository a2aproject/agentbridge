# Resolves the released binaries the demos run (docs/content/install.md).
# Override with AGENTBRIDGE=/path/to/agentbridge and SHADICTL=/path/to/shadictl.
AB="${AGENTBRIDGE:-$(command -v agentbridge || true)}"
SHADICTL="${SHADICTL:-$(command -v shadictl || true)}"
[ -n "$AB" ] && [ -x "$AB" ] || {
  echo "agentbridge not found: install a release (docs/content/install.md) or set AGENTBRIDGE=/path/to/agentbridge" >&2
  exit 1
}
AB="$(cd "$(dirname "$AB")" && pwd)/$(basename "$AB")"
