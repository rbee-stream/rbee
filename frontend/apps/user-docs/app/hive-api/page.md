# Hive API and pairing

This is for programs and web pages that manage a machine: its models and its workers. To use a model, take the
[OpenAI API](/openai-api) of the queen.

The hive answers on `http://localhost:7835`. All bodies are JSON.

## Routes

| Route | What it does |
|---|---|
| `GET /health` | Answers `ok`. Open to all |
| `GET /v1/capabilities` | The devices of the machine: `{"devices": [...]}` |
| `GET /v1/state/stream` | Server-sent events, each with all devices, models, workers and installed worker programs: one at first, and one after each change |
| `POST /v1/jobs` | Starts an [operation](#operations) as a job |
| `GET /v1/jobs/{id}/stream` | The [events of a job](#events-of-a-job), from its first one on |
| `DELETE /v1/jobs/{id}` | Cancels a job |
| `POST /v1/pair` | Gives a browser a token for a [pairing code](#pair-a-browser) |
| `DELETE /v1/pair` | Ends the pairing of the token in the request |
| `GET /v1/pair/code` | The pairing code. Not for websites |

The queen has `/health`, `/v1/state/stream` (with all machines) and the routes for jobs too. Its only operation is `infer`. There
the fields of [`request`](#operations) stand in the operation itself, and `hive_id` and `worker_id` are optional; without these it
chooses the worker:

```bash
curl http://localhost:7833/v1/jobs --json '{
  "operation": "infer",
  "model": "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
  "prompt": "The sky is"
}'
```

If the hive has a [secret](/settings#the-two-secrets), each request to `/v1` needs it, except to `/v1/pair`:

```
Authorization: Bearer <token>
```

Each answer has the header `x-rbee-protocol`, a number that changes when the messages do, and `x-rbee-version`. Send the number that
your program is made for in the same header, and a hive or queen with another one refuses to start a job or to pair, with status 400.
Without the header it takes the request as it is.

## Jobs

Start a job:

```bash
curl http://localhost:7835/v1/jobs --json '{
  "operation": "worker_spawn",
  "model": "Qwen/Qwen2.5-0.5B-Instruct-GGUF"
}'
```

The answer tells where its events are:

```json
{"job_id": "job-2dc516d3-...", "sse_url": "/v1/jobs/job-2dc516d3-.../stream"}
```

```bash
curl -N http://localhost:7835/v1/jobs/<job_id>/stream
```

### Operations

<!-- operations: written by crates/contract/tests/typescript.rs -->

| Operation | Fields | What it does | Result |
|---|---|---|---|
| `model_download` | `model: string`. "org/repo" or "org/repo:file.gguf" | Download a model. For one that is being downloaded the answer is the job that does it | `ModelInfo` |
| `model_list` |  | The models on the machine, also those that are being downloaded and the parts that are left of downloads | `ModelList` |
| `model_delete` | `id: string` | Delete a model. Also ends a download, and removes what is left of one | `null` |
| `worker_spawn` | `model: string`<br>`worker?: Backend`<br>`device?: number`<br>`context?: number`. Most tokens of a prompt and its answer together. By default 8192, and never more than the model was made for | Start a worker with a model that is on the machine. Without `worker` the hive chooses the backend; without `device` it takes the first of that backend that can run it. The hive keeps the worker until `worker_stop`, also when it starts again itself. One without requests falls asleep, as `RBEE_SLEEP_AFTER` says | `WorkerSpawned` |
| `worker_list` |  | The workers that the hive started | `WorkerList` |
| `worker_stop` | `worker_id: string` | Stop a worker. Also takes one that failed off the list | `null` |
| `infer` | `worker_id: string`<br>`request: InferRequest` | Let a worker answer. The text comes in `token` events | `InferReport` |
| `worker_install` | `backend: Backend` | Download the worker program for a backend. `worker_spawn` does this too, when it needs to | `InstalledWorker` |
| `worker_list_installed` |  | The worker programs that the hive downloaded | `InstalledWorkers` |
| `worker_remove` | `backend: Backend` | Delete a worker program | `null` |

```ts
/**
 * What a worker computes on.
 */
export type Backend = "cpu" | "cuda" | "metal" | "rocm"

export type Finish =
/**
 * The model ended its answer, or a stop text came up.
 */
"stop" |
/**
 * `max_tokens` or the context was used up.
 */
"length"

/**
 * Result of `infer`: how the answer ended.
 */
export type InferReport = { finish: Finish; prompt_tokens: number; completion_tokens: number }

/**
 * Result of `worker_install`: a worker program that this hive can start.
 */
export type InstalledWorker = { kind: WorkerKind; backend: Backend;
/**
 * That of the hive
 */
version: string;
/**
 * Bytes
 */
size: number; path: string }

/**
 * Result of `worker_list_installed`.
 */
export type InstalledWorkers = { workers: InstalledWorker[] }

/**
 * Result of `model_download`.
 */
export type ModelInfo = {
/**
 * "org/repo:file.gguf". A download has only "org/repo" while its file is being chosen.
 */
id: string; name: string;
/**
 * Bytes, also of a download when it is complete. 0 while that is not known.
 */
size: number; state: ModelState;
/**
 * How much of it is here, unless it is ready
 */
percent?: number | null;
/**
 * The job that downloads it.
 */
job_id?: string | null;
/**
 * Ids of the workers that serve it
 */
used_by: string[] }

/**
 * Result of `model_list`.
 */
export type ModelList = { models: ModelInfo[] }

export type ModelState = "ready" | "downloading" |
/**
 * A part is here, and nobody downloads the rest. `model_download` goes on after it.
 */
"partial"

/**
 * A worker that a hive started.
 */
export type WorkerInfo = {
/**
 * "cuda0-7f3a"
 */
id: string; kind: WorkerKind; backend: Backend;
/**
 * Number of its device among those of its backend
 */
device: number;
/**
 * Id of the model it serves
 */
model: string; state: WorkerState;
/**
 * It is ready, but has no process and uses no memory. The next request loads its model again and waits for that.
 */
asleep?: boolean;
/**
 * Answers it works on, also those that wait for their turn
 */
active: number;
/**
 * The job that starts it
 */
job_id?: string | null;
/**
 * Why it failed, or why one that is asleep could not load its model for the last request
 */
reason?: string | null }

/**
 * What a worker does.
 */
export type WorkerKind = "llm"

/**
 * Result of `worker_list`.
 */
export type WorkerList = { workers: WorkerInfo[] }

/**
 * Result of `worker_spawn`.
 */
export type WorkerSpawned = { worker_id: string }

export type WorkerState = "starting" | "ready" | "stopping" |
/**
 * Its process is gone.
 */
"failed"
```

<!-- /operations -->

`request` of `infer` has a `model`, and either `messages` (each with `role` and `content`) or a `prompt`. A `role` is
`system`, `user` or `assistant`. It can have `max_tokens`, `temperature`, `top_p`, `top_k`, `repetition_penalty`, `seed` and `stop` (a list).

### Events of a job

Each event is one JSON object with a `type`:

| `type` | Fields | |
|---|---|---|
| `progress` | `message`, `percent` | Text for people. `percent` is there only when it is known. At most one a second |
| `token` | `text` | A piece of generated text |
| `result` | `value` | The result of the operation |
| `done` | | The job succeeded |
| `failed` | `code`, `message` | The job failed |
| `cancelled` | | Somebody cancelled it |

The last three end the stream. A comment comes every 10 seconds when there is no event.

To go on after a lost connection, ask for the stream again with the number of the last event in the header `Last-Event-ID`. The hive
keeps the events of a finished job for 10 minutes. A job goes on when nobody reads its stream, except `infer`: that is cancelled
after 30 seconds without a reader.

`DELETE` waits up to 10 seconds for the job to end and answers with its last event. A job that needs longer gives status 202 with
`{"state": "cancelling"}`.

### Errors

A refused request, and a failed job, has one of these codes:

| Code | Status | Meaning |
|---|---|---|
| `invalid_request` | 400 | The request is wrong |
| `not_found` | 404 | There is no such job, model or worker |
| `conflict` | 409 | Not possible in the present state, such as removing a model that a worker uses |
| `unavailable` | 503 | Not now |
| `internal` | 500 | Something else failed |

A refused request has the code in `error`: `{"error": "not_found", "message": "..."}`.

## Pair a browser

A website can use a hive only after the owner of the machine has paired the browser with it.

1. The hive makes a code of 8 characters, such as `JX6H-3KY4`. `rbee hive start` prints it, and `rbee hive pair-code` shows it again.
2. The person types the code on the website. Case, spaces and dashes do not matter.
3. The website sends it and gets a token:

```http
POST /v1/pair
Content-Type: application/json

{"code": "JX6H-3KY4"}
```

```json
{"token": "rbee_<64 characters>", "token_type": "Bearer", "hive_id": "gaming-pc"}
```

The website keeps the token and sends it as `Authorization: Bearer <token>`. It stays valid when the hive restarts. A code works
once; then there is a new one. After 10 wrong codes there is a new one too.

`DELETE /v1/pair` with the token in the header ends the pairing and answers with status 204. When the hive can not save a pairing or
its end, it answers with status 500 and nothing has changed: the code or the token can be used again.

### Which websites

`https://rbee.stream` and `https://www.rbee.stream` may pair, and the development server of that site on port 7823 of this machine.
Others need a line in the settings of the hive:

```bash
RBEE_ALLOWED_ORIGINS=https://a.example,https://b.example
```

What a website can get in place of an answer:

| Status | `error` | Meaning |
|---|---|---|
| 401 | `pairing_required` | It sent no token. Ask the person for the code |
| 401 | `invalid_token` | The token is not valid any more. Drop it and pair again |
| 401 | `invalid_code` | The pairing code is wrong or was used |
| 403 | `origin_not_allowed` | This website is not on the list |

A program, and the page of the hive itself, get `token_required` (401) when the hive has a secret that they did not send, and
`host_not_allowed` (403) when they call a hive without a secret by a name that it [does not know](/settings#behind-a-proxy).

### From HTTPS pages

What a page with HTTPS, such as rbee.stream, can call on `http://` depends on the browser:

| Browser | Its own computer | Other machines on your network |
|---|---|---|
| Chrome, Edge | Yes, after it asks the person | Yes, after it asks the person |
| Firefox | Yes | No |
| Safari, and every browser on an iPhone or iPad | No | No |

For another machine, Chrome and Edge need `targetAddressSpace: 'local'` in the options of `fetch`, unless its address is an IP
address or ends in `.local`.

A hive with an HTTPS address, from a [proxy](/settings#behind-a-proxy), can be called from every browser.
