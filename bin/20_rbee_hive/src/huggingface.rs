//! The files of models on Hugging Face

use crate::download;
use anyhow::{Context, Result};
use rbee_contract::{choose_file, ErrorCode, JobError, NoSingleFile};
use rbee_daemon::Source;
use rbee_jobs::JobCtx;
use reqwest::header::{HeaderMap, ACCEPT_ENCODING, CONTENT_LENGTH, ETAG, LOCATION, RANGE};
use reqwest::{redirect, Client, Method, Response, StatusCode, Url};
use serde::Deserialize;
use std::path::PathBuf;

const REDIRECTS: u32 = 10;

pub(crate) struct HuggingFace {
    endpoint: Url,
    /// From the settings. Only for the endpoint
    token: Option<String>,
    /// Where a login leaves its token. Read for each request, because people log in while the hive runs
    login: Option<PathBuf>,
    http: Client,
}

/// What is told of a file before its download
#[derive(Debug, PartialEq)]
pub(crate) struct RemoteFile {
    /// Another one means another content
    pub(crate) etag: Option<String>,
    pub(crate) size: u64,
}

impl RemoteFile {
    /// Large files, so all models, have their SHA-256 as ETag.
    pub(crate) fn sha256(&self) -> Option<&str> {
        self.etag.as_deref().filter(|etag| etag.len() == 64 && etag.bytes().all(|byte| byte.is_ascii_hexdigit()))
    }
}

impl HuggingFace {
    pub(crate) fn read(source: &Source) -> Result<Self> {
        let home = source.get("HF_HOME").map(PathBuf::from);
        let home = home.unwrap_or_else(|| source.cache_dir.join("huggingface"));
        let endpoint = source.parse("HF_ENDPOINT")?;
        let endpoint = endpoint.unwrap_or_else(|| Url::parse("https://huggingface.co").expect("it is one"));
        let hub = Self::new(endpoint, source.get("HF_TOKEN").map(|token| token.trim().to_string()))?;
        Ok(Self { login: Some(home.join("token")), ..hub })
    }

    /// None is fine for a public model.
    fn token(&self) -> Option<String> {
        let saved = || std::fs::read_to_string(self.login.as_ref()?).ok();
        self.token.clone().or_else(saved).map(|token| token.trim().to_string()).filter(|token| !token.is_empty())
    }

    pub(crate) fn new(endpoint: Url, token: Option<String>) -> Result<Self> {
        anyhow::ensure!(
            matches!(endpoint.scheme(), "http" | "https"),
            "HF_ENDPOINT={endpoint} is not valid: it is no address of a website"
        );
        // Followed here, because the first answer tells what the last one does not.
        let http = download::client().redirect(redirect::Policy::none()).build()?;
        Ok(Self { endpoint, token, login: None, http })
    }

    /// The file that is meant when only the repository is named
    pub(crate) async fn choose_file(&self, repo: &str, job: &JobCtx) -> Result<String> {
        #[derive(Deserialize)]
        struct Info {
            siblings: Vec<Sibling>,
        }
        #[derive(Deserialize)]
        struct Sibling {
            rfilename: String,
        }
        let what = format!("model '{repo}'");
        let url = self.url(&["api", "models", repo]);
        let answer = self.ask(Method::GET, url, 0, repo, &what, job, |_| false).await?;
        let info: Info = download::json(answer, job).await?;
        let chosen = choose_file(info.siblings.iter().map(|file| file.rfilename.as_str())).map_err(|none| {
            JobError::new(ErrorCode::InvalidRequest, format!("Can not choose a file of '{repo}': {}", reason(none)))
        })?;
        Ok(chosen.to_string())
    }

