mod common;

use anyhow::{anyhow, Context};
use common::*;
use rbee_contract::{ErrorCode, JobError, JobEvent, PROTOCOL};
use rbee_jobs::{sse, sse_events, Jobs, Policy};
use serde_json::{json, Value};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{sleep, timeout, Instant};

fn failed(code: ErrorCode, message: &str) -> JobEvent {
    JobEvent::Failed(JobError::new(code, message))
}

/// Ends of a job, read from its stream
async fn ends(client: &rbee_jobs::JobClient, id: &str) -> Vec<JobEvent> {
    stream_of(client, id, 0)
        .await
        .into_iter()
        .map(|(_, event)| event)
        .filter(JobEvent::is_end)
        .collect()
}

#[tokio::test]
async fn a_job_runs_without_a_reader_and_every_reader_gets_all_of_it() {
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let (go, gone) = tokio::sync::oneshot::channel();
    let id = jobs
        .start(Policy::ToEnd, |ctx| async move {
            ctx.token("a");
            gone.await?;
            ctx.token("b");
            Ok(7)
        })
        .unwrap();
    let early = tokio::spawn({
        let (client, id) = (client.clone(), id.clone());
        async move { stream_of(&client, &id, 0).await }
    });
    sleep(Duration::from_millis(50)).await;
    go.send(()).unwrap();

    let expected: Vec<_> = [token("a"), token("b"), result(json!(7)), JobEvent::Done]
        .into_iter()
        .enumerate()
        .map(|(i, event)| ((i + 1).to_string(), event))
        .collect();
    assert_eq!(early.await.unwrap(), expected);
    assert_eq!(stream_of(&client, &id, 0).await, expected);
    assert_eq!(stream_of(&client, &id, 0).await, expected);
    // After the event a reader saw last: no gap, no repeat
    assert_eq!(stream_of(&client, &id, 1).await, expected[1..]);
    assert_eq!(stream_of(&client, &id, 4).await, []);
}

#[tokio::test]
async fn a_job_that_nobody_reads_does_its_work() {
    let jobs = Jobs::default();
    let (done, is_done) = tokio::sync::oneshot::channel();
    jobs.start(Policy::ToEnd, |_| async move { done.send(()).map_err(|()| anyhow!("nobody waits")) }).unwrap();
    timeout(Duration::from_secs(5), is_done).await.unwrap().unwrap();
}

#[tokio::test]
async fn a_panic_an_error_and_a_cancel_each_give_one_end() {
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let start = |kind: &'static str| {
        jobs.start(Policy::ToEnd, move |ctx| async move {
            match kind {
                "panic" => panic!("out of cheese"),
                "error" => std::fs::read("/nonexistent").context("Could not read the model")?,
                "not found" => {
                    Err(JobError::new(ErrorCode::NotFound, "No such model")).context("Delete")?
                }
                _ => {
                    ctx.cancel.cancelled().await;
                    anyhow::bail!("stopped half way")
                }
            };
            Ok(())
        })
        .unwrap()
    };
    let cases = [
        ("panic", failed(ErrorCode::Internal, "The job crashed: out of cheese")),
        (
            "error",
            failed(
                ErrorCode::Internal,
                "Could not read the model: No such file or directory (os error 2)",
            ),
        ),
        ("not found", failed(ErrorCode::NotFound, "Delete: No such model")),
    ];
    for (kind, end) in cases {
        assert_eq!(ends(&client, &start(kind)).await, [end]);
    }
    let id = start("cancel");
    assert_eq!(delete(&client, &id).await, (200, json!({"type": "cancelled"})));
    assert_eq!(ends(&client, &id).await, [JobEvent::Cancelled]);
    // A cancel after the end changes nothing
    assert_eq!(delete(&client, &id).await, (200, json!({"type": "cancelled"})));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_that_races_the_finish_reports_the_one_end() {
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let mut seen = std::collections::BTreeSet::new();
    for round in 0..300 {
        let id = jobs
            .start(Policy::ToEnd, move |ctx| async move {
                tokio::select! {
                    _ = ctx.cancel.cancelled() => anyhow::bail!("cancelled"),
                    _ = sleep(Duration::from_micros(round * 40)) => Ok(()),
                }
            })
            .unwrap();
        sleep(Duration::from_micros(1500)).await;
        let answer = ended(jobs.cancel(&id).await);
        assert_eq!(ends(&client, &id).await, std::slice::from_ref(&answer));
        seen.insert(format!("{answer:?}"));
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["Cancelled", "Done"]);
}

