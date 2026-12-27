//! The vocabulary of a GGUF file: from text to tokens and back
//!
//! `tokenizer.ggml.model` says how to use it:
//! - `"llama"`: SentencePiece BPE (Llama 1/2, Mistral, Gemma, TinyLlama). Merges are not
//!   stored; they are derived from token scores, as llama.cpp and HF's converter do.
//!   Spaces become `▁`, and unknown bytes fall back to `<0xNN>` tokens.
//! - `"gpt2"`: byte-level BPE (Llama 3, Qwen, Phi-4). Merges are stored, and
//!   `tokenizer.ggml.pre` names the pre-tokenizer.

use aho_corasick::{AhoCorasick, MatchKind};
use anyhow::{bail, Context, Result};
use candle_core::quantized::gguf_file::Value;
use rbee_contract::{SUPPORTED_PRETOKENIZERS, SUPPORTED_TOKENIZERS};
use std::collections::{BTreeMap, HashMap};
use tokenizers::models::bpe::{BpeConfig, BPE};
use tokenizers::normalizers::{Prepend, Replace};
use tokenizers::pipeline::{Model, Normalizer, PostProcessor, PreTokenizer};
use tokenizers::pre_tokenizers::{Sequence, Split, SplitPattern};
use tokenizers::vocab::{AddedToken, AddedVocabulary};
use tokenizers::{EncodeOptions, RegexPattern, RegexSyntax, SplitDelimiterBehavior, Tokenizer};

const GPT2_PATTERN: &str = r"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+";
const LLAMA3_PATTERN: &str = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}{1,3}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+";
const QWEN2_PATTERN: &str = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+";
const TEKKEN_PATTERN: &str = r"[^\r\n\p{L}\p{N}]?[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]*[\p{Ll}\p{Lm}\p{Lo}\p{M}]+|[^\r\n\p{L}\p{N}]?[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]+[\p{Ll}\p{Lm}\p{Lo}\p{M}]*|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n/]*|\s*[\r\n]+|\s+(?!\S)|\s+";

/// How the pre-tokenizers of [`SUPPORTED_PRETOKENIZERS`] split a text: with each pattern in turn, what is left by the
/// one before
fn patterns(pre: &str) -> Option<&'static [&'static str]> {
    Some(match pre {
        "gpt-2" => &[GPT2_PATTERN],
        "llama-bpe" | "llama3" | "llama-v3" | "smaug-bpe" | "dbrx" => &[LLAMA3_PATTERN],
        "qwen2" | "deepseek-r1-qwen" => &[QWEN2_PATTERN],
        "tekken" => &[TEKKEN_PATTERN],
        "smollm" => &[r"\p{N}", GPT2_PATTERN],
        _ => return None,
    })
}

/// Whether a word that is a token itself becomes that token, also when the merges do not lead to it. As llama.cpp has it;
/// it is `ignore_merges` in a tokenizer.json.
fn takes_whole_words(pre: &str) -> bool {
    matches!(pre, "llama-bpe" | "llama3" | "llama-v3" | "tekken")
}

/// Whether a prompt starts with the BOS token when the file does not say so
fn adds_bos(model: &str, pre: Option<&str>) -> bool {
    model == "llama" || pre.is_some_and(takes_whole_words)
}

/// Tokens that end a turn in the chat templates that have them
pub const ENDS_OF_TURN: &[&str] = &["<|im_end|>", "<|eot_id|>", "<|end|>", "<end_of_turn>"];
/// The other tokens that chat templates mark a turn with
const STARTS_OF_TURN: &[&str] = &[
    "<|im_start|>",
    "<|start_header_id|>",
    "<|end_header_id|>",
    "<start_of_turn>",
    "<|system|>",
    "<|user|>",
    "<|assistant|>",
];

/// llama.cpp token types
const NORMAL: i32 = 1;
const UNKNOWN: i32 = 2;
const CONTROL: i32 = 3;
const USER_DEFINED: i32 = 4;

/// The token of a SentencePiece file for what it has no other token for
const UNKNOWN_TEXT: &str = "<unk>";

pub struct Vocabulary {
    /// Knows the text of user-defined tokens, but not that of control tokens.
    tokenizer: Tokenizer,
    tokens: Vec<String>,
    types: Vec<i32>,
    /// Of a byte-level vocabulary: the byte that each character of a token stands for
    bytes: Option<HashMap<char, u8>>,
    /// A space goes before each text, except after another text.
    space_prefix: bool,
    /// The control tokens that take the whitespace after them with them
    swallowing: Vec<u32>,
    /// The token that every prompt starts with
    bos: Option<u32>,
    /// Finds the texts of `control_ids`, in this order.
    controls: AhoCorasick,
    control_ids: Vec<u32>,
}

