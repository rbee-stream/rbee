# Architecture

What the programs are, who owns what, and how they talk. For use, see the [documentation](https://docs.rbee.stream).

## Processes

```
rbee, OpenAI clients, AI assistants ──> queen-rbee :7833 ──> rbee-hive :7835 (one per machine) ──> workers (one per model and device)
rbee, rbee.stream ─────────────────────────────────────────> rbee-hive
```

- **`rbee`** (the keeper) is the command line and the desktop app. It serves nothing. Inference goes to the queen; commands for
  models and workers go straight to the hive of their machine.
- **`queen-rbee`** follows the state of every hive on its list, chooses a worker for each inference and has the OpenAI API. Its MCP
  server lets an AI assistant do what a person does with `rbee`.
- **`rbee-hive`** runs once per account and machine. It owns the models, the worker programs and the running workers.
- **`llm-worker-rbee-<backend>`** is a child of the hive. It listens on `127.0.0.1`, on a port that the hive chose, has one model,
  and ends when the hive ends.

Calls go one way, as the arrows do. A hive does not know the queen.

## Code

| Folder | Has |
|---|---|
| `crates/contract` | All that crosses a process: operations, results, events, error codes, state, model ids, the released builds |
| `crates/jobs` | How a job runs, its three routes, the client for them, and what each program that runs jobs shares: log, signals, connections, refusals, drain |
| `crates/daemon` | What queen and hive share: settings, access rule, instance record, list of machines, start and stop |
| `crates/control` | What can be done with the machines, over ssh and at their hives. The keeper and the MCP server of the queen call the same functions |
| `bin/00_rbee_keeper` | `rbee` |
| `bin/10_queen_rbee`, `bin/20_rbee_hive`, `bin/30_llm_worker_rbee` | The programs with those names |
| `bin/31_sd_worker_rbee` | A worker for images. Parked: it only has to compile |
| `frontend/packages/client` | `@rbee/client`, the same client for browsers. Its types are written from the contract |
| `bin/*/ui` | The pages of the keeper, the queen and the hive, which are inside their programs |
| `frontend/apps/marketplace`, `frontend/apps/user-docs` | rbee.stream and docs.rbee.stream |

No program depends on another one, except that the tests of the keeper read the command lines of the other two for the docs.
`crates/contract` depends on nothing of rbee, and changes least.

## Who owns what

| Thing | Owner | Where |
|---|---|---|
| List of machines | `crates/control` writes, in the keeper and the queen; both read | `~/.config/rbee/machines.json`, plus `RBEE_HIVES` |
| Settings of a daemon | the user | flag, environment, `~/.config/rbee/{queen,hive}.env`, default |
| Whether and where a daemon runs | that daemon | a file in `~/.local/state/rbee` that it keeps locked while it lives; the kernel tells who has the lock |
| Models | hive | a folder each in `~/.cache/rbee/models` |
| Worker programs | hive | `~/.local/share/rbee/workers/<version>`. The file is the record |
| Running workers | hive, in memory | `starting`, `ready`, `stopping`, or `failed` with a reason. One that is `ready` can be `asleep`, without a process |
| Workers that a next hive starts | hive | `~/.local/state/rbee/running-workers.json` |
| Jobs | the program that runs them, in memory | until 10 minutes after their end |

## Jobs

Work is a job, in the hive, the queen and the worker alike. `POST /v1/jobs` starts it and answers with its id.
`GET /v1/jobs/{id}/stream` gives numbered events: `progress`, `token` and `result`, then exactly one of `done`, `failed` and
`cancelled`. `DELETE /v1/jobs/{id}` cancels it, and does not say that it is cancelled while it still runs. The
[Hive API](https://docs.rbee.stream/hive-api) has the details.

- An end of the stream without an end event, or 30 seconds without a byte, is a lost connection.
- `unavailable` and `internal` mean that another worker may succeed. The queen then tries one, as long as no token was sent.
- Queen and hive also have `GET /v1/state/stream`: their whole state at first and after each change.
  No client polls for what that has. Three look on a timer at something else: the queen at its list of machines, the hive at
  the health of its workers, and the desktop window at whether the queen and hive of this machine run, and where.
- Each request and answer between programs of rbee carries the number `PROTOCOL` from the contract. A request with another number
  starts no job, and the client says which of the two to update. A request without a number, as from curl, is taken.
- Programs of rbee reach each other through one client (`JobClient::http`), never through a proxy that the environment names. Downloads
  do use it.

## Access

`crates/daemon/src/access.rs` has one rule for queen and hive. Pages and `/health` are open. A website needs to be on a list and to
have a token. A program needs the secret when there is one; without one, the name in `Host` must be of this machine, against DNS
rebinding. A daemon that listens beyond loopback does not start without a secret. That a caller comes from loopback proves nothing,
because a proxy does too.

The MCP server of the queen asks more, because it can start programs on every machine that ssh reaches: the caller must come from
loopback, call it by a name of loopback, and be no website, besides the secret when there is one.

Each secret has one use: `RBEE_API_KEY` for the queen, `RBEE_TOKEN` for a hive, a token per paired browser, and a random one between
the hive and each worker. See [Settings and security](https://docs.rbee.stream/settings).

## Flows

- **Start.** `rbee queen start` runs `queen-rbee start`. That goes through systemd when it has a unit, and else starts itself in the
  background. It returns when the daemon is ready, or shows the end of its log. The hive has the same commands.
- **Another machine.** `rbee hive install NAME` runs `install.sh` there over ssh. `rbee hive start NAME` runs `rbee-hive share` there,
  which makes the token, and then `rbee-hive start`; it puts the machine on the list and tests its address. The queen sees that the
  list changed.
- **An AI assistant.** Each tool of `/v1/mcp` that changes something is a job of the queen. A call waits 45 seconds for it at most and
  then answers with its id, because clients give up on a call. When the client ends the call before that, the job is cancelled.
- **Start a worker.** The hive finds the model, chooses a device, gets the worker program, picks a port and starts the child. The
  worker answers `/health` with 503 while it loads.
- **Inference.** The queen takes the ready worker with the fewest requests and starts a job at its hive, which starts one at the
  worker. Events pass through. A cancel or a lost caller cancels the next job in the chain.
- **A worker has nothing to do.** After `RBEE_SLEEP_AFTER` the hive ends its process, because only that gives back all memory of a
  card, and keeps its record, which stays `ready`. A request counts as an answer of the worker first, so none reaches a process that
  ends. It wakes the worker and waits for it. When that fails, the request does, and the worker sleeps on. A model that does not fit
  makes the idle workers on its device fall asleep, once for each load. The workers of the last hive begin asleep.
- **A worker hangs or crashes.** The hive kills one that makes no progress. Either becomes `failed`, with a reason. The hive tries it
  again only at its own next start, or when the user does.
- **The hive ends.** It stops its workers. When it is killed, their standard input closes and they end at once.
