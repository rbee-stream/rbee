//! Reads the start of a GGUF file while it comes in, and says whether a worker can load it

use rbee_contract::{
    SUPPORTED_ARCHITECTURES, SUPPORTED_PRETOKENIZERS, SUPPORTED_ROPE_SCALING, SUPPORTED_TENSOR_TYPES,
    SUPPORTED_TOKENIZERS,
};

/// How long the metadata of a file may be. Its vocabulary takes the most, some megabytes.
const LIMIT: usize = 64 << 20;
/// How deep arrays may be in arrays
const DEPTH: u32 = 4;

/// Looks in the bytes of a file, given in their order, for what a worker must know
#[derive(Default)]
pub(crate) struct Header {
    start: Vec<u8>,
    /// Look again when there is this much. It doubles, so that a long header is not read over and over.
    look_at: usize,
    loadable: bool,
}

impl Header {
    /// Fails with the reason when no worker can load the file.
    pub(crate) fn add(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.loadable {
            return Ok(());
        }
        self.start.extend_from_slice(bytes);
        if self.start.len() < self.look_at {
            return Ok(());
        }
        self.look_at = self.start.len() * 2;
        self.loadable = is_loadable(&self.start)?;
        if self.loadable {
            self.start = Vec::new();
        } else if self.start.len() > LIMIT {
            return Err("its header is too long".into());
        }
        Ok(())
    }

    /// The same when the file has ended
    pub(crate) fn finish(&mut self) -> Result<(), String> {
        self.look_at = 0;
        self.add(&[])?;
        self.loadable.then_some(()).ok_or_else(|| "it ends in the middle of its header".into())
    }
}

/// What decides whether a worker can load a file, as far as it is known
#[derive(Default)]
struct Facts {
    architecture: Option<String>,
    tokenizer: Option<String>,
    pretokenizer: Option<String>,
    /// Most files have none, which only their whole metadata tells.
    rope_scaling: Option<String>,
}

impl Facts {
    /// Fails when no worker can load the file.
    fn verdict(&self, header_ended: bool) -> Result<(), String> {
        let known = |what: &str, found: &str, known: &[&str]| {
            if known.contains(&found) {
                return Ok(());
            }
            Err(format!("its {what} is '{found}', and rbee knows {}", known.join(", ")))
        };
        let missing = |what: &str| if header_ended { Err(format!("it names no {what}")) } else { Ok(()) };

        if let Some(scaling) = &self.rope_scaling {
            known("rope scaling", scaling, SUPPORTED_ROPE_SCALING)?;
        }
        let Some(architecture) = &self.architecture else { return missing("architecture") };
        known("architecture", architecture, SUPPORTED_ARCHITECTURES)?;
        let Some(tokenizer) = &self.tokenizer else { return missing("tokenizer") };
        known("tokenizer", tokenizer, SUPPORTED_TOKENIZERS)?;
        if tokenizer == "gpt2" {
            let Some(pretokenizer) = &self.pretokenizer else { return missing("pre-tokenizer") };
            known("pre-tokenizer", pretokenizer, SUPPORTED_PRETOKENIZERS)?;
        }
        Ok(())
    }
}

enum Stop {
    /// The bytes that are here end too soon
    More,
    Wrong(String),
}

/// Whether a worker can load the file that starts with these bytes, or `false` when that can not be told yet
fn is_loadable(bytes: &[u8]) -> Result<bool, String> {
    match search(bytes) {
        Ok(()) => Ok(true),
        Err(Stop::More) => Ok(false),
        Err(Stop::Wrong(reason)) => Err(reason),
    }
}

