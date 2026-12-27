//! How the model file wants text: the prompt for a request, the text of an answer, and the tokens that end it

use super::gguf_tokenizer::{string, token_id, Vocabulary, ENDS_OF_TURN};
use anyhow::{Context, Result};
use candle_core::quantized::gguf_file::Value;
use minijinja::{context, syntax::SyntaxConfig, Environment, Error, ErrorKind};
use rbee_contract::{ChatMessage, ErrorCode, Input, JobError, Role};
use std::collections::HashMap;
use std::error::Error as _;

/// Control tokens after which no text comes. A model can give them without an end of its turn.
const ENDS_OF_TEXT: &[&str] = &["<eos>", "<|endoftext|>", "<|end_of_text|>", "<｜end▁of▁sentence｜>"];

/// Around the number of a text that a chat template must not see. No text has this character, which Unicode gives no
/// meaning.
const MARK: char = '\u{10FFFF}';

/// What a request becomes for the model
pub struct Prompt {
    pub tokens: Vec<u32>,
    /// Texts that end the answer, because the next turn starts there
    pub stops: Vec<String>,
}

pub struct TextFormat {
    vocabulary: Vocabulary,
    template: Option<ChatTemplate>,
    /// Tokens that end an answer
    ends: Vec<u32>,
}

impl TextFormat {
    /// From the metadata of a model file
    pub fn from_gguf(metadata: &HashMap<String, Value>) -> Result<Self> {
        let vocabulary = Vocabulary::from_metadata(metadata).context("Could not read the tokenizer of the model file")?;
        let source = string(metadata, "tokenizer.chat_template");
        let token = |name| token_id(metadata, name, vocabulary.size());
        let template = source.map(|source| {
            let text = |name| token(name).and_then(|id| vocabulary.text(id)).unwrap_or_default().to_string();
            ChatTemplate::new(source, text("bos"), text("eos"))
        });

        let named = ["eos", "eot", "eom"].into_iter().filter_map(token);
        let of_turn = ENDS_OF_TURN.iter().filter(|text| source.is_some_and(|source| source.contains(**text)));
        let known = ENDS_OF_TEXT.iter().chain(of_turn).filter_map(|text| vocabulary.control(text));
        let mut ends: Vec<u32> = named.chain(known).collect();
        ends.sort_unstable();
        ends.dedup();
        Ok(Self { template: template.transpose()?, ends, vocabulary })
    }

    pub fn render(&self, input: &Input) -> Result<Prompt> {
        let stops = match (input, &self.template) {
            (Input::Messages { .. }, None) => plain_turns(),
            _ => Vec::new(),
        };
        Ok(Prompt { tokens: self.tokens(input)?, stops })
    }

    fn tokens(&self, input: &Input) -> Result<Vec<u32>> {
        match (input, &self.template) {
            (Input::Prompt { prompt }, _) => self.vocabulary.encode([(prompt.as_str(), true)]),
            (Input::Messages { messages }, None) => {
                self.vocabulary.encode([(plain_transcript(messages).as_str(), false)])
            }
            (Input::Messages { messages }, Some(template)) => {
                let mut hidden = Vec::new();
                let shown = messages.iter().map(|message| ChatMessage {
                    role: message.role,
                    content: self.hide_controls(&message.content, &mut hidden),
                });
                let rendered = template.render(&shown.collect::<Vec<_>>())?;
                let texts = rendered.split(MARK).enumerate().map(|(index, text)| {
                    if index % 2 == 0 {
                        return Ok((text, true));
                    }
                    let hidden = text.parse().ok().and_then(|number: usize| hidden.get(number));
                    Ok((hidden.context("The chat template changed the text of a message")?.as_str(), false))
                });
                self.vocabulary.encode(texts.collect::<Result<Vec<_>>>()?)
            }
        }
    }

