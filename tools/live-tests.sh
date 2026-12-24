#!/usr/bin/env bash
# Runs the live tests of hermes-client against two throwaway gateways. Needs HERMES_AGENT, see test-server/server.sh.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
port=${PORT:-18700}
server=$here/test-server/server.sh
root=${HLN_TMP:-/tmp/hermes-light-test}
trap '"$server" stop live; "$server" stop live-gated' EXIT
"$server" start live "$port" >/dev/null &
first=$!
# Access tokens that end after seconds let the tests watch a renewal.
TTL=12 "$server" start live-gated $((port + 10)) gated manual >/dev/null
wait "$first"

cd "$here/.."
export HLN_LIVE=$root/live/info.json HLN_LIVE_GATED=$root/live-gated/info.json
failed=0
${CARGO:-cargo} test -p hermes-client --test 'live_*' --no-fail-fast || failed=1
# This one kills the gateway, so it runs alone.
HLN_RESTART="$server restart live" ${CARGO:-cargo} test -p hermes-client --test live_reconnect a_gateway_crash || failed=1
exit $failed
