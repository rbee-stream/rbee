# Add another machine

One queen can use the hives of many machines. You run these commands on the machine of the queen; `gaming-pc` is the other one.

## Over ssh

`rbee` uses your own ssh settings and never asks for a password, so this must work first:

```bash
ssh gaming-pc true
```

Then install a hive there and start it:

```bash
rbee hive install gaming-pc
rbee hive start gaming-pc
rbee status
```

`rbee hive install` runs the installer on that machine, for the same version as your `rbee`. The machine needs `curl` and
`tar`. With `--start` it does both steps in one.

`rbee hive start` gives a hive that has none a [token](/settings#the-two-secrets) and lets it listen on all its addresses,
unless its settings name one. It then puts the machine on the list of your queen and tests whether this machine reaches it. If
not, the message says which TCP port to open in the firewall there. The port is 7835 unless you set another.

To let the hive listen on one address only, such as that of a tailnet, run this on the other machine before the start:

```bash
rbee-hive share --bind 100.64.0.7
```

## Use it

`--hive` names the machine. Without it, a command is for the hive of this machine.

```bash
rbee model --hive gaming-pc download Qwen/Qwen2.5-0.5B-Instruct-GGUF
rbee worker --hive gaming-pc spawn --model Qwen/Qwen2.5-0.5B-Instruct-GGUF
rbee infer --model Qwen/Qwen2.5-0.5B-Instruct-GGUF "Hello"
```

`rbee infer` needs no machine: the queen finds one with the model. When several have it, the queen takes the one with the least
to do.

`rbee hive stop`, `restart`, `status`, `pair-code` and `uninstall` take the name of a machine too. `rbee hive list` shows the
list.

## Without ssh

[Install](/) the programs on the other machine yourself. Let its hive listen for other machines, and start it:

```bash
rbee-hive share
rbee-hive start
```

`rbee-hive share` prints its port, address and token as JSON. Add the machine on the side of the queen; the command asks for the
token:

```bash
rbee hive add gaming-pc http://192.168.1.100:7835
```

In a script, give the token on standard input. `rbee hive remove gaming-pc` takes the machine off the list and changes nothing
on it.

## Without rbee

A queen can also get its machines from its settings, for example in a container or on a server that you set up with other tools.
Put them in `~/.config/rbee/queen.env` on the machine of the queen:

```bash
RBEE_HIVES=gaming-pc=http://192.168.1.100:7835,mac=http://192.168.1.101:7835
RBEE_TOKEN=<the token of these hives>
```

and these in `~/.config/rbee/hive.env` on each of the others:

```bash
RBEE_BIND_ADDR=0.0.0.0
RBEE_TOKEN=<the same token>
```

Then start each with `queen-rbee start` and `rbee-hive start`. All hives in `RBEE_HIVES` share one token. A machine that is there
goes before one with the same name on the list of `rbee`, and is changed only there. When you reach it over ssh by its name,
`rbee hive start`, `stop` and `restart` work for it too, and change none of these settings.

## Take it away

```bash
rbee hive uninstall gaming-pc
```

This stops the hive, removes `rbee-hive` from the machine and takes it off the list. It prints what stays there: the programs
`rbee` and `queen-rbee`, and the folders with the settings, logs, models and worker programs.