fn search(bytes: &[u8]) -> Result<(), Stop> {
    let mut reader = Reader { rest: bytes, short_lengths: false };
    let magic = &bytes[..bytes.len().min(4)];
    if !b"GGUF".starts_with(magic) {
        return Err(Stop::Wrong("it is not a GGUF file".into()));
    }
    reader.take(4)?;
    reader.short_lengths = match reader.u32()? {
        1 => true,
        2 | 3 => false,
        _ => return Err(Stop::Wrong("its version of GGUF is not known".into())),
    };
    let tensors = reader.length()?;
    let mut facts = Facts::default();
    for _ in 0..reader.length()? {
        let key = reader.text()?;
        let kind = reader.u32()?;
        let fact = match key {
            b"general.architecture" => &mut facts.architecture,
            b"tokenizer.ggml.model" => &mut facts.tokenizer,
            b"tokenizer.ggml.pre" => &mut facts.pretokenizer,
            _ if key.ends_with(b".rope.scaling.type") => &mut facts.rope_scaling,
            _ => {
                reader.skip(kind, DEPTH)?;
                continue;
            }
        };
        if kind != TEXT {
            return Err(Stop::Wrong(format!("its {} is not a text", String::from_utf8_lossy(key))));
        }
        *fact = Some(String::from_utf8_lossy(reader.text()?).trim_end_matches('\0').to_string());
        facts.verdict(false).map_err(Stop::Wrong)?;
    }
    facts.verdict(true).map_err(Stop::Wrong)?;
    for _ in 0..tensors {
        let name = reader.text()?;
        for _ in 0..reader.u32()? {
            reader.length()?;
        }
        let kind = reader.u32()?;
        if SUPPORTED_TENSOR_TYPES.iter().all(|(known, _)| *known != kind) {
            let known: Vec<&str> = SUPPORTED_TENSOR_TYPES.iter().map(|(_, name)| *name).collect();
            let name = String::from_utf8_lossy(name);
            let message = format!("its tensor '{name}' is of type {kind}, and rbee knows only {}", known.join(", "));
            return Err(Stop::Wrong(message));
        }
        let _offset = reader.take(8)?;
    }
    Ok(())
}

const TEXT: u32 = 8;
const ARRAY: u32 = 9;

struct Reader<'a> {
    rest: &'a [u8],
    /// Version 1 has lengths of 4 bytes and not 8
    short_lengths: bool,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: u64) -> Result<&'a [u8], Stop> {
        let count = usize::try_from(count).map_err(|_| Stop::More)?;
        let (taken, rest) = self.rest.split_at_checked(count).ok_or(Stop::More)?;
        self.rest = rest;
        Ok(taken)
    }

    fn u32(&mut self) -> Result<u32, Stop> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")))
    }

    fn length(&mut self) -> Result<u64, Stop> {
        if self.short_lengths {
            return Ok(self.u32()?.into());
        }
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("8 bytes")))
    }

    fn text(&mut self) -> Result<&'a [u8], Stop> {
        let length = self.length()?;
        self.take(length)
    }

    /// Pass over a value of this kind.
    fn skip(&mut self, kind: u32, depth: u32) -> Result<(), Stop> {
        match (kind, size_of(kind)) {
            (_, Some(size)) => self.take(size).map(drop),
            (TEXT, _) => self.text().map(drop),
            (ARRAY, _) if depth > 0 => {
                let (kind, count) = (self.u32()?, self.length()?);
                if let Some(size) = size_of(kind) {
                    return self.take(count.saturating_mul(size)).map(drop);
                }
                (0..count).try_for_each(|_| self.skip(kind, depth - 1))
            }
            _ => Err(Stop::Wrong("its header has a value of an unknown kind".into())),
        }
    }
}

