#!/usr/bin/env bash
# Runs the real queen and hive with a worker that has a fake engine: spawn it, ask it something through the
# queen's OpenAI API, also after a restart of the queen, stop it, and stop the daemons with the keeper. Once without secrets, once with only the token
# file, once with the hive's token in only its environment and a key for the queen, and once with a hive as on another
# machine: at a second loopback address, with its own HOME. Needs no model, GPU or internet, and leaves the user's own
# rbee alone.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --locked -p queen-rbee -p rbee-hive
cargo build --locked -p llm-worker-rbee --example fake_worker
cargo build --locked -p rbee-keeper --no-default-features
target="${CARGO_TARGET_DIR:-target}/debug"

run() ( # none, file or env: where the secrets are; or remote: as env, with the hive as on another machine
# In its own HOME, so that catalogs, config and pairing data are its own too.
home="$(mktemp -d)"
hive_home="$home"
hive_id=localhost
hive_ip=127.0.0.1
if [ "$1" = remote ]; then
  hive_home="$home/remote"
  hive_id=gpu
  hive_ip=127.0.0.2
fi
worker="$hive_home/.local/bin/llm-worker-rbee-cpu"
pids=()
stop() {
  status=$?
  # The path is only this run's, so no other worker matches.
  pgrep -f "$worker" | xargs -r kill || true
  if [ "${#pids[@]}" -gt 0 ]; then
    kill "${pids[@]}" 2>/dev/null || true
    wait "${pids[@]}" 2>/dev/null || true
  fi
  if [ "$status" -ne 0 ]; then
    echo "--- last job"; tail -n 50 "$home/job.log" || true
    echo "--- queen"; tail -n 50 "$home/queen.log" || true
    echo "--- hive"; tail -n 50 "$home/hive.log" || true
  fi
  rm -rf "$home"
}
trap stop EXIT

model="e2e/fake-model:fake.gguf"
folder="$hive_home/.cache/rbee/models/e2e-fake-model-fake.gguf"
mkdir -p "$folder" "$(dirname "$worker")"
cp "$target/examples/fake_worker" "$worker"
: > "$folder/model.gguf" # The fake worker takes its behaviour from this file: ready at once.
cat > "$folder/metadata.json" <<JSON
{"artifact": {"id": "$model", "name": "fake-model", "author": null, "source": "Local", "path": "$folder/model.gguf",
  "size": 0, "status": "Available", "addedAt": "2026-01-01T00:00:00Z", "modelType": "Llm"},
 "added_at": "2026-01-01T00:00:00Z", "last_accessed": null}
JSON

read -r queen_port hive_port < <(python3 -c '
import socket
sockets = [socket.socket() for _ in range(2)]
for s in sockets: s.bind(("0.0.0.0", 0))
print(*(s.getsockname()[1] for s in sockets))')
queen="http://127.0.0.1:$queen_port"
hive="http://$hive_ip:$hive_port"

hive_env=()
queen_env=()
queen_key=()
case "$1" in
  file) mkdir -p "$home/.config/rbee" && echo "made-up-token" > "$home/.config/rbee/token" ;;
  env)
    hive_env=(RBEE_TOKEN=made-up-token)
    queen_env=(RBEE_API_KEY=made-up-key)
    queen_key=(-H "Authorization: Bearer made-up-key")
    ;;
  remote)
    hive_env=(HOME="$hive_home" RBEE_BIND_ADDR="$hive_ip" RBEE_TOKEN=made-up-token)
    ;;
esac

