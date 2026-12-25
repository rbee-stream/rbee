# rbee-hive

The daemon on each machine with workers. It downloads models, installs, starts and stops workers as its child processes,
and passes requests on to them (port 7835).

```bash
rbee-hive            # runs in this terminal; the same as `rbee-hive run`
rbee-hive start      # in the background, or with systemd when that has a unit
rbee-hive status     # JSON; exit code 3 when it does not run
rbee-hive stop
rbee-hive restart
rbee-hive share      # listen for other machines, with a token
```

`rbee hive start` and the other commands of `rbee hive` run these, here or on another machine over ssh. The commands are in
`crates/daemon/src/process.rs`, because the queen has the same ones.

- Settings: https://docs.rbee.stream/settings
- Its API, and what a browser needs: https://docs.rbee.stream/hive-api