    pub(crate) async fn describe(&self, repo: &str, file: &str, job: &JobCtx) -> Result<RemoteFile> {
        let (mut etag, mut size) = (None, None);
        // The endpoint tells both before it sends the client on to a storage, which may tell others.
        let complete = |answer: &Response| {
            etag = etag.take().or_else(|| header(answer.headers(), "x-linked-etag").map(unquoted));
            size = size.or_else(|| header(answer.headers(), "x-linked-size")?.parse().ok());
            etag.is_some() && size.is_some()
        };
        let answer = self.ask(Method::HEAD, self.url_of(repo, file), 0, repo, &what(repo, file), job, complete).await?;
        let size = size.or_else(|| header(answer.headers(), CONTENT_LENGTH.as_str())?.parse().ok());
        let size = size.with_context(|| format!("{} does not tell the size of {file}", self.endpoint))?;
        Ok(RemoteFile { etag: etag.or_else(|| header(answer.headers(), ETAG.as_str()).map(unquoted)), size })
    }

    /// The file from the byte `from` on, or the whole file when the server can not do that
    pub(crate) async fn open(&self, repo: &str, file: &str, from: u64, job: &JobCtx) -> Result<Response> {
        self.ask(Method::GET, self.url_of(repo, file), from, repo, &what(repo, file), job, |_| false).await
    }

    fn url_of(&self, repo: &str, file: &str) -> Url {
        self.url(&[repo, "resolve", "main", file])
    }

    fn url(&self, parts: &[&str]) -> Url {
        let mut url = self.endpoint.clone();
        let mut path = url.path_segments_mut().expect("it is an address of a website");
        path.pop_if_empty().extend(parts.iter().flat_map(|part| part.split('/')));
        drop(path);
        url
    }

    /// Send a request and follow where the answers lead, until `enough` of one or to the end. `what` names the thing
    /// that is asked for.
    #[allow(clippy::too_many_arguments)]
    async fn ask(
        &self,
        method: Method,
        mut url: Url,
        from: u64,
        repo: &str,
        what: &str,
        job: &JobCtx,
        mut enough: impl FnMut(&Response) -> bool,
    ) -> Result<Response> {
        let failed = |code, message: String| Err(JobError::new(code, message).into());
        for _ in 0..REDIRECTS {
            let at_home = url.origin() == self.endpoint.origin();
            let request = |token: Option<&String>| {
                let mut request = self.http.request(method.clone(), url.clone()).header(ACCEPT_ENCODING, "identity");
                if from > 0 {
                    request = request.header(RANGE, format!("bytes={from}-"));
                }
                match token {
                    Some(token) => request.bearer_auth(token),
                    None => request,
                }
            };
            let token = self.token().filter(|_| at_home);
            let mut answer = download::send(request(token.as_ref()), job).await?;
            // It refuses one that has expired also for a public model.
            if answer.status() == StatusCode::UNAUTHORIZED && token.is_some() {
                answer = download::send(request(None), job).await?;
                if answer.status() != StatusCode::UNAUTHORIZED {
                    job.progress("The Hugging Face token is refused. Goes on without it");
                }
            }

            let status = answer.status();
            if (status.is_success() || status.is_redirection()) && enough(&answer) {
                return Ok(answer);
            }
            if status.is_redirection() {
                let next = header(answer.headers(), LOCATION.as_str()).and_then(|next| url.join(next).ok());
                url = next.with_context(|| format!("{} answered {status} without an address", host(&url)))?;
                continue;
            }
            let home = self.endpoint.as_str().trim_end_matches('/');
            return match status {
                _ if status.is_success() => Ok(answer),
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if at_home => failed(
                    ErrorCode::Conflict,
                    format!(
                        "{home} refuses the {what} ({status}). It is gated or private, or does not exist. For a gated \
                         model, accept its terms on {home}/{repo} and give the hive your access token: `hf auth login` on \
                         its machine, or HF_TOKEN in its settings and a restart"
                    ),
                ),
                StatusCode::NOT_FOUND => failed(ErrorCode::NotFound, format!("{home} has no {what}")),
                StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS => {
                    failed(ErrorCode::Unavailable, format!("{} answered {status}", host(&url)))
                }
                _ if status.is_server_error() => {
                    failed(ErrorCode::Unavailable, format!("{} answered {status}", host(&url)))
                }
                _ => failed(ErrorCode::Internal, format!("{} answered {status} for the {what}", host(&url))),
            };
        }
        failed(ErrorCode::Internal, format!("The address of the {what} leads to another one again and again"))
    }
}

