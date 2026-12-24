//! Source fetcher for PKGBUILD installation
//!
//! Handles downloading and extracting sources from PKGBUILD source=() field
//! Supports git repositories with tag/branch/commit syntax

use anyhow::{Context, Result};
use rbee_jobs::JobCtx;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// Parse and fetch sources from PKGBUILD source array
///
/// Supports:
/// - `git+https://github.com/user/repo.git#tag=v1.0.0`
/// - `git+https://github.com/user/repo.git#branch=main`
/// - `git+https://github.com/user/repo.git#commit=abc123`
/// - Plain URLs (future: tarballs, etc.)
///
/// URLs are used as given: public repositories clone over HTTPS without a GitHub SSH key.
/// A PKGBUILD without sources is fine: its build() may download what it needs itself
/// (the worker catalog's release PKGBUILDs do).
pub(crate) async fn fetch_sources(sources: &[String], srcdir: &Path, job: &JobCtx) -> Result<()> {
    for (idx, source) in sources.iter().enumerate() {
        job.progress(format!("📥 Fetching source {}/{}: {}", idx + 1, sources.len(), source));

        if source.starts_with("git+") {
            fetch_git_source(source, srcdir, job).await?;
        } else if source.starts_with("http://") || source.starts_with("https://") {
            // TODO: Implement tarball/file download
            anyhow::bail!("HTTP/HTTPS file downloads not yet implemented. Use git+ URLs for now.");
        } else {
            anyhow::bail!("Unknown source type: {source}");
        }
    }

    Ok(())
}

/// Fetch a git repository
///
/// Syntax: `git+https://github.com/user/repo.git#tag=v1.0.0`
/// Syntax: `git+https://github.com/user/repo.git#branch=main`
/// Syntax: `git+https://github.com/user/repo.git#commit=abc123`
async fn fetch_git_source(source: &str, srcdir: &Path, job: &JobCtx) -> Result<()> {
    // Parse git URL
    let source = source.strip_prefix("git+").unwrap_or(source);
    
    let (url, ref_spec) = if let Some(pos) = source.find('#') {
        let (url_part, ref_part) = source.split_at(pos);
        let ref_part = &ref_part[1..]; // Skip the '#'
        (url_part, Some(ref_part))
    } else {
        (source, None)
    };

    // Extract repo name from URL for directory name
    let repo_name = url
        .rsplit('/')
        .next()
        .unwrap_or("repo")
        .trim_end_matches(".git");
    
    let clone_dir = srcdir.join(repo_name);

    // Clean up existing directory if it exists (for dev retries)
    if clone_dir.exists() {
        tokio::fs::remove_dir_all(&clone_dir)
            .await
            .context("Failed to remove existing clone directory")?;
    }

    // Clone the repository
    let mut cmd = Command::new("git");
    cmd.arg("clone")
        .arg("--depth")
        .arg("1"); // Shallow clone for speed

    // Add branch/tag if specified
    if let Some(ref_spec) = ref_spec {
        if let Some(tag) = ref_spec.strip_prefix("tag=") {
            cmd.arg("--branch").arg(tag);
        } else if let Some(branch) = ref_spec.strip_prefix("branch=") {
            cmd.arg("--branch").arg(branch);
        } else if ref_spec.starts_with("commit=") {
            // For commits, we need to clone full repo then checkout
            // Remove --depth for commit checkout
            cmd = Command::new("git");
            cmd.arg("clone");
        }
    }

    cmd.arg(url).arg(&clone_dir);
    git(cmd, job).await.context("Git clone failed")?;

    // If commit was specified, checkout the specific commit
    if let Some(ref_spec) = ref_spec {
        if let Some(commit) = ref_spec.strip_prefix("commit=") {
            let mut cmd = Command::new("git");
            cmd.arg("-C").arg(&clone_dir).arg("checkout").arg(commit);
            git(cmd, job).await.context("Git checkout failed")?;
        }
    }

    Ok(())
}

