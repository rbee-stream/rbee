# Settings and security

Everything works without settings on one machine. This page says what you can set, and what you must set before you open rbee to
other machines.

## Where settings go

The queen reads `~/.config/rbee/queen.env` and the hive `~/.config/rbee/hive.env`. Each line is `NAME=value`, and a line with
`#` in front is a comment. A variable in the environment goes before the file, and `--port` goes before both. Restart the program
after a change:

```bash
rbee queen restart
rbee hive restart
```

With a [systemd unit](/#start-at-boot) only the files count. A start then refuses a setting that is only in your environment, and
names it. It passes over `LD_LIBRARY_PATH` and `RUST_LOG`, which many shells set for themselves.

Give a file with a secret the mode 600: `chmod 600 ~/.config/rbee/hive.env`.

## The hive

| Setting | What it sets | Default |
|---|---|---|
| `HIVE_PORT` | The port | 7835 |
| `RBEE_BIND_ADDR` | The address to listen on | `127.0.0.1` |
| `RBEE_TOKEN` | The secret that callers must show. Without it, the text of `~/.config/rbee/token` | none |
| `RBEE_ALLOWED_ORIGINS` | More websites that may use the hive after pairing: `https://a.example,https://b.example` | |
| `RBEE_TRUSTED_HOSTS` | More names of this machine, such as that of a proxy: `gpu.example` | |
| `RBEE_RELEASE_URL` | An address to download worker programs from in place of GitHub | |
| `RBEE_SLEEP_AFTER` | After how many minutes without a request a worker [gives its memory back](/first-model#when-nobody-asks), or `never` | 5 |
| `HF_TOKEN` | Your token for gated models on Hugging Face | that of `hf auth login` |
| `HF_HOME` | Where `hf auth login` has put its token | `~/.cache/huggingface` |
| `HF_ENDPOINT` | A mirror of Hugging Face | `https://huggingface.co` |
| `LD_LIBRARY_PATH` | Where workers find libraries, such as those of CUDA | |
| `RUST_LOG` | How much goes to the log, such as `debug` | `info` |

## The queen

| Setting | What it sets | Default |
|---|---|---|
| `QUEEN_PORT` | The port | 7833 |
| `RBEE_BIND_ADDR` | The address to listen on | `127.0.0.1` |
| `RBEE_API_KEY` | The secret that callers must show, as their API key | none |
| `RBEE_ALLOWED_ORIGINS` | More websites that may use the queen, with that secret | |
| `RBEE_TRUSTED_HOSTS` | More names of this machine, such as that of a proxy | |
| `RBEE_HIVES` | [Machines](/another-machine#without-rbee) as `name=address`, with commas | |
| `RBEE_TOKEN` | What the queen shows to the hives in `RBEE_HIVES` | |
| `RBEE_RELEASE_URL` | An address from which hives are installed on other machines in place of GitHub | |
| `RUST_LOG` | How much goes to the log | `info` |

`RBEE_STATE_DIR` moves the folder `~/.local/state/rbee` of both. It works only in the environment, must be the same for every
program, and can not go together with a systemd unit.

## Who can use it

Both programs listen on `127.0.0.1` by default, where only this machine reaches them. There:

- **Every program and every account on this machine** may use them, without a secret, as long as you set none. Through the
  [MCP server](/mcp) of the queen that is also the control of your other machines, over your own ssh.
- **Websites** may not. rbee.stream can use the hive after [pairing](/hive-api#pair-a-browser). Other sites are refused, unless
  you put them in `RBEE_ALLOWED_ORIGINS`; then they need a token too.

A queen or hive that listens on another address does not start without a secret. Everyone who calls it, also from its own machine,
must then show that. Three things stay open:

- the pages themselves, which have no data
- `/health`
- `/v1/pair` of a hive, which gives a token for the pairing code. That token allows the same as the secret, so show the code only to
  people who may have that. The code works once, and there is a new one after 10 wrong tries

Each machine needs one open port: that of its hive, or of the queen. Workers listen on `127.0.0.1` only and answer only their own
hive.

## The two secrets

| Secret | Who shows it | What it allows |
|---|---|---|
| `RBEE_API_KEY` of the queen | Your programs, as API key | Use the models of all machines, and see the machines and their workers. On the machine of the queen also its [MCP server](/mcp), which controls all of them |
| `RBEE_TOKEN` of a hive | The queen and `rbee` | Everything at that hive: use, download and delete models, and start and stop workers |

They are separate, so a program on another machine that uses your models can not change your machines. Give each its own value. `rbee-hive share` makes
a token for you, and `rbee hive start NAME` does that on another machine and keeps the token in `~/.config/rbee/machines.json`. A
long random text also works:

```bash
openssl rand -hex 32
```

A browser that was paired has a token of its own, which allows the same as that of the hive. The hive keeps only hashes of these,
in `~/.config/rbee/hive-tokens.json`. To end all pairings, stop the hive, delete that file and start the hive.

## Use the queen from other machines

Put this in `~/.config/rbee/queen.env` and restart the queen:

```bash
RBEE_BIND_ADDR=0.0.0.0
RBEE_API_KEY=<a long random text>
```

`rbee` on that machine reads the key from there. Other programs get it as their API key.

## The traffic is not encrypted

rbee speaks plain HTTP, so everyone on the way can read prompts, answers and secrets. Use it inside a network that you trust, or
over a VPN such as Tailscale or WireGuard. Do not open its ports to the internet.

## Behind a proxy

A proxy can add TLS. Set the secret of the program **before** you put a proxy in front: the proxy calls it from the same machine, so
without a secret everyone who reaches the proxy may use it. The program can stay on `127.0.0.1`. The proxy must:

- pass on the `Host` and `Authorization` headers
- not buffer answers, which come as a stream
- not pass on `/v1/mcp` of the queen. To the queen the proxy is a program on its own machine, so with it everyone who has the key
  could control your machines

A program that has a secret takes any name in `Host`. One without a secret takes only an IP address, `localhost`, the name of the
machine (also with `.local`), the names by which containers reach it (`host.docker.internal` and `host.containers.internal`), and
those in `RBEE_TRUSTED_HOSTS`.
