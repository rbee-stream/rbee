//! Downloads from a file server on this machine that answers as Hugging Face: the file itself is at another address

use super::*;
use crate::gguf::tests::{header, header_with};
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method};
use axum::response::{IntoResponse, Response as Answer};
use rbee_contract::{JobEvent, SUPPORTED_PRETOKENIZERS};
use rbee_jobs::{ClientError, JobClient};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

/// Put a model with this text as its file into the folder of the models.
pub(crate) fn add_model(models: &Path, id: &str, text: &str) {
    let folder = models.join(name_of(id));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(FILE), text).unwrap();
    write_json(&folder.join(METADATA), &Metadata { id: id.into() }).unwrap();
}

/// How the storage sends a file
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Whole,
    /// Half of what was asked for, and then nothing more until the client goes
    Half,
    /// Half of what was asked for, and then the connection ends
    Cut,
    /// Always from the start, and half of it
    CutWithoutRanges,
    WithoutRanges,
}

#[derive(Clone)]
struct Served {
    bytes: Bytes,
    etag: String,
    /// What the endpoint says
    size: u64,
}

impl Served {
    fn new(bytes: Vec<u8>) -> Self {
        Self { etag: format!("{:x}", Sha256::digest(&bytes)), size: bytes.len() as u64, bytes: bytes.into() }
    }
}

const LLAMA: [(&str, &str); 2] = [("general.architecture", "llama"), ("tokenizer.ggml.model", "llama")];

/// A model with a header that the hive knows
fn model(size: usize) -> Vec<u8> {
    let mut bytes = header(&LLAMA);
    bytes.extend((bytes.len()..size).map(|at| (at % 251) as u8));
    bytes
}

#[derive(Debug, Clone, PartialEq)]
struct Asked {
    /// "HEAD /a/b/x.gguf"
    what: String,
    from: Option<u64>,
    token: Option<String>,
}

struct Site {
    files: HashMap<String, Served>,
    /// The next answers of the storage; after them it sends the whole
    ways: Vec<Way>,
    asked: Vec<Asked>,
    /// All answers of the endpoint have this status
    status: Option<StatusCode>,
    /// The endpoint does not answer
    silent: bool,
    /// The endpoint sends the file itself, and tells no SHA-256
    plain: bool,
    /// The only token that is good
    token: Option<&'static str>,
    storage: SocketAddr,
}

#[derive(Clone)]
struct Server {
    site: Arc<Mutex<Site>>,
    sent: Arc<std::sync::atomic::AtomicUsize>,
    /// How many bodies are being sent
    sending: watch::Sender<usize>,
}

struct Sending(watch::Sender<usize>);

impl Drop for Sending {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count -= 1);
    }
}

impl Server {
    fn note(&self, name: &str, request: &Request) -> Asked {
        let text = |name: &str| Some(request.headers().get(name)?.to_str().unwrap().to_string());
        let from = text("range").map(|range| range["bytes=".len()..].trim_end_matches('-').parse().unwrap());
        let asked = Asked { what: format!("{} {name}", request.method()), from, token: text("authorization") };
        self.site.lock().unwrap().asked.push(asked.clone());
        asked
    }

