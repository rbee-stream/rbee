# Worker catalog

The Cloudflare Worker behind https://gwc.rbee.stream. Hives of release 0.1.x install their workers from it, and
the site rbee.stream shows its entries.

It is frozen: the recipes stay at release v0.1.1, and the fields those hives and the site read keep their names and
shapes. `tests/v0.1.1/` holds those fields as the catalog served them on 2026-12-24, before it was cut
down to two workers, and the file list of the release.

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
