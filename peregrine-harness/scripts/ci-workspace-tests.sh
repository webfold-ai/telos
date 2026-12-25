#!/bin/sh
# The workspace test gate: run every workspace member's tests, one member at a
# time. Called by .github/workflows/ci.yml ("cargo test (workspace, no network)").
#
# Why a script and not an inline `cargo test --workspace --lib`:
#   * `--lib` builds no integration test (tests/), no bin target and no example,
#     so a test target that does not compile ships green. Master carried four
#     such rots for weeks (Orca item 283) while this gate reported success.
#   * `--locked` makes a stale Cargo.lock a failure instead of a silent
#     re-resolution that hides a dependency change from review.
#
# Why ONE PACKAGE AT A TIME instead of `cargo test --workspace`:
#   A single workspace test build of this tree reaches about 8.2 GB of cargo
#   target, so the build box cannot run the whole workspace as one command.
#   Each member still builds every one of its test targets (lib, bins,
#   integration tests, examples, doctests) before running them, so a target
#   that does not compile still fails the gate; only the peak footprint is
#   bounded to one member. Every member shares the same target dir
#   (CARGO_TARGET_DIR when set, else ./target), so dependencies compile once.
#   After each member its own artifacts are removed (`cargo clean -p`), so the
#   shared dir holds dependencies plus at most one member: the walk's peak is
#   printed and checked against TARGET_CAP_MB (default 8000) instead of growing
#   to the 10,415 MB the uncapped walk measured.
#
# ENVIRONMENT ROWS: a member whose system dependency is absent (bwrap for the
# audit sandbox, the xkbcommon development libraries for the GUI target, a
# Postgres store for the engine) is NOT run and is NOT a pass. It is printed as
#   ENV-SKIPPED <member>: <missing dependency>
# and counted separately. The script exits non-zero when any row was skipped
# unless --allow-env-skip is given, so a developer machine can pass while CI
# (which supplies all three) still enforces them.
#
# Members are read from `cargo metadata --no-deps` -- the workspace's own answer
# to "what is a member" -- so a Cargo.toml edit cannot silently drop one from
# the gate. Each member's output is kept under
# $CARGO_TARGET_DIR/ci-workspace-tests/<member>.log; the exit status is non-zero
# when any member fails, any environment row was skipped without
# --allow-env-skip, or the target peak exceeded the cap.
set -eu
cd "$(dirname "$0")/.."

allow_env_skip=0
for arg in "$@"; do
	case "$arg" in
	--allow-env-skip) allow_env_skip=1 ;;
	*)
		echo "unknown argument: $arg" >&2
		exit 2
		;;
	esac
done

: "${CARGO_TARGET_DIR:=$PWD/target}"
export CARGO_TARGET_DIR
: "${TARGET_CAP_MB:=8000}"
logdir="$CARGO_TARGET_DIR/ci-workspace-tests"
mkdir -p "$logdir"

members=$(cargo metadata --locked --no-deps --format-version 1 |
	python3 -c 'import json,sys; print("\n".join(p["name"] for p in json.load(sys.stdin)["packages"]))')
[ -n "$members" ] || {
	echo "no workspace members found" >&2
	exit 1
}

