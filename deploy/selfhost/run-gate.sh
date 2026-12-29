#!/usr/bin/env bash
set -euo pipefail
: "${TELOS_TOKEN_FILE:?operator token file required}"
: "${TELOS_RECEIPTS:?durable receipt path required}"
: "${TELOS_CEDAR:?reviewed Cedar file required}"
: "${TELOS_ZEN:?reviewed ZEN file required}"
: "${TELOS_TENANT:?owner tenant UUID required}"
for path in "$TELOS_TOKEN_FILE" "$TELOS_CEDAR" "$TELOS_ZEN"; do [[ -f "$path" && -r "$path" ]] || { echo "missing configured input" >&2; exit 2; }; done
umask 077
exec "${TELOS_GATE_BINARY:-./target/release/telos-gate}" --listen 127.0.0.1:8099 --token-file "$TELOS_TOKEN_FILE" --receipts "$TELOS_RECEIPTS" --cedar "$TELOS_CEDAR" --zen "$TELOS_ZEN" --tenant "$TELOS_TENANT"
