#!/usr/bin/env bash
# Runs the real queen and hive with a worker that has a fake engine: start them with the keeper, spawn the worker, ask
# it something through the queen's OpenAI API and with the keeper, also after a restart of the queen, and stop all.
# Once without secrets, once with only the token file, once with the secrets in only the environment of the start, and
# once with a hive on "another machine": a second loopback address with its own HOME, which a fake ssh reaches. Then a
# queen with two hives whose workers and hives fail in the middle of an answer, and one that an MCP client controls.
# Needs no model, GPU, systemd or internet, and leaves the user's own rbee alone.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --locked -p queen-rbee -p rbee-hive
cargo build --locked -p llm-worker-rbee --example fake_worker
cargo build --locked -p rbee-keeper --no-default-features
target="$(realpath "${CARGO_TARGET_DIR:-target}")/debug"

# The programs of a release in one folder, because the hive takes the worker that is beside it
programs="$(mktemp -d "$target/e2e.XXXXXX")"
trap 'rm -rf "$programs"' EXIT
worker="$programs/llm-worker-rbee-cpu"
ln "$target"/{rbee,queen-rbee,rbee-hive} "$programs"
ln "$target/examples/fake_worker" "$worker"

# Each run is a subshell with its own $home, and with $pids of the daemons it started itself. $started has the
# commands that stop those that the keeper started.
stop() {
  status=$?
  for command in "${started[@]}"; do keeper $command > /dev/null 2>&1 || true; done
  # The path is only this script's, so no other worker matches.
  pgrep -f "$worker" | xargs -r kill || true
  if [ "${#pids[@]}" -gt 0 ]; then
    kill "${pids[@]}" 2>/dev/null || true
    wait "${pids[@]}" 2>/dev/null || true
  fi
  if [ "$status" -ne 0 ]; then
    for log in "$home"/*.log "$home"/{,remote/}.local/state/rbee/{queen,hive}.log; do echo "--- $log"; tail -n 50 "$log" || true; done
  fi
  rm -rf "$home"
}
free_ports() { # how many
  python3 -c '
import socket, sys
sockets = [socket.socket() for _ in range(int(sys.argv[1]))]
for s in sockets: s.bind(("0.0.0.0", 0))
print(*(s.getsockname()[1] for s in sockets))' "$1"
}
add_model() { # HOME of the hive, name, the words from which the fake worker takes its behaviour
  local folder="$1/.cache/rbee/models/e2e-$2-fake.gguf"
  mkdir -p "$folder"
  echo "${3:-}" > "$folder/model.gguf"
  echo "{\"id\": \"e2e/$2:fake.gguf\"}" > "$folder/metadata.json"
}
add_fakes() { # A systemctl without units, and an ssh to the one machine "gpu", whose HOME is $home/remote
  mkdir -p "$home/bin"
  printf '#!/bin/sh\nexit 1\n' > "$home/bin/systemctl"
  cat > "$home/bin/ssh" <<'SSH'
#!/bin/sh
if [ "$1" = -G ]; then echo "hostname 127.0.0.2"; exit; fi
while [ "$1" != -- ]; do shift; done
[ "$2" = gpu ] || exit 255
exec env -i PATH="$HOME/bin:/usr/bin:/bin" HOME="$HOME/remote" sh -c "$3"
SSH
  chmod +x "$home/bin/systemctl" "$home/bin/ssh"
}
daemon() { # with exec, so that $! is the daemon and not a shell around it
  exec env -i PATH="$PATH" HOME="$home" QUEEN_PORT="$queen_port" "${@:2}" "$programs/$1"
}
settings=() # The environment that the keeper gets, and with it a daemon that it starts
keeper() { env -i PATH="$home/bin:$PATH" HOME="$home" "${settings[@]}" timeout 60 "$programs/rbee" "$@"; }
status_of() { curl -sS -o /dev/null -w '%{http_code}' "$@"; }
expect() { # what, expected, found
  if [ "$2" != "$3" ]; then
    echo "$1: expected $2, got $3" >&2
    exit 1
  fi
}
expect_no() { # what, text, file...
  local status=0
  grep -qiF -- "$2" "${@:3}" || status=$?
  # 2 when a file is missing
  if [ "$status" -ne 1 ]; then
    echo "$1: found '$2', or there is no $1" >&2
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

run() ( # none, file or env: where the secrets are; or remote: as env, with the hive as on another machine
# In its own HOME, so that catalogs, config and pairing data are its own too.
home="$(mktemp -d)"
add_fakes
hive_home="$home"
hive_id=localhost
hive_ip=127.0.0.1
if [ "$1" = remote ]; then
  hive_home="$home/remote"
  hive_id=gpu
  hive_ip=127.0.0.2
fi
pids=()
started=()
trap stop EXIT

model="e2e/fake-model:fake.gguf"
add_model "$hive_home" fake-model

read -r queen_port hive_port < <(free_ports 2)
queen="http://127.0.0.1:$queen_port"
hive="http://$hive_ip:$hive_port"

# Only the starts get these.
daemons_env=(QUEEN_PORT="$queen_port" HIVE_PORT="$hive_port")
queen_key=()
case "$1" in
  file) mkdir -p "$home/.config/rbee" && echo "made-up-token" > "$home/.config/rbee/token" ;;
  env)
    daemons_env+=(RBEE_TOKEN=made-up-token RBEE_API_KEY=made-up-key)
    queen_key=(-H "Authorization: Bearer made-up-key")
    ;;
  remote)
    mkdir -p "$hive_home/.config/rbee" "$hive_home/.local/bin"
    ln -s "$programs/rbee-hive" "$hive_home/.local/bin/rbee-hive"
    echo "HIVE_PORT=$hive_port" > "$hive_home/.config/rbee/hive.env"
    ;;
esac
serves_model() { curl -fsS "${queen_key[@]}" "$queen/v1/models" | grep -F "\"$model\""; }
start() { # what the keeper is told
  started+=("$1 stop ${3:-}")
  settings=("${daemons_env[@]}")
  keeper "$@" > "$home/job.log" 2>&1
  settings=()
}
exit_code() { local code=0; "$@" > /dev/null 2>&1 || code=$?; echo "$code"; }

start queen start
curl -fsS "$queen/health" > /dev/null
# Without the list the keeper knows no address of the other machine, so the start has to put it there.
start hive start "$hive_id"
curl -fsS "$hive/health" > /dev/null
code="$(keeper hive pair-code "$hive_id")"
[[ "$code" =~ ^[A-Z0-9]{4}-[A-Z0-9]{4}$ ]]
grep -qF "Pairing code for a browser: $code" "$home/job.log"
grep -q "Its log: $hive_home/.local/state/rbee/hive.log" "$home/job.log"
start hive start "$hive_id"
expect "the code of a hive that already ran" "$code" "$(keeper hive pair-code "$hive_id")"
if [ "$1" = remote ]; then
  # With other settings, so that the list needs its new address and token
  read -r hive_port < <(free_ports 1)
  hive="http://$hive_ip:$hive_port"
  sed -i "s/^HIVE_PORT=.*/HIVE_PORT=$hive_port/" "$hive_home/.config/rbee/hive.env"
  echo "another-made-up-token" > "$hive_home/.config/rbee/token"
fi
start hive restart "$hive_id"
keeper hive pair-code "$hive_id" > /dev/null
expect "the status of a hive that runs" 0 "$(exit_code keeper hive status "$hive_id")"

expect "the hive without its token" "$([ "$1" = none ] && echo 200 || echo 401)" "$(status_of "$hive/v1/capabilities")"
expect "the queen without its key" "$([ "$1" = env ] && echo 401 || echo 200)" "$(status_of "$queen/v1/models")"

keeper worker spawn --hive "$hive_id" --model hf:e2e/fake-model --worker cpu > "$home/job.log"
id="$(cat "$home/job.log")"
wait_for "the worker in the queen's list" serves_model

# A queen that starts later than the hive finds it too.
start queen restart
expect "the answer right after the start of the queen" "You said: Hello" \
  "$(keeper infer --model e2e/fake-model --hive "$hive_id" --worker-id "$id" Hello 2> "$home/job.log")"
keeper status | grep -qF "$id"

answer="$(curl -fsS --max-time 30 "${queen_key[@]}" "$queen/v1/chat/completions" \
  --json '{"model": "e2e/fake-model", "messages": [{"role": "user", "content": "Hello, rbee"}]}' |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["choices"][0]["message"]["content"])')"
expect "the answer" "You said: Hello, rbee" "$answer"
if keeper infer --model e2e/fake-model --worker-id cpu9-0000 Hello 2> "$home/job.log"; then
  echo "a worker that does not exist answered" >&2
  exit 1
fi
grep -qF "No machine has a worker 'cpu9-0000'" "$home/job.log"

# On this machine only, with a secret that only its hive knows, however the hive is reached.
port="$(pgrep -af "$worker" | sed 's/.*--port \([0-9]*\).*/\1/')"
job='{"operation": "infer", "model": "e2e/fake-model", "prompt": "Hello"}'
expect "the worker without its token" 401 "$(status_of "http://127.0.0.1:$port/v1/jobs" --json "$job")"

# Models and workers belong to the hive, with or without a queen.
expect "an operation for a hive at the queen" 400 \
  "$(status_of "${queen_key[@]}" "$queen/v1/jobs" --json '{"operation": "model_list", "hive_id": "localhost"}')"
keeper queen stop
expect "the status of a queen that was stopped" 3 "$(exit_code keeper queen status)"
keeper model list --hive "$hive_id" | grep -qF "$model"
if keeper model list --hive nowhere 2> "$home/job.log"; then
  echo "a machine that is not on the list has models" >&2
  exit 1
fi
grep -q "Known machines: .*localhost.* rbee hive add nowhere" "$home/job.log"
keeper worker --hive "$hive_id" list | grep -qF "$id"
keeper worker --hive "$hive_id" stop "$id"
if pgrep -f "$worker" > /dev/null; then
  echo "the worker still runs" >&2
  exit 1
fi
keeper hive stop "$hive_id"
expect "the status of a hive that was stopped" 3 "$(exit_code keeper hive status "$hive_id")"
if [ "$1" = remote ]; then
  keeper hive uninstall "$hive_id"
  if keeper hive list | grep -qF "$hive_id" || [ -e "$hive_home/.local/bin/rbee-hive" ]; then
    echo "the uninstalled hive is still there" >&2
    exit 1
  fi
fi
started=()
echo "e2e with secrets in $1: passed"
)

