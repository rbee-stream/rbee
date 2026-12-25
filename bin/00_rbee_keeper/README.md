# rbee-keeper

The `rbee` command line, and the desktop app when it is started without a command (feature `gui`, Tauri + React in `ui/`).

- An inference goes to the queen, which chooses the worker. The commands for models and workers go to the hive of their
  machine, also when no queen runs.
- `rbee queen start`, `rbee hive start` and the like run `queen-rbee` and `rbee-hive` with the same command, here or on another machine over
  ssh (`src/target.rs`). Those programs know how to start and stop themselves; see `crates/daemon/src/process.rs`.
- The functions in `src/{queen,hives,models,workers,infer}.rs` give a typed result or an error and print nothing. `src/cli`
  prints for a terminal, `src/desktop.rs` answers the window.
- A result goes to stdout, as text or with `--json` as JSON. Progress and errors go to stderr.
- The window shows the pages of the queen and the hives in frames. A page gets its token in the address
  (`#token=...`), takes it out of there and keeps it for the session.

```bash
cargo build -p rbee-keeper --no-default-features   # target/debug/rbee: only the command line, needs no GTK or WebKit
UPDATE_BINDINGS=1 cargo test -p rbee-keeper        # after a change of a command, for bindings.ts and the page of the docs

pnpm run dev:keeper                                # the page of the window and those in its frames, for the rbee of a plain cargo build
pnpm exec turbo run build --filter=@rbee/keeper-ui
cargo build -p rbee-keeper --features packaged     # rbee with that page inside
```