# The member's missing system dependency, or nothing when it can run here.
# Keep in sync with the CI job's service/package list in .github/workflows/ci.yml.
env_missing() {
	case "$1" in
	peregrine-audit-sandbox)
		command -v bwrap >/dev/null 2>&1 || echo "bwrap (Debian/Ubuntu package: bubblewrap)"
		;;
	peregrine-ui)
		if command -v cc >/dev/null 2>&1; then
			probe="$logdir/.xkb-probe-$$.c"
			printf 'int main(void){return 0;}\n' >"$probe"
			if ! cc "$probe" -lxkbcommon -lxkbcommon-x11 -o /dev/null 2>/dev/null; then
				echo "libxkbcommon-dev libxkbcommon-x11-dev (link: -lxkbcommon -lxkbcommon-x11)"
			fi
			rm -f "$probe"
		elif ! ldconfig -p 2>/dev/null | grep -q 'libxkbcommon\.so'; then
			echo "libxkbcommon-dev libxkbcommon-x11-dev (link: -lxkbcommon -lxkbcommon-x11)"
		fi
		;;
	peregrine-engine)
		# The engine's integration tests assemble a synced profile, which opens
		# the store at PEREGRINE_STORE_URL (default: local postgres).
		url="${PEREGRINE_STORE_URL:-postgres://peregrine:peregrine@127.0.0.1:5432/peregrine}"
		case "$url" in
		postgres://* | postgresql://*) ;;
		*)
			echo "a Postgres store (PEREGRINE_STORE_URL is not a postgres URL)"
			return
			;;
		esac
		hostport=$(printf '%s' "$url" | sed -e 's|^[a-z]*://||' -e 's|.*@||' -e 's|/.*||')
		host=${hostport%%:*}
		port=${hostport##*:}
		if [ "$port" = "$hostport" ]; then port=5432; fi
		if ! python3 - "$host" "$port" <<'PY' 2>/dev/null
import socket, sys
s = socket.socket()
s.settimeout(3)
try:
    s.connect((sys.argv[1], int(sys.argv[2])))
except OSError:
    sys.exit(1)
PY
		then
			echo "a Postgres store at $host:$port (PEREGRINE_STORE_URL; TCP-only probe)"
		fi
		;;
	esac
	return 0
}

# The peak is the walk's own GROWTH over whatever the target dir already held:
# a re-used dir starts above zero, and `cargo clean -p` cannot undo another
# lane's artifacts, so an absolute reading would misreport the run.
baseline=$(du -sm "$CARGO_TARGET_DIR" | cut -f1)
printf 'TARGET BASELINE %s MB\n' "$baseline"

failed=""
skipped=""
passed=0
peak=0
for pkg in $members; do
	log="$logdir/$pkg.log"
	printf '==> %s\n' "$pkg"
	missing=$(env_missing "$pkg")
	if [ -n "$missing" ]; then
		skipped="$skipped $pkg"
		printf '    ENV-SKIPPED %s: %s\n' "$pkg" "$missing"
		printf 'ENV-SKIPPED %s: %s\n' "$pkg" "$missing" >"$log"
		continue
	fi
	if cargo test --locked -p "$pkg" --no-fail-fast >"$log" 2>&1; then
		status=ok
		passed=$((passed + 1))
	else
		status=FAILED
		failed="$failed $pkg"
	fi
	results=$(grep '^test result:' "$log" | tr '\n' ' ') || true
	printf '    %s %s\n' "$status" "$results"
	[ "$status" = ok ] || grep -E '^(error(\[|:)|failures:)' "$log" | head -n 20 || true
	size=$(du -sm "$CARGO_TARGET_DIR" | cut -f1)
	delta=$((size - baseline))
	if [ "$delta" -gt "$peak" ]; then peak=$delta; fi
	# Keep the shared target at one member's footprint, not the whole walk's.
	cargo clean -p "$pkg" >/dev/null 2>&1 || true
done

count_words() { printf '%s\n' $1 | grep -c . || true; }
printf 'members: %s passed, %s failed, %s env-skipped\n' \
	"$passed" "$(count_words "$failed")" "$(count_words "$skipped")"
printf 'TARGET PEAK %s MB over the %s MB baseline (cap %s MB)\n' "$peak" "$baseline" "$TARGET_CAP_MB"

rc=0
if [ -n "$failed" ]; then
	printf 'FAILED:%s\n' "$failed" >&2
	rc=1
fi
if [ -n "$skipped" ]; then
	if [ "$allow_env_skip" -eq 1 ]; then
		printf 'ENV-SKIPPED (allowed):%s\n' "$skipped" >&2
	else
		printf 'ENV-SKIPPED (not allowed; pass --allow-env-skip to accept):%s\n' "$skipped" >&2
		rc=1
	fi
fi
if [ "$peak" -gt "$TARGET_CAP_MB" ]; then
	printf 'TARGET-CAP: peak %s MB over baseline exceeds %s MB\n' "$peak" "$TARGET_CAP_MB" >&2
	rc=1
fi
[ "$rc" -eq 0 ] || exit "$rc"
printf 'all %s workspace members passed\n' "$(printf '%s\n' "$members" | wc -l)"