# Machine "a", which is chosen first, fails in all ways, and "b" does not. Both kinds of client ask each time.
failures() (
home="$(mktemp -d)"
add_fakes
pids=()
started=()
trap stop EXIT
# No log may have it, however much it tells.
secret="a-question-for-nobody-else"

read -r queen_port port_a port_b < <(free_ports 3)
chat="http://127.0.0.1:$queen_port/v1/chat/completions"
daemon queen-rbee RUST_LOG=trace > "$home/queen.log" 2>&1 &
pids+=($!)
wait_for "the queen" curl -fsS "http://127.0.0.1:$queen_port/health"
add_hive() { # name, address, port
  daemon rbee-hive HOME="$home/$1" RBEE_BIND_ADDR="$2" HIVE_PORT="$3" RUST_LOG=trace > "$home/hive-$1.log" 2>&1 &
  pids+=($!)
  wait_for "hive $1" curl -fsS "http://$2:$3/health"
  keeper hive add "$1" "http://$2:$3" <<< "" 2> "$home/job.log"
}
add_model "$home/a" mortal mortal
add_model "$home/a" silent silent
add_model "$home/a" good
for name in mortal silent good; do add_model "$home/b" "$name"; done
add_hive a 127.0.0.2 "$port_a"
add_hive b 127.0.0.3 "$port_b"

ready_at() { # machine, model: whether the queen knows it
  keeper status --json 2> /dev/null | python3 -c '
import json, sys
machines = json.load(sys.stdin)["machines"]
workers = [w for m in machines if m["name"] == sys.argv[1] and m["state"] == "online" for w in m["snapshot"]["workers"]]
sys.exit(not any(w["model"] == f"e2e/{sys.argv[2]}:fake.gguf" and w["state"] == "ready" for w in workers))' "$1" "$2"
}
spawn() { # machine, model
  keeper worker --hive "$1" spawn --model "e2e/$2" --worker cpu > /dev/null 2> "$home/job.log"
  wait_for "the worker for $2 on $1" ready_at "$1" "$2"
}
active() { # how many answers the worker for this model on "a" works on
  keeper worker list --hive a --json | python3 -c '
import json, sys
print(*(w["active"] for w in json.load(sys.stdin)["workers"] if w["model"] == f"e2e/{sys.argv[1]}:fake.gguf"))' "$1"
}
is_active() { [ "$(active "$1")" = "$2" ]; }
body() { # model, question
  echo '{"model": "e2e/'"$1"'", "stream": true, "messages": [{"role": "user", "content": "'"$2"'"}]}'
}
ask_chat() { curl -sSN --max-time 40 -w 'status %{http_code}\n' "$chat" --json "$(body "$1" "$2")" > "$home/chat"; }
ask_cli() { keeper infer --model "e2e/$1" "$2" > "$home/cli" 2> "$home/cli-errors"; }
text_of_chat() {
  python3 -c '
import json, sys
data = [line[6:] for line in open(sys.argv[1]) if line.startswith("data: {")]
print("".join(c["delta"].get("content", "") for d in data for c in json.loads(d).get("choices", [])))' "$home/chat"
}
answered() { # both clients got the whole answer
  expect "$1, the answer to the OpenAI client" "You said: $secret" "$(text_of_chat)"
  grep -q '"finish_reason":"stop"' "$home/chat"
  grep -qx 'data: \[DONE\]' "$home/chat"
  expect "$1, the answer to the command line" "You said: $secret" "$(cat "$home/cli")"
}

# The worker crashes before its first token.
spawn b mortal
spawn a mortal
ask_chat mortal "$secret"
spawn a mortal
ask_cli mortal "$secret"
answered "after a crash of the worker"
expect "the crashes of a" 2 "$(grep -c "Worker .* failed: It ended with" "$home/hive-a.log")"

# Both can answer, but a value that no worker takes is the fault of the request.
spawn b good
spawn a good
tries() { grep -c "gets a request for 'e2e/good'" "$home/queen.log" || true; }
for value in '"temperature": 2.5' '"temperature": -1' '"top_p": 0' '"top_p": 1.5' '"max_tokens": 0'; do
  before="$(tries)"
  expect "the status for $value" 400 "$(status_of "$chat" --json "{$value, \"model\": \"e2e/good\", \"messages\": [{\"role\": \"user\", \"content\": \"Hi\"}]}")"
  expect "the tries for $value" "$((before + 1))" "$(tries)"
done
job='{"operation": "infer", "model": "e2e/good", "prompt": "Hi", "repetition_penalty": 0}'
before="$(tries)"
job_id="$(curl -fsS "http://127.0.0.1:$queen_port/v1/jobs" --json "$job" | python3 -c 'import json, sys; print(json.load(sys.stdin)["job_id"])')"
curl -fsS --max-time 20 "http://127.0.0.1:$queen_port/v1/jobs/$job_id/stream" > "$home/chat"
grep -q '"code":"invalid_request".*repetition_penalty must be from 0.01 to 100' "$home/chat"
expect "the tries for a wrong repetition_penalty" "$((before + 1))" "$(tries)"

# It crashes after its first token. With a second try the worker on "b" would crash too.
ask_chat good die
expect "the start of the broken answer" You "$(text_of_chat)"
grep -q '^data: {"error":{' "$home/chat"
grep -qx 'status 200' "$home/chat"
expect_no "a broken answer" '[DONE]' "$home/chat"
expect_no "a broken answer" cancelled "$home/chat"
expect_no "a broken answer" '"finish_reason":"' "$home/chat"
spawn a good
if ask_cli good die; then
  echo "a broken answer is no error on the command line" >&2
  exit 1
fi
expect "the start of the broken answer on the command line" You "$(cat "$home/cli")"
expect_no "a broken answer" cancelled "$home/cli-errors"
ready_at b good

# A client goes away in the middle of an answer without an end.
spawn a good
curl -sN --max-time 1 "$chat" --json "$(body good "for ever")" > "$home/chat" || true
grep -q '"content":"You"' "$home/chat"
wait_for "the end of the work for a chat client that is gone" is_active good 0
env -i PATH="$PATH" HOME="$home" timeout -s INT 1 "$programs/rbee" infer --model e2e/good "for ever" \
  > "$home/cli" 2> "$home/cli-errors" || true
grep -q "^You" "$home/cli"
grep -q "Error: Cancelled" "$home/cli-errors"
wait_for "the end of the work for a command that is gone" is_active good 0
code=0
keeper infer --model e2e/good "for ever" 2> "$home/cli-errors" | head -c 3 > "$home/cli" || code=$?
expect "the exit code of a command whose reader is gone" 1 "$code"
expect "what that reader took" You "$(cat "$home/cli")"
wait_for "the end of the work for a reader that is gone" is_active good 0

# The hive gets a SIGTERM while both clients wait for their first token.
spawn a silent
ask_chat silent "$secret" &
chat_client=$!
ask_cli silent "$secret" &
cli_client=$!
wait_for "both requests at a" is_active silent 2
spawn b silent
kill "${pids[1]}"
wait "$chat_client" "$cli_client"
answered "after a stop of the hive"
wait "${pids[1]}"

# While a hive that stops waits for an answer, its machine is not connected: the next request must not hear that no
# worker runs.
ask_chat good "for ever" &
chat_client=$!
wait_for "the start of the last answer" grep -q '"content":"You"' "$home/chat"
kill "${pids[2]}"
wait_for "the stop of b" grep -q Stopping "$home/hive-b.log"
for _ in 1 2; do
  if keeper infer --model e2e/good --hive b Hi 2> "$home/cli-errors"; then
    echo "a hive that stops took a request" >&2
    exit 1
  fi
  grep -q "Not connected: b (.*is stopping" "$home/cli-errors"
done
wait "$chat_client"
expect "how often b came online" 1 "$(grep -c "'b' is online" "$home/queen.log")"

expect_no "a log" "$secret" "$home"/queen.log "$home"/hive-*.log "$home"/?/.local/state/rbee/workers/*.log
grep -q TRACE "$home/queen.log"
grep -q TRACE "$home/hive-b.log"
cat "$home"/a/.local/state/rbee/workers/*.log | grep TRACE > /dev/null
kill "${pids[0]}"
wait "${pids[0]}" "${pids[2]}"
pids=()
echo "e2e with failures in the middle of an answer: passed"
)

# All that a person does with the keeper, done by an MCP client of the queen: a hive on another machine, a worker there, an
# answer, and the end of both.
mcp() (
home="$(mktemp -d)"
add_fakes
pids=()
started=()
trap stop EXIT
hive_home="$home/remote"
mkdir -p "$home/.ssh" "$hive_home/.config/rbee" "$hive_home/.local/bin"
echo "Host gpu" > "$home/.ssh/config"
add_model "$hive_home" fake-model
read -r queen_port hive_port < <(free_ports 2)
echo "HIVE_PORT=$hive_port" > "$hive_home/.config/rbee/hive.env"
ln -s "$programs/rbee-hive" "$hive_home/.local/bin/rbee-hive"
started+=("queen stop" "hive stop gpu")
settings=(QUEEN_PORT="$queen_port" RBEE_API_KEY=made-up-key RUST_LOG=trace)
keeper queen start > "$home/job.log" 2>&1
settings=()

expect "the MCP server without the key" 401 "$(status_of "http://127.0.0.1:$queen_port/v1/mcp" --json '{}')"
tool() { # the tool, its arguments as JSON
  curl -sS --max-time 60 "http://127.0.0.1:$queen_port/v1/mcp" -H "Authorization: Bearer made-up-key" \
    -H "Accept: application/json, text/event-stream" -H "MCP-Protocol-Version: 2025-11-25" \
    --json '{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "'"$1"'", "arguments": '"${2:-{\}}"'}}' |
    python3 -c '
import json, sys
data = [line[5:] for line in sys.stdin if line.startswith("data:") and line[5:].strip()]
answer = json.loads(data[-1])
if "error" in answer: sys.exit(print(answer["error"]["message"]) or 1)
result = answer["result"]
print("\n".join(part["text"] for part in result["content"]))
sys.exit(result.get("isError", False))'
}
refused() { # what, text, tool, arguments
  if tool "$3" "$4" > "$home/job.log"; then
    echo "$1 was not refused" >&2
    exit 1
  fi
  grep -qF -- "$2" "$home/job.log"
}
gpu='{"machine": "gpu"}'
expect "the machines that ssh knows" '["gpu"]' "$(tool ssh_machines)"
expect "the hive before its start" '{"state":"stopped"}' "$(tool hive_status "$gpu")"
refused "a machine that ssh does not reach" "Cannot connect to 'nowhere'" start_hive '{"machine": "nowhere"}'
tool start_hive "$gpu" | grep -qF "\"url\":\"http://127.0.0.2:$hive_port\""
tool status | grep -qF '"name":"gpu"'
expect "the machines that are new to rbee" '[]' "$(tool ssh_machines)"
refused "a machine that is there already" "is on the list already" add_machine '{"machine": "gpu", "url": "http://127.0.0.9:1"}'
refused "a model that is not there" "e2e/none" start_worker '{"machine": "gpu", "model": "e2e/none"}'
refused "a kind of device that does not exist" "unknown variant" start_worker '{"machine": "gpu", "model": "e2e/fake-model", "backend": "tpu"}'
id="$(tool start_worker '{"machine": "gpu", "model": "e2e/fake-model", "backend": "cpu"}' |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["worker_id"])')"
at_queen() { tool status | grep -qF "\"id\":\"$1\""; }
wait_for "the worker in the queen's list" at_queen "$id"
expect "the answer" "You said: a-question-for-nobody-else" \
  "$(tool ask '{"model": "e2e/fake-model", "prompt": "a-question-for-nobody-else", "machine": "gpu"}')"
[[ "$(tool pairing_code "$gpu")" =~ ^[A-Z0-9]{4}-[A-Z0-9]{4}$ ]]
tool restart_hive "$gpu" > /dev/null
new_id() { # The worker that the hive started again has another one.
  id="$(tool status | python3 -c '
import json, sys
print(*(w["id"] for m in json.load(sys.stdin)["machines"] if "snapshot" in m for w in m["snapshot"]["workers"]))')"
  [ -n "$id" ]
}
wait_for "the worker after a restart of its hive" new_id
expect "the end of the worker" Done "$(tool stop_worker '{"machine": "gpu", "worker_id": "'"$id"'"}')"
expect "the end of the model" Done "$(tool delete_model '{"machine": "gpu", "model": "e2e/fake-model"}')"
if [ -e "$hive_home/.cache/rbee/models/e2e-fake-model-fake.gguf" ]; then
  echo "the deleted model is still there" >&2
  exit 1
fi
expect "the end of the hive" Done "$(tool stop_hive "$gpu")"
tool uninstall_hive "$gpu" > /dev/null
if keeper hive list | grep -qF gpu || [ -e "$hive_home/.local/bin/rbee-hive" ]; then
  echo "the uninstalled hive is still there" >&2
  exit 1
fi
keeper queen stop
expect_no "the log" "a-question-for-nobody-else" "$home/.local/state/rbee/queen.log"
started=()
echo "e2e over MCP: passed"
)

for secrets in none file env remote; do run "$secrets"; done
failures
mcp
echo "e2e passed"
