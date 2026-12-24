#!/usr/bin/env bash
# Runs the real queen and hive with a worker that has a fake engine: spawn it, ask it something through the
# queen's OpenAI API, stop it. Needs no model, GPU or internet, and leaves the user's own rbee alone.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --locked -p queen-rbee -p rbee-hive
cargo build --locked -p llm-worker-rbee --example fake_worker
target="${CARGO_TARGET_DIR:-target}/debug"

# In its own HOME, so that catalogs, config and pairing data are its own too.
home="$(mktemp -d)"
worker="$home/.local/bin/llm-worker-rbee-cpu"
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
folder="$home/.cache/rbee/models/e2e-fake-model-fake.gguf"
mkdir -p "$folder" "$(dirname "$worker")"
cp "$target/examples/fake_worker" "$worker"
echo "not a model" > "$folder/model.gguf"
cat > "$folder/metadata.json" <<JSON
{"artifact": {"id": "$model", "name": "fake-model", "author": null, "source": "Local", "path": "$folder/model.gguf",
  "size": 12, "status": "Available", "addedAt": "2026-01-01T00:00:00Z", "modelType": "Llm", "config": {}},
 "added_at": "2026-01-01T00:00:00Z", "last_accessed": null}
JSON

read -r queen_port hive_port < <(python3 -c '
import socket
sockets = [socket.socket() for _ in range(2)]
for s in sockets: s.bind(("127.0.0.1", 0))
print(*(s.getsockname()[1] for s in sockets))')
queen="http://127.0.0.1:$queen_port"
hive="http://127.0.0.1:$hive_port"

daemon() { # with exec, so that $! is the daemon and not a shell around it
  exec env -i PATH="$PATH" HOME="$home" QUEEN_PORT="$queen_port" QUEEN_URL="$queen" HIVE_PORT="$hive_port" \
    HIVE_URL="$hive" HIVE_QUEEN_URL="$queen" WORKER_CATALOG_URL="http://127.0.0.1:1" "$target/$1"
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
  job="$(curl -fsS "$queen/v1/jobs" --json "$1" | python3 -c 'import json, sys; print(json.load(sys.stdin)["sse_url"])')"
  curl -fsSN --max-time 60 "$queen$job" > "$home/job.log"
  grep -q '^data: {"type":"done"}' "$home/job.log"
}
serves_model() { curl -fsS "$queen/v1/models" | grep -F "\"$model\""; }

daemon queen-rbee > "$home/queen.log" 2>&1 &
pids+=($!)
wait_for "the queen" curl -fsS "$queen/health"
daemon rbee-hive > "$home/hive.log" 2>&1 &
pids+=($!)
wait_for "the hive" curl -fsS "$hive/health"

operation '{"operation": "worker_spawn", "hive_id": "localhost", "model": "hf:e2e/fake-model", "worker": "cpu"}'
grep -q 'worker_id' "$home/job.log"
wait_for "the worker in the queen's list" serves_model

answer="$(curl -fsS --max-time 30 "$queen/v1/chat/completions" \
  --json '{"model": "e2e/fake-model", "messages": [{"role": "user", "content": "Hello, rbee"}]}' |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["choices"][0]["message"]["content"])')"
if [ "$answer" != "You said: Hello, rbee" ]; then
  echo "wrong answer: $answer" >&2
  exit 1
fi

pid="$(pgrep -f "$worker")"
operation "{\"operation\": \"worker_process_delete\", \"hive_id\": \"localhost\", \"pid\": $pid}"
if pgrep -f "$worker" > /dev/null; then
  echo "the worker still runs" >&2
  exit 1
fi
echo "e2e passed"
