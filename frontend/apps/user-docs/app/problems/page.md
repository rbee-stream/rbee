# Problems and logs

Where to look when something does not work, and what the common messages mean.

## Look at the state

```bash
rbee status
rbee queen status
rbee hive status
```

`rbee status` shows each machine, whether the queen reaches it, and its workers. The other two show address, version and log of
one program, and have exit code 3 when it does not run. All commands take `--json`.

## Logs

| Log | Place |
|---|---|
| Queen | `~/.local/state/rbee/queen.log` |
| Hive | `~/.local/state/rbee/hive.log` |
| A worker | `~/.local/state/rbee/workers/<id>.log`, on the machine of the hive |

At each start, the log of the queen or hive before it becomes `queen.log.old` or `hive.log.old`, and the logs of workers are
emptied. With a systemd unit the logs of the programs are in the journal:

```bash
journalctl --user -u rbee-hive.service
journalctl --user -u rbee-queen.service
```

For more in the log, set `RUST_LOG=debug` in the [settings](/settings#where-settings-go) and restart.

## The queen or hive does not start

The message has the end of its log. The common reasons:

- **Could not listen on 127.0.0.1:7835.** Something else has the port. Stop that, or set `HIVE_PORT` or `QUEEN_PORT`.
- **RBEE_BIND_ADDR=… opens this hive to the network, so it needs a secret.** Set `RBEE_TOKEN` for a hive, or `RBEE_API_KEY` for a
  queen. See [the two secrets](/settings#the-two-secrets).
- **It already runs, but not with the settings that it would get now.** You changed a setting. Use `restart` in place of
  `start`.

## A machine is offline

`rbee status` gives the reason.

- **not running** on this machine: `rbee hive start`. The queen notices it after a few seconds.
- **It can not be reached**: check that the hive runs there with `rbee hive status gaming-pc`, and that the firewall there lets the queen
  reach its port. Test it from the machine of the queen: `curl http://gaming-pc:7835/health` answers `ok`.
- **asks for a token** or **refused the token**: the token on the list is not that of the hive. `rbee hive start gaming-pc` gets it
  again, or add the machine again with the right token.
- **they do not understand each other**: the programs are of different versions. Install the same on both machines, and restart.

`rbee hive install` and the other commands for a machine need ssh without a password. If they fail, try `ssh gaming-pc true`.

## A model does not download

- **It is gated or private, or does not exist.** Check the name. For a gated model, accept its conditions on Hugging Face, and
  log in with `hf auth login` on the machine of the hive, or set `HF_TOKEN` for the hive and restart it.
- **No worker can load …** The file is of a kind that rbee does not support, or no whole GGUF file. See
  [which models it loads](/first-model#download-a-model).

After a lost connection, give the same command again: the download goes on where it stopped. `rbee model list` shows such a
part as `stopped at …%`, and `rbee model remove <id>` deletes it.

## A worker does not start

`rbee worker list` shows the reason, and the log of the worker has more.

- **It does not fit in memory.** Choose a smaller file of the model, a lower `--context`, or stop another worker.
- **This machine has no cuda device.** The hive finds NVIDIA GPUs with `nvidia-smi`. If that program does not work, the hive sees
  only the CPU, and the message has what `nvidia-smi` said. A worker that ran before waits about three minutes for its card after a
  start of the hive.
- **A CUDA library is not found.** Install the CUDA 13 libraries cuBLAS, cuRAND and NVRTC, or tell the hive with `LD_LIBRARY_PATH`
  where they are.
- **compute capability** too low, or a processor without **AVX2 and FMA**: the released worker does not run there. You can
  [build one yourself](https://github.com/rbee-stream/rbee#build-from-source).

A failed worker stays on the list until you stop it: `rbee worker stop <id>`.

## The first answer takes long

The worker was [asleep](/first-model#when-nobody-asks) and loads its model again. Set `RBEE_SLEEP_AFTER` in
[the settings of the hive](/settings#the-hive) to more minutes, or to `never`.

If it **could not load its model again**, something else uses the memory of the card. The worker sleeps on, and the next request
tries again.

## A request is refused

- **No worker runs for model …** Start one: `rbee worker spawn --model <model>`.
- **token_required** or **invalid_token**: the queen or hive has a secret, and the request does not have it. See
  [the two secrets](/settings#the-two-secrets).
- **host_not_allowed**: you call it by a name that it does not know. Add that to `RBEE_TRUSTED_HOSTS`, or set a secret.
- **origin_not_allowed**: a web page asks from a site that is not on the list. Add that to `RBEE_ALLOWED_ORIGINS`.

## rbee.stream does not find the hive

- Not every browser lets a website reach a hive: Safari does not, and Firefox only the hive on its own computer. See
  [what each browser reaches](/hive-api#from-https-pages). Chrome and Edge reach both.
- The browser may ask whether rbee.stream can reach devices on your network. Allow it.
- In every browser, the page of the hive itself works: `http://localhost:7835`, or `http://gaming-pc:7835` for another machine.

## Report a problem

Open an issue on [GitHub](https://github.com/rbee-stream/rbee/issues) with the output of `rbee status --json` and the end of the
log. Look through both first: they have the names of your machines and models.