#[tokio::test(start_paused = true)]
async fn a_job_is_cancelled_only_after_its_clean_up() {
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let started = Instant::now();
    let id = jobs
        .start(Policy::ToEnd, |ctx| async move {
            ctx.cancel.cancelled().await;
            sleep(Duration::from_secs(25)).await;
            ctx.token("cleaned up");
            Err::<(), _>(anyhow::anyhow!("cancelled"))
        })
        .unwrap();
    assert_eq!(delete(&client, &id).await, (202, json!({"state": "cancelling"})));
    assert!(started.elapsed() < Duration::from_secs(12), "answered after {:?}", started.elapsed());
    let events: Vec<_> =
        stream_of(&client, &id, 0).await.into_iter().map(|(_, event)| event).collect();
    assert_eq!(events, [token("cleaned up"), JobEvent::Cancelled]);
    assert!(started.elapsed() >= Duration::from_secs(25), "ended after {:?}", started.elapsed());
}

#[tokio::test]
async fn the_child_process_of_a_cancelled_job_is_gone() {
    let jobs = Jobs::default();
    let (send_pid, pid) = tokio::sync::oneshot::channel();
    let id = jobs
        .start(Policy::ToEnd, |ctx| async move {
            let mut child =
                tokio::process::Command::new("sleep").arg("600").stdout(Stdio::null()).spawn()?;
            send_pid.send(child.id().unwrap()).unwrap();
            tokio::select! {
                status = child.wait() => anyhow::bail!("sleep ended: {status:?}"),
                _ = ctx.cancel.cancelled() => {}
            }
            child.kill().await?;
            anyhow::bail!("cancelled");
            #[allow(unreachable_code)]
            Ok(())
        })
        .unwrap();
    let pid = pid.await.unwrap();
    let alive = || {
        std::process::Command::new("ps")
            .args(["-p", &pid.to_string()])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(alive());
    assert_eq!(ended(jobs.cancel(&id).await), JobEvent::Cancelled);
    assert!(!alive());
}

#[tokio::test]
async fn a_shutdown_fails_the_jobs_and_refuses_new_ones() {
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let start = || {
        jobs.start(Policy::ToEnd, |ctx| async move {
            ctx.cancel.cancelled().await;
            Err::<(), _>(anyhow::anyhow!("stopped"))
        })
    };
    let (cancelled, running) = (start().unwrap(), start().unwrap());
    jobs.cancel(&cancelled).await;
    jobs.shutdown().await;
    let message = "The program that ran this job stopped before it was done.";
    assert_eq!(ends(&client, &running).await, [failed(ErrorCode::Unavailable, message)]);
    assert_eq!(ends(&client, &cancelled).await, [JobEvent::Cancelled]);
    assert_eq!(start().unwrap_err().code, ErrorCode::Unavailable);
}

#[tokio::test(start_paused = true)]
async fn a_shutdown_ends_a_job_whose_work_does_not_stop() {
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let id = jobs.start(Policy::ToEnd, |_| std::future::pending::<anyhow::Result<()>>()).unwrap();
    jobs.shutdown().await;
    let message = "The program that ran this job stopped before it was done.";
    assert_eq!(ends(&client, &id).await, [failed(ErrorCode::Unavailable, message)]);
}

#[tokio::test(start_paused = true)]
async fn only_a_watched_job_ends_when_its_reader_leaves() {
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let start = |policy| {
        jobs.start(policy, |ctx| async move {
            tokio::select! {
                _ = ctx.cancel.cancelled() => anyhow::bail!("cancelled"),
                _ = sleep(Duration::from_secs(300)) => Ok(()),
            }
        })
        .unwrap()
    };
    let read_for = |id: String, seconds| {
        let client = client.clone();
        async move {
            timeout(Duration::from_secs(seconds), stream_of(&client, &id, 0)).await.unwrap_err()
        }
    };
    let [never_read, left, kept] =
        [Policy::WhileWatched, Policy::WhileWatched, Policy::ToEnd].map(start);
    let watched = tokio::spawn({
        let (client, id) = (client.clone(), start(Policy::WhileWatched));
        async move { ends(&client, &id).await }
    });
    tokio::join!(read_for(left.clone(), 100), read_for(kept.clone(), 1));

    // `left` has been without a reader for a moment, `never_read` for much longer than 30 s
    let log = |id: &str| {
        let id = id.to_string();
        let client = client.clone();
        async move { timeout(Duration::from_secs(1), ends(&client, &id)).await.ok() }
    };
    assert_eq!(log(&never_read).await, Some(vec![JobEvent::Cancelled]));
    assert_eq!(log(&left).await, None);
    sleep(Duration::from_secs(35)).await;
    assert_eq!(log(&left).await, Some(vec![JobEvent::Cancelled]));
    assert_eq!(ends(&client, &kept).await, [JobEvent::Done]);
    assert_eq!(watched.await.unwrap(), [JobEvent::Done]);
}

#[tokio::test(start_paused = true)]
async fn finished_jobs_are_removed() {
    let jobs = Jobs::default();
    let start = || jobs.start(Policy::ToEnd, |_| async { Ok(()) }).unwrap();
    let id = start();
    sleep(Duration::from_secs(9 * 60)).await;
    assert_eq!(ended(jobs.cancel(&id).await), JobEvent::Done);
    sleep(Duration::from_secs(2 * 60)).await;
    assert_eq!(jobs.cancel(&id).await, None);

    let mut ids = Vec::new();
    for _ in 0..1005 {
        ids.push(start());
        sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(jobs.cancel(&ids[4]).await, None);
    assert_eq!(ended(jobs.cancel(&ids[5]).await), JobEvent::Done);
}

#[tokio::test(start_paused = true)]
async fn progress_is_limited_to_the_newest_of_each_second() {
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let id = jobs
        .start(Policy::ToEnd, |ctx| async move {
            for line in 0..100 {
                ctx.progress(line.to_string());
                sleep(Duration::from_millis(30)).await;
            }
            ctx.percent("last", 99.5);
            Ok(())
        })
        .unwrap();
    let events: Vec<_> =
        stream_of(&client, &id, 0).await.into_iter().map(|(_, event)| event).collect();
    let last = JobEvent::Progress { message: "last".into(), percent: Some(99.5) };
    assert_eq!(events.first(), Some(&progress("0")));
    assert_eq!(events[events.len() - 3..], [last, result(Value::Null), JobEvent::Done]);
    assert!((4..=7).contains(&events.len()), "{events:?}");
}

#[tokio::test]
async fn unknown_jobs_and_bad_requests_are_refused() {
    #[derive(serde::Deserialize)]
    #[serde(tag = "operation", rename_all = "snake_case")]
    enum Operation {
        Known,
    }
    let jobs = Jobs::default();
    let accept = {
        let jobs = jobs.clone();
        move |Operation::Known| jobs.start(Policy::ToEnd, |_| async { Ok(()) })
    };
    let url = serve(rbee_jobs::routes(jobs, accept)).await;
    let http = reqwest::Client::new();

    let post = |body: &'static str| {
        let request = http
            .post(format!("{url}/v1/jobs"))
            .header("content-type", "application/json")
            .body(body);
        async move {
            let answer = request.send().await.unwrap();
            (answer.status().as_u16(), answer.json::<Value>().await.unwrap())
        }
    };
    for (body, reason) in [
        ("{", "EOF"),
        (r#"{"operation": "nope"}"#, "unknown variant `nope`"),
        ("{}", "`operation`"),
    ] {
        let (status, answer) = post(body).await;
        assert_eq!((status, &answer["error"]), (400, &json!("invalid_request")));
        assert!(answer["message"].as_str().unwrap().contains(reason), "{answer}");
    }
    let (status, answer) = post(r#"{"operation": "known"}"#).await;
    assert_eq!(status, 200);
    assert_eq!(
        answer["sse_url"],
        format!("/v1/jobs/{}/stream", answer["job_id"].as_str().unwrap())
    );

    let job = format!("{url}/v1/jobs/job-0");
    for request in [http.get(format!("{job}/stream")), http.delete(job)] {
        let answer = request.send().await.unwrap();
        assert_eq!(answer.status(), 404);
        assert_eq!(answer.json::<Value>().await.unwrap()["error"], "not_found");
    }
}

/// Its sender takes the answer for a failure, so the work must not start.
#[tokio::test]
async fn a_request_of_another_protocol_starts_no_job() {
    let jobs = Jobs::default();
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (starter, count) = (jobs.clone(), accepted.clone());
    let client = daemon(&jobs, move |_| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        starter.start(Policy::ToEnd, |_| async { Ok(()) })
    })
    .await;
    let http = reqwest::Client::new();
    let post = |body: &'static str, protocol: Option<String>| {
        let mut request = http.post(format!("{}/v1/jobs", client.base_url));
        if let Some(protocol) = protocol {
            request = request.header("x-rbee-protocol", protocol);
        }
        let request = request.header("content-type", "application/json").body(body);
        async move { request.send().await.unwrap() }
    };
    for protocol in [(PROTOCOL - 1).to_string(), (PROTOCOL + 1).to_string(), "x".into()] {
        // A body that this version can not read does not change the reason.
        for body in ["{}", "{"] {
            let answer = post(body, Some(protocol.clone())).await;
            assert_eq!(answer.status(), 400);
            assert_eq!(answer.headers()["x-rbee-version"], env!("CARGO_PKG_VERSION"));
            let answer = answer.json::<Value>().await.unwrap();
            assert_eq!(answer["error"], "invalid_request");
            let message = answer["message"].as_str().unwrap();
            assert!(message.contains(&format!("of protocol {protocol} and this program of {PROTOCOL}")), "{message}");
        }
    }
    assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 0);
    // curl and other clients send no number.
    for protocol in [None, Some(PROTOCOL.to_string())] {
        assert_eq!(post("{}", protocol).await.status(), 200);
    }
}

