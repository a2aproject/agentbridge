#!/usr/bin/env bash
# Copyright A2A Contributors (https://github.com/a2aproject)
# SPDX-License-Identifier: Apache-2.0
set -euo pipefail

# Only skip Rust checks for a known, nonempty docs-only diff. Callers that
# always build on merge groups, pushes or manual runs supply no SHAs.
workspace=true
if [[ -n ${BASE_SHA:-} && -n ${HEAD_SHA:-} ]]; then
  range="$BASE_SHA...$HEAD_SHA"
  # --quiet returns 1 for changes, 0 for an empty diff, and >1 on error.
  status=0
  git diff --quiet "$range" -- || status=$?
  # Check both sides of renames, including source files moved under docs/.
  if [[ $status == 1 ]] && git diff --quiet --no-renames "$range" -- \
    ':(exclude,glob)docs/**' \
    ':(exclude,glob)**/*.md' \
    ':(exclude,glob).github/CODEOWNERS' \
    ':(exclude,glob).gitignore' \
    ':(exclude,glob).github/ISSUE_TEMPLATE/**'; then
    workspace=false
  fi
fi
echo "workspace=$workspace" >>"$GITHUB_OUTPUT"
