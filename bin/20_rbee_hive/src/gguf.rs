//! Reads the start of a GGUF file while it comes in

/// How much of a file may come before its architecture
const LIMIT: usize = 64 << 20;
/// How deep arrays may be in arrays
const DEPTH: u32 = 4;

/// Looks for `general.architecture` in the bytes of a file, given in their order
#[derive(Default)]
pub(crate) struct Header {
    start: Vec<u8>,
    /// Look again when there is this much. It doubles, so that a long header is not read over and over.
    look_at: usize,
    architecture: Option<String>,
}

impl Header {
    pub(crate) fn add(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.architecture.is_some() {
            return Ok(());
        }
        self.start.extend_from_slice(bytes);
        if self.start.len() < self.look_at {
            return Ok(());
        }
        self.look_at = self.start.len() * 2;
        self.architecture = architecture(&self.start)?;
        if self.architecture.is_some() {
            self.start = Vec::new();
        } else if self.start.len() > LIMIT {
            return Err("its header is too long".into());
        }
        Ok(())
    }

    /// The architecture, once it is known
    pub(crate) fn architecture(&self) -> Option<&str> {
        self.architecture.as_deref()
    }

    /// The same when the file has ended
    pub(crate) fn finish(&mut self) -> Result<&str, String> {
        self.look_at = 0;
        self.add(&[])?;
        self.architecture().ok_or_else(|| "it ends in the middle of its header".into())
    }
}

enum Stop {
    /// The bytes that are here end too soon
    More,
    Wrong(&'static str),
}

/// The value of `general.architecture`, or `None` when it comes after these bytes
fn architecture(bytes: &[u8]) -> Result<Option<String>, String> {
    match search(bytes) {
        Ok(name) => Ok(Some(name)),
        Err(Stop::More) => Ok(None),
        Err(Stop::Wrong(reason)) => Err(reason.into()),
    }
}

fn search(bytes: &[u8]) -> Result<String, Stop> {
    let mut reader = Reader { rest: bytes, short_lengths: false };
    let magic = &bytes[..bytes.len().min(4)];
    if !b"GGUF".starts_with(magic) {
        return Err(Stop::Wrong("it is not a GGUF file"));
    }
    reader.take(4)?;
    reader.short_lengths = match reader.u32()? {
        1 => true,
        2 | 3 => false,
        _ => return Err(Stop::Wrong("its version of GGUF is not known")),
    };
    let _tensors = reader.length()?;
    for _ in 0..reader.length()? {
        let key = reader.text()?;
        let kind = reader.u32()?;
        if key != b"general.architecture" {
            reader.skip(kind, DEPTH)?;
        } else if kind == TEXT {
            return Ok(String::from_utf8_lossy(reader.text()?).trim_end_matches('\0').to_string());
        } else {
            return Err(Stop::Wrong("its architecture is not a text"));
        }
    }
    Err(Stop::Wrong("it names no architecture"))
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
            _ => Err(Stop::Wrong("its header has a value of an unknown kind")),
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
        let start = [b"GGUF" as &[u8], &3u32.to_le_bytes(), &0u64.to_le_bytes(), &(entries.len() as u64).to_le_bytes()];
        [start.concat(), entries.concat()].concat()
    }

    /// The header of a model of this architecture
    pub(crate) fn header(architecture: &str) -> Vec<u8> {
        file(&[entry("general.architecture", TEXT, &text(architecture))])
    }

    fn array(kind: u32, count: u64, values: &[u8]) -> Vec<u8> {
        [&kind.to_le_bytes()[..], &count.to_le_bytes(), values].concat()
    }

    /// One of each kind of value comes first
    fn long() -> Vec<u8> {
        let texts = [text("a"), text("")].concat();
        file(&[
            entry("bool", 7, &[1]),
            entry("u16", 2, &[1, 2]),
            entry("f32", 6, &[0; 4]),
            entry("u64", 10, &[0; 8]),
            entry("text", TEXT, &text("general.architecture")),
            entry("numbers", ARRAY, &array(4, 3, &[0; 12])),
            entry("texts", ARRAY, &array(TEXT, 2, &texts)),
            entry("arrays", ARRAY, &array(ARRAY, 1, &array(0, 2, &[1, 2]))),
            entry("general.architecture", TEXT, &text("qwen2")),
        ])
    }

    #[test]
    fn the_architecture_is_found_however_the_file_is_cut() {
        let long = long();
        for length in 0..long.len() {
            assert_eq!(architecture(&long[..length]), Ok(None), "{length}");
        }
        for size in [1, 7, 1000] {
            let mut header = Header::default();
            long.chunks(size).for_each(|bytes| header.add(bytes).unwrap());
            assert_eq!(header.finish(), Ok("qwen2"));
        }
        let mut old = [b"GGUF" as &[u8], &1u32.to_le_bytes(), &0u32.to_le_bytes(), &1u32.to_le_bytes()].concat();
        for part in ["general.architecture", "llama"] {
            old.extend((part.len() as u32).to_le_bytes());
            old.extend(part.as_bytes());
            old.extend(if part == "llama" { vec![] } else { TEXT.to_le_bytes().to_vec() });
        }
        assert_eq!(architecture(&old), Ok(Some("llama".into())));
    }

    #[test]
    fn what_is_no_model_is_told_at_once() {
        let wrong = |bytes: &[u8]| architecture(bytes).unwrap_err();
        assert_eq!(wrong(b"<!"), "it is not a GGUF file");
        assert_eq!(wrong(b"GGUF\x09\0\0\0"), "its version of GGUF is not known");
        assert_eq!(wrong(&file(&[])), "it names no architecture");
        assert_eq!(wrong(&file(&[entry("general.architecture", 7, &[1])])), "its architecture is not a text");
        assert_eq!(wrong(&file(&[entry("a", 99, &[])])), "its header has a value of an unknown kind");
        // Arrays in arrays without end
        let deep: Vec<u8> = (0..100_000).flat_map(|_| array(ARRAY, 1, &[])).collect();
        assert_eq!(wrong(&file(&[entry("a", ARRAY, &deep)])), "its header has a value of an unknown kind");
        // A length that no file has
        assert_eq!(architecture(&file(&[entry("a", ARRAY, &array(10, u64::MAX, &[]))])), Ok(None));

        let mut header = Header::default();
        header.add(&long()[..50]).unwrap();
        assert_eq!(header.finish(), Err("it ends in the middle of its header".into()));
    }
}
