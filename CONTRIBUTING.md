# Contributing

Thank you for your interest in contributing! [ARCHITECTURE.md](ARCHITECTURE.md) tells what is where.

## Build

You need Rust, pnpm, Node 26 (or 24.15, or 22.22.2) and a C compiler with the OpenSSL headers. The desktop app also needs GTK and WebKit, on Debian and
Ubuntu `libwebkit2gtk-4.1-dev`. The [README](README.md#build-from-source) tells how to get the submodules.

```bash
pnpm install
pnpm turbo run build --filter='./bin/*/ui/**'      # the pages that are inside the programs
cargo build -p queen-rbee -p rbee-hive
cargo build -p rbee-keeper --no-default-features   # rbee without the desktop app
cargo build -p llm-worker-rbee --no-default-features --features cpu --bin llm-worker-rbee-cpu
```

The hive takes the worker that is beside it in `target/debug`. To leave your own settings and models alone, try things with another
`HOME` and other ports:

```bash
export HOME=$(mktemp -d) QUEEN_PORT=17833 HIVE_PORT=17835
target/debug/rbee hive start
```

## Test

These are the checks of CI:

```bash
cargo clippy --workspace --exclude sd-worker-rbee --all-targets --features llm-worker-rbee/cpu -- -D warnings
cargo clippy -p rbee-keeper --no-default-features --all-targets -- -D warnings
cargo check -p sd-worker-rbee --all-targets --features cpu   # the parked image worker only has to compile
cargo test --workspace --features llm-worker-rbee/cpu,sd-worker-rbee/cpu
tools/e2e.sh                                       # all programs together, with a fake model
tools/check-pages.sh target/debug                  # the queen and the hive have their page
cargo build -p rbee-keeper --features packaged     # the desktop app, with its window inside

pnpm run format-and-lint
pnpm run check:web                                 # nothing in the web packages is unused
pnpm turbo run build typecheck test                # the docs check their links here
```

CI also runs `cargo machete`, which finds unused dependencies.

Some files are written from the code: the TypeScript types and constants, and parts of the docs. A test fails when one is behind:

```bash
UPDATE_BINDINGS=1 cargo test -p rbee-contract -p rbee-keeper
```

- Product features are written in Rust, not in shell scripts.
- New behaviour gets a test that fails without it.
- A change of a message between programs, or of an argument of a worker, raises `PROTOCOL` in `crates/contract/src/job.rs`.
- The docs say what the code does now. Change them together.

## Release

1. Set the version in `Cargo.toml`, under `[workspace.package]`, and run `cargo check` for `Cargo.lock`.
2. Commit it to `development`, and wait for CI.
3. Push a tag with that version, such as `v0.2.0`. `.github/workflows/release.yml` builds the programs for all platforms, and publishes
   the release only when every file is there. A version with a hyphen, such as `v0.2.0-rc.1`, is a pre-release, which the installer
   does not take by itself.
4. Deploy the sites: `pnpm --filter @rbee/user-docs run deploy` and `pnpm --filter @rbee/marketplace run deploy`.

## AI

*knock knock* human here:

I encourage vibe coders. But I still hold a vibe coding standard. Don't just ask ChatGPT to spot performance issues. Then make some random PR filled with random AI generated text (That I will AI summurize further hehe), BUT I really encourage you to use ChatGPT or Windsurf ot any other AI tool. To explain to you WHYYYYY it might be a "good" PR. Have you asked the AI to run all the tests and to see if it broke anything? Has your AI added any new tests? did your AI change any behavior that is needed upstream? Eeeh.. actually on second thouhgt. why not add an AI in the ci that rates the PR for time-wastery. (haha 😂, I'm already imaginng how much fun it would be to mess with that time-wastery AI). uuuh. So no.. I'm not going to add an AI in the ci that rates the PR for time-wastery. You just have to be nice for now. Thanks

And if you are a good contributor. YOU  ARE  THE  BEST  !
