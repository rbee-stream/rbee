//! Build a `tokenizers::Tokenizer` from the tokenizer embedded in a GGUF file.
//!
//! GGUF stores the vocabulary plus `tokenizer.ggml.model`, which says how to use it:
//! - `"llama"`: SentencePiece BPE (Llama 1/2, Mistral, Gemma, TinyLlama). Merges are not
//!   stored; they are derived from token scores, as llama.cpp and HF's converter do.
//!   Spaces become `▁`, and unknown bytes fall back to `<0xNN>` tokens.
//! - `"gpt2"`: byte-level BPE (Llama 3, Qwen, DeepSeek, Phi-3.5). Merges are stored, and
//!   `tokenizer.ggml.pre` names the pre-tokenizer regex.
//!
//! A `tokenizer.json` next to the GGUF file takes precedence, since it is exact.

use anyhow::{bail, Context, Result};
use candle_core::quantized::gguf_file::{Content, Value};
use std::collections::HashMap;
use std::path::Path;
use tokenizers::decoders::byte_fallback::ByteFallback;
use tokenizers::decoders::byte_level::ByteLevel;
use tokenizers::decoders::fuse::Fuse;
use tokenizers::decoders::sequence::Sequence as DecoderSequence;
use tokenizers::decoders::strip::Strip;
use tokenizers::models::bpe::BPE;
use tokenizers::normalizers::{Prepend, Replace, Sequence as NormalizerSequence};
use tokenizers::pre_tokenizers::sequence::Sequence as PreTokenizerSequence;
use tokenizers::pre_tokenizers::split::{Split, SplitPattern};
use tokenizers::processors::template::TemplateProcessing;
use tokenizers::{AddedToken, DecoderWrapper, NormalizerWrapper, PreTokenizerWrapper, SplitDelimiterBehavior, Tokenizer};

/// GPT-2 style pre-tokenizer patterns, keyed by `tokenizer.ggml.pre`
const LLAMA3_PATTERN: &str = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}{1,3}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+";
const QWEN2_PATTERN: &str = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+";

/// llama.cpp token types
const TOKEN_TYPE_CONTROL: i32 = 3;
const TOKEN_TYPE_USER_DEFINED: i32 = 4;

/// Load the tokenizer for a GGUF model file
pub fn extract_tokenizer_from_gguf(gguf_path: &Path) -> Result<Tokenizer> {
    if let Some(json) = gguf_path.parent().map(|p| p.join("tokenizer.json")).filter(|p| p.exists()) {
        tracing::info!(path = %json.display(), "Using tokenizer.json next to the GGUF file");
        return Tokenizer::from_file(&json).map_err(|e| anyhow::anyhow!("Failed to load tokenizer.json: {e}"));
    }

    let mut file = std::fs::File::open(gguf_path)
        .with_context(|| format!("Failed to open GGUF file: {}", gguf_path.display()))?;
    let content = Content::read(&mut file)
        .with_context(|| format!("Failed to read GGUF metadata from {}", gguf_path.display()))?;
    tokenizer_from_metadata(&content.metadata)
}