fn what(repo: &str, file: &str) -> String {
    format!("file '{file}' of '{repo}'")
}

/// Not the whole address: that of a storage can hold a signature.
fn host(url: &Url) -> &str {
    url.host_str().unwrap_or_default()
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// The text of an ETag
fn unquoted(etag: &str) -> String {
    etag.trim_start_matches("W/").trim_matches('"').to_string()
}

/// Why no file is chosen
fn reason(none: NoSingleFile) -> String {
    match none {
        NoSingleFile::NoModel => "it has no GGUF file of a model".into(),
        NoSingleFile::OnlyParts => "its GGUF files are split, and rbee loads only whole ones".into(),
        NoSingleFile::Several(mut names) => {
            names.truncate(10);
            format!("name one, as org/repo:file.gguf. It has {}", names.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_without_one_file_to_take_is_told_why() {
        for (files, expected) in [
            (
                &["a-IQ3_XS.gguf", "a-IQ2_M.gguf"][..],
                "name one, as org/repo:file.gguf. It has a-IQ2_M.gguf, a-IQ3_XS.gguf",
            ),
            (&["config.json", "mmproj-F16.gguf"], "it has no GGUF file of a model"),
            (&["b-Q4_K_M-00001-of-00002.gguf"], "its GGUF files are split, and rbee loads only whole ones"),
        ] {
            assert_eq!(reason(choose_file(files.iter().copied()).unwrap_err()), expected);
        }
    }

    #[test]
    fn token_and_address_come_from_the_settings() {
        let home = tempfile::tempdir().unwrap();
        let folder = |name: &str| home.path().join(name);
        for (place, token) in [(".cache/huggingface", "saved\n"), ("moved", " moved ")] {
            std::fs::create_dir_all(folder(place)).unwrap();
            std::fs::write(folder(place).join("token"), token).unwrap();
        }
        let read = |settings: &[(&str, &str)]| {
            let mut env = std::collections::HashMap::from([("HOME".to_string(), home.path().display().to_string())]);
            env.extend(settings.iter().map(|(name, value)| (name.to_string(), value.to_string())));
            HuggingFace::read(&Source::read(&rbee_daemon::HIVE, env).unwrap())
                .map(|hub| (hub.url_of("a/b", "q 4/x#.gguf"), hub.token()))
        };
        let (url, token) = read(&[]).unwrap();
        assert_eq!(
            (url.as_str(), token.as_deref()),
            ("https://huggingface.co/a/b/resolve/main/q%204/x%23.gguf", Some("saved"))
        );
        let moved = folder("moved").display().to_string();
        assert_eq!(read(&[("HF_HOME", &moved)]).unwrap().1.as_deref(), Some("moved"));
        assert_eq!(read(&[("HF_HOME", "/made/up")]).unwrap().1, None);
        let (url, token) =
            read(&[("HF_HOME", &moved), ("HF_TOKEN", "set"), ("HF_ENDPOINT", "http://mirror/hub/")]).unwrap();
        assert_eq!(
            (url.as_str(), token.as_deref()),
            ("http://mirror/hub/a/b/resolve/main/q%204/x%23.gguf", Some("set"))
        );
        // A login while the hive runs
        let env = std::collections::HashMap::from([("HOME".to_string(), folder("later").display().to_string())]);
        let hub = HuggingFace::read(&Source::read(&rbee_daemon::HIVE, env).unwrap()).unwrap();
        assert_eq!(hub.token(), None);
        std::fs::create_dir_all(folder("later/.cache/huggingface")).unwrap();
        std::fs::write(folder("later/.cache/huggingface/token"), "new\n").unwrap();
        assert_eq!(hub.token().as_deref(), Some("new"));
        for wrong in ["mirror", "mailto:x"] {
            assert!(read(&[("HF_ENDPOINT", wrong)]).err().unwrap().to_string().contains("HF_ENDPOINT="));
        }
    }
}
