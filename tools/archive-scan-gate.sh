#!/usr/bin/env bash
# archive-scan-gate.sh <clone-dir> <ref> [<ref> ...]
#
# Publication gate for a PR-thread archive branch (or any ref) before a push:
# for each ref it extracts the tree with `git archive` and runs two instruments
# over it.
#
# 1. regex - GATING over the whole extracted tree. It counts the provider
#    live-key shapes a publication must never carry: Stripe live keys, GitHub
#    tokens, AWS access key ids, Stripe webhook secrets and Google API keys.
#    Every shape is assembled at run time from at least two pieces, so no
#    provider-shaped literal is written to disk. One number per shape goes to
#    stderr; their sum is the `regex=` field on stdout.
# 2. terredactal - `pii-svc scan` from the published image, run ONCE over the
#    whole tree with PII_NER=false (the secrets pass is deterministic; the NER
#    pass is what makes a 1,000+ file scan exceed a 600 s timeout). Its
#    credential-class findings (API_KEY, PRIVATE_KEY, JWT) are split by path:
#      - under an ARCHIVE DIRECTORY (pr/, issue/ by default, see ARCHIVE_DIRS)
#        they GATE and are printed as `terredactal=<n>`;
#      - everywhere else they are reported as `terredactal-advisory=<n>` and
#        do NOT gate. Reason: the source tree carries synthetic credentials in
#        tests and benches - fixtures, not secrets. The publication gate for
#        those is the regex leg above plus the repository's own secret
#        scanning and push protection.
#    The SECRET keyword=VALUE class and the PII classes are expected in PR text
#    and stay non-gating; the scan's by-type summary goes to stderr.
#
# It prints exactly one line per ref on stdout:
#   <ref> regex=<n> terredactal=<n> terredactal-advisory=<n> findings
# Counts only, never matched text. Exits 0 when `regex` and `terredactal` are
# both zero for every ref, 1 when any is above zero, 2 on usage, extraction, a
# failed counting leg or scan error (a timed-out or failed scan, or a leg that
# exits non-zero or prints a non-numeric count, is never read as a zero).
#
# Environment:
#   ARCHIVE_DIRS      space-separated archive directories (default: pr issue)
#   TERREDACTAL_IMAGE the Terredactal image (default below)
# Needs: git, python3, docker, and the Terredactal image on the machine it runs
# on.
set -u
if [ $# -lt 2 ]; then
  echo "usage: $0 <clone-dir> <ref> [<ref> ...]" >&2
  exit 2
fi
CLONE=$1
shift
IMG=${TERREDACTAL_IMAGE:-webfold/terredactal:v0.1.1}
ARCHIVE_DIRS=${ARCHIVE_DIRS:-"pr issue"}
export ARCHIVE_DIRS
TMPBASE=$(dirname "$CLONE")
TMP=$(mktemp -d "$TMPBASE/.archive-scan-gate.XXXXXX") || exit 2
STATUS=0
for ref in "$@"; do
  TREE=$TMP/tree
  mkdir -p "$TREE"
  if ! git -C "$CLONE" archive "$ref" 2>/dev/null | tar -x -C "$TREE"; then
    echo "$ref extract-failed"
    STATUS=2
    find "$TREE" -mindepth 1 -delete 2>/dev/null
    continue
  fi
  NFILES=$(find "$TREE" -type f | wc -l)
  if [ "$NFILES" -eq 0 ]; then
    echo "$ref empty-tree"
    STATUS=2
    continue
  fi

  # ---- instrument 1: provider live-key shapes, assembled at run time ----
  if ! REGEX=$(python3 - "$TREE" <<'PY'
import os
import re
import sys

gh_prefixes = ["gh" + "p_", "gh" + "o_", "gh" + "u_", "gh" + "s_"]
aws_prefixes = ["AK" + "IA", "AS" + "IA"]

patterns = [
    ("stripe-live", re.compile("sk_" + "live" + "_" + r"[0-9A-Za-z]{16,}")),
    ("github-token", re.compile(
        "(?:" + "|".join(re.escape(p) for p in gh_prefixes) + r")[A-Za-z0-9_]{36}")),
    ("aws-access-key-id", re.compile(
        "(?:" + "|".join(aws_prefixes) + r")[A-Z0-9]{16}")),
    ("stripe-webhook-secret", re.compile("wh" + "sec_" + r"[0-9A-Za-z]{24,}")),
    ("google-api-key", re.compile("AI" + "za" + r"[0-9A-Za-z_-]{35}")),
]

counts = {name: 0 for name, _pat in patterns}
for dirpath, _dirs, files in os.walk(sys.argv[1]):
    for name in files:
        try:
            with open(os.path.join(dirpath, name), "r",
                      encoding="utf-8", errors="replace") as fh:
                for line in fh:
                    for shape, pat in patterns:
                        counts[shape] += len(pat.findall(line))
        except OSError:
            pass
for shape, _pat in patterns:
    print("%s=%d" % (shape, counts[shape]), file=sys.stderr)
print(sum(counts.values()))
PY
  ); then
    echo "$ref regex-leg-failed"
    STATUS=2
    find "$TREE" -mindepth 1 -delete
    rmdir "$TREE" 2>/dev/null
    continue
  fi
  case "$REGEX" in
    ''|*[!0-9]*)
      echo "$ref regex-leg-failed"
      STATUS=2
      find "$TREE" -mindepth 1 -delete
      rmdir "$TREE" 2>/dev/null
      continue
      ;;
  esac

  # ---- instrument 2: Terredactal, once over the whole tree ----
  nice -n 10 timeout 900 docker run --rm -e PII_NER=false -v "$TREE":/scan:ro "$IMG" scan /scan >"$TMP/out" 2>"$TMP/err"
  RC=$?
  if [ "$RC" -ne 0 ] && [ "$RC" -ne 1 ]; then
    echo "$ref regex=$REGEX terredactal=unknown terredactal-advisory=unknown findings (scan rc=$RC)"
    tail -2 "$TMP/err" >&2
    STATUS=2
    find "$TREE" -mindepth 1 -delete
    rmdir "$TREE" 2>/dev/null
    continue
  fi

  # ---- split the credential-class findings by path ----
  read -r TERR TERR_ADV < <(python3 - "$TMP/out" <<'PY'
import os
import sys

classes = {"API_KEY", "PRIVATE_KEY", "JWT"}
prefixes = tuple(d.strip("/") + "/" for d in os.environ.get("ARCHIVE_DIRS", "pr issue").split())
gating = advisory = 0
with open(sys.argv[1], "r", encoding="utf-8", errors="replace") as fh:
    for line in fh:
        fields = line.split()
        if len(fields) < 2 or fields[1] not in classes:
            continue
        path = fields[0]
        if path.startswith("/scan/"):
            path = path[len("/scan/"):]
        if path.startswith(prefixes):
            gating += 1
        else:
            advisory += 1
print(gating, advisory)
PY
)
  TERR_BAD=0
  case "$TERR" in ''|*[!0-9]*) TERR_BAD=1 ;; esac
  case "$TERR_ADV" in ''|*[!0-9]*) TERR_BAD=1 ;; esac
  if [ "$TERR_BAD" -ne 0 ]; then
    echo "$ref terredactal-count-invalid"
    STATUS=2
    find "$TREE" -mindepth 1 -delete
    rmdir "$TREE" 2>/dev/null
    continue
  fi

  echo "$ref regex=$REGEX terredactal=$TERR terredactal-advisory=$TERR_ADV findings"
  tail -1 "$TMP/err" >&2
  if [ "$REGEX" -gt 0 ] || [ "$TERR" -gt 0 ]; then
    STATUS=1
  fi
  find "$TREE" -mindepth 1 -delete
  rmdir "$TREE" 2>/dev/null
done
find "$TMP" -mindepth 1 -delete
rmdir "$TMP" 2>/dev/null
exit $STATUS