impl Vocabulary {
    pub fn from_metadata(metadata: &HashMap<String, Value>) -> Result<Self> {
        let model = string(metadata, "tokenizer.ggml.model").context("it names no tokenizer")?;
        let tokens = strings(metadata, "tokenizer.ggml.tokens")?.context("it has no tokenizer.ggml.tokens")?;
        let mut types = ints(metadata, "tokenizer.ggml.token_type")?.unwrap_or_default();
        types.resize(tokens.len(), NORMAL);
        // Whatever their type is, these have a meaning of their own.
        for key in ["bos", "eos", "eot", "eom"] {
            if let Some(id) = token_id(metadata, key, tokens.len()) {
                types[id as usize] = CONTROL;
            }
        }
        // Some files have the marks of a turn as user-defined tokens.
        for (text, kind) in tokens.iter().zip(&mut types) {
            if *kind == USER_DEFINED && ENDS_OF_TURN.iter().chain(STARTS_OF_TURN).any(|mark| mark == text) {
                *kind = CONTROL;
            }
        }

        let pre = string(metadata, "tokenizer.ggml.pre");
        let ((bpe, pre_tokenizer), bytes) = match model {
            "llama" => {
                let scores = floats(metadata, "tokenizer.ggml.scores")?.context("its tokenizer has no scores")?;
                ((sentencepiece_bpe(&tokens, &scores, &types)?, PreTokenizer::None), None)
            }
            "gpt2" => {
                let merges = strings(metadata, "tokenizer.ggml.merges")?.context("its tokenizer has no merges")?;
                (byte_level_bpe(&tokens, &merges, pre.context("it names no pre-tokenizer")?)?, Some(byte_characters()))
            }
            other => bail!("its tokenizer is '{other}', and rbee knows {}", SUPPORTED_TOKENIZERS.join(", ")),
        };

        let space_prefix = flag(metadata, "tokenizer.ggml.add_space_prefix").unwrap_or(model == "llama");
        let mut normalizers = Vec::new();
        if space_prefix {
            normalizers.push(Normalizer::Prepend(Prepend::new(" ".to_string())));
        }
        if model == "llama" {
            normalizers.push(Normalizer::Replace(Replace::new(" ", "▁").map_err(tk_err)?));
        }

        let of_type = |wanted| {
            let all = (0..).zip(&tokens).zip(&types);
            all.filter(move |((_, text), kind)| **kind == wanted && !text.is_empty()).map(|(token, _)| token)
        };
        // They are found in the text as it is, not as the normalizer leaves it.
        let as_it_is = |(_, text): (u32, &String)| AddedToken::from(text.clone(), false).normalized(false);
        let ids: HashMap<&str, u32> = tokens.iter().map(String::as_str).zip(0..).collect();
        let id = |text: &str| ids.get(text).copied();
        let mut user_defined = AddedVocabulary::new();
        user_defined
            .add_tokens(of_type(USER_DEFINED).map(as_it_is), tokens.len(), id, None::<&Normalizer>)
            .map_err(tk_err)?;
        let tokenizer = Tokenizer::from_parts(
            user_defined,
            normalizers,
            None,
            pre_tokenizer,
            Model::BPE(bpe),
            PostProcessor::default(),
            None,
            BTreeMap::new(),
            None,
            None,
        );
        let (control_ids, controls): (Vec<u32>, Vec<&String>) = of_type(CONTROL).unzip();
        // The tokenizer.json of Phi 3 says so, and a GGUF file can not. As llama.cpp has it.
        let is_phi3 = model == "llama" && string(metadata, "general.architecture") == Some("phi3");
        let swallows = |id: &u32| is_phi3 && !["<s>", "<unk>", "<|endoftext|>"].contains(&tokens[*id as usize].as_str());
        let swallowing = control_ids.iter().copied().filter(swallows).collect();
        let controls = AhoCorasick::builder().match_kind(MatchKind::LeftmostLongest).build(controls)?;

        let add_bos = flag(metadata, "tokenizer.ggml.add_bos_token").unwrap_or_else(|| adds_bos(model, pre));
        let bos = token_id(metadata, "bos", tokens.len()).filter(|_| add_bos);
        Ok(Self { tokenizer, tokens, types, bytes, space_prefix, swallowing, bos, controls, control_ids })
    }

