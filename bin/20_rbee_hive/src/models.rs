//! The models on this machine: each is one file in a folder of its own, downloaded once

use crate::download;
use crate::gguf::Header;
use crate::huggingface::{HuggingFace, RemoteFile};
use anyhow::{ensure, Context, Result};
use nix::sys::statvfs::statvfs;
use rbee_contract::{is_split_part, resolve, ErrorCode, JobError, ModelId, ModelInfo, ModelList, ModelState, NoSingleModel};
use rbee_daemon::write_private;
use rbee_jobs::{JobCtx, Jobs, Policy};
use reqwest::header::CONTENT_RANGE;
use reqwest::{Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;
use tokio::time::sleep;

const FILE: &str = "model.gguf";
/// Written before the file gets its name, so a folder with this file and [`FILE`] has a model, and any other a part.
const METADATA: &str = "metadata.json";
const PART: &str = "model.gguf.part";
const PART_METADATA: &str = "model.gguf.part.json";

/// How often a download that gets no further is tried again
const RETRIES: u32 = 3;

/// metadata.json
#[derive(Serialize, Deserialize)]
struct Metadata {
    id: String,
}

/// model.gguf.part.json
#[derive(Serialize, Deserialize)]
struct PartMetadata {
    id: String,
    etag: Option<String>,
    /// Bytes of the whole file
    size: u64,
}

/// A model that is complete
pub(crate) struct Model {
    pub(crate) id: String,
    pub(crate) path: PathBuf,
    size: u64,
}

/// A folder of the store with a model, or with a part of one
struct Folder {
    id: String,
    path: PathBuf,
    /// Bytes of the model when it is complete
    size: u64,
    /// How much of the file is here, unless it is complete
    percent: Option<f32>,
}

impl Folder {
    fn model(self) -> Option<Model> {
        self.percent.is_none().then(|| Model { path: self.path.join(FILE), size: self.size, id: self.id })
    }
}

/// A download, from the request on
#[derive(Clone)]
pub(crate) struct Download {
    query: ModelId,
    /// Has a file, unlike the query sometimes
    id: Option<ModelId>,
    /// Bytes, 0 while that is not known
    size: u64,
    percent: Option<f32>,
    /// Bytes that it still has to write, once it was found that they fit on the disk
    left: u64,
    job_id: String,
    /// Somebody deletes the model, and takes this off the list when that is done
    deleting: bool,
    ended: bool,
}

impl Download {
    fn id(&self) -> &ModelId {
        self.id.as_ref().unwrap_or(&self.query)
    }

    fn is_for(&self, id: &ModelId) -> bool {
        self.query == *id || self.id() == id
    }
}

/// What a delete is about
enum Target {
    /// Id of its job
    Download(String),
    Folder(String),
}

/// Tells the workers that use the model with this id
pub(crate) trait Users: Fn(&str) -> Vec<String> {}
impl<F: Fn(&str) -> Vec<String>> Users for F {}

#[derive(Clone)]
pub(crate) struct Models {
    /// Has a folder for each model. The files in there tell which: the name of a folder is only a name.
    dir: PathBuf,
    hub: Arc<HuggingFace>,
    downloads: watch::Sender<Vec<Download>>,
    /// Lock it to give a folder to a model, or to take it away.
    folders: Arc<Mutex<()>>,
    /// Before a download is tried again
    pause: Duration,
}

impl Models {
    pub(crate) fn new(dir: PathBuf, hub: HuggingFace) -> Result<Self> {
        std::fs::create_dir_all(&dir).with_context(|| format!("Could not make {}", dir.display()))?;
        Ok(Self {
            dir,
            hub: Arc::new(hub),
            downloads: watch::Sender::default(),
            folders: Arc::default(),
            pause: Duration::from_secs(1),
        })
    }

    /// The complete model that `query` means
    pub(crate) fn find(&self, query: &str) -> Result<Model, JobError> {
        let _lock = self.lock();
        let mut models: Vec<Model> = self.folders().into_iter().filter_map(Folder::model).collect();
        let Some(id) = one_of(query, models.iter().map(|model| model.id.as_str()))? else {
            let message =
                format!("Model '{query}' is not downloaded on this machine. Download it first (model_download).");
            return Err(JobError::new(ErrorCode::NotFound, message));
        };
        let at = models.iter().position(|model| model.id == id).expect("it is one of them");
        Ok(models.swap_remove(at))
    }

    /// Tells of each change of what `list` gives. The percentage of a download counts in whole numbers.
    pub(crate) fn changes(&self) -> watch::Receiver<Vec<Download>> {
        self.downloads.subscribe()
    }

    pub(crate) fn list(&self, users: impl Users) -> ModelList {
        // Read first: a download that ends now is then found twice and not missed.
        let downloads = self.downloads.borrow().clone();
        let mut models: Vec<ModelInfo> = self.folders().into_iter().map(|folder| info(folder, &users)).collect();
        for download in downloads {
            let id = download.id().to_string();
            // The part of this download
            models.retain(|model| model.id != id || model.state == ModelState::Ready);
            if models.iter().all(|model| model.id != id) {
                models.push(ModelInfo {
                    name: name_of(&id),
                    size: download.size,
                    state: ModelState::Downloading,
                    percent: download.percent,
                    job_id: Some(download.job_id),
                    used_by: Vec::new(),
                    id,
                });
            }
        }
        models.sort_by(|a, b| a.id.cmp(&b.id));
        ModelList { models }
    }

    /// Start the job that downloads a model, or tell the one that does it already.
    pub(crate) fn download(
        &self,
        jobs: &Jobs,
        query: &str,
        users: impl Users + Send + Sync + 'static,
    ) -> Result<String, JobError> {
        let query = ModelId::parse(query).map_err(|error| invalid(error.to_string()))?;
        if let Some(file) = query.file.as_ref().filter(|file| is_split_part(file)) {
            return Err(invalid(format!("'{file}' is one part of a split model, and rbee loads only whole ones")));
        }
        let mut job = Err(not_here(""));
        self.downloads.send_modify(|downloads| {
            if let Some(running) = downloads.iter().find(|download| download.is_for(&query)) {
                job = if running.deleting || running.ended || jobs.is_cancelled(&running.job_id) {
                    let message = format!("A download of '{query}' is being cancelled. Try it again");
                    Err(JobError::new(ErrorCode::Conflict, message))
                } else {
                    Ok(running.job_id.clone())
                };
                return;
            }
            let (models, wanted) = (self.clone(), query.clone());
            // It can not look at the list before its download is there.
            job = jobs.start(Policy::ToEnd, |job| async move {
                let _running = Running { models: models.clone(), job_id: job.id.clone() };
                let model = models.fetch(wanted, &job).await?;
                Ok(info(Folder { id: model.id, path: model.path, size: model.size, percent: None }, &users))
            });
            if let Ok(job_id) = job.clone() {
                let id = query.file.is_some().then(|| query.clone());
                let (deleting, ended) = (false, false);
                downloads.push(Download { query, id, size: 0, percent: None, left: 0, job_id, deleting, ended });
            }
        });
        job
    }

    /// Delete a model, or what is there of one. A download of it is cancelled first.
    pub(crate) async fn delete(&self, jobs: &Jobs, query: &str, users: impl Users) -> Result<()> {
        let mut target = self.target(query)?;
        loop {
            let job = match target {
                Target::Folder(id) => {
                    ensure!(self.remove(&id, &users)?, not_here(query));
                    return Ok(());
                }
                Target::Download(job) => job,
            };
            jobs.cancel(&job).await;
            let mut downloads = self.downloads.subscribe();
            let of_job = |download: &Download| download.job_id == job;
            let ended = downloads.wait_for(|all| all.iter().find(|it| of_job(it)).is_none_or(|it| it.ended));
            let ended = ended.await.expect("this holds the sender").iter().find(|it| of_job(it)).cloned();
            let removed = ended.and_then(|it| it.id).map(|id| self.remove(&id.to_string(), &users));
            self.downloads.send_modify(|downloads| downloads.retain(|download| !of_job(download)));
            if let Some(removed) = removed {
                return removed.map(drop);
            }
            // It had no file yet, but the query can also mean one that was here before.
            target = match self.target(query) {
                Err(error) if error.code == ErrorCode::NotFound => return Ok(()),
                target => target?,
            };
        }
    }

    /// What `query` means among the downloads and the models, or else among the parts that are left of downloads
    fn target(&self, query: &str) -> Result<Target, JobError> {
        let (models, parts): (Vec<Folder>, Vec<Folder>) =
            self.folders().into_iter().partition(|folder| folder.percent.is_none());
        let ids_of = |folders: &[Folder]| folders.iter().map(|folder| folder.id.clone()).collect::<Vec<_>>();
        let (models, parts) = (ids_of(&models), ids_of(&parts));
        let mut target = Err(not_here(query));
        self.downloads.send_modify(|downloads| {
            let ids: Vec<String> = downloads.iter().map(|download| download.id().to_string()).collect();
            let listed = one_of(query, ids.iter().chain(&models).map(String::as_str));
            let found = match listed {
                Ok(None) => one_of(query, parts.iter().map(String::as_str)),
                listed => listed,
            };
            let id = match found {
                Ok(Some(id)) => id,
                Ok(None) => return,
                Err(error) => {
                    target = Err(error);
                    return;
                }
            };
            target = match ids.iter().position(|download| *download == id).map(|at| &mut downloads[at]) {
                None => Ok(Target::Folder(id)),
                Some(download) if download.deleting => {
                    Err(JobError::new(ErrorCode::Conflict, format!("'{id}' is being deleted already")))
                }
                Some(download) => {
                    download.deleting = true;
                    Ok(Target::Download(download.job_id.clone()))
                }
            };
        });
        target
    }

    /// Remove the folder of a model, unless a worker uses it. Whether there was one.
    fn remove(&self, id: &str, users: impl Users) -> Result<bool> {
        let _lock = self.lock();
        let Some(folder) = self.folder_of(id) else { return Ok(false) };
        // One that starts is among them before it looks for its model, and that waits for the lock.
        if let Some(worker) = users(id).first() {
            let message = format!("Worker '{worker}' uses the model '{id}'. Stop it first");
            return Err(JobError::new(ErrorCode::Conflict, message).into());
        }
        remove_folder(&folder.path)?;
        // It was no download, but the list is another one.
        self.downloads.send_modify(|_| ());
        Ok(true)
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.folders.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn folders(&self) -> Vec<Folder> {
        let entries = std::fs::read_dir(&self.dir).into_iter().flatten().flatten();
        entries.filter_map(|entry| read_folder(entry.path())).collect()
    }

    fn folder_of(&self, id: &str) -> Option<Folder> {
        self.folders().into_iter().find(|folder| folder.id == id)
    }

    /// Give a model its folder, and note which content the part of its file has. Whether the part that is there has
    /// that content, so that the download can go on after it.
    fn claim(&self, id: &str, remote: &RemoteFile) -> Result<(PathBuf, bool)> {
        let _lock = self.lock();
        let folder = match self.folder_of(id) {
            Some(folder) => folder.path,
            None => {
                let name = id.replace(['/', '\\', ':'], "-");
                let plain = self.dir.join(&name);
                // 'a/b-c' and 'a-b/c' have the same plain name.
                let hash = format!("{:x}", Sha256::digest(id));
                if plain.exists() {
                    self.dir.join(format!("{name}-{}", &hash[..8]))
                } else {
                    plain
                }
            }
        };
        let old = read_json::<PartMetadata>(&folder.join(PART_METADATA));
        let same = old.is_some_and(|old| old.id == id && old.etag.is_some() && old.etag == remote.etag);
        let fits = std::fs::metadata(folder.join(PART)).is_ok_and(|part| part.len() <= remote.size);
        if !(same && fits) {
            let part = PartMetadata { id: id.to_string(), etag: remote.etag.clone(), size: remote.size };
            write_json(&folder.join(PART_METADATA), &part)?;
        }
        Ok((folder, same && fits))
    }

    fn change(&self, job: &JobCtx, change: impl FnOnce(&mut Download)) {
        self.downloads.send_modify(|downloads| {
            downloads.iter_mut().find(|download| download.job_id == job.id).map(change);
        });
    }

    /// Download the model that is meant, unless it is here.
    async fn fetch(&self, query: ModelId, job: &JobCtx) -> Result<Model> {
        let mut id = query.file.is_some().then(|| query.clone());
        let mut part = None;
        let (mut furthest, mut tries) = (0, 0);
        loop {
            let error = match self.attempt(&query, &mut id, &mut part, job).await {
                Ok(model) => return Ok(model),
                Err(error) => error,
            };
            let length = part.as_ref().map_or(0, |part: &Part| part.length);
            if length > furthest {
                (furthest, tries) = (length, 0);
            }
            let lost = error.downcast_ref::<JobError>().is_some_and(|error| error.code == ErrorCode::Unavailable);
            if !lost || tries == RETRIES || job.cancel.is_cancelled() {
                if let Some(useless) = part.filter(Part::is_useless) {
                    remove_folder(&useless.folder)?;
                }
                return Err(error);
            }
            tries += 1;
            job.progress(format!("{error:#}. Tries it again"));
            job.cancel.run_until_cancelled(sleep(self.pause)).await;
        }
    }

    async fn attempt(
        &self,
        query: &ModelId,
        id: &mut Option<ModelId>,
        part: &mut Option<Part>,
        job: &JobCtx,
    ) -> Result<Model> {
        if id.is_none() {
            job.progress(format!("Looking for the file of '{query}'"));
            let file = self.hub.choose_file(&query.repo, job).await?;
            let chosen = ModelId { file: Some(file), ..query.clone() };
            // The names in the list come from a stranger.
            let chosen = ModelId::parse(&chosen.to_string()).map_err(|error| invalid(error.to_string()))?;
            self.choose(&chosen, job)?;
            *id = Some(chosen);
        }
        let id = id.as_ref().expect("it was set");
        let (repo, file, id) = (&id.repo, id.file.as_deref().expect("it was chosen"), id.to_string());
        if let Some(model) = self.folder_of(&id).and_then(Folder::model) {
            return Ok(model);
        }

        let remote = self.hub.describe(repo, file, job).await?;
        self.change(job, |download| download.size = remote.size);
        // One that was here already does not have to be read again.
        let part = match part.take() {
            Some(same) if remote.etag.is_some() && same.etag == remote.etag => part.insert(same),
            _ => {
                let (folder, go_on) = self.claim(&id, &remote)?;
                part.insert(Part::open(folder, remote.etag.clone(), go_on).await?)
            }
        };
        part.read(file, job).await?;
        self.reserve(remote.size.saturating_sub(part.length), job)?;
        if part.length < remote.size {
            let answer = self.hub.open(repo, file, part.length, job).await?;
            let received = self.receive(answer, file, remote.size, part, job).await;
            let saved = part.file.flush().await;
            received?;
            saved.with_context(|| format!("Could not save {file}"))?;
        }
        part.finish(file, &remote, job).await?;

        let done = |to: &str| part.folder.join(to);
        write_json(&done(METADATA), &Metadata { id: id.clone() })?;
        std::fs::rename(done(PART), done(FILE))
            .with_context(|| format!("Could not write in {}", part.folder.display()))?;
        let _ = std::fs::remove_file(done(PART_METADATA));
        Ok(Model { id, path: done(FILE), size: remote.size })
    }

    /// Take the place for `needed` bytes on the disk, unless other downloads need it.
    fn reserve(&self, needed: u64, job: &JobCtx) -> Result<()> {
        let mut fits = Ok(());
        // One at a time, so that of two that start together the second counts the first.
        self.downloads.send_if_modified(|downloads| {
            let others = downloads.iter().filter(|it| it.job_id != job.id && !it.ended).map(|it| it.left).sum();
            fits = free_space(&self.dir).and_then(|free| Ok(check_space(&self.dir, needed, others, free)?));
            if fits.is_ok() {
                downloads.iter_mut().filter(|it| it.job_id == job.id).for_each(|it| it.left = needed);
            }
            false
        });
        fits
    }

    /// Tell which file a download is for, unless another one is for the same.
    fn choose(&self, id: &ModelId, job: &JobCtx) -> Result<(), JobError> {
        let mut other = None;
        self.downloads.send_modify(|downloads| {
            other = downloads.iter().find(|it| it.job_id != job.id && it.is_for(id)).map(|it| it.job_id.clone());
            if other.is_none() {
                downloads.iter_mut().filter(|it| it.job_id == job.id).for_each(|it| it.id = Some(id.clone()));
            }
        });
        other.map_or(Ok(()), |other| {
            Err(JobError::new(ErrorCode::Conflict, format!("Model '{id}' is being downloaded already, by {other}")))
        })
    }

    /// Add the body of an answer to a part of a file with this size.
    async fn receive(&self, mut answer: Response, file: &str, size: u64, part: &mut Part, job: &JobCtx) -> Result<()> {
        if answer.status() == StatusCode::PARTIAL_CONTENT {
            let range = answer.headers().get(CONTENT_RANGE).and_then(|range| range.to_str().ok()).unwrap_or_default();
            let expected = format!("bytes {}-", part.length);
            ensure!(
                range.starts_with(&expected),
                "The server sent another range of {file} than '{expected}': '{range}'"
            );
        } else {
            part.restart().await?;
        }
        let promised = answer.content_length().map(|length| part.length + length);
        if let Some(other) = promised.filter(|promised| *promised != size) {
            return Err(part.wrong(format!("{file} has {other} bytes and should have {size}")));
        }
        while let Some(bytes) = download::chunk(&mut answer, job).await? {
            if part.length + bytes.len() as u64 > size {
                return Err(part.wrong(format!("{file} has more than the {size} bytes that it should have")));
            }
            part.look(&bytes, file)?;
            part.file.write_all(&bytes).await.with_context(|| format!("Could not save {file}"))?;
            let percent = (part.length as f64 / size as f64 * 100.0) as f32;
            self.downloads.send_if_modified(|downloads| {
                let Some(download) = downloads.iter_mut().find(|it| it.job_id == job.id) else { return false };
                download.left = size - part.length;
                let before = download.percent.replace(percent);
                before.map(f32::floor) != Some(percent.floor())
            });
            job.percent(format!("Downloading {file}"), percent);
        }
        if part.length < size {
            let message = format!("The server stopped after {} of the {size} bytes of {file}", part.length);
            return Err(JobError::new(ErrorCode::Unavailable, message).into());
        }
        Ok(())
    }
}

/// Takes a download off the list when its work ends
struct Running {
    models: Models,
    job_id: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.models.downloads.send_modify(|downloads| {
            downloads.retain_mut(|download| {
                download.ended |= download.job_id == self.job_id;
                !download.ended || download.deleting
            });
        });
    }
}

/// The part of a file that is here
struct Part {
    folder: PathBuf,
    file: File,
    etag: Option<String>,
    length: u64,
    hash: Sha256,
    header: Header,
    /// No worker could load the file, or it is not what it should be
    refused: bool,
}

impl Part {
    async fn open(folder: PathBuf, etag: Option<String>, go_on: bool) -> Result<Self> {
        let path = folder.join(PART);
        let file = File::options().read(true).write(true).create(true).truncate(!go_on).open(&path).await;
        let file = file.with_context(|| format!("Could not open {}", path.display()))?;
        Ok(Self { folder, file, etag, length: 0, hash: Sha256::new(), header: Header::default(), refused: false })
    }

    /// What is on the disk counts: of a part that was there, not all has to be read yet.
    fn is_useless(&self) -> bool {
        self.refused || std::fs::metadata(self.folder.join(PART)).is_ok_and(|file| file.len() == 0)
    }

    /// Look at what is in the file after the bytes that were looked at.
    async fn read(&mut self, name: &str, job: &JobCtx) -> Result<()> {
        let mut bytes = vec![0; 1 << 20];
        loop {
            ensure!(!job.cancel.is_cancelled(), "Cancelled");
            let count =
                self.file.read(&mut bytes).await.with_context(|| format!("Could not read the part of {name}"))?;
            if count == 0 {
                return Ok(());
            }
            job.progress(format!("Reading the part of {name} that is here"));
            self.look(&bytes[..count], name)?;
        }
    }

    async fn restart(&mut self) -> Result<()> {
        let folder = std::mem::take(&mut self.folder);
        *self = Self::open(folder, self.etag.take(), false).await?;
        Ok(())
    }

    /// Take the next bytes into account, and refuse a file that no worker can load.
    fn look(&mut self, bytes: &[u8], name: &str) -> Result<()> {
        self.length += bytes.len() as u64;
        self.hash.update(bytes);
        self.header.add(bytes).map_err(|reason| self.unloadable(name, &reason))
    }

    /// Check a file that has all its bytes, and make sure that they are on the disk.
    async fn finish(&mut self, name: &str, remote: &RemoteFile, job: &JobCtx) -> Result<()> {
        self.header.finish().map_err(|reason| self.unloadable(name, &reason))?;
        if self.length != remote.size {
            return Err(self.wrong(format!("{name} has {} bytes and should have {}", self.length, remote.size)));
        }
        let found = format!("{:x}", self.hash.clone().finalize());
        if let Some(sum) = remote.sha256().filter(|sum| !found.eq_ignore_ascii_case(sum)) {
            return Err(self.wrong(format!("The SHA-256 of {name} is {found} and should be {sum}")));
        }
        self.file.sync_all().await.with_context(|| format!("Could not save {name}"))?;
        ensure!(!job.cancel.is_cancelled(), "Cancelled");
        Ok(())
    }

    /// It is not the file that the server told of.
    fn wrong(&mut self, reason: String) -> anyhow::Error {
        self.refused = true;
        JobError::new(ErrorCode::Internal, reason).into()
    }

    fn unloadable(&mut self, name: &str, reason: &str) -> anyhow::Error {
        self.refused = true;
        invalid(format!("No worker can load {name}: {reason}")).into()
    }
}

fn invalid(reason: String) -> JobError {
    JobError::new(ErrorCode::InvalidRequest, reason)
}

fn not_here(query: &str) -> JobError {
    JobError::new(ErrorCode::NotFound, format!("Model '{query}' is not on this machine"))
}

/// The one of `ids` that `query` means
fn one_of<'a>(query: &str, ids: impl IntoIterator<Item = &'a str>) -> Result<Option<String>, JobError> {
    match resolve(query, ids) {
        Ok(id) => Ok(Some(id.to_string())),
        Err(NoSingleModel::NotFound) => Ok(None),
        Err(NoSingleModel::Several(files)) => {
            let files = files.join(", ");
            let message = format!("Several files of '{query}' are on this machine. Ask for one of: {files}");
            Err(JobError::new(ErrorCode::Conflict, message))
        }
    }
}