daemon() { # with exec, so that $! is the daemon and not a shell around it
  exec env -i PATH="$PATH" HOME="$home" QUEEN_PORT="$queen_port" HIVE_PORT="$hive_port" \
    WORKER_CATALOG_URL="http://127.0.0.1:1" "${@:2}" "$target/$1"
}
keeper() { env -i PATH="$PATH" HOME="$home" "$target/rbee-keeper" "$@"; }
status_of() { curl -sS -o /dev/null -w '%{http_code}' "$@"; }
expect() { # what, expected, found
  if [ "$2" != "$3" ]; then
    echo "$1: expected $2, got $3" >&2
    exit 1
  fi
}
wait_for() { # what, command...
  local what="$1"
  shift
  for _ in $(seq 100); do
    if "$@" > /dev/null 2>&1; then return; fi
    sleep 0.2
  done
  echo "timed out waiting for $what" >&2
  exit 1
}
# Runs an operation as the keeper does: through the queen. Fails unless the job ends well.
operation() {
  local job
  job="$(curl -fsS "${queen_key[@]}" "$queen/v1/jobs" --json "$1" | python3 -c 'import json, sys; print(json.load(sys.stdin)["sse_url"])')"
  curl -fsSN "${queen_key[@]}" --max-time 60 "$queen$job" > "$home/job.log"
  grep -q '^data: {"type":"done"}' "$home/job.log"
}
serves_model() { curl -fsS "${queen_key[@]}" "$queen/v1/models" | grep -F "\"$model\""; }

daemon queen-rbee "${queen_env[@]}" > "$home/queen.log" 2>&1 &
pids+=($!)
wait_for "the queen" curl -fsS "$queen/health"
daemon rbee-hive "${hive_env[@]}" > "$home/hive.log" 2>&1 &
pids+=($!)
wait_for "the hive" curl -fsS "$hive/health"
if [ "$1" = remote ]; then
  keeper hive add "$hive_id" "$hive" <<< made-up-token
fi

expect "the hive without its token" "$([ "$1" = none ] && echo 200 || echo 401)" "$(status_of "$hive/v1/capabilities")"
expect "the queen without its key" "$([ "$1" = env ] && echo 401 || echo 200)" "$(status_of "$queen/v1/models")"

operation '{"operation": "worker_spawn", "hive_id": "'$hive_id'", "model": "hf:e2e/fake-model", "worker": "cpu"}'
id="$(sed -n 's/.*"worker_id":"\([^"]*\)".*/\1/p' "$home/job.log")"
wait_for "the worker in the queen's list" serves_model

# A queen that starts later than the hive finds it too.
keeper queen stop
wait "${pids[0]}"
daemon queen-rbee "${queen_env[@]}" > "$home/queen.log" 2>&1 &
pids[0]=$!
wait_for "the worker in the list of the next queen" serves_model
keeper status | grep -qF "$id"

answer="$(curl -fsS --max-time 30 "${queen_key[@]}" "$queen/v1/chat/completions" \
  --json '{"model": "e2e/fake-model", "messages": [{"role": "user", "content": "Hello, rbee"}]}' |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["choices"][0]["message"]["content"])')"
expect "the answer" "You said: Hello, rbee" "$answer"
expect "the answer of the command line" "You said: Hello" \
  "$(keeper infer --model e2e/fake-model Hello 2> "$home/job.log")"
grep -q completion_tokens "$home/job.log"

# On this machine only, with a secret that only its hive knows, however the hive is reached.
port="$(pgrep -af "$worker" | sed 's/.*--port \([0-9]*\).*/\1/')"
job='{"operation": "infer", "model": "e2e/fake-model", "prompt": "Hello"}'
expect "the worker without its token" 401 "$(status_of "http://127.0.0.1:$port/v1/jobs" --json "$job")"
keeper worker --hive "$hive_id" list | grep -qF "$id" # through the queen
keeper worker --hive "$hive_id" stop "$id"
if pgrep -f "$worker" > /dev/null; then
  echo "the worker still runs" >&2
  exit 1
fi
keeper model --hive "$hive_id" list | grep -qF "$model" # through the queen
keeper queen stop
if [ "$1" = remote ]; then
  kill "${pids[1]}" # the keeper would stop it over ssh
else
  keeper model list | grep -qF "$model" # from the hive itself
  keeper hive stop
fi
wait "${pids[@]}"
pids=()
echo "e2e with secrets in $1: passed"
)

for secrets in none file env remote; do run "$secrets"; done
echo "e2e passed"