/// Run a git command for at most 60 s. When this returns, git and the helpers it started have ended, also after a cancel.
async fn git(mut command: Command, job: &JobCtx) -> Result<()> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Its helpers (git-remote-https) do not end with it, so all of them are stopped as one group
    #[cfg(unix)]
    command.process_group(0);
    let child = command.kill_on_drop(true).spawn()?;
    #[cfg(unix)]
    let group = child.id().context("git has no process id")? as i32;
    let mut output = Box::pin(child.wait_with_output());
    let stopped = tokio::select! {
        output = &mut output => {
            let output = output?;
            anyhow::ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr).trim());
            return Ok(());
        }
        _ = tokio::time::sleep(Duration::from_secs(60)) => anyhow::anyhow!("Timed out after 60 seconds"),
        _ = job.cancel.cancelled() => anyhow::anyhow!("Cancelled"),
    };
    #[cfg(unix)]
    {
        unsafe { libc::kill(-group, libc::SIGKILL) };
        // Ends when the last process of the group has closed its output
        let _ = output.await;
    }
    Err(stopped)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use rbee_contract::JobEvent;
    use rbee_jobs::{Cancel, Jobs, Policy};
    use tokio::io::AsyncReadExt;

    /// Processes with `text` in their command line
    fn processes_with(text: &str) -> Vec<String> {
        let command_line = |entry: std::io::Result<std::fs::DirEntry>| {
            let line = std::fs::read(entry.ok()?.path().join("cmdline")).ok()?;
            Some(String::from_utf8_lossy(&line).replace('\0', " "))
        };
        std::fs::read_dir("/proc").unwrap().filter_map(command_line).filter(|line| line.contains(text)).collect()
    }

    #[tokio::test]
    async fn a_clone_gives_the_files_or_what_git_said() {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin");
        let script = "git init -q \"$0\" && cd \"$0\" && echo hi > file && git add file && \
                      git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false commit -qm first";
        let made = std::process::Command::new("sh").arg("-c").arg(script).arg(&origin).status().unwrap();
        assert!(made.success());
        let srcdir = dir.path().join("src");
        let sources = [format!("git+file://{}", origin.display()), "git+file:///nonexistent/x.git".to_string()];
        let cloned = srcdir.join("origin/file");
        let jobs = Jobs::default();
        let work = move |job: JobCtx| async move { fetch_sources(&sources, &srcdir, &job).await };
        let id = jobs.start(Policy::ToEnd, work).unwrap();
        while !cloned.exists() { tokio::time::sleep(Duration::from_millis(5)).await }
        tokio::time::sleep(Duration::from_secs(1)).await;
        let Some(Cancel::Ended(JobEvent::Failed(error))) = jobs.cancel(&id).await else { panic!("not failed") };
        assert!(error.message.contains("Git clone failed: ") && error.message.contains("/nonexistent/x.git"), "{error:?}");
    }

    #[tokio::test]
    async fn a_cancelled_clone_has_ended_with_its_helpers() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap().to_string();
        let dir = tempfile::tempdir().unwrap();
        let (source, srcdir) = (format!("git+http://{address}/x.git"), dir.path().to_path_buf());
        let jobs = Jobs::default();
        let work = |job: JobCtx| async move { fetch_sources(&[source], &srcdir, &job).await };
        let id = jobs.start(Policy::ToEnd, work).unwrap();

        // The helper has asked and waits for an answer that does not come
        let (mut connection, _) = server.accept().await.unwrap();
        assert!(connection.read(&mut [0; 1024]).await.unwrap() > 0);
        assert!(processes_with(&address).len() > 1, "{:?}", processes_with(&address));

        assert_eq!(jobs.cancel(&id).await, Some(Cancel::Ended(JobEvent::Cancelled)));
        assert_eq!(processes_with(&address), Vec::<String>::new());
    }

    #[tokio::test]
    async fn an_unknown_source_is_an_error() {
        let (tell, told) = tokio::sync::oneshot::channel();
        let work = |job: JobCtx| async move {
            let _ = tell.send(fetch_sources(&["local.patch".into()], Path::new("/nowhere"), &job).await);
            Ok(())
        };
        rbee_jobs::Jobs::default().start(rbee_jobs::Policy::ToEnd, work).unwrap();
        assert_eq!(told.await.unwrap().unwrap_err().to_string(), "Unknown source type: local.patch");
    }
}
