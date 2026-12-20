#!/bin/sh
# mesh-publish.sh - publish the telos-bridge MCP endpoint under its dialkey.
#
# Orca item 694 (Operately orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR),
# Slice B. The bridge's address is the workstation's NetBird address, which is
# not a public DNS name; consumers (the 0sec launcher) resolve
# `_telos-bridge._mcp` under this dialkey on wf-meshd instead of hardcoding it.
#
# The dialkey is a shared secret read from a 0400 file, never argv.
# `meshctl` is webfold-ai/transport's publisher/resolver (src/bin/meshctl.rs).
#
# Usage: mesh-publish.sh <dialkey-file> <listen ip:port> [relay-url]
set -eu
[ "$#" -ge 2 ] || { echo "usage: $0 <dialkey-file> <listen ip:port> [relay-url]" >&2; exit 2; }
ip=${2%:*}
port=${2##*:}
case $ip:$port in
  *[!0-9:.]*|*:) echo "listen must be ip:port, got $2" >&2; exit 2 ;;
esac
relay=${3:-http://10.7.46.25:6881}
exec meshctl publish \
  --dialkey-file "$1" \
  --ip "$ip" \
  --service _telos-bridge._mcp \
  --port "$port" \
  --meta path=/mcp \
  --relay "$relay"