    fn body(&self, file: &Served, asked: &Asked, way: Way) -> Answer {
        let from =
            asked.from.filter(|_| !matches!(way, Way::WithoutRanges | Way::CutWithoutRanges)).unwrap_or(0) as usize;
        let mut bytes = file.bytes.slice(from..);
        let mut answer = HeaderMap::new();
        answer.insert("content-length", bytes.len().into());
        if from > 0 {
            let range = format!("bytes {from}-{}/{}", file.bytes.len() - 1, file.bytes.len());
            answer.insert("content-range", range.parse().unwrap());
        }
        let status = if from > 0 { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
        if !matches!(way, Way::Whole | Way::WithoutRanges) {
            bytes.truncate(bytes.len() / 2);
        }
        self.sending.send_modify(|count| *count += 1);
        let (server, sending) = (self.clone(), Sending(self.sending.clone()));
        let body = async_stream::stream! {
            let _sending = sending;
            while !bytes.is_empty() {
                let part = bytes.split_to(bytes.len().min(16 << 10));
                server.sent.fetch_add(part.len(), std::sync::atomic::Ordering::Relaxed);
                yield Ok(part);
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            match way {
                Way::Half => std::future::pending::<()>().await,
                Way::Cut | Way::CutWithoutRanges => yield Err(std::io::Error::other("cut")),
                Way::Whole | Way::WithoutRanges => {}
            }
        };
        (status, answer, Body::from_stream(body)).into_response()
    }
}

async fn endpoint(State(server): State<Server>, request: Request) -> Answer {
    let name = request.uri().path().to_string();
    let asked = server.note(&name, &request);
    if server.site.lock().unwrap().silent {
        std::future::pending::<()>().await;
    }
    let site = server.site.lock().unwrap();
    if let Some(status) = site.status {
        return status.into_response();
    }
    if site.token.is_some_and(|token| asked.token.as_ref().is_some_and(|asked| *asked != format!("Bearer {token}"))) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if let Some(repo) = name.strip_prefix("/api/models/") {
        let files = site.files.keys().filter_map(|name| name.strip_prefix(&format!("/{repo}/resolve/main/")));
        let files: Vec<Value> = files.map(|file| json!({"rfilename": file})).collect();
        return axum::Json(json!({"siblings": files})).into_response();
    }
    // A repository that got another name
    if let Some(rest) = name.strip_prefix("/old/") {
        return (StatusCode::TEMPORARY_REDIRECT, [("location", format!("/a/{rest}"))]).into_response();
    }
    let Some(file) = site.files.get(&name) else { return StatusCode::NOT_FOUND.into_response() };
    if site.plain {
        let mut answer = server.body(file, &asked, Way::Whole);
        answer.headers_mut().insert("etag", "W/\"abc\"".parse().unwrap());
        return answer;
    }
    let headers = [
        ("location", format!("http://{}{name}?signature=1", site.storage)),
        ("x-linked-etag", format!("\"{}\"", file.etag)),
        ("x-linked-size", file.size.to_string()),
        ("etag", "\"another\"".to_string()),
    ];
    (StatusCode::FOUND, headers).into_response()
}

async fn storage(State(server): State<Server>, request: Request) -> Answer {
    // It is signed for GET.
    assert_eq!(request.method(), Method::GET);
    let name = request.uri().path().to_string();
    let asked = server.note(&format!("storage{name}"), &request);
    let (file, way) = {
        let mut site = server.site.lock().unwrap();
        let way = if site.ways.is_empty() { Way::Whole } else { site.ways.remove(0) };
        (site.files[&name].clone(), way)
    };
    server.body(&file, &asked, way)
}

async fn listen<H, T>(server: &Server, handler: H) -> SocketAddr
where
    H: axum::handler::Handler<T, Server>,
    T: 'static,
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let routes = axum::Router::new().fallback(handler).with_state(server.clone());
    tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    address
}

struct Test {
    folder: tempfile::TempDir,
    server: Server,
    hive: crate::job_router::HiveState,
    models: Models,
    client: JobClient,
}

const X: &str = "a/b:x.gguf";

impl Test {
    /// A site with these files, each named as "a/b:x.gguf"
    async fn new(files: &[(&str, &[u8])]) -> Self {
        Self::with_token(files, None).await
    }

    async fn with_token(files: &[(&str, &[u8])], token: Option<&str>) -> Self {
        let site = Site {
            files: HashMap::new(),
            ways: Vec::new(),
            asked: Vec::new(),
            status: None,
            silent: false,
            plain: false,
            token: None,
            storage: "127.0.0.1:1".parse().unwrap(),
        };
        let server = Server { site: Arc::new(Mutex::new(site)), sent: Arc::default(), sending: watch::Sender::new(0) };
        server.site.lock().unwrap().storage = listen(&server, storage).await;
        let url = format!("http://{}", listen(&server, endpoint).await);

        let folder = tempfile::tempdir().unwrap();
        let mut hive = crate::job_router::HiveState::in_folder(folder.path());
        let hub = HuggingFace::new(url.parse().unwrap(), token.map(str::to_string)).unwrap();
        hive.models = Models::new(folder.path().join("models"), hub).unwrap();
        hive.models.pause = Duration::from_millis(10);
        let (jobs, state) = (Jobs::default(), hive.clone());
        let routes =
            rbee_jobs::routes(jobs.clone(), move |operation| crate::job_router::accept(&jobs, &state, operation));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = JobClient {
            http: JobClient::http(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            token: None,
            name: "hive".into(),
            update: "update".into(),
        };
        let router = routes.layer(rbee_jobs::protocol_layer());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let test = Self { folder, server, models: hive.models.clone(), hive, client };
        files.iter().for_each(|(id, bytes)| test.serve(id, Served::new(bytes.to_vec())));
        test
    }

    fn site(&self) -> MutexGuard<'_, Site> {
        self.server.site.lock().unwrap()
    }

    fn serve(&self, id: &str, file: Served) {
        let (repo, name) = id.split_once(':').unwrap();
        self.site().files.insert(format!("/{repo}/resolve/main/{name}"), file);
    }

    fn sent(&self) -> usize {
        self.server.sent.swap(0, std::sync::atomic::Ordering::Relaxed)
    }

    /// The questions since the last look, without tokens
    fn asked(&self) -> Vec<(String, Option<u64>)> {
        std::mem::take(&mut self.site().asked).into_iter().map(|asked| (asked.what, asked.from)).collect()
    }

    /// From which byte on the storage was asked, each time
    fn ranges(&self) -> Vec<Option<u64>> {
        self.asked().into_iter().filter(|(what, _)| what.contains("storage")).map(|(_, from)| from).collect()
    }

    async fn run<T: DeserializeOwned>(&self, operation: Value) -> Result<T, ClientError> {
        let job = self.client.start(&operation).await?;
        timeout(LIMIT, job.finish(|_| ())).await.expect("it does not end")
    }

    async fn download(&self, id: &str) -> Result<ModelInfo, ClientError> {
        self.run(json!({"operation": "model_download", "model": id})).await
    }

    async fn delete(&self, id: &str) -> Result<(), ClientError> {
        self.run(json!({"operation": "model_delete", "id": id})).await
    }

    async fn list(&self) -> Vec<ModelInfo> {
        self.run::<ModelList>(json!({"operation": "model_list"})).await.unwrap().models
    }

