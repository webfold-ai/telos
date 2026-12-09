#!/bin/sh
# Box gate for the Orca item 308 hook-install lane (sweep-308-hook-install).
# One release build of telos-hook, one test run of the same package, then the binary is staged into the mirror's
# sync-excluded .box dir for fetch. Full logs stay in .box so every count below traces to a file.
set -u
W="${BOXRUN_WORK:-.box}"
mkdir -p "$W"
echo "[gate] host=the-build-box cwd=$(basename "$(pwd)") target=${CARGO_TARGET_DIR:-?} jobs=${CARGO_BUILD_JOBS:-?} nice=$(ps -o ni= -p $$ | tr -d ' ')"
echo "[gate] start=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
cargo --version
rustc --version
echo "[gate] df -m / before: $(df -m / | tail -1)"

echo "[gate] === cargo build --release -p telos-hook"
S=$(date +%s)
cargo build --release -p telos-hook > "$W/build.log" 2>&1
RC_BUILD=$?
E=$(date +%s)
echo "[gate] build rc=$RC_BUILD wall=$((E - S))s log=$W/build.log ($(wc -l < "$W/build.log") lines)"
tail -n 6 "$W/build.log"

echo "[gate] === cargo test --release -p telos-hook"
S=$(date +%s)
cargo test --release -p telos-hook > "$W/test.log" 2>&1
RC_TEST=$?
E=$(date +%s)
echo "[gate] test rc=$RC_TEST wall=$((E - S))s log=$W/test.log ($(wc -l < "$W/test.log") lines)"
echo "[gate] --- per-binary results (from $W/test.log)"
grep -E '^\s*Running |^test result:' "$W/test.log"
echo "[gate] --- totals (summed over every 'test result' line)"
grep -E '^test result:' "$W/test.log" | awk '{ p += $4; f += $6; i += $8 } END { printf "passed=%d failed=%d ignored=%d\n", p, f, i }'
echo "[gate] --- r_x_table section"
awk '/Running .*r_x_table-/ { on = 1 } on && /^test result:/ { print; on = 0 }' "$W/test.log"
echo "[gate] --- failures, if any"
grep -nE 'FAILED|panicked|^failures:' "$W/test.log" | head -20

echo "[gate] === binary"
BIN="$CARGO_TARGET_DIR/release/telos-hook"
if [ -f "$BIN" ]; then
  cp "$BIN" "$W/telos-hook"
  sha256sum "$BIN" "$W/telos-hook"
  ls -l "$BIN"
  echo "[gate] target dir: $(du -sm "$CARGO_TARGET_DIR" | cut -f1) MB"
  echo "[gate] box ldd:"; ldd "$W/telos-hook"
  echo "[gate] box version line: $("$W/telos-hook" version)"
  echo "[gate] box harness version line: $("$W/telos-hook" harness version)"
  echo "[gate] box glibc: $(ldd --version | head -1)"
else
  echo "[gate] NO BINARY at $BIN"
fi
echo "[gate] df -m / after: $(df -m / | tail -1)"
echo "[gate] end=$(date -u +%Y-%m-%dT%H:%M:%SZ) rc_build=$RC_BUILD rc_test=$RC_TEST"
[ "$RC_BUILD" -eq 0 ] && [ "$RC_TEST" -eq 0 ]
