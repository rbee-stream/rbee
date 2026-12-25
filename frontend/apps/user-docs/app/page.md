# Install

rbee stream runs language models on the machines you own and puts them behind one OpenAI-compatible API. Your prompts stay
on your network. It is free software (GPL-3.0-or-later).

## Install the programs

On Linux and macOS, and on Windows inside WSL 2:

```bash
curl -fsSL https://rbee.stream/install | sh
```

This puts three programs in `~/.local/bin`. It needs `curl` and `tar`, and no root.

| Program | What it does | Port |
|---|---|---|
| `rbee` | The command line | |
| `queen-rbee` | One for all your machines. Has the OpenAI-compatible API and sends each request to a worker that has its model | 7833 |
| `rbee-hive` | One on each machine that runs models. Downloads models, and installs, starts and stops workers | 7835 |

A **worker** runs one model on one device. The hive downloads the program for it at its first use.

If the installer says that `~/.local/bin` is not on your `PATH`, add it with the line that it prints.

## Start them

```bash
rbee hive start
rbee queen start
rbee status
```

Both keep running when you close the terminal. `rbee status` shows whether the queen reaches the hive; the queen needs a few
seconds to notice a hive that has just started. Next: [run your first model](/first-model).

## What it runs on

These programs are released:

| System | Processor | Worker |
|---|---|---|
| Linux | x86_64 | `cpu`, for a processor with AVX2 and FMA (most since 2013) |
| Linux | x86_64 with an NVIDIA GPU | `cuda`, for compute capability 8.0 or newer (RTX 30 series and later) |
| Linux | aarch64 | `cpu` |
| macOS | Apple Silicon | `metal` |
| macOS | Intel | `cpu`, for a processor with AVX2 and FMA |

The CUDA worker needs the NVIDIA driver, with `nvidia-smi`, and the CUDA 13 libraries cuBLAS, cuRAND and NVRTC. No worker
for AMD GPUs is released. There, models run on the CPU.

For another device or processor you can
[build a worker yourself](https://github.com/rbee-stream/rbee#build-from-source).

## Settings of the installer

The installer reads three variables:

| Variable | What it sets |
|---|---|
| `VERSION` | The release to install, such as `0.2.0`. Default: the latest |
| `INSTALL_DIR` | Where the programs go. Default: `~/.local/bin` |
| `RBEE_RELEASE_URL` | An address to download from in place of GitHub |

They must be set for `sh`, not for `curl`:

```bash
curl -fsSL https://rbee.stream/install | VERSION=0.2.0 sh
```

It checks what it downloads against the checksums of the release.

## Start at boot

On Linux, systemd can run the queen and the hive as services of your account. The units come with each release, and
each lists its steps: [rbee-queen.service](https://github.com/rbee-stream/rbee/releases/latest/download/rbee-queen.service) and
[rbee-hive.service](https://github.com/rbee-stream/rbee/releases/latest/download/rbee-hive.service). With a unit in place,
`rbee queen start`, `rbee hive start` and the commands to stop and restart go through systemd. Settings then have to be in
[the settings files](/settings#where-settings-go).

A hive starts its last workers again, and each holds its model in memory also when it is idle. On a machine that you also use
for other work, start the hive when you need it.

## Update and remove

To update, run the installer again and restart what runs. Use the same version on all your machines.

```bash
rbee queen restart
rbee hive restart
```

To remove everything, stop both and delete the programs and these folders:

```bash
rbee hive stop
rbee queen stop
rm ~/.local/bin/rbee ~/.local/bin/queen-rbee ~/.local/bin/rbee-hive
rm -rf ~/.config/rbee ~/.cache/rbee ~/.local/share/rbee ~/.local/state/rbee
```

`~/.cache/rbee` has the models.