fn info(folder: Folder, users: &impl Users) -> ModelInfo {
    let Folder { id, size, percent, .. } = folder;
    ModelInfo {
        name: name_of(&id),
        size,
        state: if percent.is_none() { ModelState::Ready } else { ModelState::Partial },
        percent,
        job_id: None,
        used_by: users(&id),
        id,
    }
}

/// "repo" of "org/repo:file.gguf"
fn name_of(id: &str) -> String {
    let repo = id.split(':').next().unwrap_or(id);
    repo.rsplit('/').next().unwrap_or(repo).to_string()
}

fn read_folder(path: PathBuf) -> Option<Folder> {
    let metadata = read_json::<Metadata>(&path.join(METADATA)).map(|metadata| metadata.id);
    let part = read_json::<PartMetadata>(&path.join(PART_METADATA));
    let is_model = metadata.is_some();
    let id = metadata.or_else(|| Some(part.as_ref()?.id.clone()))?;
    ModelId::parse(&id).ok()?.file?;
    let file = |name: &str| std::fs::metadata(path.join(name)).ok().filter(|file| file.is_file());
    let length = |name: &str| file(name).map(|file| file.len());
    let (size, percent) = match length(FILE).filter(|_| is_model) {
        Some(size) => (size, None),
        None => {
            let size = part.map_or(0, |part| part.size);
            (size, Some((length(PART).unwrap_or(0) as f64 / size.max(1) as f64 * 100.0) as f32))
        }
    };
    Some(Folder { id, path, size, percent })
}