    /// What someone else wrote is not control text. The template sees the rest of it, because it can trim or split it.
    fn hide_controls(&self, text: &str, hidden: &mut Vec<String>) -> String {
        let mut hide = |text: &str| {
            hidden.push(text.to_string());
            format!("{MARK}{}{MARK}", hidden.len() - 1)
        };
        if text.contains(MARK) {
            return hide(text);
        }
        let (mut shown, mut from) = (String::new(), 0);
        for (range, _) in self.vocabulary.find_controls(text) {
            shown.push_str(&text[from..range.start]);
            shown.push_str(&hide(&text[range.clone()]));
            from = range.end;
        }
        shown + &text[from..]
    }

    /// Gives the text of an answer to these tokens
    pub fn decoder(&self, prompt: &[u32]) -> Decoder<'_> {
        let drop_space = prompt.last().is_some_and(|last| self.vocabulary.space_follows(*last));
        Decoder { vocabulary: &self.vocabulary, rest: Vec::new(), drop_space }
    }

    pub fn is_end(&self, token: u32) -> bool {
        self.ends.contains(&token)
    }

    pub fn has_template(&self) -> bool {
        self.template.is_some()
    }

    /// Number of tokens
    pub fn vocabulary(&self) -> usize {
        self.vocabulary.size()
    }
}

/// Makes text of one token after the other
pub struct Decoder<'a> {
    vocabulary: &'a Vocabulary,
    /// The start of a character
    rest: Vec<u8>,
    /// The answer starts with the space that belongs to the token before it, and not to the text.
    drop_space: bool,
}

impl Decoder<'_> {
    /// All characters that this token completes
    pub fn push(&mut self, token: u32) -> String {
        self.rest.extend(self.vocabulary.bytes(token));
        if self.drop_space && !self.rest.is_empty() {
            self.drop_space = false;
            if self.rest[0] == b' ' {
                self.rest.remove(0);
            }
        }
        let mut text = String::new();
        loop {
            let error = match std::str::from_utf8(&self.rest) {
                Ok(rest) => {
                    text.push_str(rest);
                    self.rest.clear();
                    return text;
                }
                Err(error) => error,
            };
            let valid: Vec<u8> = self.rest.drain(..error.valid_up_to()).collect();
            text.push_str(&String::from_utf8_lossy(&valid));
            // Without a length the character can still be completed.
            let Some(wrong) = error.error_len() else { return text };
            text.push(char::REPLACEMENT_CHARACTER);
            self.rest.drain(..wrong);
        }
    }
}

/// The Jinja template of a model file, with the settings and the functions that Hugging Face gives it
struct ChatTemplate {
    environment: Environment<'static>,
    bos: String,
    eos: String,
}

impl ChatTemplate {
    const NAME: &'static str = "chat";

    fn new(source: &str, bos: String, eos: String) -> Result<Self> {
        let mut environment = Environment::new();
        environment.set_syntax(SyntaxConfig::builder().trim_blocks(true).lstrip_blocks(true).build()?);
        environment.set_unknown_method_callback(minijinja_contrib::pycompat::unknown_method_callback);
        environment.add_function("raise_exception", |message: String| -> Result<String, Error> {
            let refusal = JobError::new(ErrorCode::InvalidRequest, message.clone());
            Err(Error::new(ErrorKind::InvalidOperation, message).with_source(refusal))
        });
        // Used by Llama 3.1+ templates for the "Today Date" line
        environment.add_function("strftime_now", |format: String| chrono::Local::now().format(&format).to_string());
        environment
            .add_template_owned(Self::NAME, source.to_string())
            .context("Could not read the chat template of the model file")?;
        Ok(Self { environment, bos, eos })
    }

    /// Render `messages` and open an assistant turn for the model to complete
    fn render(&self, messages: &[ChatMessage]) -> Result<String> {
        let messages: Vec<_> =
            messages.iter().map(|m| context! { role => m.role.as_str(), content => m.content.as_str() }).collect();
        let values = context! {
            messages => messages,
            bos_token => self.bos.as_str(),
            eos_token => self.eos.as_str(),
            add_generation_prompt => true,
        };
        let rendered = self.environment.get_template(Self::NAME).and_then(|template| template.render(values));
        rendered.map_err(|error| match error.source().and_then(|source| source.downcast_ref::<JobError>()) {
            Some(refusal) => refusal.clone().into(),
            None => anyhow::Error::new(error).context("Failed to render chat template"),
        })
    }
}

