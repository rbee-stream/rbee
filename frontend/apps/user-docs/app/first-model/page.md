# First model

This page starts a small model on one machine and asks it something. [Install](/) the programs first, and start the hive and
the queen.

## Download a model

```bash
rbee model download Qwen/Qwen2.5-0.5B-Instruct-GGUF
rbee model list
```

A model is a repository on Hugging Face with GGUF files. rbee picks one file of it: the first of the kinds `Q4_K_M`, `Q4_K_S`,
`Q5_K_M`, `Q4_0`, `Q5_K_S`, `Q5_0`, `Q6_K`, `Q8_0`, `Q3_K_M`, `F16` and `BF16` that is there. If there is none of these, it takes
the only file, and asks you to name one when there are several. To choose the file yourself, put its name after a colon:

```bash
rbee model download Qwen/Qwen2.5-0.5B-Instruct-GGUF:qwen2.5-0.5b-instruct-q8_0.gguf
```

A download that was interrupted goes on where it stopped when you give the same command again.

rbee loads GGUF files of the architectures `llama`, `qwen2`, `phi3` and `gemma3`, and no models that are split into parts. It
refuses a file with a tokenizer that it does not know, or whose context was made longer with YaRN. The
[model catalog](https://rbee.stream/models) shows which models that are, and how much memory each file needs.

For a gated model, accept its conditions on Hugging Face and give the hive a token: log in with `hf auth login` on the machine of
the hive, or set `HF_TOKEN` in [its settings](/settings#the-hive) and restart it.

## Start a worker

```bash
rbee worker spawn --model Qwen/Qwen2.5-0.5B-Instruct-GGUF
rbee worker list
```

The hive takes the best device that a worker can run on, and downloads the worker program for it when it has none. To choose
yourself:

```bash
rbee worker spawn --model Qwen/Qwen2.5-0.5B-Instruct-GGUF --worker cuda --device 1
```

`--worker` is `cpu`, `cuda` or `metal`. `--device` counts from 0 among the devices of that kind.

A chat, prompt and answer together, has room for 8192 tokens, or fewer if the model was made for fewer. More room takes more
memory:

```bash
rbee worker spawn --model Qwen/Qwen2.5-0.5B-Instruct-GGUF --context 32768
```

## Ask it something

```bash
rbee infer --model Qwen/Qwen2.5-0.5B-Instruct-GGUF "Why is the sky blue?"
```

The question goes to the queen, which picks a machine that has a worker for the model. Your own programs use the queen too, as
an [OpenAI API](/openai-api):

```bash
curl http://localhost:7833/v1/chat/completions --json '{
  "model": "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
  "messages": [{"role": "user", "content": "Why is the sky blue?"}]
}'
```

## Stop it

A worker holds its model in memory until you stop it, and the hive starts it again when the hive itself starts.

```bash
rbee worker stop <id>
rbee model remove Qwen/Qwen2.5-0.5B-Instruct-GGUF
```

`rbee worker list` shows the id. A model can be removed when no worker uses it.

## In the browser

The queen and the hive each have a page of their own, on `http://localhost:7833` and `http://localhost:7835`. You can also
control the hive of this computer from [rbee.stream](https://rbee.stream/connect): it asks for the code that
`rbee hive start` printed. To see that code again:

```bash
rbee hive pair-code
```

Safari does not let websites reach your own computer. Use Chrome, Edge or Firefox for rbee.stream.
