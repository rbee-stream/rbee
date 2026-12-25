# AI assistants (MCP)

An AI assistant on the machine of the queen, such as Claude Code, can do what you do with `rbee`: see your machines, download models,
start and stop workers, install a hive on another machine and ask your models something. The queen has an MCP server for that,
which runs whenever the queen does.

## Connect it

The address is:

```
http://localhost:7833/v1/mcp
```

For Claude Code:

```bash
claude mcp add --transport http --scope user rbee http://localhost:7833/v1/mcp
```

In the settings of most other programs:

```json
{"mcpServers": {"rbee": {"type": "http", "url": "http://localhost:7833/v1/mcp"}}}
```

A queen with a [secret](/settings#the-two-secrets) needs it here too, as the header `Authorization: Bearer <secret>`. For Claude Code,
add `--header "Authorization: Bearer <secret>"` to the command.

Then ask for what you want: "Which models run on my machines?", or "Install rbee on gaming-pc and start a small Qwen model there".

## What it can do

| Tool | What it does |
|---|---|
| `status` | Shows all machines with their devices, models and workers |
| `ask` | Lets a model answer |
| `download_model` | Downloads a model to a machine |
| `delete_model` | Deletes one, or ends its download |
| `start_worker` | Starts a worker for a model |
| `stop_worker` | Stops one |
| `install_worker_program` | Downloads the worker program for a kind of device. The first worker does this by itself |
| `delete_worker_program` | Deletes it |
| `ssh_machines` | Lists the machines in your ssh settings that rbee does not use yet |
| `install_hive` | Installs or updates a hive on another machine, and starts it |
| `start_hive` | Starts a hive, and puts its machine on the list |
| `stop_hive` | Stops one, with its workers |
| `restart_hive` | Starts one again, with its settings of now |
| `hive_status` | Asks the machine itself whether its hive runs |
| `uninstall_hive` | Removes a hive from a machine |
| `pairing_code` | Shows the code with which rbee.stream can use a hive |
| `add_machine` | Puts a machine on the list whose hive has no token |
| `remove_machine` | Takes one off the list |
| `wait_for_job` | Goes on waiting for work that takes long |
| `cancel_job` | Stops that work |

Other machines are reached [over ssh](/another-machine#over-ssh), as your account and without a password. A call answers within 45
seconds. A download or an install that takes longer goes on, and the assistant asks again with `wait_for_job`.

Two things stay for you: `rbee queen stop` and `rbee queen restart`, because the assistant would lose its connection, and
`rbee hive add` for a hive with a token, so that the token does not end up in a chat.

## Who can use it

Only programs on the machine of the queen, and no website. Without a secret that is **every** program and account there, and they
can then also start and stop programs of rbee on the machines that your ssh reaches. Set `RBEE_API_KEY` for the
[queen](/settings#the-queen) when you do not want that.

An assistant decides by itself what to call. Most ask you first, and the tools that stop or delete something say so. Let it ask for
those.
