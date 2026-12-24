#!/usr/bin/env bash
# Runs the Linux window on a virtual screen, feeds it driver commands, and takes a picture at the end:
#
#   cargo build -p hermes-light --features driver
#   tools/ui.sh OUT.png <<'X'
#   find label:"Send"
#   type hello
#   key enter
#   shot /tmp/while-answering.png
#   X
#
# Commands are those of the gpui-kit driver (type, key, click X Y, scroll, find, frame); "shot FILE" takes one more picture.
# HERMES_LIGHT_DATA  data folder (default: a new empty one)       SIZE  window size (default 1280x820)
# BIN                the program (default target/debug)            WARM  seconds before the first command (default 1.5)
# Needs Xvfb, ffmpeg, python3 and a software Vulkan driver (mesa-vulkan-drivers).
set -euo pipefail

out=${1:?usage: ui.sh OUT.png < commands}
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${BIN:-${CARGO_TARGET_DIR:-$root/target}/debug/hermes-light-native}
size=${SIZE:-1280x820}
work=$(mktemp -d)
export HERMES_LIGHT_DATA=${HERMES_LIGHT_DATA:-$work/data}
mkdir -p "$HERMES_LIGHT_DATA"

exec 3<&0
Xvfb -displayfd 4 -screen 0 1600x1000x24 4>"$work/display" >/dev/null 2>&1 3<&- &
screen=$!
app=
trap 'kill $app $screen 2>/dev/null || true; wait 2>/dev/null || true; rm -rf "$work"' EXIT
for _ in $(seq 50); do [ -s "$work/display" ] && break; sleep 0.1; done
DISPLAY=:$(cat "$work/display")
export DISPLAY

RUST_LOG=${RUST_LOG:-warn,gpui=error} GPUI_KIT_DRIVER=socket:$work/driver GPUI_KIT_DRIVER_SIZE=$size \
  "$bin" >"$work/log" 2>&1 3<&- &
app=$!

python3 -I - "$work/driver" "$size" "$out" "${WARM:-1.5}" <<'PY' || { tail -20 "$work/log" >&2; exit 1; }
import os, socket, subprocess, sys, time

path, size, out, warm = sys.argv[1:]
width, height = size.split("x")


def shot(name):
    crop = f"crop={width}:{height}:(in_w-{width})/2:(in_h-{height})/2"
    grab = ["-f", "x11grab", "-video_size", "1600x1000", "-i", os.environ["DISPLAY"], "-frames:v", "1", "-vf", crop]
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *grab, name], check=True, stdin=subprocess.DEVNULL)


end = time.time() + 20
while not os.path.exists(path):
    if time.time() > end:
        sys.exit("the program did not start; was it built with --features driver?")
    time.sleep(0.1)
driver = socket.socket(socket.AF_UNIX)
driver.connect(path)
lines = driver.makefile("rw")
time.sleep(float(warm))
for line in os.fdopen(3):
    line = line.rstrip("\n")
    if line.startswith("shot "):
        shot(line[5:])
    elif line.strip():
        lines.write(line + "\n")
        lines.flush()
        answer = lines.readline().strip()
        if '"ok":true' not in answer or line.startswith("find"):
            print(line[:80], "->", answer[:1500], flush=True)
shot(out)
PY
