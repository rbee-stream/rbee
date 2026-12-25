//! Chat templates: turn a list of messages into the prompt format a model was trained on.
//!
//! Templates are the Jinja `tokenizer.chat_template` of a GGUF file. They are rendered with minijinja and
//! its Python-compatible string methods, which HF templates rely on.

use anyhow::{Context, Result};
use candle_core::quantized::gguf_file::Value;
use minijinja::{Environment, Error, ErrorKind};
use rbee_contract::ChatMessage;
use std::collections::HashMap;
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

    /// The chat template of a model file, if it has one
    pub fn from_metadata(metadata: &HashMap<String, Value>, tokenizer: &Tokenizer) -> Option<Self> {
        let source = metadata.get("tokenizer.chat_template")?.to_string().ok()?;
        let token = |key: &str| {
            let id = metadata.get(key).and_then(|id| id.to_u32().ok());
            id.and_then(|id| tokenizer.id_to_token(id)).unwrap_or_default()
        };
        let (bos, eos) = (token("tokenizer.ggml.bos_token_id"), token("tokenizer.ggml.eos_token_id"));
        Some(Self::new(source, bos, eos))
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
    fn reads_template_and_tokens_of_a_model_file() {
        let mut metadata = crate::backend::gguf_tokenizer::tests::spm_metadata();
        let tokenizer = crate::backend::gguf_tokenizer::tokenizer_from_metadata(&metadata).unwrap();
        assert!(ChatTemplate::from_metadata(&metadata, &tokenizer).is_none());

        metadata.insert("tokenizer.chat_template".into(), Value::String(CHATML.into()));
        metadata.insert("tokenizer.ggml.eos_token_id".into(), Value::U32(2));
        let t = ChatTemplate::from_metadata(&metadata, &tokenizer).unwrap();
        assert_eq!((t.source.as_str(), t.bos_token.as_str(), t.eos_token.as_str()), (CHATML, "<s>", "</s>"));
    }

    #[test]
    fn plain_transcript_for_models_without_templates() {
        assert_eq!(plain_transcript(&msgs()), "system: Be brief.\nuser: Hi\nassistant:");
    }
}
