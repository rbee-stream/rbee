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

llm-worker-rbee-cuda --worker-id test --model model.gguf --model-ref org/repo:model.gguf --port 8090 --device 0
```

`--stop-with-parent` ends it as soon as its stdin closes. `--version` prints its version and that of the protocol.

## HTTP

It listens before it loads the model.

- `GET /health`, open to everybody: 503 `{"state":"loading","idle_ms":…}` while it loads the model, then 200
  `{"state":"ready","busy":…,"idle_ms":…,"model":…,"version":…}`. `idle_ms` is the time since the work last got a step
  further: a read of the GGUF file, or a token. Safetensors are mapped into memory, so their reads do not count.
- `POST /v1/jobs`, `GET /v1/jobs/{id}/stream` and `DELETE /v1/jobs/{id}`: the jobs of `crates/jobs`, with the one
  operation `infer`. One answer runs at a time and 32 can wait.

At SIGTERM or Ctrl-C the running answer gets 10 seconds to end; one that waits fails at once.

## Settings

| Variable | Meaning |
| --- | --- |
| `RBEE_WORKER_BIND_ADDR`, else `RBEE_BIND_ADDR` | Address to listen on, by default 127.0.0.1 |
| `RBEE_TOKEN` | Secret that callers must show. Needed for an address that is not loopback |
| `RUST_LOG` | What it logs to stderr, by default `info` |

For developers:

| Variable | Meaning |
| --- | --- |
| `RBEE_DTYPE` | Number type of safetensors weights: `f32`, `f16` or `bf16`. By default `bf16` on CUDA and `f32` elsewhere |
| `RBEE_CUDA_FORCE_DMMV` | `0` uses Candle's faster CUDA kernels for quantized weights, which give wrong answers for some models |

## Tests

`cargo test -p llm-worker-rbee` needs no model: `examples/fake_worker.rs` is the whole worker with an engine that
repeats what it is asked. `tools/e2e.sh` runs it with a real queen and hive.
