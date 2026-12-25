# rbee-hive browser API: pairing and tokens

What a website (rbee.stream, `frontend/packages/client/src/hive.ts`) must send to talk to
rbee-hive (`http://<machine>:7835`) from the browser. Implementation: `crates/daemon/src/access.rs` (the
rule) and `src/pairing.rs`.

## Rules

| Route | From rbee.stream | From a program, the hive's own page or the desktop app |
|---|---|---|
| Pages, `GET /health` | open | open |
| `POST /v1/pair`, `DELETE /v1/pair` | open | open |
| `GET /v1/pair/code` | 403 | the hive's token, if it has one |
| `GET /v1/jobs/{id}/stream` | **token** (header or `?token=`) | the hive's token, if it has one (also as `?token=`) |
| Any other `/v1` route | **token** | the hive's token, if it has one |

The hive has a token when `RBEE_TOKEN` or `~/.config/rbee/token` is set. A pairing token is as good as that one.

A hive without a token answers programs only when the name in `Host` is one of its machine: an IP address,
`localhost`, the hostname (also with `.local`), or a name that containers use for it. Add others with
`RBEE_TRUSTED_HOSTS=gpu.example`; an unknown name gets `403 {"error":"host_not_allowed"}`.

Any other browser origin gets `403 {"error":"origin_not_allowed"}` and no CORS headers.

Allowed website origins: `https://rbee.stream`, `https://www.rbee.stream`, and the marketplace
dev server on port 7823 of localhost. Add more with
`RBEE_ALLOWED_ORIGINS=https://a.example,https://b.example`.

## 1. Pair (once per browser)

The hive prints a one-time code at startup (and a new one after every pairing). `rbee hive start` and
`rbee hive pair-code` print it too:

```
🔑 [HIVE] Pairing code: JX6H-3KY4
```

The user types it into the website. Case, dashes and spaces are ignored.

```http
POST /v1/pair
Content-Type: application/json

{"code": "JX6H-3KY4"}
```

`200`:

```json
{"token": "rbee_<64 hex chars>", "token_type": "Bearer", "hive_id": "gaming-pc"}
```

`401 {"error":"invalid_code","message":"..."}`: wrong or already-used code. After 10 wrong
attempts the hive replaces the code and prints the new one.

Store the token per machine URL (e.g. `localStorage`). Tokens survive hive restarts (stored
as SHA-256 hashes in `~/.config/rbee/hive-tokens.json`).

## 2. Use the token

Header on every protected request:

```
Authorization: Bearer rbee_<64 hex chars>
```

`frontend/packages/client` reads the job stream with `fetch` and sends the header there too. For
clients that use `EventSource`, which cannot set headers, the job stream also takes the token as a
query parameter (`?token=`).

Cancelling (`DELETE /v1/jobs/{id}`) and `GET /v1/capabilities` need the header too.

Errors on protected routes:

- `401 {"error":"pairing_required"}`: no token sent. Show the pairing form.
- `401 {"error":"token_required"}`: the same for the hive's own page, also when its token is wrong.
- `401 {"error":"invalid_token"}`: token unknown or revoked. Drop it and pair again.
- `403 {"error":"origin_not_allowed"}`: the page's origin is not allow-listed.

All of these carry CORS headers for allowed origins, so `fetch` sees the status.

## 3. Unpair

```http
DELETE /v1/pair
Authorization: Bearer rbee_...
```

`204` on success, `401` if the token was not known.

## Browser notes

- Chrome's Private Network Access preflight (`Access-Control-Request-Private-Network`) is
  answered with `Access-Control-Allow-Private-Network: true`.
- From `https://rbee.stream`, `http://localhost:7835` and `http://127.0.0.1:7835` are allowed
  by browsers. `http://192.168.x.x:7835` (another machine on the LAN) is blocked as mixed content;
  that needs HTTPS on the hive or a different transport.

## worker_spawn

`worker_spawn` now installs the worker first when this machine has none for the backend. It
first looks for an already-built `llm-worker-rbee-<backend>` binary (`~/.local/bin`,
`/usr/local/bin`, `PATH`, the cargo target dir next to rbee-hive), then falls back to the worker
catalog (`WORKER_CATALOG_URL`, default `http://localhost:8787`). Progress arrives as
`progress` events on the job stream. The model must already be downloaded (`model_download`); the
worker is started with that file.
