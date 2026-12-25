# Command line

`rbee` is the command for daily use. `queen-rbee` and `rbee-hive` are the programs that it starts, on this machine or on another
one.

Results go to standard output, all else to standard error. A command that fails has an exit code other than 0:

| Exit code | Meaning |
|---|---|
| 1 | It failed. The message says why |
| 2 | The command is not written right |
| 3 | `status`: the queen or hive does not run |
| 4 | `queen-rbee start` and `rbee-hive start`: it runs already, with other settings. `run`: it runs already |

<!-- commands: written by bin/00_rbee_keeper/src/cli/docs.rs -->

## rbee

Runs language models on your own machines. Without a command it opens the desktop app, when it has that

```text
rbee [OPTIONS] [COMMAND]
```

| Argument | Meaning |
|---|---|
| `--json` | Print the result as JSON |

### rbee status

Show the machines of the queen, whether it reaches them, and their workers

```text
rbee status [OPTIONS]
```

### rbee queen

The queen of this machine

### rbee queen start

Start the queen in the background, or with systemd when that has a unit for it

```text
rbee queen start [OPTIONS]
```

### rbee queen stop

Stop the queen

```text
rbee queen stop [OPTIONS]
```

### rbee queen restart

Stop the queen and start it with the settings of now

```text
rbee queen restart [OPTIONS]
```

### rbee queen status

Print whether and where the queen runs. The exit code is 3 when it does not run

```text
rbee queen status [OPTIONS]
```

### rbee hive

The hives and the list of machines (start, stop, install, add, etc.)

### rbee hive list

List the machines whose hives the queen and `rbee` use

```text
rbee hive list [OPTIONS]
```

Also: `ls`

### rbee hive add

Put a machine on that list, or change it. Its token comes from stdin, or is asked for

```text
rbee hive add [OPTIONS] <NAME> <URL>
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Name of your choice, for `--hive` |
| `<URL>` | Address of its hive, e.g. `http://192.168.1.5:7835`. `rbee-hive share` prints the port |
| `--ssh <SSH>` | Its name in ~/.ssh/config. A machine that is changed keeps the one it has |

### rbee hive remove

Take a machine off that list

```text
rbee hive remove [OPTIONS] <NAME>
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Machine on the list |

### rbee hive start

Start a hive. One on another machine is made reachable from here with a token, and put on the list

```text
rbee hive start [OPTIONS] [NAME]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Machine on the list, or a name for ssh. Default: `localhost` |

### rbee hive stop

Stop a hive

```text
rbee hive stop [OPTIONS] [NAME]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Machine on the list, or a name for ssh. Default: `localhost` |

### rbee hive restart

Stop a hive and start it with the settings of now

```text
rbee hive restart [OPTIONS] [NAME]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Machine on the list, or a name for ssh. Default: `localhost` |

### rbee hive status

Print whether and where a hive runs. The exit code is 3 when it does not run

```text
rbee hive status [OPTIONS] [NAME]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Machine on the list, or a name for ssh. Default: `localhost` |

### rbee hive pair-code

Print the code with which a browser can use a hive

```text
rbee hive pair-code [OPTIONS] [NAME]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Machine on the list. Default: `localhost` |

### rbee hive install

Install rbee on another machine, in the version of this program. A hive that runs there is started again

```text
rbee hive install [OPTIONS] <NAME>
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Machine on the list, or a name for ssh |
| `-b, --binary <BINARY>` | Install this rbee-hive program instead of a release |
| `--start` | Also start a hive that does not run, and put the machine on the list |

### rbee hive uninstall

Stop a hive, remove its program, and take the machine off the list

```text
rbee hive uninstall [OPTIONS] <NAME>
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Machine on the list, or a name for ssh |

### rbee worker

The workers and the worker programs of a machine

| Argument | Meaning |
|---|---|
| `--hive <MACHINE>` | Machine to operate on, as in `rbee hive list`. Default: `localhost` |

### rbee worker installed

List the worker programs that the hive downloaded

```text
rbee worker installed [OPTIONS]
```

### rbee worker install

Download the worker program for a backend. A start of a worker does this too

```text
rbee worker install [OPTIONS] <BACKEND>
```

| Argument | Meaning |
|---|---|
| `<BACKEND>` | cpu, cuda or metal |

### rbee worker remove

Remove a worker program that the hive downloaded

```text
rbee worker remove [OPTIONS] <BACKEND>
```

Also: `rm`

| Argument | Meaning |
|---|---|
| `<BACKEND>` | cpu, cuda or metal |

### rbee worker spawn

Start a worker with a model

```text
rbee worker spawn [OPTIONS] --model <MODEL>
```

