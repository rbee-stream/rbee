# rbee stream (pronounced "are-bee")

rbee stream runs language models on the machines you own and puts them behind one OpenAI-compatible API. A desktop with
an NVIDIA card, a Mac and a server without a GPU can all take part. Your prompts stay on your network.

It is an early release (0.2), written almost entirely by AI. Audit it before you rely on it.

- Documentation: [docs.rbee.stream](https://docs.rbee.stream)
- Models and workers to choose from, and control of your machines from the browser: [rbee.stream](https://rbee.stream)

## How it fits together

```
rbee, your editor, curl ──> queen-rbee (one, port 7833) ──> rbee-hive (each machine, port 7835) ──> workers
```

- **`queen-rbee`** has the OpenAI-compatible API and sends each request to a worker that has its model.
- **`rbee-hive`** runs on each machine with workers. It downloads models, and installs, starts and stops workers.
- **A worker** runs one model on one device: CPU, CUDA (NVIDIA) or Metal (Apple Silicon). The hive downloads the program
  for it at its first use.
- **`rbee`** is the command line for all of this.

The worker for images (`bin/31_sd_worker_rbee`) is parked: it compiles, but it is not part of a release.

## Install

On Linux and macOS (on Windows: in WSL 2):

```bash
curl -fsSL https://rbee.stream/install | sh
```

This puts `rbee`, `queen-rbee` and `rbee-hive` in `~/.local/bin`.

## Use it

```bash
rbee queen start
rbee hive start                 # prints the code with which rbee.stream can control this machine

rbee model download Qwen/Qwen2.5-0.5B-Instruct-GGUF
rbee worker spawn --model Qwen/Qwen2.5-0.5B-Instruct-GGUF --worker cpu   # or cuda, or metal
rbee infer --model Qwen/Qwen2.5-0.5B-Instruct-GGUF "Hello"

rbee status                     # the machines, whether the queen reaches them, and their workers
rbee status --json              # every command can print its result as JSON
rbee worker spawn --model <model> --context 32768   # room for longer chats than the default of 8192 tokens; takes more memory
rbee worker list
rbee worker stop <id>
```

Point any OpenAI client at the queen, or let an [AI assistant](https://docs.rbee.stream/mcp) control your machines:

```bash
curl http://localhost:7833/v1/chat/completions --json '{
  "model": "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
  "messages": [{"role": "user", "content": "Hello"}]
}'
```

Its base URL is `http://localhost:7833/v1`. The API key can be any text, unless you set `RBEE_API_KEY` for the queen.

The queen and the hive have the same commands. Both keep running when you close the terminal:

```bash
rbee queen stop
rbee queen restart              # with the settings of now
rbee queen status               # address, log and more; exit code 3 when it does not run
rbee hive pair-code             # the code for the browser again
```

Settings go in `~/.config/rbee/queen.env` and `~/.config/rbee/hive.env`, or in the environment of the start. See
[Settings and security](https://docs.rbee.stream/settings).

## A second machine

`rbee` installs and starts a hive on another machine over ssh. It uses your own ssh settings, so `ssh gaming-pc` must work
without a password.

```bash
rbee hive install gaming-pc
rbee hive start gaming-pc

rbee model --hive gaming-pc download Qwen/Qwen2.5-0.5B-Instruct-GGUF
rbee worker --hive gaming-pc spawn --model Qwen/Qwen2.5-0.5B-Instruct-GGUF --worker cuda
rbee infer --model Qwen/Qwen2.5-0.5B-Instruct-GGUF "Hello"
```

The first start gives that hive a token, lets it listen on all addresses, and puts the machine on the list of your queen
(`~/.config/rbee/machines.json`). When this machine does not reach the hive, the message tells which port to open. To
choose the address, for example that of a tailnet, run `rbee-hive share --bind <address>` there first.

`rbee hive stop`, `restart`, `status`, `pair-code` and `uninstall` take the name of a machine too, and `rbee hive list`
shows the list. For a machine that you do not reach over ssh, run `rbee-hive share` and `rbee-hive start` on it, and add it
here with its token:

```bash
rbee hive add gaming-pc http://192.168.1.100:7835
```

## With systemd

To let systemd run the queen or a hive, use the user units of the release, [`rbee-queen.service`](https://github.com/rbee-stream/rbee/releases/latest/download/rbee-queen.service) and
[`rbee-hive.service`](https://github.com/rbee-stream/rbee/releases/latest/download/rbee-hive.service); each lists its steps.
With the unit in place, `rbee queen start`, `rbee hive start` and the commands to stop and restart go through systemd.
Settings then have to be in `queen.env` or `hive.env`, of which [`deploy/systemd/`](deploy/systemd/) has examples.

Both are light and can start at boot. A worker takes memory of the graphics card while it has work and for 5 minutes after, and
then sleeps until the next request. `RBEE_SLEEP_AFTER` in `hive.env` sets another number of minutes, or `never`.

## Security

- All programs listen on `127.0.0.1` by default. There every program on the machine may use them; websites may not, except
  after pairing.
- A queen or hive that listens for other machines needs a secret, and does not start without one. Workers never do; they
  answer only their hive.
- The traffic is not encrypted. Use a tailnet, or a proxy with TLS. Set the secret before you put a proxy in front.

More in [Settings and security](https://docs.rbee.stream/settings).

## Build from source

This needs Rust, a C compiler and the OpenSSL headers; the web pages need pnpm. The forks in `deps/` are submodules:

```bash
git clone https://github.com/rbee-stream/rbee.git
cd rbee
git -c url."https://github.com/".insteadOf="git@github.com:" submodule update --init deps/candle deps/rocm-rs

# The web pages of queen and hive. Without this step they have none.
pnpm install && pnpm exec turbo run build --filter=@rbee/queen-rbee-ui --filter=@rbee/rbee-hive-ui

cargo build --release -p rbee-keeper --no-default-features
cargo build --release -p queen-rbee -p rbee-hive
install -m 755 target/release/{rbee,queen-rbee,rbee-hive} ~/.local/bin/
```

A worker is a build of its own for each kind of device. The hive takes the one beside it, when that is of the same version:

```bash
cargo build --release -p llm-worker-rbee --no-default-features --features cuda --bin llm-worker-rbee-cuda
install -m 755 target/release/llm-worker-rbee-cuda ~/.local/bin/
```

For an `rbee` with the desktop app, which needs GTK and WebKit (`libwebkit2gtk-4.1-dev` on Debian and Ubuntu):

```bash
pnpm exec turbo run build --filter=@rbee/keeper-ui
cargo build --release -p rbee-keeper --features packaged
```

To bring your build to another machine:
`rbee hive install gaming-pc --binary target/release/rbee-hive`.

How it works inside is in [ARCHITECTURE.md](ARCHITECTURE.md), and how to change it in [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). Built by [Vince Liem](https://www.linkedin.com/in/vincepaulliem/).