/// Bytes of a value of this kind, when they are always the same
fn size_of(kind: u32) -> Option<u64> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn text(text: &str) -> Vec<u8> {
        [&(text.len() as u64).to_le_bytes()[..], text.as_bytes()].concat()
    }

    fn entry(key: &str, kind: u32, value: &[u8]) -> Vec<u8> {
        [&text(key)[..], &kind.to_le_bytes(), value].concat()
    }

    fn file(entries: &[Vec<u8>]) -> Vec<u8> {
        file_with(entries, &[])
    }

    /// With a tensor of each of these types
    fn file_with(entries: &[Vec<u8>], types: &[u32]) -> Vec<u8> {
        let (tensors, count) = (types.len() as u64, entries.len() as u64);
        let start = [b"GGUF" as &[u8], &3u32.to_le_bytes(), &tensors.to_le_bytes(), &count.to_le_bytes()];
        let tensor = |kind: &u32| {
            let sizes = [32u64.to_le_bytes(), 256u64.to_le_bytes()].concat();
            [&text("t")[..], &2u32.to_le_bytes(), &sizes, &kind.to_le_bytes(), &0u64.to_le_bytes()].concat()
        };
        [start.concat(), entries.concat(), types.iter().flat_map(tensor).collect()].concat()
    }

    /// The header of a model with these texts
    pub(crate) fn header(texts: &[(&str, &str)]) -> Vec<u8> {
        header_with(texts, &[])
    }

    pub(crate) fn header_with(texts: &[(&str, &str)], types: &[u32]) -> Vec<u8> {
        file_with(&texts.iter().map(|(key, value)| entry(key, TEXT, &text(value))).collect::<Vec<_>>(), types)
    }

    const ARCHITECTURE: &str = "general.architecture";
    const TOKENIZER: &str = "tokenizer.ggml.model";
    const PRETOKENIZER: &str = "tokenizer.ggml.pre";

    fn array(kind: u32, count: u64, values: &[u8]) -> Vec<u8> {
        [&kind.to_le_bytes()[..], &count.to_le_bytes(), values].concat()
    }

    /// One of each kind of value comes first
    fn long() -> Vec<u8> {
        let texts = [text("a"), text("")].concat();
        let entries = [
            entry("bool", 7, &[1]),
            entry("u16", 2, &[1, 2]),
            entry("f32", 6, &[0; 4]),
            entry("u64", 10, &[0; 8]),
            entry("text", TEXT, &text("general.architecture")),
            entry("numbers", ARRAY, &array(4, 3, &[0; 12])),
            entry("texts", ARRAY, &array(TEXT, 2, &texts)),
            entry("arrays", ARRAY, &array(ARRAY, 1, &array(0, 2, &[1, 2]))),
            entry(ARCHITECTURE, TEXT, &text("qwen2")),
            entry("more", 7, &[1]),
            entry(TOKENIZER, TEXT, &text("gpt2")),
            entry(PRETOKENIZER, TEXT, &text("qwen2")),
        ];
        file_with(&entries, &[12, 0])
    }

    #[test]
    fn the_facts_are_found_however_the_file_is_cut() {
        let long = long();
        for length in 0..long.len() {
            assert_eq!(is_loadable(&long[..length]), Ok(false), "{length}");
        }
        for size in [1, 7, 1000] {
            let mut header = Header::default();
            long.chunks(size).for_each(|bytes| header.add(bytes).unwrap());
            assert_eq!(header.finish(), Ok(()));
        }
        let mut old = [b"GGUF" as &[u8], &1u32.to_le_bytes(), &0u32.to_le_bytes(), &2u32.to_le_bytes()].concat();
        for part in [ARCHITECTURE, "llama", TOKENIZER, "llama"] {
            old.extend((part.len() as u32).to_le_bytes());
            old.extend(part.as_bytes());
            old.extend(if part == "llama" { vec![] } else { TEXT.to_le_bytes().to_vec() });
        }
        // Its one tensor: "t", with one size of 4 bytes, of type 0, at 0
        old[8] = 1;
        old.extend([&1u32.to_le_bytes()[..], b"t", &1u32.to_le_bytes(), &32u32.to_le_bytes(), &[0; 12]].concat());
        assert_eq!(is_loadable(&old), Ok(true));
    }

    #[test]
    fn what_is_no_model_is_told_at_once() {
        let wrong = |bytes: &[u8]| is_loadable(bytes).unwrap_err();
        assert_eq!(wrong(b"<!"), "it is not a GGUF file");
        assert_eq!(wrong(b"GGUF\x09\0\0\0"), "its version of GGUF is not known");
        assert_eq!(wrong(&file(&[])), "it names no architecture");
        assert_eq!(wrong(&file(&[entry(ARCHITECTURE, 7, &[1])])), "its general.architecture is not a text");
        assert_eq!(wrong(&file(&[entry("a", 99, &[])])), "its header has a value of an unknown kind");
        // Arrays in arrays without end
        let deep: Vec<u8> = (0..100_000).flat_map(|_| array(ARRAY, 1, &[])).collect();
        assert_eq!(wrong(&file(&[entry("a", ARRAY, &deep)])), "its header has a value of an unknown kind");
        // A length that no file has
        assert_eq!(is_loadable(&file(&[entry("a", ARRAY, &array(10, u64::MAX, &[]))])), Ok(false));

        let mut header = Header::default();
        header.add(&long()[..50]).unwrap();
        assert_eq!(header.finish(), Err("it ends in the middle of its header".into()));
    }

    #[test]
    fn a_worker_must_know_the_type_of_each_tensor() {
        let llama = [(ARCHITECTURE, "llama"), (TOKENIZER, "llama")];
        let known: Vec<u32> = SUPPORTED_TENSOR_TYPES.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(is_loadable(&header_with(&llama, &known)), Ok(true));
        // IQ4_XS
        let wrong = is_loadable(&header_with(&llama, &[0, 23])).unwrap_err();
        assert!(wrong.starts_with("its tensor 't' is of type 23, and rbee knows only F32, F16, Q4_0, "), "{wrong}");
    }

    #[test]
    fn a_worker_must_know_the_architecture_and_the_tokenizer() {
        let verdict = |texts: &[(&str, &str)]| is_loadable(&header(texts));
        let wrong = |texts: &[(&str, &str)]| verdict(texts).unwrap_err();
        for architecture in SUPPORTED_ARCHITECTURES {
            // Only a byte-level tokenizer needs a pre-tokenizer.
            for pre in [&[][..], &[(PRETOKENIZER, "anything")]] {
                assert_eq!(verdict(&[&[(ARCHITECTURE, *architecture), (TOKENIZER, "llama")], pre].concat()), Ok(true));
            }
            for pre in SUPPORTED_PRETOKENIZERS {
                let texts = [(PRETOKENIZER, *pre), (TOKENIZER, "gpt2"), (ARCHITECTURE, *architecture)];
                assert_eq!(verdict(&texts), Ok(true));
            }
        }
        let llama = (ARCHITECTURE, "llama");
        assert_eq!(wrong(&[llama]), "it names no tokenizer");
        assert_eq!(wrong(&[llama, (TOKENIZER, "bert")]), "its tokenizer is 'bert', and rbee knows llama, gpt2");
        assert_eq!(wrong(&[llama, (TOKENIZER, "gpt2")]), "it names no pre-tokenizer");
        assert!(wrong(&[llama, (TOKENIZER, "gpt2"), (PRETOKENIZER, "deepseek-llm")]).starts_with(
            "its pre-tokenizer is 'deepseek-llm', and rbee knows gpt-2, llama-bpe, "
        ));

        let qwen = [(ARCHITECTURE, "qwen2"), (TOKENIZER, "llama")];
        for scaling in SUPPORTED_ROPE_SCALING {
            assert_eq!(verdict(&[&qwen[..], &[("qwen2.rope.scaling.type", scaling)]].concat()), Ok(true));
        }
        let yarn = ("qwen2.rope.scaling.type", "yarn");
        for texts in [[yarn, qwen[0], qwen[1]], [qwen[0], qwen[1], yarn]] {
            assert_eq!(wrong(&texts), "its rope scaling is 'yarn', and rbee knows none, linear, longrope");
        }

        // A refusal does not wait for the rest of the header.
        let mut early = header(&[(ARCHITECTURE, "mixtral"), (TOKENIZER, "llama")]);
        early.truncate(early.len() - 10);
        assert!(is_loadable(&early).unwrap_err().starts_with("its architecture is 'mixtral'"));
    }
}