| Argument | Meaning |
|---|---|
| `--model <MODEL>` | Model to load |
| `--worker <WORKER>` | cpu, cuda or metal (default: the hive chooses the best one that this machine can run) |
| `--device <DEVICE>` | Number of the device among those of its backend (default: the first that can run it) |
| `--context <CONTEXT>` | Most tokens of a prompt and its answer together. More takes more memory (default: 8192, and never more than the model was made for) |

### rbee worker list

List the workers that the hive started, with their state

```text
rbee worker list [OPTIONS]
```

Also: `ls`

### rbee worker stop

Stop a worker, or forget one that failed

```text
rbee worker stop [OPTIONS] <WORKER_ID>
```

| Argument | Meaning |
|---|---|
| `<WORKER_ID>` | Worker from `rbee worker list` (e.g., "cuda0-7f3a") |

### rbee model

The models on a machine

| Argument | Meaning |
|---|---|
| `--hive <MACHINE>` | Machine to operate on, as in `rbee hive list`. Default: `localhost` |

### rbee model download

Download a model from Hugging Face

```text
rbee model download [OPTIONS] <MODEL>
```

Also: `dl`

| Argument | Meaning |
|---|---|
| `<MODEL>` | org/repo, or org/repo:file.gguf when the repository has several files |

### rbee model list

List the models, also those that are being downloaded and downloads that stopped

```text
rbee model list [OPTIONS]
```

Also: `ls`

### rbee model get

Show one model

```text
rbee model get [OPTIONS] <ID>
```

Also: `show`

| Argument | Meaning |
|---|---|
| `<ID>` | Model from `rbee model list` |

### rbee model remove

Remove a model, or end its download and remove what is left of that

```text
rbee model remove [OPTIONS] <ID>
```

Also: `rm`

| Argument | Meaning |
|---|---|
| `<ID>` | Model from `rbee model list` |

### rbee infer

Let a model answer. Only the answer goes to stdout

```text
rbee infer [OPTIONS] --model <MODEL> <PROMPT>
```

| Argument | Meaning |
|---|---|
| `--hive <MACHINE>` | Machine to run inference on, as in `rbee status` (default: the queen chooses) |
| `--model <MODEL>` | Model identifier |
| `<PROMPT>` | Your question, which the model gets as one message |
| `--max-tokens <MAX_TOKENS>` | Maximum tokens to generate (default: 512) |
| `--temperature <TEMPERATURE>` | Sampling temperature, from 0 to 2 (default: 0.7) |
| `--top-p <TOP_P>` | Nucleus sampling, above 0 and at most 1 (default: 0.9) |
| `--top-k <TOP_K>` | Choose from so many of the most likely tokens, 0 for all (default: 50) |
| `--worker-id <WORKER_ID>` | Worker to use, as in `rbee status` (default: the queen chooses) |

## queen-rbee

rbee queen: chooses a worker for each inference, and offers the OpenAI API

```text
queen-rbee [OPTIONS]
queen-rbee <COMMAND>
```

| Argument | Meaning |
|---|---|
| `-p, --port <PORT>` | Port to listen on, instead of the one in the settings |

### queen-rbee run

Run here until it is told to stop. The same as no command

```text
queen-rbee run [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `-p, --port <PORT>` | Port to listen on, instead of the one in the settings |

### queen-rbee start

Start it in the background, or with systemd when that has a unit for it

```text
queen-rbee start
```

### queen-rbee stop

Stop it

```text
queen-rbee stop
```

### queen-rbee restart

Stop it and start it with the settings of now

```text
queen-rbee restart
```

### queen-rbee status

Print whether and where it runs, as JSON. The exit code is 3 when it does not run

```text
queen-rbee status
```

## rbee-hive

rbee Hive Daemon - Worker and model management

```text
rbee-hive [OPTIONS]
rbee-hive <COMMAND>
```

| Argument | Meaning |
|---|---|
| `-p, --port <PORT>` | Port to listen on, instead of the one in the settings |

### rbee-hive run

Run here until it is told to stop. The same as no command

```text
rbee-hive run [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `-p, --port <PORT>` | Port to listen on, instead of the one in the settings |

### rbee-hive start

Start it in the background, or with systemd when that has a unit for it

```text
rbee-hive start
```

### rbee-hive stop

Stop it

```text
rbee-hive stop
```

### rbee-hive restart

Stop it and start it with the settings of now

```text
rbee-hive restart
```

### rbee-hive status

Print whether and where it runs, as JSON. The exit code is 3 when it does not run

```text
rbee-hive status
```

### rbee-hive share

Let the hive listen for other machines from its next start on, and print its port, address and token as JSON. An address and a token that are set stay

```text
rbee-hive share [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `--bind <BIND>` | Address to listen on, in place of the one that is set. Without either it is 0.0.0.0 |
| `--show` | Change nothing, only print |

<!-- /commands -->
