#!/usr/bin/env bash
# A throwaway Hermes gateway with a mock model, for the live tests and for trying the window.
#
#   server.sh start NAME PORT [token|password|gated] [off|manual]     prints its info.json
#   server.sh restart NAME                                           kills the gateway like a crash, then starts it again
#   server.sh stop NAME
#
#   token      no login, a session token (the default)
#   password   a login is offered on a loopback address
#   gated      the login is enforced; access tokens live $TTL seconds (default 3600)
#   off|manual whether tools need an approval
#
# HERMES_AGENT   a checkout of NousResearch/hermes-agent, v1.1.0 or later
# HERMES_PYTHON  a Python that has its dependencies (default: $HERMES_AGENT/.venv/bin/python)
#
# Everything lives in $HLN_TMP/NAME (default /tmp/hermes-light-test). ~/.hermes is never touched.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
action=${1:-}
name=${2:-}
[[ $action =~ ^(start|restart|stop)$ && $name =~ ^[a-z0-9-]+$ ]] || { sed -n '2,18s/^# \{0,1\}//p' "$0"; exit 2; }
root=${HLN_TMP:-/tmp/hermes-light-test}/$name

# Every process of a server carries HLN_ROOT in its environment. That is how they are found again.
processes() {
  local pid
  for pid in $(pgrep -u "$(id -u)" . || true); do
    if tr '\0' '\n' 2>/dev/null <"/proc/$pid/environ" | grep -qxF "HLN_ROOT=$root"; then echo "$pid"; fi
  done
}

stop() {
  local signal pids
  for signal in TERM KILL; do
    pids=$(processes)
    [ -n "$pids" ] || break
    # shellcheck disable=SC2086
    kill -$signal $pids 2>/dev/null || true
    for _ in $(seq 20); do [ -z "$(processes)" ] && break; sleep 0.1; done
  done
  rm -rf "$root"
}

# Starts the gateway of $root with the environment it was given first, and waits until it answers.
serve() {
  local pid port
  port=$(cat "$root/port")
  cd "$root"
  mapfile -d '' -t clean <environment
  setsid env -i "${clean[@]}" "$(cat python)" -m hermes_cli.main serve --host 127.0.0.1 --port "$port" >>serve.log 2>&1 </dev/null &
  pid=$!
  for _ in $(seq 300); do
    curl -sf -o /dev/null "http://127.0.0.1:$port/api/status" && return
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.2
  done
  echo "the server did not start:" >&2
  tail -40 serve.log >&2
  return 1
}

case $action in
  stop) stop; exit ;;
  restart)
    for pid in $(processes); do
      grep -qz mock_llm "/proc/$pid/cmdline" || kill -KILL "$pid" 2>/dev/null || true
    done
    sleep 1
    serve
    exit
    ;;
esac

port=${3:?usage: server.sh start NAME PORT}
auth=${4:-token}
approvals=${5:-off}
: "${HERMES_AGENT:?a checkout of hermes-agent}"
python=${HERMES_PYTHON:-$HERMES_AGENT/.venv/bin/python}
stop
for used in "$port" $((port + 1)); do
  if (exec 3<>"/dev/tcp/127.0.0.1/$used") 2>/dev/null; then echo "port $used is in use" >&2; exit 1; fi
done
home=$root/home/.hermes
token=$(head -c 24 /dev/urandom | base64 | tr '+/' '-_')
mkdir -p "$home"

cat >"$home/config.yaml" <<Y
model: {default: mock-model, provider: custom, base_url: "http://127.0.0.1:$((port + 1))/v1", context_length: 64000}
custom_providers: [{name: Mock, base_url: "http://127.0.0.1:$((port + 1))/v1", key_env: OPENAI_API_KEY}]
auxiliary: {title_generation: {enabled: false}}
approvals: {mode: "$approvals"}
onboarding: {run: false}
Y
case $auth in
  token) ;;
  password) cat >>"$home/config.yaml" <<Y ;;
dashboard: {basic_auth: {username: tester, password: test-pass-1234}, public_url: "http://127.0.0.1:$port"}
Y
  # A public address that is not a loopback one is what makes the server enforce the login.
  gated) cat >>"$home/config.yaml" <<Y ;;
dashboard: {basic_auth: {username: tester, password: test-pass-1234, secret: "0123456789abcdef0123456789abcdef", session_ttl_seconds: ${TTL:-3600}}, public_url: "https://hln.test:$((port + 3))/hermes"}
Y
  *) echo "unknown sign-in: $auth" >&2; exit 2 ;;
esac
echo OPENAI_API_KEY=mock-key >"$home/.env"

echo "$port" >"$root/port"
echo "$python" >"$root/python"
environment=("PATH=$PATH" "USER=$(id -un)" LANG=C.UTF-8 "HOME=$root/home" "HERMES_HOME=$home" "HLN_ROOT=$root" "PYTHONPATH=$HERMES_AGENT")
[ "$auth" = token ] && environment+=("HERMES_DASHBOARD_SESSION_TOKEN=$token")
printf '%s\0' "${environment[@]}" >"$root/environment"
cd "$root"
setsid env -i "${environment[@]}" "$python" "$here/mock_llm.py" $((port + 1)) >mock.log 2>&1 </dev/null &
serve
printf '{"url":"http://127.0.0.1:%s","auth":"%s","token":"%s","username":"tester","password":"test-pass-1234","home":"%s","log":"%s"}\n' \
  "$port" "$auth" "$token" "$home" "$root/serve.log" | tee info.json
