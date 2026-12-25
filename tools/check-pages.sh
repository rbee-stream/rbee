#!/usr/bin/env bash
# Starts the built queen and hive of a folder (target/release) and fails when one does not answer / with its web page
# and the script of it: a build without the pages also succeeds. Runs on Linux and macOS, and leaves the user's own
# rbee alone.
set -euo pipefail
programs="$1"
home="$(mktemp -d)"
pid=
stop() {
  if [ -n "$pid" ]; then kill "$pid" 2> /dev/null || true; fi
  rm -rf "$home"
}
trap stop EXIT

check() { # program, the variable of its port, title of its page
  local port url page script
  port="$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"
  url="http://127.0.0.1:$port"
  env -i PATH="$PATH" HOME="$home" "$2=$port" "$programs/$1" > "$home/log" 2>&1 &
  pid=$!
  for _ in $(seq 50); do
    if curl -sf --max-time 2 "$url/health" > /dev/null; then break; fi
    sleep 0.2
  done
  page="$(curl -sS --max-time 5 "$url/")" || page=
  script="$(printf '%s' "$page" | sed -n 's/.*src="\(\/assets\/[^"]*\.js\)".*/\1/p')"
  if ! printf '%s' "$page" | grep -q "<title>$3</title>" || [ -z "$script" ] ||
    ! curl -sSf --max-time 5 -o /dev/null "$url$script"; then
    echo "$1 does not answer / with its page. Was ui/app built before it?" >&2
    cat "$home/log" >&2
    exit 1
  fi
  kill "$pid"
  wait "$pid" || true
  pid=
  echo "$1 has its page"
}

check queen-rbee QUEEN_PORT 'Queen Dashboard'
check rbee-hive HIVE_PORT 'Hive Dashboard'
