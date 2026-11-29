# rbee-hive browser API: pairing and tokens

What a website (rbee.stream, `frontend/apps/marketplace/lib/hive.ts`) must send to talk to
rbee-hive (`http://<machine>:7835`) from the browser. Implementation: `src/http/auth.rs`.

## Rules

| Route | From rbee.stream | From CLI / queen / curl (no `Origin`) | From the hive's own UI (same origin) |
|---|---|---|---|
| `GET /health` | open | open | open |
| `POST /v1/pair`, `DELETE /v1/pair` | open (origin must be allow-listed) | open | open |
| `GET /v1/capabilities` | **token** | open | open |
| `POST /v1/jobs`, `DELETE /v1/jobs/{id}` | **token** | open | open |
| `GET /v1/jobs/{id}/stream` | **token** (header or `?token=`) | open | open |
| `POST /v1/shutdown` | **token** | open | open |
| `GET /v1/pair/code` | 403 | open | open |

Any other browser origin gets `403 {"error":"origin_not_allowed"}` and no CORS headers.

Allowed website origins: `https://rbee.stream`, `https://www.rbee.stream`, and the marketplace
dev server `http://localhost:7823` / `http://127.0.0.1:7823`. Add more with
`RBEE_HIVE_ALLOWED_ORIGINS=https://a.example,https://b.example`.

Also trusted without a token: the Tauri keeper webview (`tauri://localhost`,
`http://tauri.localhost`) and, in debug builds only, rbee's own UI dev servers on localhost
(7843/7844/7845, 5173/7834/7836).

## 1. Pair (once per browser)

The hive prints a one-time code at startup (and a new one after every pairing):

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
{"token": "rbee_<64 hex chars>", "token_type": "Bearer", "hive_id": "localhost"}
```

`401 {"error":"invalid_code","message":"..."}`: wrong or already-used code. After 10 wrong
attempts the hive replaces the code and prints the new one.

Store the token per machine URL (e.g. `localStorage`). Tokens survive hive restarts (stored
as SHA-256 hashes in `~/.config/rbee/hive-tokens.json`, or `$RBEE_HIVE_TOKENS_FILE`).

## 2. Use the token

Header on every protected request:

```
Authorization: Bearer rbee_<64 hex chars>
```

`EventSource` cannot set headers, so the job stream also takes the token as a query
parameter:

```js
new EventSource(`${hiveUrl}${sse_url}?token=${encodeURIComponent(token)}`)
```

Cancelling (`DELETE /v1/jobs/{id}`) and `GET /v1/capabilities` need the header too.

Errors on protected routes:

- `401 {"error":"pairing_required"}`: no token sent. Show the pairing form.
- `401 {"error":"invalid_token"}`: token unknown or revoked. Drop it and pair again.
- `403 {"error":"origin_not_allowed"}`: the page's origin is not allow-listed.

All of these carry CORS headers for allowed origins, so `fetch` sees the status.

## 3. Unpair

```http
DELETE /v1/pair
Authorization: Bearer rbee_...
```

`204` on success, `401` if the token was not known.

## Changes needed in `lib/hive.ts`

- `getDevices`, `runJob` (POST and the cancel `DELETE`): add `Authorization: Bearer <token>`.
- `runJob`'s `EventSource`: append `?token=<token>` to `sse_url`.
- Add `pairHive(hiveUrl, code)` → `POST /v1/pair`, then store the token for `hiveUrl`.
- On `401`, clear the stored token and ask for the pairing code again.
- `checkHealth` stays as it is (`/health` is open).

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
catalog (`WORKER_CATALOG_URL`, default `http://localhost:8787`). Progress arrives as normal
narration on the job stream. The model must already be downloaded (`model_download`); the
worker is started with that file.