/// Build a tokenizer from GGUF metadata
pub fn tokenizer_from_metadata(metadata: &HashMap<String, Value>) -> Result<Tokenizer> {
    let model = string(metadata, "tokenizer.ggml.model").unwrap_or("llama");
    let tokens = strings(metadata, "tokenizer.ggml.tokens")?.context("GGUF has no tokenizer.ggml.tokens")?;
    let token_types = ints(metadata, "tokenizer.ggml.token_type")?;

    let mut tokenizer = match model {
        "llama" => {
            let scores = floats(metadata, "tokenizer.ggml.scores")?.context("SentencePiece GGUF has no scores")?;
            sentencepiece_bpe(&tokens, &scores, token_types.as_deref())?
        }
        "gpt2" => {
            let merges = strings(metadata, "tokenizer.ggml.merges")?.context("byte-level GGUF has no merges")?;
            let pre = string(metadata, "tokenizer.ggml.pre").unwrap_or("default");
            byte_level_bpe(&tokens, &merges, pre)?
        }
        other => bail!("Unsupported GGUF tokenizer model '{other}' (supported: llama, gpt2)"),
    };

    // Control and user-defined tokens (<|eot_id|>, <|im_start|>, ...) must never be split.
    if let Some(types) = &token_types {
        let special: Vec<AddedToken> = tokens
            .iter()
            .zip(types)
            .filter(|(_, t)| **t == TOKEN_TYPE_CONTROL || **t == TOKEN_TYPE_USER_DEFINED)
            .map(|(tok, _)| AddedToken::from(tok.clone(), true))
            .collect();
        tokenizer.add_special_tokens(&special);
    }

    let bos_id = uint(metadata, "tokenizer.ggml.bos_token_id");
    let add_bos = bool_value(metadata, "tokenizer.ggml.add_bos_token").unwrap_or(model == "llama");
    if let (true, Some(bos_id)) = (add_bos, bos_id) {
        let bos = tokens.get(bos_id as usize).context("bos_token_id out of range")?.clone();
        let processor = TemplateProcessing::builder()
            .try_single(format!("{bos}:0 $A:0"))
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .try_pair(format!("{bos}:0 $A:0 {bos}:1 $B:1"))
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .special_tokens(vec![(bos, bos_id)])
            .build()?;
        tokenizer.with_post_processor(Some(processor));
    }

    Ok(tokenizer)
}

/// SentencePiece-style BPE: merges come from scores, spaces are `▁`, bytes fall back to `<0xNN>`
fn sentencepiece_bpe(tokens: &[String], scores: &[f32], types: Option<&[i32]>) -> Result<Tokenizer> {
    let vocab: HashMap<String, u32> = tokens.iter().enumerate().map(|(i, t)| (t.clone(), i as u32)).collect();

    // A merge (a, b) exists for every vocab token that is the concatenation of two other
    // vocab tokens; higher-scoring results merge first.
    let mut merges: Vec<(f32, u32, u32, (String, String))> = Vec::new();
    for (id, piece) in tokens.iter().enumerate() {
        if types.and_then(|t| t.get(id)).is_some_and(|t| *t == TOKEN_TYPE_CONTROL) {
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

    let unk = if vocab.contains_key("<unk>") { Some("<unk>".to_string()) } else { None };
    let mut builder = BPE::builder().vocab_and_merges(vocab, merges).byte_fallback(true).fuse_unk(true);
    if let Some(unk) = unk {
        builder = builder.unk_token(unk);
    }
    let bpe = builder.build().map_err(|e| anyhow::anyhow!("Failed to build SentencePiece BPE: {e}"))?;

    let mut tokenizer = Tokenizer::new(bpe);
    tokenizer.with_normalizer(Some(NormalizerWrapper::Sequence(NormalizerSequence::new(vec![
        NormalizerWrapper::Prepend(Prepend::new("▁".to_string())),
        NormalizerWrapper::Replace(Replace::new(" ", "▁").map_err(tk_err)?),
    ]))));
    tokenizer.with_decoder(Some(DecoderWrapper::Sequence(DecoderSequence::new(vec![
        DecoderWrapper::Replace(Replace::new("▁", " ").map_err(tk_err)?),
        DecoderWrapper::ByteFallback(ByteFallback::default()),
        DecoderWrapper::Fuse(Fuse::default()),
        DecoderWrapper::Strip(Strip::new(' ', 1, 0)),
    ]))));
    Ok(tokenizer)
}

/// GPT-2 style byte-level BPE with the pre-tokenizer named by `tokenizer.ggml.pre`
fn byte_level_bpe(tokens: &[String], merges: &[String], pre: &str) -> Result<Tokenizer> {
    let vocab: HashMap<String, u32> = tokens.iter().enumerate().map(|(i, t)| (t.clone(), i as u32)).collect();
    let merges: Vec<(String, String)> = merges
        .iter()
        .filter_map(|m| m.split_once(' ').map(|(a, b)| (a.to_string(), b.to_string())))
        .collect();
    let bpe = BPE::builder()
        .vocab_and_merges(vocab, merges)
        .build()
        .map_err(|e| anyhow::anyhow!("Failed to build byte-level BPE: {e}"))?;

    let mut tokenizer = Tokenizer::new(bpe);
    let pattern = match pre {
        "llama-bpe" | "llama3" | "llama-v3" | "smaug-bpe" | "deepseek-llm" | "deepseek-coder" => Some(LLAMA3_PATTERN),
        "qwen2" => Some(QWEN2_PATTERN),
        _ => None, // GPT-2's own regex, built into ByteLevel
    };
    let pre_tokenizer = match pattern {
        Some(pattern) => PreTokenizerWrapper::Sequence(PreTokenizerSequence::new(vec![
            PreTokenizerWrapper::Split(Split::new(
                SplitPattern::Regex(pattern.to_string()),
                SplitDelimiterBehavior::Isolated,
                false,
            )
            .map_err(tk_err)?),
            PreTokenizerWrapper::ByteLevel(ByteLevel::new(false, false, false)),
        ])),
        None => PreTokenizerWrapper::ByteLevel(ByteLevel::new(false, false, true)),
    };
    tokenizer.with_pre_tokenizer(Some(pre_tokenizer));
    tokenizer.with_decoder(Some(DecoderWrapper::ByteLevel(ByteLevel::default())));
    Ok(tokenizer)
}

fn tk_err(e: tokenizers::Error) -> anyhow::Error {
    anyhow::anyhow!("{e}")
}

fn string<'a>(metadata: &'a HashMap<String, Value>, key: &str) -> Option<&'a str> {
    metadata.get(key)?.to_string().ok().map(String::as_str)
}

