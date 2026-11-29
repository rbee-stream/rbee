//! Chat templates: turn a list of messages into the prompt format a model was trained on.
//!
//! Templates are the Jinja `chat_template` that ships with the model, from
//! `tokenizer_config.json` / `chat_template.jinja` next to safetensors weights, or from
//! the `tokenizer.chat_template` key of a GGUF file. They are rendered with minijinja and
//! its Python-compatible string methods, which HF templates rely on.

use anyhow::{Context, Result};
use minijinja::{Environment, Error, ErrorKind};
use operations_contract::ChatMessage;
use std::path::Path;
use tokenizers::Tokenizer;

/// A model's chat template plus the special tokens it refers to
#[derive(Debug, Clone)]
pub struct ChatTemplate {
    source: String,
    bos_token: String,
    eos_token: String,
}

impl ChatTemplate {
    /// Create a template from Jinja source
    pub fn new(source: impl Into<String>, bos_token: impl Into<String>, eos_token: impl Into<String>) -> Self {
        Self { source: source.into(), bos_token: bos_token.into(), eos_token: eos_token.into() }
    }

    /// Find the chat template for a model path (safetensors directory or .gguf file)
    pub fn find(model_path: &Path, tokenizer: &Tokenizer) -> Option<Self> {
        let found = if model_path.extension().and_then(|e| e.to_str()) == Some("gguf") {
            from_gguf(model_path, tokenizer)
        } else {
            let dir = if model_path.is_dir() { model_path } else { model_path.parent()? };
            from_model_dir(dir)
        };
        match found {
            Ok(template) => template,
            Err(e) => {
                tracing::warn!("Ignoring unreadable chat template: {e:#}");
                None
            }
        }
    }

    /// Render `messages` and open an assistant turn for the model to complete
    pub fn render(&self, messages: &[ChatMessage]) -> Result<String> {
        let mut env = Environment::new();
        env.set_unknown_method_callback(minijinja_contrib::pycompat::unknown_method_callback);
        env.add_function("raise_exception", |msg: String| -> Result<String, Error> {
            Err(Error::new(ErrorKind::InvalidOperation, msg))
        });
        // Used by Llama 3.1+ templates for the "Today Date" line
        env.add_function("strftime_now", |format: String| chrono::Local::now().format(&format).to_string());

        let messages: Vec<_> = messages
            .iter()
            .map(|m| minijinja::context! { role => m.role.as_str(), content => m.content.as_str() })
            .collect();
        env.render_str(
            &self.source,
            minijinja::context! {
                messages => messages,
                bos_token => self.bos_token.as_str(),
                eos_token => self.eos_token.as_str(),
                add_generation_prompt => true,
            },
        )
        .context("Failed to render chat template")
    }
}

/// Prompt for models without a chat template: a plain "role: content" transcript
pub fn plain_transcript(messages: &[ChatMessage]) -> String {
    let mut prompt = String::new();
    for m in messages {
        prompt.push_str(&m.role);
        prompt.push_str(": ");
        prompt.push_str(m.content.trim());
        prompt.push('\n');
    }
    prompt.push_str("assistant:");
    prompt
}

fn from_model_dir(dir: &Path) -> Result<Option<ChatTemplate>> {
    let config: serde_json::Value = match std::fs::read_to_string(dir.join("tokenizer_config.json")) {
        Ok(text) => serde_json::from_str(&text).context("tokenizer_config.json is not valid JSON")?,
        Err(_) => serde_json::Value::Null,
    };

    // Newer HF repos ship the template as its own file
    let source = match std::fs::read_to_string(dir.join("chat_template.jinja")) {
        Ok(source) => Some(source),
        Err(_) => match &config["chat_template"] {
            serde_json::Value::String(s) => Some(s.clone()),
            // A list of named templates; "default" is the chat one
            serde_json::Value::Array(list) => list
                .iter()
                .find(|t| t["name"] == "default")
                .or_else(|| list.first())
                .and_then(|t| t["template"].as_str())
                .map(str::to_string),
            _ => None,
        },
    };

    Ok(source.map(|source| ChatTemplate::new(source, token_text(&config["bos_token"]), token_text(&config["eos_token"]))))
}

