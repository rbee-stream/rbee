# rbee-keeper

The `rbee` command line, and the desktop app when it is started without a command (feature `gui`, Tauri + React in `ui/`).

- An inference goes to the queen, which chooses the worker. The commands for models and workers go to the hive of their
  machine, also when no queen runs.
- `rbee queen …` and `rbee hive …` run `queen-rbee` and `rbee-hive` with the same command, here or on another machine over
  ssh (`src/target.rs`). Those programs know how to start and stop themselves; see `crates/daemon/src/process.rs`.
- Results go to stdout, everything meant for people to stderr.

```bash
cargo build -p rbee-keeper --no-default-features   # only the command line, needs no GTK or WebKit
cargo test -p rbee-keeper                          # also writes ui/src/generated/bindings.ts
```
