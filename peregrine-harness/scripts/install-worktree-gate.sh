#!/bin/sh
# Opt-in: install only the pre-commit gate. Refuse existing hooks; preserve LFS pre-push.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
hook=$(git rev-parse --git-path hooks/pre-commit)
if [ -n "$(git config --get core.hooksPath || :)" ]; then
  echo 'Existing core.hooksPath: install scripts/hooks/pre-commit there manually; not changing it.' >&2
  exit 1
fi
if [ -e "$hook" ]; then
  echo "Existing hook at $hook: refusing to overwrite it." >&2
  exit 1
fi
mkdir -p "$(dirname "$hook")"
cp "$root/scripts/hooks/pre-commit" "$hook"
chmod +x "$hook"
echo "Installed $hook (pre-push/LFS unchanged)."
