#!/usr/bin/env bash
# Fetch read-only vendored references (not stored in git — see references/NOTES.md).
set -euo pipefail
cd "$(dirname "$0")/.."

fetch() { # fetch <owner/repo> <dir>
  if [ -d "references/$2/.git" ]; then
    echo "references/$2: already present"
  else
    echo "references/$2: cloning $1"
    git clone --depth 1 "https://github.com/$1" "references/$2"
  fi
}

fetch alphaXiv/OpenResearch OpenResearch
fetch ianalloway/solvent-agent solvent-agent
