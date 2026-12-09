#!/usr/bin/env bash
# Margin → Mattermost/Slack digest.
# Prints the dashboard's /markdown digest. Wire to a cron or incoming webhook:
#
#   # Mattermost incoming webhook:
#   curl -s -X POST -H 'Content-Type: application/json' \
#     -d "{\"channel\":\"<channel>\",\"text\":\"$(bash "$0" | jq -Rs .)\"}" \
#     "$MATTERMOST_WEBHOOK_URL"
#
#   # Or via hermes (this VM):  hermes send mattermost <channel> --text "$(bash "$0")"
set -euo pipefail
PORT="${PORT:-3210}"
exec curl -sf "http://localhost:${PORT}/markdown"
