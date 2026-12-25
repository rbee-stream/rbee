use std::collections::BTreeSet;
use std::fmt;

/// A model is a repository and a file in it. Without a file it is a question: whichever file is there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelId {
    pub repo: String,
    pub file: Option<String>,
}

impl ModelId {
    /// Reads "org/repo" or "org/repo:file.gguf", with or without "hf:" in front.
    pub fn parse(text: &str) -> Result<Self, InvalidModelId> {
        let text = text.trim();
        let id = text.strip_prefix("hf:").unwrap_or(text);
        let (repo, file) = match id.split_once(':') {
            Some((repo, file)) => (repo, Some(file)),
            None => (id, None),
        };
        if repo.split('/').count() == 2 && is_inside(repo) && file.is_none_or(is_inside) {
            Ok(Self { repo: repo.to_string(), file: file.map(str::to_string) })
        } else {
            Err(InvalidModelId(text.to_string()))
        }
    }
}

/// True when `path` names something below the folder it is joined to.
fn is_inside(path: &str) -> bool {
    path.split(['/', '\\']).all(|part| !matches!(part, "" | "." | ".."))
}

impl fmt::Display for ModelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.file {
            Some(file) => write!(f, "{}:{}", self.repo, file),
            None => f.write_str(&self.repo),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidModelId(String);

impl fmt::Display for InvalidModelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "'{}' is not a model id; expected org/repo or org/repo:file.gguf", self.0)
    }
}

impl std::error::Error for InvalidModelId {}

/// Why [`resolve`] found no single model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoSingleModel {
    NotFound,
    /// Ids of the files of the repository that was asked for
    Several(Vec<String>),
}

/// The one of `ids` that `query` means: an equal id, or for a query without a file the only id of that repository.
pub fn resolve<'a>(query: &str, ids: impl IntoIterator<Item = &'a str>) -> Result<&'a str, NoSingleModel> {
    let ids: BTreeSet<&str> = ids.into_iter().collect();
    let wanted = ModelId::parse(query).ok();
    let parsed = |id: &str| ModelId::parse(id).ok();

    // A worker that was started by hand can serve a model whose id is a path.
    if let Some(id) = ids.iter().find(|id| **id == query.trim() || (wanted.is_some() && parsed(id) == wanted)) {
        return Ok(id);
    }
    let Some(ModelId { repo, file: None }) = wanted else {
        return Err(NoSingleModel::NotFound);
    };
    let files: Vec<&str> = ids.into_iter().filter(|id| parsed(id).is_some_and(|id| id.repo == repo)).collect();
    match files[..] {
        [] => Err(NoSingleModel::NotFound),
        [id] => Ok(id),
        _ => Err(NoSingleModel::Several(files.into_iter().map(str::to_string).collect())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_does_not_make_another_model() {
        let id = ModelId::parse("a/b").unwrap();
        assert_eq!(ModelId::parse("hf:a/b").unwrap(), id);
        assert_eq!(ModelId::parse(" a/b ").unwrap(), id);
        assert_ne!(ModelId::parse("a/b:x.gguf").unwrap(), id);
        assert_eq!(ModelId::parse("hf:a/b:q4/x.gguf").unwrap().to_string(), "a/b:q4/x.gguf");
    }

    #[test]
    fn ids_stay_inside_the_folder_they_name() {
        for id in ["x", "a/b/c", "https://a/b", "../x", "a/../../x", "a/b:../x", "/etc/passwd", "a/b:/x", "a\\..\\x", "a/b:", "", ":x", ".."] {
            assert!(ModelId::parse(id).is_err(), "{id:?}");
        }
        assert!(ModelId::parse("a/b..c").is_ok());
    }

    #[test]
    fn a_repository_means_its_only_file() {
        assert_eq!(resolve("a/b", []), Err(NoSingleModel::NotFound));
        assert_eq!(resolve("a/b", ["a/c:x"]), Err(NoSingleModel::NotFound));
        assert_eq!(resolve("hf:a/b", ["a/b:x", "a/c:x", "a/b:x"]), Ok("a/b:x"));
        assert_eq!(
            resolve("a/b", ["a/b:y", "a/b:x"]),
            Err(NoSingleModel::Several(vec!["a/b:x".into(), "a/b:y".into()]))
        );
    }

    #[test]
    fn an_equal_id_wins() {
        // A download has the id of its repository while its file is being chosen.
        assert_eq!(resolve("a/b", ["a/b", "a/b:x"]), Ok("a/b"));
        assert_eq!(resolve("a/b:x", ["a/b", "a/b:x"]), Ok("a/b:x"));
        assert_eq!(resolve("a/b:x", ["a/b"]), Err(NoSingleModel::NotFound));
        assert_eq!(resolve("/models/x.gguf", ["/models/x.gguf"]), Ok("/models/x.gguf"));
    }
}