/// `bos_token`/`eos_token` are either a string or `{"content": "..."}`
fn token_text(value: &serde_json::Value) -> String {
    value.as_str().or_else(|| value["content"].as_str()).unwrap_or_default().to_string()
}

fn from_gguf(path: &Path, tokenizer: &Tokenizer) -> Result<Option<ChatTemplate>> {
    let mut file = std::fs::File::open(path)?;
    let content = candle_core::quantized::gguf_file::Content::read(&mut file)?;
    let get = |key: &str| content.metadata.get(key);
    let Some(source) = get("tokenizer.chat_template").and_then(|v| v.to_string().ok()) else {
        return Ok(None);
    };
    let token = |key: &str| {
        get(key)
            .and_then(|v| v.to_u32().ok())
            .and_then(|id| tokenizer.id_to_token(id))
            .unwrap_or_default()
    };
    Ok(Some(ChatTemplate::new(
        source.clone(),
        token("tokenizer.ggml.bos_token_id"),
        token("tokenizer.ggml.eos_token_id"),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs() -> Vec<ChatMessage> {
        vec![
            ChatMessage { role: "system".into(), content: "Be brief.".into() },
            ChatMessage { role: "user".into(), content: "Hi".into() },
        ]
    }

    /// The ChatML template used by Qwen and many fine-tunes
    const CHATML: &str = "{% for message in messages %}{{'<|im_start|>' + message['role'] + '\n' + message['content'] + '<|im_end|>' + '\n'}}{% endfor %}{% if add_generation_prompt %}{{ '<|im_start|>assistant\n' }}{% endif %}";

    /// Abridged Llama 3 template: uses .strip(), loop.first and bos_token
    const LLAMA3: &str = "{% set loop_messages = messages %}{% for message in loop_messages %}{% set content = '<|start_header_id|>' + message['role'] + '<|end_header_id|>\n\n'+ message['content'] | trim + '<|eot_id|>' %}{% if loop.index0 == 0 %}{% set content = bos_token + content %}{% endif %}{{ content }}{% endfor %}{% if add_generation_prompt %}{{ '<|start_header_id|>assistant<|end_header_id|>\n\n' }}{% endif %}";

    #[test]
    fn renders_chatml() {
        let t = ChatTemplate::new(CHATML, "", "<|im_end|>");
        assert_eq!(
            t.render(&msgs()).unwrap(),
            "<|im_start|>system\nBe brief.<|im_end|>\n<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn renders_llama3_with_bos() {
        let t = ChatTemplate::new(LLAMA3, "<|begin_of_text|>", "<|eot_id|>");
        assert_eq!(
            t.render(&msgs()).unwrap(),
            "<|begin_of_text|><|start_header_id|>system<|end_header_id|>\n\nBe brief.<|eot_id|><|start_header_id|>user<|end_header_id|>\n\nHi<|eot_id|><|start_header_id|>assistant<|end_header_id|>\n\n"
        );
    }

    #[test]
    fn python_string_methods_and_raise_exception_work() {
        let t = ChatTemplate::new(
            "{% if messages[0]['role'] != 'system' %}{{ raise_exception('need system') }}{% endif %}{{ messages[1]['content'].strip().upper() }}",
            "",
            "",
        );
        assert_eq!(t.render(&msgs()).unwrap(), "HI");
        let err = t.render(&msgs()[1..]).unwrap_err();
        assert!(format!("{err:#}").contains("need system"));
    }

    #[test]
    fn reads_template_and_tokens_from_tokenizer_config() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("tokenizer_config.json"),
            serde_json::json!({
                "chat_template": [{"name": "tool_use", "template": "x"}, {"name": "default", "template": CHATML}],
                "bos_token": {"content": "<s>"},
                "eos_token": "</s>",
            })
            .to_string(),
        )
        .unwrap();

        let t = from_model_dir(dir.path()).unwrap().unwrap();
        assert_eq!(t.source, CHATML);
        assert_eq!((t.bos_token.as_str(), t.eos_token.as_str()), ("<s>", "</s>"));
    }

    #[test]
    fn plain_transcript_for_models_without_templates() {
        assert_eq!(plain_transcript(&msgs()), "system: Be brief.\nuser: Hi\nassistant:");
    }
}