/// The browser client is tested with these bytes (`jobStream` in frontend/packages/client/src/testing.ts).
#[tokio::test]
async fn a_stream_has_the_bytes_of_the_client_fixtures() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../frontend/packages/client/fixtures/job_events.json"
    );
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let expected = |names: &[&str]| {
        let events = names.iter().enumerate().map(|(i, name)| {
            let data: JobEvent = serde_json::from_value(fixture[name].clone()).unwrap();
            assert_eq!(serde_json::to_value(&data).unwrap(), fixture[name]);
            format!("id: {}\ndata: {}\n\n", i + 1, serde_json::to_string(&data).unwrap())
        });
        events.collect::<String>()
    };
    let jobs = Jobs::default();
    let client = daemon(&jobs, |_| unreachable!()).await;
    let bytes = |id: String| {
        let request = client.http.get(format!("{}/v1/jobs/{id}/stream", client.base_url));
        async move { request.send().await.unwrap().text().await.unwrap() }
    };

    let done = jobs.start(Policy::ToEnd, |ctx| async move {
        ctx.progress("Checking the model");
        sleep(Duration::from_millis(1100)).await;
        ctx.percent("Downloading", 42.5);
        ctx.token("Hello");
        Ok(json!({"worker_id": "cuda0-7f3a"}))
    });
    assert_eq!(
        bytes(done.unwrap()).await,
        expected(&["progress", "progress_percent", "token", "result", "done"])
    );

    let missing = "Model 'nobody/missing' is not on this machine.";
    let failed = jobs.start(Policy::ToEnd, move |_| async move {
        Err::<(), _>(JobError::new(ErrorCode::NotFound, missing).into())
    });
    assert_eq!(bytes(failed.unwrap()).await, expected(&["failed"]));

    let cancelled = jobs.start(Policy::ToEnd, |ctx| async move {
        ctx.cancel.cancelled().await;
        Err::<(), _>(anyhow::anyhow!("cancelled"))
    });
    let id = cancelled.unwrap();
    jobs.cancel(&id).await;
    assert_eq!(bytes(id).await, expected(&["cancelled"]));
}