    /// Ids of the complete models
    async fn ready(&self) -> Vec<String> {
        let models = self.list().await.into_iter();
        models.filter(|model| model.state == ModelState::Ready).map(|model| model.id).collect()
    }

    /// All files in the folder of the models
    fn files(&self) -> Vec<String> {
        let folders = std::fs::read_dir(&self.models.dir).unwrap().map(|entry| entry.unwrap().path());
        let files = folders.flat_map(|folder| std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()));
        let mut files: Vec<String> =
            files.map(|file| file.strip_prefix(&self.models.dir).unwrap().display().to_string()).collect();
        files.sort();
        files
    }

    fn part(&self) -> u64 {
        std::fs::metadata(self.models.dir.join("a-b-x.gguf").join(PART)).map_or(0, |part| part.len())
    }

    /// Start a download that stands still at half of the file, and give the id of its job.
    async fn half(&self, id: &str) -> String {
        self.site().ways = vec![Way::Half];
        let body = json!({"operation": "model_download", "model": id});
        let job = self.accepted(&body).await;
        let half = async {
            while !self.list().await.iter().any(|model| model.percent.is_some_and(|percent| percent >= 49.0)) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(LIMIT, half).await.expect("it does not get to the half");
        job
    }

    /// The answer to a POST
    async fn accepted(&self, body: &Value) -> String {
        let url = format!("{}/v1/jobs", self.client.base_url);
        let answer: Value = self.client.http.post(url).json(body).send().await.unwrap().json().await.unwrap();
        answer["job_id"].as_str().unwrap_or_else(|| panic!("{answer}")).to_string()
    }

    async fn cancel(&self, job: &str) -> Value {
        let url = format!("{}/v1/jobs/{job}", self.client.base_url);
        self.client.http.delete(url).send().await.unwrap().json().await.unwrap()
    }

    /// All events of a job
    async fn events(&self, job: &str) -> Vec<JobEvent> {
        let url = format!("{}/v1/jobs/{job}/stream", self.client.base_url);
        let text = async { self.client.http.get(url).send().await.unwrap().text().await.unwrap() };
        let text = timeout(LIMIT, text).await.expect("it does not end");
        text.lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .map(|data| serde_json::from_str(data).unwrap())
            .collect()
    }

    /// The storage sends nothing any more.
    async fn until_closed(&self) {
        let mut sending = self.server.sending.subscribe();
        timeout(LIMIT, sending.wait_for(|count| *count == 0)).await.expect("it still sends").unwrap();
    }
}

fn error(outcome: Result<impl std::fmt::Debug, ClientError>) -> JobError {
    match outcome {
        Err(ClientError::Failed(error)) => error,
        Err(ClientError::Refused { status: 400, message, .. }) => JobError::new(ErrorCode::InvalidRequest, message),
        Err(ClientError::Refused { status: 409, message, .. }) => JobError::new(ErrorCode::Conflict, message),
        other => panic!("{other:?}"),
    }
}

const DONE: [&str; 2] = ["a-b-x.gguf/metadata.json", "a-b-x.gguf/model.gguf"];

#[tokio::test]
async fn a_model_is_one_file_that_is_downloaded_once() {
    let bytes = model(100_000);
    let test = Test::new(&[("a/b:x.gguf", &bytes), ("a/c:sub/y.gguf", &bytes)]).await;
    let expected = ModelInfo {
        id: X.into(),
        name: "b".into(),
        size: 100_000,
        state: ModelState::Ready,
        percent: None,
        job_id: None,
        used_by: vec![],
    };
    assert_eq!(test.download("a/b").await.unwrap(), expected);
    assert_eq!(test.files(), DONE);
    assert_eq!(std::fs::read(test.models.dir.join(DONE[1])).unwrap(), bytes);
    let file = "/a/b/resolve/main/x.gguf";
    let asked =
        ["GET /api/models/a/b".into(), format!("HEAD {file}"), format!("GET {file}"), format!("GET storage{file}")];
    assert_eq!(test.asked(), asked.map(|what| (what, None)));

    // The same file by its name needs no question, and by its repository only the one for the choice.
    assert_eq!(test.download(X).await.unwrap(), expected);
    assert_eq!(test.asked(), []);
    assert_eq!(test.download("hf:a/b").await.unwrap(), expected);
    assert_eq!(test.asked(), [("GET /api/models/a/b".into(), None)]);
    assert_eq!(test.list().await, [expected]);

    assert_eq!(test.download("a/c").await.unwrap().id, "a/c:sub/y.gguf");
    test.delete("a/c").await.unwrap();
    assert_eq!(test.files(), DONE);
    assert_eq!(error(test.delete("a/c").await).code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_cancel_closes_the_connection_and_the_next_download_goes_on_after_the_part() {
    let bytes = model(1_000_000);
    let test = Test::new(&[(X, &bytes)]).await;
    let job = test.half("a/b").await;
    let [running] = &test.list().await[..] else { panic!() };
    assert_eq!((running.id.as_str(), running.size, running.state), (X, 1_000_000, ModelState::Downloading));
    assert_eq!((running.percent, running.job_id.as_ref()), (Some(50.0), Some(&job)));
    assert_eq!(test.cancel(&job).await, json!({"type": "cancelled"}));
    test.until_closed().await;
    // The list tells what is left, for who wants to go on or to delete it.
    let [left] = &test.list().await[..] else { panic!() };
    assert_eq!((left.id.as_str(), left.size, left.state), (X, 1_000_000, ModelState::Partial));
    assert_eq!((left.percent, &left.job_id), (Some(50.0), &None));
    assert_eq!((test.part(), test.sent()), (500_000, 500_000));
    // It is no model yet.
    assert!(test.models.find("a/b").is_err());

    test.asked();
    assert_eq!(test.download(X).await.unwrap().size, 1_000_000);
    assert_eq!((test.ranges(), test.sent()), (vec![Some(500_000)], 500_000));
    assert_eq!(std::fs::read(test.models.dir.join(DONE[1])).unwrap(), bytes);
    assert_eq!(test.files(), DONE);
}

#[tokio::test]
async fn a_cancel_before_the_part_is_read_keeps_it() {
    let test = Test::new(&[(X, &model(1_000_000))]).await;
    let job = test.half(X).await;
    test.cancel(&job).await;
    let jobs = Jobs::default();
    let job = test.models.download(&jobs, X, |_: &str| vec![]).unwrap();
    // The size is known just before the part is opened.
    let mut downloads = test.models.downloads.subscribe();
    timeout(LIMIT, downloads.wait_for(|all| all[0].size > 0)).await.unwrap().unwrap();
    jobs.cancel(&job).await;
    assert_eq!((test.part(), test.ranges()), (500_000, vec![None]));
}

#[tokio::test]
async fn a_part_of_another_content_is_not_used() {
    let test = Test::new(&[(X, &model(1_000_000))]).await;
    let job = test.half(X).await;
    test.cancel(&job).await;
    let mut other = model(900_000);
    other[899_999] ^= 1;
    test.serve(X, Served::new(other.clone()));
    test.asked();
    test.download(X).await.unwrap();
    assert_eq!(test.ranges(), [None]);
    assert_eq!(std::fs::read(test.models.dir.join(DONE[1])).unwrap(), other);

    // A server that can not send a range sends all of it.
    test.delete(X).await.unwrap();
    let job = test.half(X).await;
    test.cancel(&job).await;
    test.site().ways = vec![Way::WithoutRanges];
    test.download(X).await.unwrap();
    assert_eq!(std::fs::read(test.models.dir.join(DONE[1])).unwrap(), other);
}

#[tokio::test]
async fn a_lost_connection_is_tried_again_while_that_helps() {
    let bytes = model(1 << 20);
    let test = Test::new(&[(X, &bytes)]).await;
    // More often than a download that gets no further may fail
    test.site().ways = vec![Way::Cut; 6];
    test.download(X).await.unwrap();
    let ranges = test.ranges();
    assert_eq!((ranges.len(), ranges[..2].to_vec()), (7, vec![None, Some(1 << 19)]));
    assert_eq!(std::fs::read(test.models.dir.join(DONE[1])).unwrap(), bytes);

    test.delete(X).await.unwrap();
    test.site().ways = vec![Way::CutWithoutRanges; 10];
    assert_eq!(error(test.download(X).await).code, ErrorCode::Unavailable);
    assert_eq!(test.ranges().len(), 1 + RETRIES as usize);
    // What is there is of use later.
    assert_eq!(test.part(), 1 << 19);
    test.delete("a/b").await.unwrap();
    assert_eq!(test.files(), [""; 0]);

    test.site().status = Some(StatusCode::SERVICE_UNAVAILABLE);
    test.asked();
    assert_eq!(
        error(test.download("a/b").await),
        JobError::new(ErrorCode::Unavailable, "127.0.0.1 answered 503 Service Unavailable")
    );
    assert_eq!(test.asked().len(), 1 + RETRIES as usize);
}

#[tokio::test]
async fn a_server_that_falls_silent_is_asked_for_the_rest() {
    let test = Test::new(&[(X, &model(1_000_000))]).await;
    let job = test.half(X).await;
    test.asked();
    tokio::time::pause();
    while test.site().asked.is_empty() {
        sleep(Duration::from_secs(1)).await;
    }
    tokio::time::resume();
    assert_eq!(test.events(&job).await.last(), Some(&JobEvent::Done));
    assert_eq!(test.ranges(), [Some(500_000)]);
}

#[tokio::test]
async fn a_file_that_no_worker_can_load_is_refused_early() {
    let long = |start: Vec<u8>| [start, vec![0; 20_000_000]].concat();
    let mixtral = header(&[("general.architecture", "mixtral")]);
    let unknown_pre =
        header(&[LLAMA[0], ("tokenizer.ggml.model", "gpt2"), ("tokenizer.ggml.pre", "deepseek-llm")]);
    let known = format!("its pre-tokenizer is 'deepseek-llm', and rbee knows {}", SUPPORTED_PRETOKENIZERS.join(", "));
    let unknown_type = "its tensor 't' is of type 23, and rbee knows only F32, F16, Q4_0, Q4_1, Q5_0, Q5_1, Q8_0, Q8_1, \
        Q2_K, Q3_K, Q4_K, Q5_K, Q6_K, Q8_K, BF16";
    for (bytes, reason) in [
        (long(mixtral), "its architecture is 'mixtral', and rbee knows llama, qwen2, phi3, gemma3"),
        (long(unknown_pre), known.as_str()),
        (long(header_with(&LLAMA, &[0, 23])), unknown_type),
        (long(b"PK\x03\x04".to_vec()), "it is not a GGUF file"),
        (header(&LLAMA)[..30].to_vec(), "it ends in the middle of its header"),
        (vec![], "it ends in the middle of its header"),
    ] {
        let test = Test::new(&[(X, &bytes)]).await;
        let expected = JobError::new(ErrorCode::InvalidRequest, format!("No worker can load x.gguf: {reason}"));
        assert_eq!(error(test.download(X).await), expected);
        test.until_closed().await;
        assert!(test.sent() < 5_000_000, "{reason}");
        assert_eq!((test.files(), test.list().await), (vec![], vec![]), "{reason}");
    }
}

#[tokio::test]
async fn a_split_file_is_refused_without_a_question() {
    let test = Test::new(&[("a/b:x-00001-of-00002.gguf", &model(1000)), ("a/b:x-00002-of-00002.gguf", &[])]).await;
    let refused = error(test.download("a/b:x-00001-of-00002.gguf").await);
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert!(refused.message.contains("one part of a split model"), "{refused}");
    assert_eq!(test.asked(), []);
    let refused = error(test.download("a/b").await);
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert!(refused.message.contains("its GGUF files are split"), "{refused}");
}

#[tokio::test]
async fn a_file_that_is_not_the_one_that_was_told_of_is_refused() {
    let good = Served::new(model(100_000));
    let sum = "0".repeat(64);
    for (file, reason) in [
        (Served { etag: sum.clone(), ..good.clone() }, format!("and should be {sum}")),
        (Served { size: 99_999, ..good.clone() }, "x.gguf has 100000 bytes and should have 99999".into()),
        (Served { size: 100_001, ..good.clone() }, "x.gguf has 100000 bytes and should have 100001".into()),
    ] {
        let test = Test::new(&[]).await;
        test.serve(X, file);
        let refused = error(test.download(X).await);
        assert!(refused.code == ErrorCode::Internal && refused.message.contains(&reason), "{refused}");
        assert_eq!((test.files(), test.ranges().len()), (vec![], 1), "{reason}");
    }

    // More than this machine can hold
    let test = Test::new(&[]).await;
    test.serve(X, Served { size: 1 << 60, ..good });
    let refused = error(test.download(X).await);
    assert!(refused.code == ErrorCode::Conflict && refused.message.contains("GB free"), "{refused}");
    assert_eq!((test.files(), test.ranges()), (vec![], vec![]));
}

#[test]
fn a_model_needs_no_more_than_the_free_space() {
    assert_eq!(check_space(Path::new("/m"), 10, 5, 15), Ok(()));
    let message = "The model needs 4.5 GB more and /m has only 1.0 GB free";
    assert_eq!(
        check_space(Path::new("/m"), 4_500_000_000, 0, 1_000_000_000),
        Err(JobError::new(ErrorCode::Conflict, message))
    );
    let message = "The model needs 10.0 GB more and /m has only 5.0 GB free beside what other downloads still need";
    assert_eq!(
        check_space(Path::new("/m"), 10_000_000_000, 10_000_000_000, 15_000_000_000),
        Err(JobError::new(ErrorCode::Conflict, message))
    );
}

#[tokio::test]
async fn a_download_leaves_the_space_that_others_still_need() {
    let test = Test::new(&[(X, &model(1_000_000)), ("a/b:y.gguf", &model(1000))]).await;
    let job = test.half(X).await;
    let set = |left| test.models.downloads.send_modify(|all| all[0].left = left);
    assert_eq!(test.models.downloads.borrow()[0].left, 500_000);
    // As if the first one were larger than the disk
    set(1 << 60);
    let refused = error(test.download("a/b:y.gguf").await);
    assert!(refused.code == ErrorCode::Conflict && refused.message.contains("other downloads still need"), "{refused}");
    set(500_000);
    test.download("a/b:y.gguf").await.unwrap();
    test.cancel(&job).await;
}

#[tokio::test]
async fn a_server_that_tells_no_sum_is_believed_on_the_size() {
    let test = Test::new(&[(X, &model(100_000))]).await;
    test.site().plain = true;
    assert_eq!(test.download(X).await.unwrap().size, 100_000);
}

#[tokio::test]
async fn a_refusal_tells_of_gated_models_and_a_missing_one_is_not_found() {
    let test = Test::with_token(&[(X, &model(1000))], Some("made-up")).await;
    for status in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN] {
        test.site().status = Some(status);
        for id in ["a/b", X] {
            let refused = error(test.download(id).await);
            assert_eq!(refused.code, ErrorCode::Conflict);
            assert!(refused.message.contains("gated") && refused.message.contains("HF_TOKEN"), "{refused}");
            assert!(!refused.message.contains("made-up"));
        }
    }
    test.site().status = None;
    let missing = error(test.download("a/b:z.gguf").await);
    assert_eq!(missing.code, ErrorCode::NotFound);
    assert!(missing.message.ends_with("has no file 'z.gguf' of 'a/b'"), "{missing}");
}

#[tokio::test]
async fn the_token_goes_only_to_the_endpoint() {
    let test = Test::with_token(&[(X, &model(1000))], Some("good")).await;
    test.site().token = Some("good");
    // By its old name, so with a redirect on the endpoint too
    assert_eq!(test.download("old/b:x.gguf").await.unwrap().id, "old/b:x.gguf");
    let asked = std::mem::take(&mut test.site().asked);
    assert_eq!(asked.len(), 5);
    for Asked { what, token, .. } in asked {
        let expected = (!what.contains("storage")).then_some("Bearer good");
        assert_eq!(token.as_deref(), expected, "{what}");
    }

    // One that has expired does not keep anybody from a public model.
    let test = Test::with_token(&[(X, &model(1000))], Some("old")).await;
    test.site().token = Some("good");
    test.download("a/b").await.unwrap();
}

#[tokio::test]
async fn a_second_request_follows_the_same_download() {
    let test = Test::new(&[(X, &model(1_000_000))]).await;
    let job = test.half("a/b").await;
    let request = |model: &str| json!({"operation": "model_download", "model": model});
    for id in ["a/b", "hf:a/b", X] {
        assert_eq!(test.accepted(&request(id)).await, job);
    }
    // Another file of the repository is another download.
    assert_ne!(test.accepted(&request("a/b:z.gguf")).await, job);

    // A request by the repository that turns out to mean a file that is on its way
    test.cancel(&job).await;
    let job = test.half(X).await;
    let late = error(test.download("a/b").await);
    assert_eq!(late.code, ErrorCode::Conflict);
    assert!(late.message.contains(X) && late.message.contains(&job), "{late}");

    let (first, second) = tokio::join!(test.events(&job), async {
        sleep(Duration::from_millis(50)).await;
        let second = test.accepted(&request(X)).await;
        let events = test.events(&second);
        let (events, _) = tokio::join!(events, async {
            sleep(Duration::from_millis(50)).await;
            test.cancel(&job).await
        });
        events
    });
    assert_eq!(first, second);
    assert_eq!(first.last(), Some(&JobEvent::Cancelled));
    assert!(matches!(&first[0], JobEvent::Progress { .. }), "{first:?}");
}

#[tokio::test]
async fn a_delete_ends_a_download_and_leaves_no_part() {
    let test = Test::new(&[(X, &model(1_000_000))]).await;
    for id in [X, "a/b"] {
        let job = test.half("a/b").await;
        assert!(test.part() > 0);
        test.delete(id).await.unwrap();
        assert_eq!(test.events(&job).await.last(), Some(&JobEvent::Cancelled));
        test.until_closed().await;
        assert_eq!((test.files(), test.list().await), (vec![], vec![]));
        assert!(test.models.downloads.borrow().is_empty());
    }
    // Also the part of one that was cancelled before
    let job = test.half(X).await;
    test.cancel(&job).await;
    test.delete("a/b").await.unwrap();
    assert_eq!(test.files(), [""; 0]);
    test.download(X).await.unwrap();
}

/// Start a download by the repository that gets no answer to the question for its files.
async fn without_file(test: &Test) -> String {
    test.site().silent = true;
    test.asked();
    let job = test.accepted(&json!({"operation": "model_download", "model": "a/b"})).await;
    let asked = async {
        while test.site().asked.is_empty() {
            sleep(Duration::from_millis(1)).await;
        }
    };
    timeout(LIMIT, asked).await.unwrap();
    test.site().silent = false;
    job
}

#[tokio::test]
async fn a_delete_during_the_choice_of_a_file_takes_what_was_here() {
    let test = Test::new(&[(X, &model(1_000_000))]).await;
    // Nothing, a model, and a part of one
    for before in 0..3 {
        match before {
            0 => {}
            1 => drop(test.download(X).await.unwrap()),
            _ => {
                let job = test.half(X).await;
                test.cancel(&job).await;
            }
        }
        assert_eq!(test.files().is_empty(), before == 0);
        let job = without_file(&test).await;
        test.delete("a/b").await.unwrap();
        assert_eq!(test.events(&job).await.last(), Some(&JobEvent::Cancelled));
        assert_eq!((test.files(), test.list().await), (vec![], vec![]), "{before}");
    }

    // Two models: it does not choose one.
    test.serve("a/b:y.gguf", Served::new(model(1000)));
    test.download(X).await.unwrap();
    test.download("a/b:y.gguf").await.unwrap();
    without_file(&test).await;
    assert_eq!(error(test.delete("a/b").await).code, ErrorCode::Conflict);
    assert_eq!(test.ready().await, [X, "a/b:y.gguf"]);
}

#[tokio::test]
async fn a_part_that_is_left_does_not_hide_a_model() {
    let test = Test::new(&[(X, &model(1000)), ("a/b:y.gguf", &model(1_000_000))]).await;
    let job = test.half("a/b:y.gguf").await;
    test.cancel(&job).await;
    test.download(X).await.unwrap();
    assert_eq!(test.models.find("a/b").unwrap().id, X);
    test.delete("a/b").await.unwrap();
    assert_eq!(test.files(), ["a-b-y.gguf/model.gguf.part", "a-b-y.gguf/model.gguf.part.json"]);
    test.delete("a/b:y.gguf").await.unwrap();
    assert_eq!(test.files(), [""; 0]);
}

#[tokio::test]
async fn while_a_model_is_deleted_nobody_downloads_it() {
    let test = Test::new(&[(X, &model(1000))]).await;
    // Work that has not ended yet
    let jobs = Jobs::default();
    let job_id = jobs.start(Policy::ToEnd, |job| async move {
        job.cancel.cancelled().await;
        anyhow::Ok(())
    });
    let job_id = job_id.unwrap();
    let id = ModelId::parse(X).unwrap();
    let running = Running { models: test.models.clone(), job_id: job_id.clone() };
    let (deleting, ended) = (false, false);
    let download =
        Download { query: id.clone(), id: Some(id), size: 0, percent: None, left: 0, job_id, deleting, ended };
    test.models.downloads.send_modify(|downloads| downloads.push(download));
    let (models, all) = (test.models.clone(), jobs.clone());
    let deleting = tokio::spawn(async move { models.delete(&all, X, |_| vec![]).await });
    timeout(LIMIT, test.models.downloads.subscribe().wait_for(|all| all[0].deleting)).await.unwrap().unwrap();
    assert_eq!(error(test.download(X).await).code, ErrorCode::Conflict);
    assert_eq!(error(test.delete(X).await).code, ErrorCode::Conflict);
    drop(running);
    timeout(LIMIT, deleting).await.unwrap().unwrap().unwrap();
    test.download(X).await.unwrap();
}

#[tokio::test]
async fn nobody_follows_a_download_that_is_being_cancelled() {
    let test = Test::new(&[]).await;
    let jobs = Jobs::default();
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let job_id = jobs.start(Policy::ToEnd, |_| async move { anyhow::Ok(released.await?) }).unwrap();
    let id = ModelId::parse(X).unwrap();
    let (deleting, ended) = (false, false);
    let download =
        Download { query: id, id: None, size: 0, percent: None, left: 0, job_id: job_id.clone(), deleting, ended };
    test.models.downloads.send_modify(|downloads| downloads.push(download));
    let request = || test.models.download(&jobs, X, |_: &str| vec![]);
    assert_eq!(request(), Ok(job_id.clone()));

    let (all, id) = (jobs.clone(), job_id.clone());
    let cancelling = tokio::spawn(async move { all.cancel(&id).await });
    let cancelled = async {
        while !jobs.is_cancelled(&job_id) {
            sleep(Duration::from_millis(1)).await;
        }
    };
    timeout(LIMIT, cancelled).await.unwrap();
    assert_eq!(request().unwrap_err().code, ErrorCode::Conflict);
    release.send(()).unwrap();
    cancelling.await.unwrap();
}

#[tokio::test]
async fn a_model_that_a_worker_uses_is_not_deleted() {
    let test = Test::new(&[(X, &model(1000))]).await;
    test.download(X).await.unwrap();
    let users = |id: &str| if id == X { vec!["cpu0-1a2b".to_string()] } else { vec![] };
    let error = test.models.delete(&Jobs::default(), "a/b", users).await.unwrap_err().downcast::<JobError>().unwrap();
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(error.message.contains("'cpu0-1a2b'"), "{error}");
    assert_eq!(test.files(), DONE);
    assert_eq!(test.models.list(users).models[0].used_by, ["cpu0-1a2b"]);
    assert!(test.hive.workers.users_of(X).is_empty());
}

#[tokio::test]
async fn only_what_the_files_say_makes_a_model() {
    let test = Test::new(&[("a/b-c:x.gguf", &model(1000)), ("a-b/c:x.gguf", &model(2000))]).await;
    // The same plain name for the folder of both
    let (first, second) = tokio::join!(test.download("a/b-c"), test.download("a-b/c"));
    assert_eq!((first.unwrap().size, second.unwrap().size), (1000, 2000));
    assert_eq!(test.ready().await, ["a-b/c:x.gguf", "a/b-c:x.gguf"]);
    assert_eq!(std::fs::metadata(test.models.find("a-b/c").unwrap().path).unwrap().len(), 2000);
    test.delete("a/b-c").await.unwrap();
    assert_eq!(test.ready().await, ["a-b/c:x.gguf"]);
    test.delete("a-b/c").await.unwrap();

    let folder = |name: &str, metadata: Option<&str>| {
        let folder = test.models.dir.join(name);
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join(FILE), "x").unwrap();
        if let Some(text) = metadata {
            std::fs::write(folder.join(METADATA), text).unwrap();
        }
    };
    folder("any-name", Some(r#"{"id": "a/b:x.gguf"}"#));
    folder("no-file", Some(r#"{"id": "a/b"}"#));
    folder("cut", Some(r#"{"id": "a/"#));
    folder("outside", Some(r#"{"id": "../x:y"}"#));
    folder("part", None);
    folder("a-c-x.gguf", None);
    assert_eq!(test.ready().await, [X]);
    // A folder that says nothing is left alone.
    test.serve("a/c:x.gguf", Served::new(model(1000)));
    test.download("a/c").await.unwrap();
    assert_eq!(std::fs::read(test.models.dir.join("a-c-x.gguf").join(FILE)).unwrap(), b"x");

    for id in ["../x", "a/b:../../x", "/etc/passwd"] {
        assert_eq!(error(test.download(id).await).code, ErrorCode::InvalidRequest);
        assert_eq!(error(test.delete(id).await).code, ErrorCode::NotFound);
    }
    test.serve("a/b:y.gguf", Served::new(model(1000)));
    test.download("a/b:y.gguf").await.unwrap();
    for refused in [error(test.delete("a/b").await), test.models.find("a/b").err().unwrap()] {
        assert_eq!(refused.code, ErrorCode::Conflict);
        assert!(refused.message.ends_with("a/b:x.gguf, a/b:y.gguf"), "{refused}");
    }
    assert!(test.folder.path().join("models").exists());
}

#[tokio::test]
async fn reading_the_models_writes_nothing() {
    let test = Test::new(&[(X, &model(1000))]).await;
    test.download(X).await.unwrap();
    let written = || std::fs::metadata(test.models.dir.join(DONE[0])).unwrap().modified().unwrap();
    let before = written();
    sleep(Duration::from_millis(20)).await;
    test.models.find("a/b").unwrap();
    test.list().await;
    assert_eq!((written(), test.files()), (before, DONE.map(String::from).to_vec()));
}

#[tokio::test]
async fn the_state_stream_tells_of_downloads_and_deletes() {
    // 200 pieces until its half
    let test = Test::new(&[(X, &model(400 * (16 << 10)))]).await;
    let mut next = crate::state::snapshots(test.hive.clone(), Default::default()).await;
    assert_eq!(next().await.unwrap().models, []);
    let job = test.half("a/b").await;
    let mut told = 0;
    loop {
        let models = next().await.unwrap().models;
        told += 1;
        if matches!(&models[..], [model] if model.id == X && model.percent >= Some(49.0)) {
            break;
        }
    }
    // One for each percent, and a few before the first
    assert!(told < 70, "{told}");
    test.cancel(&job).await;
    while !matches!(&next().await.unwrap().models[..], [model] if model.state == ModelState::Partial) {}
    test.download(X).await.unwrap();
    while !matches!(&next().await.unwrap().models[..], [model] if model.state == ModelState::Ready) {}

    // No download is about to end now.
    let mut next = crate::state::snapshots(test.hive.clone(), Default::default()).await;
    assert_eq!(next().await.unwrap().models.len(), 1);
    assert!(test.models.remove(X, |_: &str| vec![]).unwrap());
    assert_eq!(next().await.unwrap().models, []);
}

#[tokio::test]
async fn a_model_whose_metadata_was_not_saved_is_not_forgotten() {
    let test = Test::new(&[(X, &model(100_000))]).await;
    let job = test.half(X).await;
    test.cancel(&job).await;
    std::fs::create_dir(test.models.dir.join("a-b-x.gguf").join("metadata.json.tmp")).unwrap();
    assert!(error(test.download(X).await).message.contains("Could not write"));
    assert_eq!(test.ready().await, [""; 0]);
    // The hive still knows what is in the folder.
    test.delete(X).await.unwrap();
    assert_eq!(test.files(), [""; 0]);
    test.download(X).await.unwrap();
    assert_eq!(test.files(), DONE);
}

/// The hive can be killed between any two steps of the end of a download.
#[tokio::test]
async fn a_download_that_was_killed_at_its_end_does_not_start_again() {
    let test = Test::new(&[(X, &model(100_000))]).await;
    test.download(X).await.unwrap();
    test.asked();
    let folder = test.models.dir.join("a-b-x.gguf");
    let etag = Some(Served::new(model(100_000)).etag);
    write_json(&folder.join(PART_METADATA), &PartMetadata { id: X.into(), etag, size: 100_000 }).unwrap();
    // It has its name, and the metadata of the part is still there.
    assert_eq!(test.ready().await, [X]);

    std::fs::rename(folder.join(FILE), folder.join(PART)).unwrap();
    // With the metadata of the model, and before that
    for written in [true, false] {
        if !written {
            std::fs::rename(folder.join(FILE), folder.join(PART)).unwrap();
            std::fs::remove_file(folder.join(METADATA)).unwrap();
            let etag = Some(Served::new(model(100_000)).etag);
            write_json(&folder.join(PART_METADATA), &PartMetadata { id: X.into(), etag, size: 100_000 }).unwrap();
        }
        let [left] = &test.list().await[..] else { panic!() };
        assert_eq!((left.state, left.percent), (ModelState::Partial, Some(100.0)));
        assert!(test.models.find(X).is_err());
        assert_eq!(test.download(X).await.unwrap().size, 100_000);
        assert_eq!((test.ranges(), test.files()), (vec![], DONE.map(String::from).to_vec()));
    }
}

#[tokio::test]
async fn a_checked_file_is_kept_when_its_metadata_can_not_be_written() {
    let test = Test::new(&[(X, &model(100_000))]).await;
    let job = test.half(X).await;
    test.cancel(&job).await;
    // A folder in the place of the file
    let metadata = test.models.dir.join("a-b-x.gguf").join(METADATA);
    std::fs::create_dir_all(metadata.join("in the way")).unwrap();
    test.download(X).await.unwrap_err();
    std::fs::remove_dir_all(metadata).unwrap();
    test.asked();
    test.download(X).await.unwrap();
    assert_eq!((test.ranges(), test.files()), (vec![], DONE.map(String::from).to_vec()));
}