    pub fn size(&self) -> usize {
        self.tokens.len()
    }

    pub fn text(&self, id: u32) -> Option<&str> {
        self.tokens.get(id as usize).map(String::as_str)
    }

    /// The control token with this text
    pub fn control(&self, text: &str) -> Option<u32> {
        self.control_ids.iter().copied().find(|id| self.tokens[*id as usize] == text)
    }

    /// Where control tokens are in a text
    pub fn find_controls<'a>(&'a self, text: &'a str) -> impl Iterator<Item = (std::ops::Range<usize>, u32)> + 'a {
        self.controls.find_iter(text).map(|found| (found.range(), self.control_ids[found.pattern().as_usize()]))
    }

    /// The tokens of a prompt that consists of these texts. Only where one comes with `true`, the text of a control
    /// token means that token.
    pub fn encode<'a>(&self, texts: impl IntoIterator<Item = (&'a str, bool)>) -> Result<Vec<u32>> {
        let mut ids = Vec::new();
        // Texts that touch are encoded as one, because a token can go over the border.
        let mut plain = String::new();
        for (text, has_controls) in texts {
            let mut from = 0;
            if has_controls {
                for (range, id) in self.find_controls(text) {
                    plain.push_str(&text[from..range.start]);
                    self.encode_plain(&mut plain, &mut ids)?;
                    ids.push(id);
                    from = range.end;
                    if self.swallowing.contains(&id) {
                        from = text.len() - text[from..].trim_start().len();
                    }
                }
            }
            plain.push_str(&text[from..]);
        }
        self.encode_plain(&mut plain, &mut ids)?;
        if let Some(bos) = self.bos.filter(|bos| ids.first() != Some(bos)) {
            ids.insert(0, bos);
        }
        Ok(ids)
    }

    fn encode_plain(&self, text: &mut String, ids: &mut Vec<u32>) -> Result<()> {
        let encodings = self.tokenizer.encode(std::mem::take(text), &EncodeOptions::default()).wait().map_err(tk_err)?;
        encodings.iter().for_each(|encoding| self.push_known(encoding.ids(), ids));
        Ok(())
    }

    /// Add these tokens to `ids`. A character of which the file does not have every byte is unknown as a whole.
    fn push_known(&self, tokens: &[u32], ids: &mut Vec<u32>) {
        let count = self.size() as u32;
        if tokens.iter().all(|id| *id < count) {
            return ids.extend(tokens);
        }
        let unknown = self.tokens.iter().rposition(|text| text == UNKNOWN_TEXT).map(|id| id as u32);
        let byte = |id: u32| id.checked_sub(count).map_or_else(|| byte_token(self.text(id)?), |byte| Some(byte as u8));
        let (mut rest, mut after_unknown) = (tokens, false);
        while let Some(first) = rest.first() {
            let length = byte(*first).map_or(1, |byte| byte.leading_ones().max(1) as usize);
            let (character, others) = rest.split_at(length.min(rest.len()));
            let is_known = character.iter().all(|id| *id < count);
            match unknown {
                _ if is_known => ids.extend(character),
                // One for all that follow each other
                Some(unknown) if !after_unknown => ids.push(unknown),
                _ => {}
            }
            (rest, after_unknown) = (others, !is_known);
        }
    }

    /// Whether the encoder puts a space before a text after this token
    pub fn space_follows(&self, id: u32) -> bool {
        self.space_prefix && matches!(self.types.get(id as usize), Some(&(CONTROL | USER_DEFINED)))
    }

    /// The bytes of a token in an answer, which can be a part of a character. A control token has none.
    pub fn bytes(&self, id: u32) -> Vec<u8> {
        let id = id as usize;
        let (Some(token), Some(kind)) = (self.tokens.get(id), self.types.get(id)) else { return Vec::new() };
        match (*kind, &self.bytes) {
            (CONTROL | UNKNOWN, _) => Vec::new(),
            (USER_DEFINED, Some(_)) => token.clone().into_bytes(),
            (_, Some(bytes)) => {
                let known: Option<Vec<u8>> = token.chars().map(|character| bytes.get(&character).copied()).collect();
                known.unwrap_or_else(|| token.clone().into_bytes())
            }
            (_, None) => match byte_token(token) {
                Some(byte) => vec![byte],
                None => token.replace('▁', " ").into_bytes(),
            },
        }
    }
}