fn uint(metadata: &HashMap<String, Value>, key: &str) -> Option<u32> {
    metadata.get(key)?.to_u32().ok()
}

fn bool_value(metadata: &HashMap<String, Value>, key: &str) -> Option<bool> {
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
mod tests {
    use super::*;

    fn arr<T>(items: &[T], f: impl Fn(&T) -> Value) -> Value {
        Value::Array(items.iter().map(f).collect())
    }

    /// A tiny SentencePiece vocab: specials, byte fallbacks for '!' and '\n', and pieces
    fn spm_metadata() -> HashMap<String, Value> {
        let tokens = ["<unk>", "<s>", "</s>", "<0x0A>", "<0x21>", "▁", "h", "e", "l", "o", "w", "r", "d",
            "he", "ll", "llo", "hello", "▁hello", "wo", "or", "▁w", "▁wor", "ld", "▁world"];
        // Longer pieces score higher, so they merge first
        let scores: Vec<f32> = tokens.iter().map(|t| if t.starts_with('<') { 0.0 } else { t.chars().count() as f32 }).collect();
        let types: Vec<i32> = tokens
            .iter()
            .map(|t| match *t {
                "<unk>" => 2,
                "<s>" | "</s>" => 3,
                t if t.starts_with("<0x") => 6,
                _ => 1,
            })
            .collect();
        HashMap::from([
            ("tokenizer.ggml.model".to_string(), Value::String("llama".into())),
            ("tokenizer.ggml.tokens".to_string(), arr(&tokens, |t| Value::String(t.to_string()))),
            ("tokenizer.ggml.scores".to_string(), arr(&scores, |s| Value::F32(*s))),
            ("tokenizer.ggml.token_type".to_string(), arr(&types, |t| Value::I32(*t))),
            ("tokenizer.ggml.bos_token_id".to_string(), Value::U32(1)),
        ])
    }

    #[test]
    fn sentencepiece_round_trips_with_bos_and_byte_fallback() {
        let tokenizer = tokenizer_from_metadata(&spm_metadata()).unwrap();

        let enc = tokenizer.encode("hello world!\n", true).unwrap();
        assert_eq!(enc.get_tokens(), &["<s>", "▁hello", "▁world", "<0x21>", "<0x0A>"]);

        let text = tokenizer.decode(enc.get_ids(), true).unwrap();
        assert_eq!(text, "hello world!\n");
    }

    #[test]
    fn control_tokens_are_not_split() {
        let tokenizer = tokenizer_from_metadata(&spm_metadata()).unwrap();
        let enc = tokenizer.encode("hello</s>", false).unwrap();
        assert_eq!(enc.get_tokens().last().map(String::as_str), Some("</s>"));
    }

    #[test]
    fn byte_level_round_trips() {
        // Byte-level alphabet: 'Ġ' stands for a space
        let tokens = ["<|begin_of_text|>", "h", "i", "Ġ", "t", "e", "r", "hi", "Ġt", "Ġth", "he", "Ġthe", "re", "Ġthere", "123", "1", "2", "3", "4"];
        let merges = ["h i", "Ġ t", "Ġt h", "Ġth e", "r e", "Ġthe re", "h e", "1 2", "12 3"];
        let mut tokens: Vec<String> = tokens.iter().map(|s| s.to_string()).collect();
        tokens.push("12".into());
        let types: Vec<i32> = tokens.iter().map(|t| if t.starts_with("<|") { 3 } else { 1 }).collect();
        let md = HashMap::from([
            ("tokenizer.ggml.model".to_string(), Value::String("gpt2".into())),
            ("tokenizer.ggml.pre".to_string(), Value::String("llama-bpe".into())),
            ("tokenizer.ggml.tokens".to_string(), arr(&tokens, |t| Value::String(t.clone()))),
            ("tokenizer.ggml.merges".to_string(), arr(&merges, |m| Value::String(m.to_string()))),
            ("tokenizer.ggml.token_type".to_string(), arr(&types, |t| Value::I32(*t))),
            ("tokenizer.ggml.bos_token_id".to_string(), Value::U32(0)),
            ("tokenizer.ggml.add_bos_token".to_string(), Value::Bool(true)),
        ]);
        let tokenizer = tokenizer_from_metadata(&md).unwrap();

        let enc = tokenizer.encode("hi there 1234", true).unwrap();
        // Llama 3 splits digits into groups of at most three
        assert_eq!(enc.get_tokens(), &["<|begin_of_text|>", "hi", "Ġthere", "Ġ", "123", "4"]);
        assert_eq!(tokenizer.decode(enc.get_ids(), true).unwrap(), "hi there 1234");
    }

    /// Streaming decode, piece by piece, must equal decoding everything at once
    fn assert_streams_like_full_decode(tokenizer: &Tokenizer, text: &str) {
        let ids = tokenizer.encode(text, false).unwrap().get_ids().to_vec();
        let mut stream = crate::token_output_stream::TokenOutputStream::new(tokenizer);
        let mut out = String::new();
        for id in &ids {
            if let Some(piece) = stream.next_token(*id).unwrap() {
                out.push_str(&piece);
            }
        }
        if let Some(rest) = stream.decode_rest().unwrap() {
            out.push_str(&rest);
        }
        assert_eq!(out, tokenizer.decode(&ids, true).unwrap());
    }

    #[test]
    fn streaming_decode_matches_full_decode() {
        let tokenizer = tokenizer_from_metadata(&spm_metadata()).unwrap();
        assert_streams_like_full_decode(&tokenizer, "hello world!\nhello, world");
    }

    #[test]
    fn rejects_unknown_tokenizer_models() {
        let mut md = spm_metadata();
        md.insert("tokenizer.ggml.model".into(), Value::String("bert".into()));
        assert!(tokenizer_from_metadata(&md).is_err());
    }
}