#[tokio::test(start_paused = true)]
async fn quiet_jobs_and_quiet_state_streams_stay_connected() {
    let jobs = Jobs::default();
    // One answer at a time, as in a worker: the second job waits behind the first
    let engine = Arc::new(tokio::sync::Mutex::new(()));
    let accept = {
        let jobs = jobs.clone();
        move |answer: Value| {
            let engine = engine.clone();
            jobs.start(Policy::WhileWatched, |_| async move {
                let _engine = engine.lock().await;
                sleep(Duration::from_secs(300)).await;
                Ok(answer)
            })
        }
    };
    let client = daemon(&jobs, accept).await;
    let first = client.start(&json!("first")).await.unwrap();
    let second = client.start(&json!("second")).await.unwrap();
    let started = Instant::now();
    let (first, second) =
        tokio::join!(first.finish::<String>(|_| {}), second.finish::<String>(|_| {}));
    assert_eq!((first.unwrap(), second.unwrap()), ("first".to_string(), "second".to_string()));
    assert!(started.elapsed() >= Duration::from_secs(599));

    use futures::StreamExt;
    let idle = axum::Router::new()
        .route("/", axum::routing::get(|| async { sse(futures::stream::pending()) }));
    let answer = reqwest::get(serve(idle).await).await.unwrap();
    let mut events = Box::pin(sse_events(answer));
    timeout(Duration::from_secs(600), events.next())
        .await
        .expect_err("no event and no lost connection");
}