/// SentencePiece-style BPE: merges come from scores, spaces are `▁`, bytes fall back to `<0xNN>`
fn sentencepiece_bpe(tokens: &[String], scores: &[f32], types: &[i32]) -> Result<BPE> {
    let mut vocab: HashMap<String, u32> = tokens.iter().enumerate().map(|(i, t)| (t.clone(), i as u32)).collect();

    // A merge (a, b) exists for every vocab token that is the concatenation of two other
    // vocab tokens; higher-scoring results merge first.
    let mut merges: Vec<(f32, u32, u32, (String, String))> = Vec::new();
    for (id, piece) in tokens.iter().enumerate() {
        // No text makes one of the others.
        if !matches!(types[id], NORMAL | USER_DEFINED) {
            continue;
        }
        for (split, _) in piece.char_indices().skip(1) {
            let (left, right) = piece.split_at(split);
            if let (Some(&l), Some(&r)) = (vocab.get(left), vocab.get(right)) {
                let score = scores.get(id).copied().unwrap_or(0.0);
                merges.push((score, l, r, (left.to_string(), right.to_string())));
            }
        }
    }
    merges.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let merges = merges.into_iter().map(|m| m.3).collect();

    // With a token for one byte there must be one for each. Those that the file does not have get the numbers after its
    // own.
    let (known, missing): (Vec<_>, Vec<_>) =
        (0..=255u8).map(|byte| (format!("<0x{byte:02X}>"), byte)).partition(|(text, _)| vocab.contains_key(text));
    if !known.is_empty() {
        vocab.extend(missing.into_iter().map(|(text, byte)| (text, tokens.len() as u32 + u32::from(byte))));
    }

    let mut config = BpeConfig::default();
    config.unk_token = vocab.contains_key(UNKNOWN_TEXT).then(|| UNKNOWN_TEXT.to_string());
    (config.vocab, config.merges) = (vocab, merges);
    (config.byte_fallback, config.fuse_unk) = (true, true);
    BPE::from_config(config).map_err(|e| anyhow::anyhow!("Failed to build SentencePiece BPE: {e}"))
}

/// The byte of "<0x0A>"
fn byte_token(token: &str) -> Option<u8> {
    let digits = token.strip_prefix("<0x")?.strip_suffix('>')?;
    u8::from_str_radix(digits, 16).ok().filter(|_| digits.len() == 2)
}

/// GPT-2 style byte-level BPE with the pre-tokenizer named by `tokenizer.ggml.pre`
fn byte_level_bpe(tokens: &[String], merges: &[String], pre: &str) -> Result<(BPE, PreTokenizer)> {
    let known = || SUPPORTED_PRETOKENIZERS.join(", ");
    let patterns =
        patterns(pre).with_context(|| format!("its pre-tokenizer is '{pre}', and rbee knows {}", known()))?;
    // No text makes the others. As bytes they could be the same as one of these.
    let bytes = byte_characters();
    let is_bytes = |text: &str| text.chars().all(|character| bytes.contains_key(&character));
    let of_bytes = tokens.iter().zip(0..).filter(|(text, _)| is_bytes(text));
    let vocab: HashMap<String, u32> = of_bytes.map(|(text, id)| (text.clone(), id)).collect();
    let merges: Vec<(String, String)> = merges
        .iter()
        .filter_map(|m| m.split_once(' ').map(|(a, b)| (a.to_string(), b.to_string())))
        .filter(|(a, b)| is_bytes(a) && is_bytes(b))
        .collect();
    let mut config = BpeConfig::default();
    (config.vocab, config.merges) = (vocab, merges);
    (config.byte_level, config.ignore_merges) = (true, takes_whole_words(pre));
    let bpe = BPE::from_config(config).map_err(|e| anyhow::anyhow!("Failed to build byte-level BPE: {e}"))?;

    let split = |pattern: &&str| {
        let pattern = SplitPattern::Regex(RegexPattern::new(pattern.to_string(), RegexSyntax::Oniguruma));
        Split::new(pattern, SplitDelimiterBehavior::Isolated, false).map(PreTokenizer::Split).map_err(tk_err)
    };
    let steps = patterns.iter().map(split).collect::<Result<Vec<_>>>()?;
    Ok((bpe, PreTokenizer::Sequence(Sequence::new(steps))))
}

