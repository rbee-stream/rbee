# User docs

The site docs.rbee.stream: eight pages in `app/**/page.md`, made with Next.js and Nextra into static files, and served by a
Cloudflare Worker (`worker.ts`) that also gives each page as Markdown.

```bash
pnpm --filter @rbee/user-docs dev      # http://localhost:7824
pnpm --filter @rbee/user-docs build    # out/, with the Markdown versions, and a check of all links
pnpm --filter @rbee/user-docs test     # of worker.ts and the menu
```

The pages say what the programs do now. Tests keep them so:

- `app/command-line/page.md` and the table of operations in `app/hive-api/page.md` are written from the code:
  `UPDATE_BINDINGS=1 cargo test -p rbee-keeper -p rbee-contract`.
- `bin/00_rbee_keeper/src/cli/docs.rs` checks every command, setting, route and address of a page that the docs, the READMEs, the
  installer and the website name.

A new page also needs a line in `app/_meta.ts`, for its place in the menus. The build fails without it.
