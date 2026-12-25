#!/bin/bash
#
# The remote half of run_checks.py: check the base machine and every mutant.
# Runs inside the build container. EVERYSTATE_BIN and SEAM_WORK come from the
# environment; nothing here is drawn by hand.
--
set -u
: "${EVERYSTATE_BIN:?}"
: "${SEAM_WORK:?}"
cd "$SEAM_WORK"

fail=0
"$EVERYSTATE_BIN" Seam.tla > base.log 2>&1
base=$?
echo "BASE_EXIT=$base"
tail -4 base.log
[ "$base" -eq 0 ] || fail=1

while IFS=$'\t' read -r control invariant; do
  "$EVERYSTATE_BIN" -config "mutants/$control.cfg" Seam.tla > "mutants/$control.log" 2>&1
  rc=$?
  if grep -q "Invariant $invariant is violated" "mutants/$control.log"; then
    echo "MUTANT $control -> $invariant violated (exit $rc) OK"
  else
    echo "MUTANT $control -> expected $invariant, NOT violated (exit $rc) BAD"
    fail=1
  fi
done < mutants.tsv

for v in stage auditPath exemption monitors; do
  "$EVERYSTATE_BIN" -dump "projected:$v" "$v.json" Seam.tla > "dump-$v.log" 2>&1
  echo "DUMP $v exit=$?"
done

exit "$fail"