/// The metadata goes first, so that a folder that is half removed has no model.
fn remove_folder(path: &Path) -> Result<()> {
    let _ = std::fs::remove_file(path.join(METADATA));
    std::fs::remove_dir_all(path).with_context(|| format!("Could not remove {}", path.display()))
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    write_private(path, &serde_json::to_string_pretty(value)?)
}

/// Bytes that this account can write in a folder
fn free_space(folder: &Path) -> Result<u64> {
    let found = statvfs(folder).with_context(|| format!("Could not see the free space of {}", folder.display()))?;
    #[allow(clippy::unnecessary_cast)] // Other types on macOS
    Ok(found.blocks_available() as u64 * found.fragment_size() as u64)
}

/// Whether there is room for `needed` bytes beside those that `others` will write
fn check_space(folder: &Path, needed: u64, others: u64, free: u64) -> Result<(), JobError> {
    let left = free.saturating_sub(others);
    if needed <= left {
        return Ok(());
    }
    let gb = |bytes: u64| bytes as f64 / 1e9;
    let beside = if others > 0 { " beside what other downloads still need" } else { "" };
    let message = format!(
        "The model needs {:.1} GB more and {} has only {:.1} GB free{beside}",
        gb(needed),
        folder.display(),
        gb(left)
    );
    Err(JobError::new(ErrorCode::Conflict, message))
}

#[cfg(test)]
pub(crate) mod tests;
