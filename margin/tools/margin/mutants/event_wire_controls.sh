#!/usr/bin/env bash
# margin-events negative mutation controls.
#
# Protocol per AGENTS.md Pillar 4: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
# A test that passes regardless of a mutant has zero evidentiary weight, so every
# invariant this crate claims gets a mutant that must turn the suite red.
#
# Each mutant is an explicit (find, replace) pair applied to the crate source.
# If the `find` text is absent the control ABORTS rather than silently passing:
# a control that cannot mutate anything is a vacuous control.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "${ROOT}"

TARGET="services/events/src/lib.rs"
BACKUP="$(mktemp)"
cp "${TARGET}" "${BACKUP}"
restore() { cp "${BACKUP}" "${TARGET}"; rm -f "${BACKUP}"; }
trap restore EXIT INT TERM

mutate() { # name, find-text, replace-text
    echo ""
    echo "############################################################"
    echo "# MUTANT: $1"
    echo "############################################################"
    cp "${BACKUP}" "${TARGET}"
    if ! FIND="$2" REPL="$3" python3 - <<'PY'
import os, sys
p = "services/events/src/lib.rs"
find = os.environ["FIND"]
repl = os.environ["REPL"]
s = open(p).read()
if find not in s:
    print(f"MUTANT TARGET NOT FOUND: {find!r} — control would be vacuous", file=sys.stderr)
    sys.exit(3)
open(p, "w").write(s.replace(find, repl, 1))
PY
    then
        echo "-> FAIL: could not apply mutant (control would be vacuous)" >&2
        exit 1
    fi
    if git diff --quiet -- "${TARGET}" 2>/dev/null; then
        echo "-> FAIL: mutant produced no diff (control would be vacuous)" >&2
        exit 1
    fi
    # A mutant that merely breaks the BUILD also turns the suite red, which is
    # not evidence that any test detects the fault. Require the mutant to
    # compile before accepting its RED as detection.
    if ! cargo check -p margin-events --tests --quiet >/dev/null 2>&1; then
        echo "-> FAIL: mutant does not compile; the red would be a build error, not detection" >&2
        restore; return 1
    fi

    if cargo test -p margin-events --quiet >/dev/null 2>&1; then
        echo "-> FAIL: mutant did NOT turn the suite red (vacuous test)" >&2
        cp "${BACKUP}" "${TARGET}"
        exit 1
    fi
    echo "-> PASS: mutant turned the suite RED"
    cp "${BACKUP}" "${TARGET}"
    if ! cargo test -p margin-events --quiet >/dev/null 2>&1; then
        echo "-> FAIL: suite did not return GREEN after restore" >&2
        exit 1
    fi
    echo "-> PASS: suite returned GREEN after restore"
}

echo "margin-events mutation control suite"
echo "BASELINE:"
cargo test -p margin-events --quiet >/dev/null
echo "-> PASS: baseline green"

# 1. URI scheme — the consumer-facing address. Break the scheme.
mutate "event URI scheme is ptyktos://" \
  'format!("ptyktos://margin/{workorder_id}/{state}")' \
  'format!("event://margin/{workorder_id}/{state}")'

# 2. URI composition — break the path order.
mutate "event URI path is <workorder>/<state>" \
  'format!("ptyktos://margin/{workorder_id}/{state}")' \
  'format!("ptyktos://margin/{state}/{workorder_id}")'

# 3. Dedup-by-content-hash — conduit's documented property that identical bodies
#    collapse. Remove the hash from the key.
mutate "hcom key includes the body hash" \
  'format!("{session_id}|{kind}|{agent_id}|{:016x}", h.finish())' \
  'format!("{session_id}|{kind}|{agent_id}")'

# 4. Key shape — session|kind|agent|hash. Drop the agent field.
mutate "hcom key is session|kind|agent|hash" \
  'format!("{session_id}|{kind}|{agent_id}|{:016x}", h.finish())' \
  'format!("{session_id}|{kind}|{:016x}", h.finish())'

# 5. Durable write — the whole point is the event lands in the lake.
mutate "publish writes to the lake" \
  'lake.set(&lake_key, &hex_encode(body_text.as_bytes()))
                .map_err(EventError::Io)?;' \
  'let _ = (&lake_key, &body_text);'

# 6. Collection name — must equal conduit's "hcom" or conduit reads nothing.
mutate "lake collection is hcom" \
  'pub const HCOM_COLLECTION: &str = "hcom";' \
  'pub const HCOM_COLLECTION: &str = "margin_events";'

# 7. Hex encoding — 2 lowercase chars per byte, as conduit's decoder expects.
mutate "hex encoding is lowercase" \
  'const HEX: &[u8; 16] = b"0123456789abcdef";' \
  'const HEX: &[u8; 16] = b"0123456789ABCDEF";'

# 8. Lake directory — $HCOM_LEDGER or ~/.syndesi/hcom.lake. If this drifts,
#    conduit and Margin write to different lakes and no event is ever shared.
mutate "hcom lake dir is HCOM_LEDGER or ~/.syndesi/hcom.lake" \
  'Path::new(&home).join(".syndesi").join("hcom.lake")' \
  'Path::new(&home).join(".margin").join("events.lake")'

echo ""
echo "############################################################"
echo "# ALL CONTROLS PASSED"
echo "############################################################"