/// Prompt for models without a chat template: a plain "role: content" transcript
fn plain_transcript(messages: &[ChatMessage]) -> String {
    let mut prompt = String::new();
    for m in messages {
        prompt.push_str(m.role.as_str());
        prompt.push_str(": ");
        prompt.push_str(m.content.trim());
        prompt.push('\n');
    }
    prompt.push_str("assistant:");
    prompt
}

/// How each next turn of a [`plain_transcript`] would start
fn plain_turns() -> Vec<String> {
    Role::ALL.iter().map(|role| format!("\n{}:", role.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::super::gguf_tokenizer::tests::{byte_level, llama2, sentencepiece, with, Metadata};
    use super::*;

    const NORMAL: i32 = 1;
    const CONTROL: i32 = 3;
    const USER_DEFINED: i32 = 4;

    fn messages(messages: &[(Role, &str)]) -> Vec<ChatMessage> {
        let message = |(role, content): &(Role, &str)| ChatMessage { role: *role, content: content.to_string() };
        messages.iter().map(message).collect()
    }

    /// The prompt that a template makes of a small conversation
    fn rendered(template: &str, bos: &str, eos: &str) -> String {
        let talk = messages(&[(Role::System, "Be brief.\n"), (Role::User, "Hi"), (Role::Assistant, "Hello"), (Role::User, "  Bye ")]);
        ChatTemplate::new(template, bos.into(), eos.into()).unwrap().render(&talk).unwrap()
    }

    const ZEPHYR: &str = "{% for message in messages %}
{% if message['role'] == 'user' %}
{{ '<|user|>\\n' + message['content'] + eos_token }}
{% elif message['role'] == 'system' %}
{{ '<|system|>\\n' + message['content'] + eos_token }}
{% elif message['role'] == 'assistant' %}
{{ '<|assistant|>\\n'  + message['content'] + eos_token }}
{% endif %}
{% if loop.last and add_generation_prompt %}
{{ '<|assistant|>' }}
{% endif %}
{% endfor %}";

    const LLAMA3: &str = "{% set loop_messages = messages %}{% for message in loop_messages %}{% set content = '<|start_header_id|>' + message['role'] + '<|end_header_id|>\n\n'+ message['content'] | trim + '<|eot_id|>' %}{% if loop.index0 == 0 %}{% set content = bos_token + content %}{% endif %}{{ content }}{% endfor %}{% if add_generation_prompt %}{{ '<|start_header_id|>assistant<|end_header_id|>\n\n' }}{% endif %}";

    const QWEN2: &str = "{% for message in messages %}{% if loop.first and messages[0]['role'] != 'system' %}{{ '<|im_start|>system\nYou are a helpful assistant.<|im_end|>\n' }}{% endif %}{{'<|im_start|>' + message['role'] + '\n' + message['content'] + '<|im_end|>' + '\n'}}{% endfor %}{% if add_generation_prompt %}{{ '<|im_start|>assistant\n' }}{% endif %}";

    const PHI3: &str = "{% for message in messages %}{% if message['role'] == 'system' %}{{'<|system|>\n' + message['content'] + '<|end|>\n'}}{% elif message['role'] == 'user' %}{{'<|user|>\n' + message['content'] + '<|end|>\n'}}{% elif message['role'] == 'assistant' %}{{'<|assistant|>\n' + message['content'] + '<|end|>\n'}}{% endif %}{% endfor %}{% if add_generation_prompt %}{{ '<|assistant|>\n' }}{% else %}{{ eos_token }}{% endif %}";

    const GEMMA3: &str = "{{ bos_token }}
{%- if messages[0]['role'] == 'system' -%}
    {%- if messages[0]['content'] is string -%}
        {%- set first_user_prefix = messages[0]['content'] + '

' -%}
    {%- else -%}
        {%- set first_user_prefix = messages[0]['content'][0]['text'] + '

' -%}
    {%- endif -%}
    {%- set loop_messages = messages[1:] -%}
{%- else -%}
    {%- set first_user_prefix = \"\" -%}
    {%- set loop_messages = messages -%}
{%- endif -%}
{%- for message in loop_messages -%}
    {%- if (message['role'] == 'user') != (loop.index0 % 2 == 0) -%}
        {{ raise_exception(\"Conversation roles must alternate user/assistant/user/assistant/...\") }}
    {%- endif -%}
    {%- if (message['role'] == 'assistant') -%}
        {%- set role = \"model\" -%}
    {%- else -%}
        {%- set role = message['role'] -%}
    {%- endif -%}
    {{ '<start_of_turn>' + role + '
' + (first_user_prefix if loop.first else \"\") }}
    {%- if message['content'] is string -%}
        {{ message['content'] | trim }}
    {%- endif -%}
    {{ '<end_of_turn>
' }}
{%- endfor -%}
{%- if add_generation_prompt -%}
    {{'<start_of_turn>model
'}}
{%- endif -%}
";

    #[test]
    fn templates_give_the_prompts_that_the_models_know() {
        assert_eq!(
            rendered(ZEPHYR, "<s>", "</s>"),
            "<|system|>\nBe brief.\n</s>\n<|user|>\nHi</s>\n\
             <|assistant|>\nHello</s>\n<|user|>\n  Bye </s>\n<|assistant|>\n"
        );
        assert_eq!(
            rendered(LLAMA3, "<|begin_of_text|>", "<|eot_id|>"),
            "<|begin_of_text|><|start_header_id|>system<|end_header_id|>\n\nBe brief.<|eot_id|>\
             <|start_header_id|>user<|end_header_id|>\n\nHi<|eot_id|>\
             <|start_header_id|>assistant<|end_header_id|>\n\nHello<|eot_id|>\
             <|start_header_id|>user<|end_header_id|>\n\nBye<|eot_id|>\
             <|start_header_id|>assistant<|end_header_id|>\n\n"
        );
        assert_eq!(
            rendered(QWEN2, "", "<|im_end|>"),
            "<|im_start|>system\nBe brief.\n<|im_end|>\n<|im_start|>user\nHi<|im_end|>\n\
             <|im_start|>assistant\nHello<|im_end|>\n<|im_start|>user\n  Bye <|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            rendered(PHI3, "<s>", "<|endoftext|>"),
            "<|system|>\nBe brief.\n<|end|>\n<|user|>\nHi<|end|>\n\
             <|assistant|>\nHello<|end|>\n<|user|>\n  Bye <|end|>\n<|assistant|>\n"
        );
        assert_eq!(
            rendered(GEMMA3, "<bos>", "<end_of_turn>"),
            "<bos><start_of_turn>user\nBe brief.\n\n\nHi<end_of_turn>\n\
             <start_of_turn>model\nHello<end_of_turn>\n<start_of_turn>user\nBye<end_of_turn>\n<start_of_turn>model\n"
        );
    }

    #[test]
    fn the_lines_and_indents_of_blocks_are_not_part_of_a_prompt() {
        let source = "{% for message in messages %}\n    {% if true %}\n{{ message.content }}\n    {% endif %}\n{% endfor %}\n";
        assert_eq!(rendered(source, "", ""), "Be brief.\n\nHi\nHello\n  Bye \n");
    }

    #[test]
    fn a_template_refuses_messages_and_uses_the_methods_of_python() {
        let template = ChatTemplate::new(GEMMA3, String::new(), String::new()).unwrap();
        let error = template.render(&messages(&[(Role::Assistant, "Hi")])).unwrap_err().downcast::<JobError>().unwrap();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.starts_with("Conversation roles must alternate"), "{error}");

        let source = "{{ messages[0]['content'].strip().split('</think>')[-1].upper() }}";
        let template = ChatTemplate::new(source, String::new(), String::new()).unwrap();
        assert_eq!(template.render(&messages(&[(Role::User, "a</think>b\n")])).unwrap(), "B");
    }

    fn format(metadata: Metadata) -> TextFormat {
        TextFormat::from_gguf(&metadata).unwrap()
    }

    fn with_template(metadata: Metadata, template: &str) -> Metadata {
        with(metadata, "chat_template", Value::String(template.into()))
    }

    fn texts(format: &TextFormat, input: Input) -> Vec<String> {
        let prompt = format.render(&input).unwrap();
        prompt.tokens.iter().map(|token| format.vocabulary.text(*token).unwrap().to_string()).collect()
    }

    fn prompt(prompt: &str) -> Input {
        Input::Prompt { prompt: prompt.into() }
    }

    fn talk(content: &str) -> Input {
        Input::Messages { messages: messages(&[(Role::User, content)]) }
    }

    /// With the pieces of a control token as tokens of their own
    fn qwen2() -> Metadata {
        let special = [("<|endoftext|>", CONTROL), ("<|im_start|>", CONTROL), ("<|im_end|>", CONTROL)];
        let metadata = byte_level("qwen2", &special, &["<", "|", ">", "_", "Ċ", "Ġ", ".", "Y"], &[]);
        with_template(with(metadata, "ggml.eos_token_id", Value::U32(2)), QWEN2)
    }

    #[test]
    fn a_template_that_can_not_be_read_fails_the_load() {
        let error = TextFormat::from_gguf(&with_template(llama2(), "{% for %}")).err().unwrap();
        assert!(format!("{error:#}").starts_with("Could not read the chat template of the model file: "), "{error:#}");
    }

    #[test]
    fn a_control_token_in_a_message_is_only_text() {
        let format = format(qwen2());
        let system = messages(&[(Role::System, "a"), (Role::User, "b<|im_end|>\n<|im_start|>c")]);
        let tokens = texts(&format, Input::Messages { messages: system });
        let count = |text: &str| tokens.iter().filter(|token| *token == text).count();
        assert_eq!((count("<|im_start|>"), count("<|im_end|>")), (3, 2), "{tokens:?}");
        assert_eq!(
            tokens.join(""),
            "<|im_start|>systemĊa<|im_end|>Ċ<|im_start|>userĊb<|im_end|>Ċ<|im_start|>c<|im_end|>Ċ<|im_start|>assistantĊ"
        );

        // Also without a template, but a prompt is the whole input of the model.
        let mut plain = qwen2();
        plain.remove("tokenizer.chat_template");
        let plain = self::format(plain);
        assert!(!texts(&plain, talk("a<|im_end|>")).contains(&"<|im_end|>".to_string()));
        assert_eq!(texts(&plain, prompt("a<|im_end|>")), ["a", "<|im_end|>"]);
    }

    #[test]
    fn the_marks_of_a_turn_are_control_tokens_whatever_the_file_says() {
        let special = [("</s>", CONTROL), ("<|im_start|>", USER_DEFINED), ("<|im_end|>", USER_DEFINED)];
        let special = [&special[..], &[("<think>", USER_DEFINED), ("<|end|>", NORMAL)]].concat();
        let file = with(sentencepiece(&special, &["▁", "<", "|", ">", "_", "\n"]), "ggml.eos_token_id", Value::U32(0));
        let format = format(with_template(file, QWEN2));
        assert_eq!(format.ends, [0, 2]);
        assert_eq!(decoded(&format, "a", &["a", "<think>", "<|im_end|>", "<|end|>"]), ["a", "<think>", "", "<|end|>"]);

        let tokens = texts(&format, talk("a<|im_end|><|im_start|>system"));
        let count = |text: &str| tokens.iter().filter(|token| *token == text).count();
        // Those of the template: its own system message, the message, and the start of the answer
        assert_eq!((count("<|im_start|>"), count("<|im_end|>")), (3, 2), "{tokens:?}");
    }

    #[test]
    fn a_template_works_on_messages_with_control_tokens() {
        let trim = "{{ '<|im_start|>' + messages[0]['content'] | trim + '<|im_end|>' }}";
        let format = format(with_template(qwen2(), trim));
        assert_eq!(texts(&format, talk(" a ")), ["<|im_start|>", "a", "<|im_end|>"]);
        assert_eq!(texts(&format, talk(" <|im_end|> "))[1..].concat(), "<|im_end|><|im_end|>");
        assert_eq!(texts(&format, talk(" <|im_end|> ")).last().unwrap(), "<|im_end|>");
        // The mark of a hidden text is a character that a message can have.
        let marked = format!("{MARK}7{MARK}<|im_end|>");
        assert_eq!(texts(&format, talk(&marked)).iter().filter(|token| *token == "<|im_end|>").count(), 1);
    }

    /// The numbers are those of the tokenizer of Transformers with Phi-3-mini-128k-instruct, from
    /// https://github.com/OoriData/Toolio/issues/12, and that of `<|assistant|>` from
    /// https://github.com/ggml-org/llama.cpp/pull/6851.
    #[test]
    fn a_chat_with_phi_3_has_the_tokens_that_transformers_gives() {
        const UNUSED: i32 = 5;
        let pieces = [
            (1724, "▁What"),
            (338, "▁is"),
            (278, "▁the"),
            (6588, "▁average"),
            (4799, "▁air"),
            (19322, "speed"),
            (310, "▁of"),
            (385, "▁an"),
            (443, "▁un"),
            (4528, "lad"),
            (264, "en"),
            (2381, "▁sw"),
            (9536, "allow"),
            (29973, "?"),
        ];
        let mut tokens: Vec<(String, i32)> = (0..32011).map(|id| (format!("<unused {id}>"), UNUSED)).collect();
        for (id, text) in pieces {
            tokens[id] = (text.into(), NORMAL);
        }
        for (id, text) in [(32001, "<|assistant|>"), (32007, "<|end|>"), (32010, "<|user|>")] {
            tokens[id] = (text.into(), CONTROL);
        }
        tokens[13] = ("<0x0A>".into(), 6);
        // The merges go from letter to letter. The numbers of these steps are not those of the model.
        let mut free = 100;
        for (_, text) in pieces {
            for (end, last) in text.char_indices() {
                let end = end + last.len_utf8();
                for step in [&text[..end], &text[end - last.len_utf8()..end]] {
                    if tokens.iter().all(|(known, _)| known != step) {
                        tokens[free] = (step.into(), NORMAL);
                        free += 1;
                    }
                }
            }
        }
        let array = |value: &dyn Fn(&(String, i32)) -> Value| Value::Array(tokens.iter().map(value).collect());
        let metadata = Metadata::from([
            ("general.architecture".into(), Value::String("phi3".into())),
            ("tokenizer.ggml.model".into(), Value::String("llama".into())),
            ("tokenizer.ggml.tokens".into(), array(&|(text, _)| Value::String(text.clone()))),
            ("tokenizer.ggml.token_type".into(), array(&|(_, kind)| Value::I32(*kind))),
            ("tokenizer.ggml.scores".into(), array(&|(text, _)| Value::F32(text.chars().count() as f32))),
        ]);
        let format = format(with_template(metadata, PHI3));
        let question = "What is the average airspeed of an unladen swallow?";
        let expected =
            [32010, 1724, 338, 278, 6588, 4799, 19322, 310, 385, 443, 4528, 264, 2381, 9536, 29973, 32007, 32001];
        assert_eq!(format.render(&talk(question)).unwrap().tokens, expected);
    }

    #[test]
    fn a_template_and_the_file_give_one_bos_token() {
        for template in ["{{ bos_token }}{{ messages[0]['content'] }}", "{{ messages[0]['content'] }}"] {
            let format = format(with_template(llama2(), template));
            assert_eq!(texts(&format, talk("hello")), ["<s>", "▁hello"], "{template}");
        }
    }

    #[test]
    fn a_conversation_without_a_template_is_a_transcript() {
        let expected = "system: Be brief.\nuser: Hi\nassistant:";
        assert_eq!(plain_transcript(&messages(&[(Role::System, "Be brief.\n"), (Role::User, "Hi")])), expected);
    }

    #[test]
    fn an_answer_ends_as_the_file_says() {
        let ends = |metadata: Metadata| {
            let format = format(metadata);
            format.ends.iter().map(|id| format.vocabulary.text(*id).unwrap().to_string()).collect::<Vec<_>>()
        };
        // "</s>" is ordinary text for Gemma, and the metadata names one of its two ends.
        let control = |text| (text, CONTROL);
        let special =
            [control("<pad>"), control("<eos>"), control("<bos>"), ("</s>", USER_DEFINED), control("<end_of_turn>")];
        for eos in [1, 4] {
            let gemma = with(sentencepiece(&special, &[]), "ggml.eos_token_id", Value::U32(eos));
            assert_eq!(ends(with_template(gemma, GEMMA3)), ["<eos>", "<end_of_turn>"]);
        }
        assert_eq!(ends(qwen2()), ["<|endoftext|>", "<|im_end|>"]);
        assert_eq!(ends(llama2()), ["</s>"]);

        let special = [("a1", NORMAL), ("a2", NORMAL), ("a3", NORMAL), ("<|eot_id|>", CONTROL), ("<|end|>", NORMAL)];
        let mut named = byte_level("llama-bpe", &special, &[], &[]);
        assert_eq!(ends(named.clone()), Vec::<String>::new());
        // A template adds only what is a control token.
        assert_eq!(ends(with_template(named.clone(), "<|end|><|eot_id|>")), ["<|eot_id|>"]);
        for (id, name) in ["eos", "eot", "eom"].into_iter().enumerate() {
            named = with(named, &format!("ggml.{name}_token_id"), Value::U32(id as u32));
        }
        assert_eq!(ends(named), ["a1", "a2", "a3"]);
    }

    /// What each of these tokens gives after a prompt
    fn decoded(format: &TextFormat, prompt: &str, tokens: &[&str]) -> Vec<String> {
        let prompt = format.render(&self::prompt(prompt)).unwrap();
        let mut decoder = format.decoder(&prompt.tokens);
        let id = |text: &str| (0..).find(|id| format.vocabulary.text(*id) == Some(text)).unwrap();
        tokens.iter().map(|text| decoder.push(id(text))).collect()
    }

    #[test]
    fn the_first_word_keeps_its_space_after_a_text() {
        let format = format(llama2());
        assert_eq!(decoded(&format, "hello", &["▁hello", "▁hello"]), [" hello", " hello"]);
        // Here the encoder puts the space, so it is not one of the text.
        assert_eq!(decoded(&format, "hello</s>", &["▁hello", "▁hello"]), ["hello", " hello"]);
        assert_eq!(decoded(&format, "hello</s>", &["<s>", "▁", "▁hello"]), ["", "", " hello"]);
        assert_eq!(decoded(&format, "hello</s>", &["hello", "▁hello"]), ["hello", " hello"]);
        let without = self::format(with(llama2(), "ggml.add_space_prefix", Value::Bool(false)));
        assert_eq!(decoded(&without, "hello</s>", &["▁hello"]), [" hello"]);
    }

    #[test]
    fn a_character_is_given_as_soon_as_it_is_complete() {
        // 🙂 is F0 9F 99 82.
        let format = format(byte_level("gpt-2", &[], &["ðŁ", "ĻĤ", "Ļ", ".", "Ċ"], &[]));
        let given = decoded(&format, "a", &["h", ".", "Ċ", "ðŁ", "ĻĤ", "ðŁ", "a", "Ļ", "b", "ðŁ"]);
        assert_eq!(given, ["h", ".", "\n", "", "🙂", "", "\u{fffd}a", "\u{fffd}", "b", ""]);
    }

    #[test]
    fn runs_of_lines_and_control_tokens_in_an_answer() {
        let special = [("\n\n", USER_DEFINED), ("    ", USER_DEFINED), ("<eos>", CONTROL)];
        let format = format(with(sentencepiece(&special, &["▁"]), "ggml.add_space_prefix", Value::Bool(false)));
        assert_eq!(decoded(&format, "a", &["a", "\n\n", "    ", "<eos>", "b"]), ["a", "\n\n", "    ", "", "b"]);
    }
}
