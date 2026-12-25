//! Which GGUF file of a repository is meant. frontend/packages/client/src/gguf.ts has the same rule for the site, and
//! both are tested against frontend/packages/client/fixtures/gguf_files.json.

/// Quantisations, the best trade of size and quality first
pub const PREFERRED_QUANTS: &[&str] =
    &["Q4_K_M", "Q4_K_S", "Q5_K_M", "Q4_0", "Q5_K_S", "Q5_0", "Q6_K", "Q8_0", "Q3_K_M", "F16", "BF16"];

/// A GGUF file with one of these in its name is no model but stands beside one: a vision projector, or the data that
/// quantisations were made with.
pub const NOT_A_MODEL: &[&str] = &["mmproj", "imatrix.gguf", "imatrix_unsloth.gguf"];

/// Why a repository does not mean one file
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoSingleFile {
    /// It has no GGUF file of a model
    NoModel,
    /// It has only parts of split models, which no worker loads
    OnlyParts,
    /// None of these is of a preferred quantisation
    Several(Vec<String>),
}

/// The file that is meant when only its repository is named, of all paths there: the first of the preferred
/// quantisations, and of several with that the one with the shortest path. Else the only one.
pub fn choose_file<'a>(paths: impl IntoIterator<Item = &'a str>) -> Result<&'a str, NoSingleFile> {
    let models = paths.into_iter().filter(|path| is_model(path));
    let (parts, mut whole): (Vec<&str>, Vec<&str>) = models.partition(|path| is_split_part(path));
    let rank = |path: &str| {
        let quant = quant_of(path)?;
        PREFERRED_QUANTS.iter().position(|preferred| *preferred == quant)
    };
    let ranked = whole.iter().filter_map(|path| Some((rank(path)?, path.len(), *path)));
    if let Some((_, _, best)) = ranked.min() {
        return Ok(best);
    }
    match whole[..] {
        [only] => Ok(only),
        [] if parts.is_empty() => Err(NoSingleFile::NoModel),
        [] => Err(NoSingleFile::OnlyParts),
        _ => {
            whole.sort_unstable();
            Err(NoSingleFile::Several(whole.into_iter().map(str::to_string).collect()))
        }
    }
}

fn name_of(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase()
}

fn is_model(path: &str) -> bool {
    let name = name_of(path);
    name.ends_with(".gguf") && !NOT_A_MODEL.iter().any(|mark| name.contains(mark))
}

/// Whether this is a part of a split model, as `model-Q4_K_M-00001-of-00002.gguf`
pub fn is_split_part(path: &str) -> bool {
    let name = name_of(path);
    let mut words = name.trim_end_matches(".gguf").rsplit('-');
    let is_number = |word: Option<&str>| {
        word.is_some_and(|word| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit()))
    };
    is_number(words.next()) && words.next() == Some("of") && is_number(words.next())
}

/// The quantisation in the name of a file, in capitals: the last word that is one. Words end at `-` and `.`, and start
/// there or at `_`.
fn quant_of(path: &str) -> Option<String> {
    let name = name_of(path).to_ascii_uppercase();
    let of_word = |word: &str| {
        let starts = std::iter::once(0).chain(word.match_indices('_').map(|(at, _)| at + 1));
        starts.map(|at| &word[at..]).find(|word| is_quant(word)).map(str::to_string)
    };
    name.trim_end_matches(".GGUF").rsplit(['-', '.']).find_map(of_word)
}

/// Whether this is as `Q4_0`, `Q4_K_M`, `IQ3_XS` or `F16`
fn is_quant(word: &str) -> bool {
    if ["BF16", "F16", "F32"].contains(&word) {
        return true;
    }
    let Some(rest) = word.strip_prefix('I').unwrap_or(word).strip_prefix('Q') else { return false };
    let mut parts = rest.split('_');
    let is_digit = |part: &str| matches!(part.as_bytes(), [digit] if digit.is_ascii_digit());
    parts.next().is_some_and(is_digit)
        && parts.all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphanumeric()))
}
