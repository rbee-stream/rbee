# Worker catalog

The Cloudflare Worker behind https://gwc.rbee.stream. rbee-hive installs its workers from it, and the site
rbee.stream shows its entries. The recipes download release v0.1.1; `tests/v0.1.1/` holds the file list of that release.

- `GET /workers`, `GET /workers/:id`: the entries of `src/data.ts`
- `GET /health`: the version from `package.json`
- `GET /pkgbuilds/release/*`: recipes that download a prebuilt worker of v0.1.1
- `GET /pkgbuilds/source/*`: recipes that build a worker from the source of v0.1.1, or of `RBEE_WORKER_REF`
- `GET /images/*`: worker pictures

```bash
pnpm dev         # http://localhost:7811
pnpm test
pnpm type-check
pnpm cf-typegen  # after a change of wrangler.jsonc
```
