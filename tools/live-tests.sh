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
tests=("${CARGO:-cargo}" test -p hermes-client --no-fail-fast)
failed=0
"${tests[@]}" --test 'live_*' -- --skip token_connect_and_lists || failed=1
# These two need the server for themselves: one expects its chat to be the newest, the other kills the gateway.
"${tests[@]}" --test live_chats token_connect_and_lists || failed=1
HLN_RESTART="$server restart live" "${tests[@]}" --test live_reconnect a_gateway_crash || failed=1
if [ $failed = 1 ]; then tail -n 60 "$root"/live*/serve.log; fi
exit $failed