/// How GPT-2 writes bytes: one that can be seen as itself, and the others as the characters from 256 on
fn byte_characters() -> HashMap<char, u8> {
    let (seen, others): (Vec<u8>, Vec<u8>) =
        (0..=255).partition(|byte| matches!(byte, b'!'..=b'~' | 0xA1..=0xAC | 0xAE..=0xFF));
    let others = ('\u{100}'..).zip(others);
    seen.into_iter().map(|byte| (char::from(byte), byte)).chain(others).collect()
}

fn tk_err(e: tokenizers::Error) -> anyhow::Error {
    anyhow::anyhow!("{e}")
}

pub fn string<'a>(metadata: &'a HashMap<String, Value>, key: &str) -> Option<&'a str> {
    metadata.get(key)?.to_string().ok().map(String::as_str)
}

/// The token for "bos", "eos" and so on, if the file names one of its `count` tokens
pub fn token_id(metadata: &HashMap<String, Value>, name: &str, count: usize) -> Option<u32> {
    let id = metadata.get(&format!("tokenizer.ggml.{name}_token_id"))?.to_u32().ok()?;
    ((id as usize) < count).then_some(id)
}

fn flag(metadata: &HashMap<String, Value>, key: &str) -> Option<bool> {
    metadata.get(key)?.to_bool().ok()
}

