#!/bin/sh
# The standing run of the nested-description check (Operately task
# orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR).
#
# Runs the walk at the standing pace and files its output OUTSIDE the
# repository (the results directory below), then exits with the check's own
# status, so a timer or a cron line can gate on it: 1 a failing finding,
# 2 the walk could not be completed, 0 clean.
#
# Cost, stated: one full walk measured 6,669 interface calls (every record is
# read on its own, documents and links included) and ran 50 minutes at a 300 ms
# pause; at the standing pace of 500 ms between calls it scales to about 80
# minutes - roughly a third of the pace that refused an unrelated user of the
# same key while the review's walk ran at full speed. The user timer beside
# this script runs it weekly and states this cost beside it;
# NESTED_CHECK_DELAY_MS widens or narrows the pause for a one-off run.
#
# The results carry names, kinds, layer counts and lengths - and no part of
# any value; the check never prints one.
set -u

HERE=$(cd "$(dirname "$0")" && pwd)
CHECK="$HERE/nested_description_check.py"
DELAY_MS="${NESTED_CHECK_DELAY_MS:-500}"
RESULTS="${NESTED_CHECK_RESULTS_DIR:-$HOME/.cache/nested-description-check}"

STAMP=$(date -u +%Y-%m-%dT%H%M%SZ)
OUT="$RESULTS/walk-$STAMP.out"
ERR="$RESULTS/walk-$STAMP.err"
mkdir -p "$RESULTS"

echo "[nested-check] start=$STAMP delay_ms=$DELAY_MS results=$RESULTS"
python3 "$CHECK" --delay-ms "$DELAY_MS" --verbose >"$OUT" 2>"$ERR"
RC=$?
echo "[nested-check] rc=$RC stdout=$OUT stderr=$ERR"
if [ -s "$OUT" ]; then
    echo "[nested-check] findings:"
    cat "$OUT"
fi
tail -n 3 "$ERR"
exit $RC
