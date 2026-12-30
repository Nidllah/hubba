#!/usr/bin/env bash
# Two pretend computers that run hubba with invented data, on screens nobody sees.
# For trying hubba out in a throwaway Linux container (Ubuntu or Debian, x64).
#
#   review.sh setup              everything: packages, hubba, data, start, first picture
#   review.sh start | stop       both computers ("desk" and "laptop", paired)
#   review.sh reset              throw the data away, make it again, start
#   review.sh newcomer           a third computer, "new", with an empty hubba: the very first start
#   review.sh shot NAME          picture of the desk computer: $KIT/shots/NAME.png
#   review.sh click X Y [BUTTON] also: move X Y, drag X1 Y1 X2 Y2, wheel up|down [TIMES]
#   review.sh type TEXT          also: key ctrl+k, key Escape
#   review.sh size W H           make the window another size
#   review.sh mcp TOOL [JSON]    call one of the tools an AI has, e.g. mcp tasks_list_boards
#   review.sh log                what hubba printed
#
# Put ON=laptop (or ON=new) in front to do it on another computer.
# Several demos on one machine: give each its own KIT=/tmp/name and SCREEN=101 (111, 121 ...).
# HUBBA_BIN=/path/to/hubba uses your own build instead of the released one.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
KIT="${KIT:-/tmp/hubba-review}"
BIN="${HUBBA_BIN:-$KIT/hubba}"
RELEASE=https://github.com/Nidllah/hubba/releases/download/build-43/hubba-linux-x64
SHA=a832094f51269e8c44e3a7b903c8919a9c465dd166ad17d51cd55904c7e04c24
ON="${ON:-desk}"
SCREEN="${SCREEN:-91}" # and the two after it
mkdir -p "$KIT/shots"

screen() { case "$1" in desk) echo ":$SCREEN" ;; laptop) echo ":$((SCREEN + 1))" ;; new) echo ":$((SCREEN + 2))" ;; *) echo "no computer '$1'" >&2; exit 1 ;; esac; }
name() { case "$1" in desk) echo "Desk PC" ;; laptop) echo "Travel laptop" ;; new) echo "New PC" ;; esac; }
x() { DISPLAY="$(screen "$ON")" "$@"; }
window() { x xdotool search --onlyvisible --name '^hubba$' | tail -n 1; }