fn strings(metadata: &HashMap<String, Value>, key: &str) -> Result<Option<Vec<String>>> {
    let Some(value) = metadata.get(key) else { return Ok(None) };
    value
        .to_vec()?
        .iter()
        .map(|v| v.to_string().cloned().map_err(anyhow::Error::from))
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

fn floats(metadata: &HashMap<String, Value>, key: &str) -> Result<Option<Vec<f32>>> {
    let Some(value) = metadata.get(key) else { return Ok(None) };
    value.to_vec()?.iter().map(|v| v.to_f32().map_err(anyhow::Error::from)).collect::<Result<_>>().map(Some)
}

fn ints(metadata: &HashMap<String, Value>, key: &str) -> Result<Option<Vec<i32>>> {
    let Some(value) = metadata.get(key) else { return Ok(None) };
    value.to_vec()?.iter().map(|v| v.to_i32().map_err(anyhow::Error::from)).collect::<Result<_>>().map(Some)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) type Metadata = HashMap<String, Value>;

    /// The metadata of a file with these tokens, of the type after each
    fn metadata(model: &str, tokens: &[(&str, i32)]) -> Metadata {
        HashMap::from([
            ("tokenizer.ggml.model".into(), Value::String(model.into())),
            ("tokenizer.ggml.tokens".into(), list(tokens, |(text, _)| Value::String(text.to_string()))),
            ("tokenizer.ggml.token_type".into(), list(tokens, |(_, kind)| Value::I32(*kind))),
        ])
    }

    fn list<T>(items: &[T], value: impl Fn(&T) -> Value) -> Value {
        Value::Array(items.iter().map(value).collect())
    }

    const BYTE: i32 = 6;

    /// The tokens that are bytes, and one for each letter
    fn with_letters(special: &[(&'static str, i32)], more: &[&'static str]) -> Vec<(&'static str, i32)> {
        const LETTERS: [&str; 26] = [
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u",
            "v", "w", "x", "y", "z",
        ];
        special.iter().copied().chain(LETTERS.iter().chain(more).map(|text| (*text, NORMAL))).collect()
    }

    /// A SentencePiece file with these tokens before the letters and `more` after them. Longer pieces merge first.
    pub(crate) fn sentencepiece(special: &[(&'static str, i32)], more: &[&'static str]) -> Metadata {
        let tokens = with_letters(special, more);
        let mut metadata = metadata("llama", &tokens);
        let scores = list(&tokens, |(text, _)| Value::F32(text.chars().count() as f32));
        metadata.insert("tokenizer.ggml.scores".into(), scores);
        metadata
    }

    /// A byte-level file with these tokens before the letters, and `more` and the result of each merge after them
    pub(crate) fn byte_level(
        pre: &str,
        special: &[(&'static str, i32)],
        more: &[&'static str],
        merges: &[&str],
    ) -> Metadata {
        let mut tokens: Vec<(String, i32)> =
            with_letters(special, more).into_iter().map(|(text, kind)| (text.to_string(), kind)).collect();
        tokens.extend(merges.iter().map(|merge| (merge.replace(' ', ""), NORMAL)));
        let tokens: Vec<_> = tokens.iter().map(|(text, kind)| (text.as_str(), *kind)).collect();
        let mut metadata = metadata("gpt2", &tokens);
        metadata.insert("tokenizer.ggml.pre".into(), Value::String(pre.into()));
        metadata.insert("tokenizer.ggml.merges".into(), list(merges, |merge| Value::String(merge.to_string())));
        metadata
    }

    /// The same with one key more
    pub(crate) fn with(mut metadata: Metadata, key: &str, value: Value) -> Metadata {
        metadata.insert(format!("tokenizer.{key}"), value);
        metadata
    }

    fn texts(metadata: &Metadata, parts: &[(&str, bool)]) -> Vec<String> {
        let vocabulary = Vocabulary::from_metadata(metadata).unwrap();
        let ids = vocabulary.encode(parts.iter().copied()).unwrap();
        ids.iter().map(|id| vocabulary.text(*id).unwrap().to_string()).collect()
    }

    fn plain(metadata: &Metadata, text: &str) -> Vec<String> {
        texts(metadata, &[(text, false)])
    }

    fn round_trip(metadata: &Metadata, text: &str) -> String {
        let vocabulary = Vocabulary::from_metadata(metadata).unwrap();
        let ids = vocabulary.encode([(text, false)]).unwrap();
        String::from_utf8(ids.iter().flat_map(|id| vocabulary.bytes(*id)).collect()).unwrap()
    }

    /// Of Llama 2 and TinyLlama
    pub(crate) fn llama2() -> Metadata {
        let special = [("<unk>", UNKNOWN), ("<s>", CONTROL), ("</s>", CONTROL), ("<0x0A>", BYTE), ("<0x21>", BYTE)];
        let metadata = sentencepiece(&special, &["▁", "<", ">", "|", "/", "he", "llo", "ll", "lo", "hello", "▁hello"]);
        with(with(metadata, "ggml.bos_token_id", Value::U32(1)), "ggml.eos_token_id", Value::U32(2))
    }

    #[test]
    fn sentencepiece_merges_and_falls_back_to_bytes() {
        assert_eq!(plain(&llama2(), "hello hello!\n"), ["<s>", "▁hello", "▁hello", "<0x21>", "<0x0A>"]);
        assert_eq!(round_trip(&llama2(), "hello hello!\n"), " hello hello!\n");
    }

    #[test]
    fn a_text_never_makes_a_token_of_another_type() {
        let metadata = sentencepiece(
            &[("<unk>", UNKNOWN), ("<s>", CONTROL), ("<0x0A>", BYTE)],
            &["▁", "<", ">", "0", "A", "<u", "<un", "<unk", "<s", "<0", "<0x", "0A>", "0A"],
        );
        assert_eq!(plain(&metadata, "<unk>"), ["▁", "<unk", ">"]);
        assert_eq!(plain(&metadata, "<s>"), ["▁", "<s", ">"]);
        assert_eq!(plain(&metadata, "<0x0A>"), ["▁", "<0x", "0A>"]);
    }

    #[test]
    fn a_space_goes_before_each_text_only_when_the_file_wants_it() {
        let parts = [("<s>hello", true), ("hello", false), ("</s>hello", true)];
        assert_eq!(texts(&llama2(), &parts), ["<s>", "▁hello", "hello", "</s>", "▁hello"]);
        let without = with(llama2(), "ggml.add_space_prefix", Value::Bool(false));
        assert_eq!(texts(&without, &parts), ["<s>", "hello", "hello", "</s>", "hello"]);
        assert_eq!(plain(&without, "hello hello"), ["<s>", "hello", "▁hello"]);

        let bytes = byte_level("qwen2", &[], &["Ġ"], &["h i", "Ġ hi"]);
        assert_eq!(plain(&bytes, "hi"), ["hi"]);
        assert_eq!(plain(&with(bytes, "ggml.add_space_prefix", Value::Bool(true)), "hi"), ["Ġhi"]);
    }

    #[test]
    fn a_token_can_go_over_the_border_of_two_texts() {
        assert_eq!(texts(&llama2(), &[("hel", true), ("lo", false)]), ["<s>", "▁hello"]);
    }

    #[test]
    fn user_defined_tokens_are_found_whole_and_keep_their_text() {
        let runs = [("\n", USER_DEFINED), ("\n\n", USER_DEFINED), ("\n\n\n", USER_DEFINED), ("    ", USER_DEFINED)];
        let gemma = with(sentencepiece(&runs, &["▁"]), "ggml.add_space_prefix", Value::Bool(false));
        assert_eq!(plain(&gemma, "a\n\n\n    b\n"), ["a", "\n\n\n", "    ", "b", "\n"]);
        assert_eq!(round_trip(&gemma, "a\n\n\n    b\n"), "a\n\n\n    b\n");

        // The space that goes before each text hides none.
        let prefixed = sentencepiece(&[("\n\n", USER_DEFINED)], &["▁"]);
        assert_eq!(plain(&prefixed, "a\n\nb"), ["▁", "a", "\n\n", "▁", "b"]);

        let qwen = byte_level("qwen2", &[("<think>", USER_DEFINED), ("\n é", USER_DEFINED)], &["Ġ"], &[]);
        assert_eq!(plain(&qwen, "a<think>b\n é"), ["a", "<think>", "b", "\n é"]);
        assert_eq!(round_trip(&qwen, "a<think>b\n é"), "a<think>b\n é");
    }

    #[test]
    fn a_prompt_starts_with_one_bos_token_when_the_file_wants_it() {
        for text in ["hello", "<s>hello"] {
            assert_eq!(texts(&llama2(), &[(text, true)]), ["<s>", "▁hello"]);
        }
        let without = with(llama2(), "ggml.add_bos_token", Value::Bool(false));
        assert_eq!(plain(&without, "hello"), ["▁hello"]);
        assert_eq!(texts(&without, &[("<s>hello", true)]), ["<s>", "▁hello"]);

        // What a byte-level file means when it does not say so
        for (pre, bos) in [("llama-bpe", true), ("tekken", true), ("qwen2", false), ("gpt-2", false)] {
            let metadata = with(byte_level(pre, &[("<s>", CONTROL)], &[], &[]), "ggml.bos_token_id", Value::U32(0));
            assert_eq!(plain(&metadata, "a"), if bos { vec!["<s>", "a"] } else { vec!["a"] }, "{pre}");
            for told in [true, false] {
                let metadata = with(metadata.clone(), "ggml.add_bos_token", Value::Bool(told));
                assert_eq!(plain(&metadata, "a").len(), if told { 2 } else { 1 }, "{pre}");
            }
        }
    }

    /// `rstrip` of the special tokens in llama.cpp (src/llama-vocab.cpp, "phi-3")
    #[test]
    fn only_the_marks_of_phi_3_take_the_whitespace_after_them() {
        let marks = ["<unk>", "<s>", "<|endoftext|>", "<|user|>"].map(|mark| (mark, CONTROL));
        let special = [&marks[..], &[("\n", BYTE)]].concat();
        let of = |architecture: &str, metadata: Metadata| {
            let architecture = Value::String(architecture.into());
            metadata.into_iter().chain([("general.architecture".to_string(), architecture)]).collect::<Metadata>()
        };
        let file = || with(sentencepiece(&special, &["▁"]), "ggml.add_space_prefix", Value::Bool(false));
        let phi3 = of("phi3", file());
        assert_eq!(texts(&phi3, &[("<|user|> \n a\n<|user|>\n", true)]), ["<|user|>", "a", "\n", "<|user|>"]);
        for mark in ["<unk>", "<s>", "<|endoftext|>"] {
            assert_eq!(texts(&phi3, &[(&format!("{mark}\na"), true)]), [mark, "\n", "a"]);
        }
        // What somebody wrote stays as it is.
        assert_eq!(texts(&phi3, &[("<|user|>", true), ("\na", false)]), ["<|user|>", "\n", "a"]);
        assert_eq!(texts(&of("llama", file()), &[("<|user|>\na", true)]), ["<|user|>", "\n", "a"]);
        // Phi 4 has the same architecture and another tokenizer.
        let phi4 = of("phi3", byte_level("gpt-2", &[("<|user|>", CONTROL)], &["Ċ"], &[]));
        assert_eq!(texts(&phi4, &[("<|user|>\na", true)]), ["<|user|>", "Ċ", "a"]);
    }

    #[test]
    fn each_pretokenizer_splits_in_its_way() {
        let split = |pre: &str, text: &str| {
            // With everything merged, the tokens are the splits.
            let merges = ["1 2", "12 3", "123 4", "Ġ 1", "' s", "' S", "B a", "Ġ Ġ", ". Ċ", ".Ċ /", "x Ba"];
            let more = ["1", "2", "3", "4", "Ġ", "'", "S", "A", "B", "/", "Ċ", "."];
            plain(&byte_level(pre, &[], &more, &merges), text).join("|")
        };
        for (pre, number, quote, end) in [
            ("gpt-2", "1234", "'|S", ".|Ċ|/"),
            ("llama-bpe", "123|4", "'S", ".Ċ|/"),
            ("qwen2", "1|2|3|4", "'S", ".Ċ|/"),
            ("tekken", "1|2|3|4", "'S", ".Ċ/"),
            ("smollm", "1|2|3|4", "'|S", ".|Ċ|/"),
        ] {
            assert_eq!([split(pre, "1234"), split(pre, "'S"), split(pre, ".\n/")], [number, quote, end], "{pre}");
        }
        assert_eq!([split("gpt-2", " 1"), split("smollm", " 1"), split("smollm", "  1")], ["Ġ1", "Ġ|1", "ĠĠ|1"]);
        // A word ends before a capital only for Tekken.
        assert_eq!([split("qwen2", "xBa"), split("tekken", "xBa")], ["xBa", "x|Ba"]);

        for name in ["llama3", "llama-v3", "smaug-bpe", "dbrx"] {
            assert_eq!(patterns(name), patterns("llama-bpe"));
        }
        assert_eq!(patterns("deepseek-r1-qwen"), patterns("qwen2"));
    }

    #[test]
    fn a_word_that_is_a_token_needs_no_merges() {
        for (pre, whole) in [
            ("llama-bpe", true),
            ("llama3", true),
            ("llama-v3", true),
            ("tekken", true),
            ("smaug-bpe", false),
            ("dbrx", false),
            ("qwen2", false),
            ("gpt-2", false),
        ] {
            let metadata = byte_level(pre, &[], &["abc"], &["b c"]);
            let split: &[&str] = if whole { &["abc"] } else { &["a", "bc"] };
            assert_eq!(plain(&metadata, "abc"), split, "{pre}");
            assert_eq!(plain(&metadata, "abcd"), ["a", "bc", "d"], "{pre}");
        }
    }

    #[test]
    fn a_merge_that_no_text_can_need_is_left_out() {
        let metadata = byte_level("gpt-2", &[], &["世", "界"], &["世 界", "b c"]);
        assert_eq!(plain(&metadata, "abc"), ["a", "bc"]);
    }

    #[test]
    fn every_supported_tokenizer_is_read() {
        for model in SUPPORTED_TOKENIZERS {
            // With what each of them needs
            let scores = sentencepiece(&[], &[]).remove("tokenizer.ggml.scores").unwrap();
            let metadata = with(byte_level("gpt-2", &[], &[], &[]), "ggml.scores", scores);
            let metadata = with(metadata, "ggml.model", Value::String(model.to_string()));
            assert!(Vocabulary::from_metadata(&metadata).is_ok(), "{model}");
        }
        let unknown = with(llama2(), "ggml.model", Value::String("bert".into()));
        let error = Vocabulary::from_metadata(&unknown).err().unwrap();
        assert_eq!(error.to_string(), "its tokenizer is 'bert', and rbee knows llama, gpt2");
    }

    #[test]
    fn every_supported_pretokenizer_has_a_pattern() {
        for pre in SUPPORTED_PRETOKENIZERS {
            assert_eq!(plain(&byte_level(pre, &[], &[], &[]), "a"), ["a"], "{pre}");
        }
        let refusal = |metadata| format!("{:#}", Vocabulary::from_metadata(&metadata).err().unwrap());
        let unknown = refusal(byte_level("deepseek-llm", &[], &[], &[]));
        assert!(unknown.starts_with("its pre-tokenizer is 'deepseek-llm', and rbee knows gpt-2, "), "{unknown}");
        let mut unnamed = byte_level("gpt-2", &[], &[], &[]);
        unnamed.remove("tokenizer.ggml.pre");
        assert_eq!(refusal(unnamed), "it names no pre-tokenizer");
        // A SentencePiece file does not use it.
        assert!(Vocabulary::from_metadata(&with(llama2(), "ggml.pre", Value::String("default".into()))).is_ok());
    }

    #[test]
    fn byte_level_text_survives() {
        let every_byte: Vec<String> = byte_characters().into_keys().map(String::from).collect();
        let mut metadata = byte_level("gpt-2", &[], &[], &[]);
        metadata.insert("tokenizer.ggml.tokens".into(), list(&every_byte, |text| Value::String(text.clone())));
        metadata.remove("tokenizer.ggml.token_type");
        let text = "Hé, 世界 🙂\t\r\n\0 it's  12.\u{a0}\u{ad}";
        assert_eq!(round_trip(&metadata, text), text);
    }
}
