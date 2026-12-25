# OpenAI API

Programs that can talk to OpenAI can use your own models through the queen.

Give them this base URL:

```
http://localhost:7833/v1
```

The API key can be any text, unless the queen has a [secret](/settings#the-two-secrets): then it is that one. A queen that
listens for other machines always has one.

```bash
export OPENAI_BASE_URL=http://localhost:7833/v1
export OPENAI_API_KEY=none
```

## Models

`GET /v1/models` lists the models that have a worker which is ready. `model` in a request is a name from there, such as
`Qwen/Qwen2.5-0.5B-Instruct-GGUF:qwen2.5-0.5b-instruct-q4_k_m.gguf`. The part before the colon is enough when workers serve only
one file of that repository.

A model without a worker is not started by a request. [Start a worker](/first-model#start-a-worker) for it first.

## Chat completions

`POST /v1/chat/completions`:

```bash
curl http://localhost:7833/v1/chat/completions --json '{
  "model": "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
  "messages": [
    {"role": "system", "content": "Answer in one sentence."},
    {"role": "user", "content": "Why is the sky blue?"}
  ],
  "stream": true
}'
```

With the Python package of OpenAI:

```python
from openai import OpenAI

client = OpenAI(base_url="http://localhost:7833/v1", api_key="none")
answer = client.chat.completions.create(
    model="Qwen/Qwen2.5-0.5B-Instruct-GGUF",
    messages=[{"role": "user", "content": "Why is the sky blue?"}],
)
print(answer.choices[0].message.content)
```

### What a request can have

| Field | Meaning | Default |
|---|---|---|
| `model` | Required | |
| `messages` | Required. `role` is `system`, `developer` (the same as `system`), `user` or `assistant`. `content` is text, or a list of parts of type `text` | |
| `max_tokens`, `max_completion_tokens` | The most tokens of the answer | 512 |
| `temperature` | From 0 to 2. 0 always takes the most likely token | 0.7 |
| `top_p` | Above 0 and at most 1 | 0.9 |
| `stop` | A text, or a list of texts, before which the answer ends | |
| `seed` | The same seed gives the same choices | random |
| `stream` | Send the answer in pieces, as server-sent events | `false` |
| `stream_options.include_usage` | Send the token counts in the last piece | `false` |

### What it does not support

A request with one of these gets status 400, and `param` in the error names the field:

- `tools`, `functions` and `function_call`, a `tool_choice` other than `none` or `auto`, and messages with tool calls or their
  results
- a `response_format` other than `text`
- `n` other than 1
- `logprobs`, `top_logprobs` and `logit_bias`
- a `frequency_penalty` or `presence_penalty` other than 0
- content other than text, such as images

Other fields are ignored. There are no other OpenAI routes: no embeddings, no Responses API, no legacy completions.

## Errors

Errors have the form of OpenAI, except 401 and 403, which have the [form of the hive](/hive-api#errors):

```json
{"error": {"code": null, "message": "rbee does not support this value of 'tools'", "param": "tools", "type": "invalid_request_error"}}
```

| Status | When |
|---|---|
| 400 | The request is wrong, or asks for something that is not supported |
| 401 | The queen has a secret and the key is not that |
| 404 | No worker runs for this model (`code` is `model_not_found`) |
| 503 | A worker still loads the model, or its machine is not reached |
| 500 | The worker failed |

When a worker fails before its first token, the queen tries others that have the model, three at most in all.
