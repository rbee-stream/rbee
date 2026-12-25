# llm-worker-rbee

The program that runs a language model for a hive. It loads one model with [Candle](https://github.com/huggingface/candle)
and answers for it over HTTP. `rbee-hive` starts it; you only start it yourself to work on it.

There is one program per backend, each built with its own feature:

| Program | Feature | Runs on |
| --- | --- | --- |
| `llm-worker-rbee-cpu` | `cpu` (default) | CPU |
| `llm-worker-rbee-cuda` | `cuda` | NVIDIA GPU |
| `llm-worker-rbee-metal` | `metal` | Apple Silicon GPU |
| `llm-worker-rbee-rocm` | `rocm` | AMD GPU (never tested, not released) |

```bash
cargo build --release -p llm-worker-rbee --no-default-features --features cuda --bin llm-worker-rbee-cuda

llm-worker-rbee-cuda --model model.gguf --model-id org/repo:model.gguf --port 8090 --device 0
```

The model is one GGUF file with the architecture `llama`, `qwen2`, `phi3` or `gemma3`. `--context` is the most tokens of a
prompt and its answer together, by default 8192, and never more than the file says that the model was made for. The
memory for a conversation grows with it.

A file whose `rope.scaling.type` is not in `SUPPORTED_ROPE_SCALING` of `crates/contract`, as `yarn`, is refused. Phi 3 models
for a long context have two lists of rope factors: a context above that of their first training takes the long one, as in
llama.cpp.

The file also decides how text becomes tokens, the chat template and which tokens end an answer. A file whose
`tokenizer.ggml.model` is `gpt2` must name one of the pre-tokenizers in `SUPPORTED_PRETOKENIZERS` of `crates/contract`; a new
one needs its pattern in `src/backend/gguf_tokenizer.rs`.

`--stop-with-parent` ends it as soon as its stdin closes. `--version` prints its version and that of the protocol.

## HTTP

It listens on 127.0.0.1 only, and before it loads the model.

- `GET /health`, open to everybody: 503 `{"state":"loading","idle_ms":…}` while it loads the model, then 200
  `{"state":"ready","busy":…,"idle_ms":…,"model":…}`. The header `x-rbee-version` has its version. `idle_ms` is the time since the work last got a step
  further: a read of the model file, a part of the prompt (512 tokens, or 16 on a CPU), or a token of the answer.
- `POST /v1/jobs`, `GET /v1/jobs/{id}/stream` and `DELETE /v1/jobs/{id}`: the jobs of `crates/jobs`, with the one
  operation `infer`. One answer runs at a time and 32 can wait.

At SIGTERM or Ctrl-C the running answer gets 10 seconds to end; one that waits fails at once.

## Settings

| Variable | Meaning |
| --- | --- |
| `RBEE_WORKER_TOKEN` | Secret that callers must show. A hive gives each of its workers a new one |
| `RUST_LOG` | What it logs to stderr, by default `info` |

## Tests

`cargo test -p llm-worker-rbee` needs no model: `examples/fake_worker.rs` is the whole worker with an engine that
repeats what it is asked. `tools/e2e.sh` runs it with a real queen and hive.
The tests of the models write their own, with tiny random weights.

`tests/gpu.rs` compares a GPU with the CPU, on a machine that has one:

```bash
cargo test -p llm-worker-rbee --no-default-features --features cuda --test gpu -- --ignored   # or metal
```