packages() {
  local missing=() p
  for p in xvfb xdotool x11-utils imagemagick curl python3 libgl1-mesa-dri libegl1 libxkbcommon-x11-0; do
    dpkg -s "$p" >/dev/null 2>&1 || missing+=("$p")
  done
  [ ${#missing[@]} = 0 ] && return
  local root=(); [ "$(id -u)" = 0 ] || root=(sudo)
  "${root[@]}" apt-get update -qq || true
  "${root[@]}" env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "${missing[@]}" >/dev/null
}

get_hubba() {
  [ -n "${HUBBA_BIN:-}" ] && return
  if ! echo "$SHA  $BIN" | sha256sum -c --quiet >/dev/null 2>&1; then
    curl -fsSL --retry 3 "$RELEASE" -o "$BIN"
    echo "$SHA  $BIN" | sha256sum -c --quiet
  fi
  chmod +x "$BIN"
}

run() { # one computer's window
  local c="$1" d; d="$(screen "$c")"
  mkdir -p "$KIT/$c/home/Documents" "$KIT/$c/home/Pictures"
  if ! DISPLAY="$d" xdpyinfo >/dev/null 2>&1; then
    setsid Xvfb "$d" -screen 0 1600x1000x24 >/dev/null 2>&1 &
    echo $! >"$KIT/$c/xvfb.pid"
    for _ in $(seq 50); do DISPLAY="$d" xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
  fi
  env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS DISPLAY="$d" HOME="$KIT/$c/home" COMPUTERNAME="$(name "$c")" \
    HUBBA_DATA_DIR="$KIT/$c/data" WGPU_BACKEND=gl setsid "$BIN" >>"$KIT/$c/log.txt" 2>&1 &
  echo $! >"$KIT/$c/hubba.pid"
}

wait_window() {
  for _ in $(seq 150); do [ -n "$(ON="$1" window 2>/dev/null)" ] && return; sleep 0.2; done
  echo "the window of $1 didn't open:" >&2; tail -n 20 "$KIT/$1/log.txt" >&2; exit 1
}

quit() {
  local pid
  pid="$(cat "$KIT/$1/hubba.pid" 2>/dev/null)" || return 0
  kill "$pid" 2>/dev/null || true
  for _ in $(seq 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
  rm -f "$KIT/$1/hubba.pid"
}

start() {
  local c
  for c in desk laptop; do run "$c"; done
  for c in desk laptop; do wait_window "$c"; done
  for c in desk laptop; do ON="$c" size 1440 900; done
}

stop() { quit desk; quit laptop; quit new; }

newcomer() {
  quit new
  rm -rf "$KIT/new"
  mkdir -p "$KIT/new/data"
  echo '{"check_updates": false}' >"$KIT/new/data/settings.json"
  run new; wait_window new
  sleep 1; ON=new size 1440 900
  ON=new shot newcomer
}

reset() {
  stop
  rm -rf "$KIT/desk/data" "$KIT/laptop/data"
  python3 "$HERE/demo.py" "$KIT/desk/data"
  mkdir -p "$KIT/laptop/data"
  echo '{"check_updates": false}' >"$KIT/laptop/data/settings.json"
  # The first start gives each computer its identity; then they are made to know each other.
  start; sleep 4; stop
  python3 "$HERE/pair.py" "$KIT/desk/data" "$KIT/laptop/data"
  start; sleep 6
  # The card that asks "A or B?" gets a picture, like one the AI took.
  local key
  key="$(mcp tasks_list_tasks '{"board": "Larder", "query": "icons only"}' | sed -n 's/.*"key": "\(.*\)".*/\1/p' | head -n 1)"
  [ -z "$key" ] || mcp tasks_add_image "{\"id\": \"$key\", \"path\": \"$(shot picture)\"}" >/dev/null
}

size() { x xdotool windowmove "$(window)" 0 0 windowsize "$(window)" "$1" "$2"; sleep 0.7; }
focus() { x xdotool windowfocus "$(window)" 2>/dev/null || true; }

shot() {
  sleep 0.6
  x import -window "$(window)" "$KIT/shots/$1.png"
  echo "$KIT/shots/$1.png"
}

mcp() {
  HUBBA_DATA_DIR="$KIT/$ON/data" HOME="$KIT/$ON/home" python3 - "$BIN" "$1" "${2:-{\}}" <<'PY'
import json, subprocess, sys
exe, tool, args = sys.argv[1:]
calls = [{"method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "review", "version": "1"}}},
         {"method": "tools/call", "params": {"name": tool, "arguments": json.loads(args)}}]
lines = "".join(json.dumps({"jsonrpc": "2.0", "id": i, **c}) + "\n" for i, c in enumerate(calls))
out = subprocess.run([exe, "mcp"], input=lines, capture_output=True, text=True).stdout.splitlines()
answer = json.loads(out[-1])
print(answer["result"]["content"][0].get("text", "(a picture)") if "result" in answer else answer)
PY
}

setup() {
  packages; get_hubba; reset
  echo "hubba: $("$BIN" --version)"
  shot first
  case "$(mcp devices_list_devices)" in
    *'"connected": true'*) echo "the two computers are connected" ;;
    *) echo "NOTE: the two computers are not connected (the Devices page shows less; the rest works)" ;;
  esac
  echo "SETUP OK"
}

cmd="${1:-help}"; shift || true
case "$cmd" in
  setup | start | stop | reset | newcomer | shot | size | mcp) "$cmd" "$@" ;;
  move) x xdotool mousemove "$1" "$2" ;;
  click) focus; x xdotool mousemove "$1" "$2"; sleep 0.15; x xdotool click "${3:-1}"; sleep 0.3 ;;
  drag)
    focus; x xdotool mousemove "$1" "$2"; sleep 0.15; x xdotool mousedown 1; sleep 0.15
    for i in 1 2 3 4 5 6 7 8; do x xdotool mousemove $(($1 + ($3 - $1) * i / 8)) $(($2 + ($4 - $2) * i / 8)); sleep 0.05; done
    sleep 0.2; x xdotool mouseup 1; sleep 0.3 ;;
  wheel) focus; b=5; [ "$1" = up ] && b=4; x xdotool click --repeat "${2:-5}" --delay 40 "$b"; sleep 0.3 ;;
  type) focus; x xdotool type --delay 25 -- "$1"; sleep 0.2 ;;
  key) focus; x xdotool key "$1"; sleep 0.3 ;;
  log) tail -n 40 "$KIT/$ON/log.txt" ;;
  *) sed -n '2,/^set -/p' "${BASH_SOURCE[0]}" | sed '$d; s/^# \{0,1\}//' ;;
esac
