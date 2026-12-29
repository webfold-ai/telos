#!/usr/bin/env bash
set -euo pipefail
: "${TELOS_WORK:?absolute owner-managed workspace required}"
: "${TELOS_MODEL:?explicit provider/model required}"
[[ "$TELOS_WORK" == /* && -d "$TELOS_WORK" && ! -L "$TELOS_WORK" ]] || { echo "invalid workspace" >&2; exit 2; }
[[ "$TELOS_MODEL" == */* ]] || { echo "model must be provider/model" >&2; exit 2; }
umask 077
exec flock -n "$TELOS_WORK/.daemon-owner-lock" "${TELOS_RUNTIME_BINARY:-./target/release/telos-runtime}" daemon run --work "$TELOS_WORK" --events "$TELOS_WORK/events.jsonl" --mode guarded --model "$TELOS_MODEL" --max-ticks 1
