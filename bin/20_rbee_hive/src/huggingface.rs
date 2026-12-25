//! The files of models on Hugging Face

use crate::{download, VERSION};
use anyhow::{Context, Result};
use rbee_contract::{ErrorCode, JobError};
use rbee_daemon::Source;
use rbee_jobs::JobCtx;
use reqwest::header::{HeaderMap, ACCEPT_ENCODING, CONTENT_LENGTH, ETAG, LOCATION, RANGE};
use reqwest::{redirect, Client, Method, Response, StatusCode, Url};
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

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
        let http = Client::builder()
            .user_agent(format!("rbee-hive/{VERSION}"))
            .connect_timeout(Duration::from_secs(10))
            // Followed here, because the first answer tells what the last one does not.
            .redirect(redirect::Policy::none())
            .build()?;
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
        let files: Vec<String> = info.siblings.into_iter().map(|file| file.rfilename).collect();
        pick_gguf_file(&files).map_err(|reason| {
            JobError::new(ErrorCode::InvalidRequest, format!("Can not choose a file of '{repo}': {reason}")).into()
        })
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

/// Names of quantisations, the best choice first
const PREFERRED_QUANTS: [&str; 6] = ["Q4_K_M", "Q5_K_M", "Q4_0", "Q5_0", "Q8_0", "F16"];

/// The GGUF file to take of these: one with the best quantisation, and of several the one with the shortest path. Else
/// the only one. Or why there is none.
fn pick_gguf_file(files: &[String]) -> Result<String, String> {
    let is_gguf = |file: &&String| file.to_ascii_lowercase().ends_with(".gguf");
    let (parts, whole): (Vec<&String>, Vec<&String>) =
        files.iter().filter(is_gguf).partition(|file| is_split_part(file));
    let with = |quant: &str| {
        whole.iter().filter(|file| has_quant_token(file, quant)).min_by_key(|file| (file.len(), file.as_str()))
    };
    if let Some(best) = PREFERRED_QUANTS.iter().find_map(|quant| with(quant)) {
        return Ok(best.to_string());
    }
    match &whole[..] {
        [only] => Ok(only.to_string()),
        [] if parts.is_empty() => Err("it has no GGUF files".into()),
        [] => Err("its GGUF files are split, and rbee loads only whole ones".into()),
        several => {
            let names: Vec<&str> = several.iter().take(10).map(|file| file.as_str()).collect();
            Err(format!("name one, as org/repo:file.gguf. It has {}", names.join(", ")))
        }
    }
}

/// Whether `file` has `quant` as a word: Q4_0_4_4 is not Q4_0.
fn has_quant_token(file: &str, quant: &str) -> bool {
    let (file, quant) = (file.to_ascii_lowercase(), quant.to_ascii_lowercase());
    file.match_indices(&quant).any(|(start, _)| {
        let (before, after) = (&file[..start], &file[start + quant.len()..]);
        (before.is_empty() || before.ends_with(['-', '_', '.', '/'])) && after.starts_with(['.', '-'])
    })
}

/// Whether this is a part of a split model, as `model-Q4_K_M-00001-of-00002.gguf`
pub(crate) fn is_split_part(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    let mut words = lower.trim_end_matches(".gguf").rsplit('-');
    let is_number = |word: Option<&str>| {
        word.is_some_and(|word| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit()))
    };
    is_number(words.next()) && words.next() == Some("of") && is_number(words.next())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(files: &[&str]) -> Result<String, String> {
        pick_gguf_file(&files.iter().map(|file| file.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_repository_means_its_file_with_the_best_quantisation() {
        for (files, best) in [
            (&["README.md", "q-fp16.gguf", "q-q4_0.gguf", "q-q4_k_m.gguf", "q-q8_0.gguf"][..], "q-q4_k_m.gguf"),
            (&["l.Q8_0.gguf", "l.Q5_K_M.gguf", "l.Q4_0.gguf"], "l.Q5_K_M.gguf"),
            (&["model-Q4_0_4_4.gguf", "model-Q8_0.gguf"], "model-Q8_0.gguf"),
            (&["b-Q4_K_M-00001-of-00002.gguf", "b-Q4_K_M-00002-of-00002.gguf", "b-Q8_0.gguf"], "b-Q8_0.gguf"),
            (&["Q4_K_M/model-Q4_K_M.gguf", "model-Q4_K_M.gguf"], "model-Q4_K_M.gguf"),
            (&["README.md", "model-IQ3_XS.gguf"], "model-IQ3_XS.gguf"),
        ] {
            assert_eq!(pick(files).as_deref(), Ok(best));
        }
        for (files, reason) in [
            (
                &["a-IQ3_XS.gguf", "a-IQ2_M.gguf"][..],
                "name one, as org/repo:file.gguf. It has a-IQ3_XS.gguf, a-IQ2_M.gguf",
            ),
            (&["config.json", "model.safetensors"], "it has no GGUF files"),
            (&["b-Q4_K_M-00001-of-00002.gguf"], "its GGUF files are split, and rbee loads only whole ones"),
        ] {
            assert_eq!(pick(files), Err(reason.into()));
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
