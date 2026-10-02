#!/usr/bin/env bash
# margin-events negative mutation controls (Ptyktos DoD Pillar 4).
#
# Protocol per mutant, matching webfold's tools/webfold/controls.sh:
#   BASELINE GREEN -> MUTANT RED -> RESTORE GREEN
#
# Each control injects one named fault into src/lib.rs, runs the named
# test, asserts the test FAILS, restores the file, then asserts it PASSES
# again. A mutant whose test still passes is rejected: it proves the test
# was vacuous.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "${ROOT_DIR}"

TARGET="services/events/src/lib.rs"
BACKUP="$(mktemp -t margin-events-control-XXXXXX.rs)"
cp "${TARGET}" "${BACKUP}"

cleanup() {
  if [[ -f "${BACKUP}" ]]; then
    cp "${BACKUP}" "${TARGET}"
    rm -f "${BACKUP}"
    echo "[cleanup] restored ${TARGET}"
  fi
}
trap cleanup EXIT INT TERM

# control <name> <test-name> <python-mutation-expr>
#
# The mutation expression receives the source path as $1 and must edit it
# in place, returning non-zero if the anchor text was not found.
control() {
  local name="$1" test_name="$2" mutation="$3"

  echo "--> Control: ${name} (must flip ${test_name} RED)"

  # BASELINE GREEN
  if ! cargo test -p margin-events "${test_name}" --quiet >/dev/null 2>&1; then
    echo "FAIL: ${name} — baseline is not GREEN before mutation" >&2
    return 1
  fi
  echo "    baseline GREEN ok"

  cp "${TARGET}" "${BACKUP}"
  python3 -c "${mutation}" "${TARGET}" || {
    echo "FAIL: ${name} — mutation anchor not found (test may be vacuous)" >&2
    cp "${BACKUP}" "${TARGET}"
    return 1
  }

  # MUTANT RED
  if cargo test -p margin-events "${test_name}" --quiet >/dev/null 2>&1; then
    echo "FAIL: ${name} — test ${test_name} still passed under mutation (vacuous test)" >&2
    cp "${BACKUP}" "${TARGET}"
    return 1
  fi
  echo "    mutant RED ok"

  # RESTORE GREEN
  cp "${BACKUP}" "${TARGET}"
  if ! cargo test -p margin-events "${test_name}" --quiet >/dev/null 2>&1; then
    echo "FAIL: ${name} — did not return to GREEN after restore" >&2
    return 1
  fi
  echo "    restore GREEN ok"
  echo "--> PASS: ${name}"
}

# ─────────────────────────────────────────────────────────────────────────────
# CONTROL 1: drop the content hash from the hcom key.
# Without the body hash every event of the same (session,kind,agent)
# collapses onto one ledger entry, so distinct transitions are lost.
# ─────────────────────────────────────────────────────────────────────────────
control "hcom-key-drops-body-hash" "different_bodies_produce_different_keys" '
import sys
p = sys.argv[1]
s = open(p).read()
anchor = "format!(\"{session_id}|{kind}|{agent_id}|{:016x}\", h.finish())"
if anchor not in s:
    sys.exit(1)
s = s.replace(anchor, "let _ = &mut h; format!(\"{session_id}|{kind}|{agent_id}\")")
open(p, "w").write(s)
'

# ─────────────────────────────────────────────────────────────────────────────
# CONTROL 2: break the dedup-by-construction property.
# Adding a per-call counter to the key makes replays of the same event
# grow the ledger instead of deduping — the exact double-count this
# surface exists to prevent.
# ─────────────────────────────────────────────────────────────────────────────
control "hcom-key-defeats-dedup" "identical_bodies_dedup_by_construction" '
import sys
p = sys.argv[1]
s = open(p).read()
anchor = "let mut h = DefaultHasher::new();\n    body.hash(&mut h);"
if anchor not in s:
    sys.exit(1)
s = s.replace(anchor, "let mut h = DefaultHasher::new();\n    body.hash(&mut h);\n    h.write_usize(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0));")
open(p, "w").write(s)
'

# ─────────────────────────────────────────────────────────────────────────────
# CONTROL 3: store the body as plaintext instead of hex.
# Breaks the conduit wire contract (value must be hex-encoded), which is
# what makes these events readable by conduit::hcom.
# ─────────────────────────────────────────────────────────────────────────────
control "lake-value-not-hex-encoded" "publish_round_trips_through_the_lake" '
import sys
p = sys.argv[1]
s = open(p).read()
anchor = "&hex_encode(body_text.as_bytes())"
if anchor not in s:
    sys.exit(1)
s = s.replace(anchor, "body_text.as_bytes()")
open(p, "w").write(s)
'

# ─────────────────────────────────────────────────────────────────────────────
# CONTROL 4: the URI no longer identifies the work order.
# A consumer subscribing to ptyktos://margin/<id>/<state> can no longer
# route an event back to its WorkOrder.
# ─────────────────────────────────────────────────────────────────────────────
control "uri-drops-workorder-id" "uri_uses_the_ptyktos_scheme" '
import sys
p = sys.argv[1]
s = open(p).read()
anchor = "format!(\"ptyktos://margin/{workorder_id}/{state}\")"
if anchor not in s:
    sys.exit(1)
s = s.replace(anchor, "format!(\"ptyktos://margin/{state}\")")
open(p, "w").write(s)
'

# ─────────────────────────────────────────────────────────────────────────────
# CONTROL 5: publish returns without writing to the lake.
# The caller believes the transition was recorded; nothing is durable.
# ─────────────────────────────────────────────────────────────────────────────
control "publish-skips-lake-write" "publish_round_trips_through_the_lake" '
import sys
p = sys.argv[1]
s = open(p).read()
anchor = "lake.set(&lake_key, &hex_encode(body_text.as_bytes()))\n                .map_err(EventError::Io)?;"
if anchor not in s:
    sys.exit(1)
s = s.replace(anchor, "let _ = (&lake, &lake_key);")
open(p, "w").write(s)
'

# ─────────────────────────────────────────────────────────────────────────────
# CONTROL 6: drift the hcom key format away from conduit's shape.
# The key-format guard is the test that catches this class of drift, so it
# must fail when the shape changes.
# ─────────────────────────────────────────────────────────────────────────────
control "hcom-key-format-drift" "key_format_matches_the_conduit_hcom_shape" '
import sys
p = sys.argv[1]
s = open(p).read()
anchor = "format!(\"{session_id}|{kind}|{agent_id}|{:016x}\", h.finish())"
if anchor not in s:
    sys.exit(1)
s = s.replace(anchor, "format!(\"{session_id}/{kind}/{agent_id}/{:016x}\", h.finish())")
open(p, "w").write(s)
'

echo
echo "margin-events mutation controls: all controls flipped RED and restored GREEN."