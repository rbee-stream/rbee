# Marketplace

The site rbee.stream: what rbee stream is, the models and workers it can run, and control of your machines from the browser. Next.js
on a Cloudflare Worker, through OpenNext. `worker.ts` goes around it, keeps pages at the edge and gives each page as Markdown.

```bash
pnpm --filter @rbee/marketplace dev        # http://localhost:7823
pnpm --filter @rbee/marketplace test
pnpm --filter @rbee/marketplace preview    # as on Cloudflare; needs Node 22.22.2, 24.15, or 26 and newer
```

A hive accepts the development server as a website, so pairing works there too.
