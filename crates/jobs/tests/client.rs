mod common;

use common::*;
use rbee_contract::{AccessCode, ErrorCode, JobError, JobEvent, RefusalCode, PROTOCOL};
use rbee_jobs::{Cancel, ClientError, Jobs, Policy};
use serde_json::{json, Value};
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout, Instant};

/// Requests a server got, in order
type Seen = Arc<Mutex<Vec<String>>>;

fn first_line(request: &str) -> String {
    request.lines().next().unwrap_or_default().trim_end_matches(" HTTP/1.1").to_string()
}

/// A daemon whose one job runs until it is cancelled
async fn waiting_daemon(jobs: &Jobs) -> rbee_jobs::JobClient {
    let starter = jobs.clone();
    daemon(jobs, move |_| {
        starter.start(Policy::ToEnd, |ctx| async move {
            ctx.token("started");
            ctx.cancel.cancelled().await;
            Err::<(), _>(anyhow::anyhow!("cancelled"))
        })
    })
    .await
}

#[tokio::test]
async fn text_of_a_job_can_not_end_it() {
    let jobs = Jobs::default();
    let starter = jobs.clone();
    let client = daemon(&jobs, move |_| {
        starter.start(Policy::ToEnd, |ctx| async move {
            ctx.progress("[DONE]");
            ctx.token("[ERROR] no\ndata: {\"type\":\"done\"}\n\n");
            Ok("fine")
        })
    })
    .await;
    let mut events = Vec::new();
    let value: String =
        client.start(&json!({})).await.unwrap().finish(|event| events.push(event)).await.unwrap();
    assert_eq!(value, "fine");
    assert_eq!(events, [progress("[DONE]"), token("[ERROR] no\ndata: {\"type\":\"done\"}\n\n")]);
}

#[tokio::test]
async fn a_job_is_cancelled_only_for_the_side_that_asked() {
    let jobs = Jobs::default();
    let client = waiting_daemon(&jobs).await;

    let mut asked = client.start(&json!({})).await.unwrap();
    assert_eq!(asked.cancel().await.unwrap(), Cancel::Ended(JobEvent::Cancelled));
    assert_eq!(
        read_to_end(&mut asked).await,
        (vec![token("started")], Err(ClientError::Cancelled))
    );

    let mut other = client.start(&json!({})).await.unwrap();
    assert_eq!(other.next().await.unwrap(), Some(token("started")));
    // The job this side did not cancel itself: the only one that still runs
    jobs.shutdown().await;
    let ClientError::Failed(error) = other.next().await.unwrap_err() else { panic!("not failed") };
    assert_eq!(error.code, ErrorCode::Unavailable);
}

#[tokio::test]
async fn a_cancel_that_nobody_here_asked_for_is_a_failure() {
    let client = raw_server(|request, mut connection| async move {
        if request.starts_with("POST") {
            return accept_job(&mut connection).await;
        }
        open_stream(&mut connection).await;
        send(&mut connection, "id: 1\ndata: {\"type\":\"cancelled\"}\n\n").await;
    })
    .await;
    let error = client.start(&json!({})).await.unwrap().finish::<Value>(|_| {}).await.unwrap_err();
    let message = "The job was stopped on hive 'pc'.";
    assert_eq!(error, ClientError::Failed(JobError::new(ErrorCode::Unavailable, message)));
}

#[tokio::test]
async fn a_dropped_job_is_cancelled() {
    let jobs = Jobs::default();
    let ids = Arc::new(Mutex::new(Vec::new()));
    let (starter, started) = (jobs.clone(), ids.clone());
    let client = daemon(&jobs, move |_| {
        let id = starter.start(Policy::ToEnd, |ctx| async move {
            ctx.cancel.cancelled().await;
            Err::<(), _>(anyhow::anyhow!("cancelled"))
        })?;
        started.lock().unwrap().push(id.clone());
        Ok(id)
    })
    .await;
    drop(client.start(&json!({})).await.unwrap());
    let id = ids.lock().unwrap()[0].clone();
    let events = timeout(Duration::from_secs(5), stream_of(&client, &id, 0)).await.unwrap();
    assert_eq!(events, [("1".to_string(), JobEvent::Cancelled)]);
}

#[tokio::test]
async fn cancelling_a_job_cancels_the_job_it_waits_for() {
    let jobs_b = Jobs::default();
    let b = waiting_daemon(&jobs_b).await;
    let jobs_a = Jobs::default();
    let a = daemon(&jobs_a, |_| unreachable!()).await;
    let id_a = jobs_a
        .start(
            Policy::ToEnd,
            move |ctx| async move { b.start(&json!({})).await?.relay(&ctx).await },
        )
        .unwrap();
    // Until the token of B arrives through A
    while events_so_far(&a, &id_a).await.is_empty() {}

    let started = Instant::now();
    assert_eq!(delete(&a, &id_a).await, (200, json!({"type": "cancelled"})));
    assert!(started.elapsed() < Duration::from_secs(5));
    let events: Vec<_> =
        stream_of(&a, &id_a, 0).await.into_iter().map(|(_, event)| event).collect();
    assert_eq!(events, [token("started"), JobEvent::Cancelled]);
}

/// The other program is told to stop at the same time, and lets the job go on for a while.
#[tokio::test]
async fn a_stop_waits_for_a_job_that_ends_with_it() {
    let there = Jobs::default();
    let starter = there.clone();
    let b = daemon(&there, move |_| {
        starter.start(Policy::ToEnd, |ctx| async move {
            ctx.token("started");
            let cancelled = tokio::time::timeout(Duration::from_millis(500), ctx.cancel.cancelled()).await;
            anyhow::ensure!(cancelled.is_err(), "cancelled");
            ctx.token("the rest");
            Ok("whole")
        })
    })
    .await;
    let jobs = Jobs::default();
    let here = daemon(&jobs, |_| unreachable!()).await;
    let work = |ctx: rbee_jobs::JobCtx| async move {
        b.start(&json!({})).await?.relay(&ctx).await
    };
    let id = jobs.start(Policy::ToEnd, work).unwrap();
    while events_so_far(&here, &id).await.is_empty() {}

    jobs.shutdown().await;
    let events: Vec<_> = stream_of(&here, &id, 0).await.into_iter().map(|(_, event)| event).collect();
    let whole = JobEvent::Result { value: json!("whole") };
    assert_eq!(events, [token("started"), token("the rest"), whole, JobEvent::Done]);
}

/// A job here that waits for one on `there`, cancelled after the first token: the answer to that cancel, and its events
async fn cancel_through(there: rbee_jobs::JobClient) -> ((u16, Value), Vec<JobEvent>) {
    let jobs = Jobs::default();
    let here = daemon(&jobs, |_| unreachable!()).await;
    let id =
        jobs.start(Policy::ToEnd, move |ctx| async move {
            there.start(&json!({})).await?.relay(&ctx).await
        })
        .unwrap();
    while events_so_far(&here, &id).await.is_empty() {}
    let answer = delete(&here, &id).await;
    let events = stream_of(&here, &id, 0).await.into_iter().map(|(_, event)| event).collect();
    (answer, events)
}

fn unconfirmed(cause: &str) -> JobEvent {
    let message =
        format!("hive 'pc' did not confirm the cancel, so the job may still run there: {cause}");
    JobEvent::Failed(JobError::new(ErrorCode::Unavailable, message))
}

/// A server whose job goes on whatever `on_delete` does with a cancel; and how many cancels it got
async fn job_that_goes_on<F>(
    on_delete: fn(TcpStream) -> F,
) -> (rbee_jobs::JobClient, Arc<AtomicUsize>)
where
    F: Future<Output = ()> + Send + 'static,
{
    let deletes = Arc::new(AtomicUsize::new(0));
    let seen = deletes.clone();
    let client = raw_server(move |request, mut connection| {
        let seen = seen.clone();
        async move {
            match first_line(&request).as_str() {
                "POST /v1/jobs" => accept_job(&mut connection).await,
                "DELETE /v1/jobs/job-1" => {
                    seen.fetch_add(1, Ordering::SeqCst);
                    on_delete(connection).await;
                }
                _ => {
                    open_stream(&mut connection).await;
                    send(
                        &mut connection,
                        "id: 1\ndata: {\"type\":\"token\",\"text\":\"started\"}\n\n",
                    )
                    .await;
                    loop {
                        sleep(Duration::from_secs(5)).await;
                        if connection.write_all(b":\n\n").await.is_err() {
                            return;
                        }
                    }
                }
            }
        }
    })
    .await;
    (client, deletes)
}

#[tokio::test(start_paused = true)]
async fn a_cancel_that_gets_no_answer_is_not_reported_as_cancelled() {
    let (there, deletes) = job_that_goes_on(|connection| async move {
        sleep(Duration::from_secs(3600)).await;
        drop(connection);
    })
    .await;
    let url = there.base_url.clone();
    let (answer, events) = cancel_through(there).await;
    assert_eq!(answer, (202, json!({"state": "cancelling"})));
    let end = unconfirmed(&format!("Could not reach hive 'pc' at {url}: no answer in 20 s"));
    assert_eq!(events, [token("started"), end]);
    // Giving up on the job asks once more
    sleep(Duration::from_secs(1)).await;
    assert_eq!(deletes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_cancel_that_is_refused_or_cut_is_not_reported_as_cancelled() {
    let (there, _) = job_that_goes_on(|connection| async move { drop(connection) }).await;
    let (_, events) = cancel_through(there).await;
    let [_, JobEvent::Failed(error)] = &events[..] else { panic!("{events:?}") };
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert!(error.message.contains("may still run there: Could not reach"), "{error:?}");

    let (there, _) = job_that_goes_on(|mut connection| async move {
        let refusal = head("503 X") + "content-length: 4\r\n\r\nbusy";
        send(&mut connection, &refusal).await;
    })
    .await;
    let (_, events) = cancel_through(there).await;
    let end = unconfirmed("hive 'pc' refused the request (503): busy");
    assert_eq!(events, [token("started"), end]);
}

#[tokio::test(start_paused = true)]
async fn a_stream_lost_after_the_cancel_is_not_reported_as_cancelled() {
    let there = raw_server(|request, mut connection| async move {
        match first_line(&request).as_str() {
            "POST /v1/jobs" => accept_job(&mut connection).await,
            "DELETE /v1/jobs/job-1" => {
                let body = r#"{"state":"cancelling"}"#;
                let head = head("202 Accepted");
                let length = body.len();
                send(&mut connection, &format!("{head}content-length: {length}\r\n\r\n{body}"))
                    .await;
            }
            _ => {
                open_stream(&mut connection).await;
                send(&mut connection, "id: 1\ndata: {\"type\":\"token\",\"text\":\"started\"}\n\n")
                    .await;
                sleep(Duration::from_secs(3600)).await;
            }
        }
    })
    .await;
    let (_, events) = cancel_through(there).await;
    assert_eq!(events, [token("started"), unconfirmed("Lost the connection to hive 'pc'")]);
}

#[tokio::test(start_paused = true)]
async fn a_job_cancelled_while_it_starts_elsewhere_is_not_reported_as_cancelled() {
    // It may have taken the job before it went silent
    let there = raw_server(|_, connection| async move {
        sleep(Duration::from_secs(3600)).await;
        drop(connection);
    })
    .await;
    let message = format!("Could not reach hive 'pc' at {}: no answer in 15 s", there.base_url);
    let jobs = Jobs::default();
    let here = daemon(&jobs, |_| unreachable!()).await;
    let id =
        jobs.start(Policy::ToEnd, move |ctx| async move {
            there.start(&json!({})).await?.relay(&ctx).await
        })
        .unwrap();
    assert_eq!(delete(&here, &id).await.0, 202);
    let end = JobEvent::Failed(JobError::new(ErrorCode::Unavailable, message));
    assert_eq!(stream_of(&here, &id, 0).await, [("1".to_string(), end)]);
}

async fn events_so_far(client: &rbee_jobs::JobClient, id: &str) -> Vec<JobEvent> {
    use futures::StreamExt;
    let answer =
        client.http.get(format!("{}/v1/jobs/{id}/stream", client.base_url)).send().await.unwrap();
    let events = rbee_jobs::sse_events(answer)
        .map(|event| serde_json::from_str(&event.unwrap().data).unwrap());
    events.take_until(sleep(Duration::from_millis(100))).collect().await
}

#[tokio::test]
async fn a_relayed_job_keeps_its_events_and_its_error() {
    let jobs_b = Jobs::default();
    let starter = jobs_b.clone();
    let b = daemon(&jobs_b, move |fail: Value| {
        starter.start(Policy::ToEnd, move |ctx| async move {
            ctx.percent("Loading", 12.5);
            ctx.token("Hi");
            if fail == json!(true) {
                Err(JobError::new(ErrorCode::Conflict, "Model 'x' is in use"))?;
            }
            Ok(json!({"n": 1}))
        })
    })
    .await;
    let jobs_a = Jobs::default();
    let a = daemon(&jobs_a, |_| unreachable!()).await;
    let through_a = |fail: bool| {
        let b = b.clone();
        let id = jobs_a
            .start(Policy::ToEnd, move |ctx| async move {
                b.start(&json!(fail)).await?.relay(&ctx).await
            })
            .unwrap();
        let a = a.clone();
        async move {
            stream_of(&a, &id, 0).await.into_iter().map(|(_, event)| event).collect::<Vec<_>>()
        }
    };
    let loading = JobEvent::Progress { message: "Loading".into(), percent: Some(12.5) };
    assert_eq!(
        through_a(false).await,
        [loading.clone(), token("Hi"), result(json!({"n": 1})), JobEvent::Done]
    );
    let error = JobEvent::Failed(JobError::new(ErrorCode::Conflict, "Model 'x' is in use"));
    assert_eq!(through_a(true).await, [loading, token("Hi"), error]);
}

#[tokio::test]
async fn a_cut_stream_goes_on_where_it_stopped() {
    let seen = Seen::default();
    let log = seen.clone();
    let client = raw_server(move |request, mut connection| {
        let log = log.clone();
        async move {
            if request.starts_with("POST") {
                return accept_job(&mut connection).await;
            }
            open_stream(&mut connection).await;
            let last = request.lines().find_map(|line| line.strip_prefix("last-event-id: ")).unwrap_or("none");
            log.lock().unwrap().push(last.to_string());
            let events = match last {
                "none" => "id: 1\ndata: {\"type\":\"token\",\"text\":\"a\"}\n\nid: 2\ndata: {\"type\":\"tok",
                _ => "id: 2\ndata: {\"type\":\"token\",\"text\":\"b\"}\n\nid: 3\ndata: {\"type\":\"done\"}\n\n",
            };
            send(&mut connection, events).await;
        }
    })
    .await;
    let mut job = client.start(&json!({})).await.unwrap();
    assert_eq!(read_to_end(&mut job).await, (vec![token("a"), token("b")], Ok(())));
    assert_eq!(*seen.lock().unwrap(), ["none", "1"]);
}

#[tokio::test(start_paused = true)]
async fn a_stream_that_stays_cut_is_a_lost_connection() {
    let client = raw_server(|request, mut connection| async move {
        match first_line(&request).as_str() {
            "POST /v1/jobs" => accept_job(&mut connection).await,
            _ => open_stream(&mut connection).await,
        }
    })
    .await;
    let error = client.start(&json!({})).await.unwrap().finish::<Value>(|_| {}).await.unwrap_err();
    assert_eq!(error, ClientError::ConnectionLost { name: "hive 'pc'".into() });
}

#[tokio::test]
async fn characters_split_between_packets_arrive_whole() {
    let client = raw_server(|request, mut connection| async move {
        if request.starts_with("POST") {
            return accept_job(&mut connection).await;
        }
        open_stream(&mut connection).await;
        connection.set_nodelay(true).unwrap();
        for byte in "id: 1\r\ndata: {\"type\":\"token\",\"text\":\"é🐝漢\"}\r\n\r\nid: 2\ndata: {\"type\":\"done\"}\n\n".bytes() {
            connection.write_all(&[byte]).await.unwrap();
            tokio::task::yield_now().await;
        }
    })
    .await;
    let mut job = client.start(&json!({})).await.unwrap();
    assert_eq!(read_to_end(&mut job).await, (vec![token("é🐝漢")], Ok(())));
}

async fn answer_with(text: &'static str) -> ClientError {
    let client =
        raw_server(move |_, mut connection| async move { send(&mut connection, text).await }).await;
    client.start(&json!({})).await.err().unwrap()
}

#[tokio::test]
async fn a_refusal_shows_what_the_server_said() {
    let body = r#"{"error":"token_required","message":"This hive requires RBEE_TOKEN as a bearer token."}"#;
    let jobs = Jobs::default();
    let app = rbee_jobs::routes(jobs, |_: Value| unreachable!())
        .layer(axum::middleware::from_fn(
            move |_: axum::extract::Request, _: axum::middleware::Next| async move {
                (axum::http::StatusCode::UNAUTHORIZED, body)
            },
        ))
        .layer(rbee_jobs::protocol_layer());
    let error = client(serve(app).await).start(&json!({})).await.err().unwrap();
    let message = "This hive requires RBEE_TOKEN as a bearer token.";
    assert_eq!(
        error,
        ClientError::Refused {
            name: "hive 'pc'".into(),
            status: 401,
            code: RefusalCode::Access(AccessCode::TokenRequired),
            message: message.into()
        }
    );
    assert_eq!(error.to_string(), format!("hive 'pc' refused the request (401): {message}"));
}

#[tokio::test]
async fn a_refusal_has_its_code_or_that_of_its_status() {
    let refused = |status: u16, body: &'static str| async move {
        let client = raw_server(move |_, mut connection| async move {
            let head = head(&format!("{status} X"));
            send(&mut connection, &format!("{head}content-length: {}\r\n\r\n{body}", body.len())).await;
        })
        .await;
        let error = client.start(&json!({})).await.err().unwrap();
        (error.code(), error.to_string())
    };
    for code in ErrorCode::ALL {
        let status = code.http_status();
        let message = format!("hive 'pc' refused the request ({status}): no");
        assert_eq!(refused(status, "no").await, (code, message));
    }
    assert_eq!(refused(418, r#"{"error":"conflict","message":"in use"}"#).await.0, ErrorCode::Conflict);
    assert_eq!(refused(401, "no").await.0, ErrorCode::Internal);
}

#[tokio::test]
async fn every_request_has_the_number_of_the_protocol() {
    let seen = Seen::default();
    let log = seen.clone();
    let client = raw_server(move |request, mut connection| {
        let number = request.lines().find_map(|line| line.strip_prefix("x-rbee-protocol: "));
        log.lock().unwrap().push(format!("{} {number:?}", first_line(&request)));
        async move {
            match first_line(&request).as_str() {
                "POST /v1/jobs" => accept_job(&mut connection).await,
                "DELETE /v1/jobs/job-1" => send(&mut connection, &head("500 X")).await,
                _ => {
                    open_stream(&mut connection).await;
                    sleep(Duration::from_secs(5)).await;
                }
            }
        }
    })
    .await;
    let mut job = client.start(&json!({})).await.unwrap();
    job.cancel().await.unwrap_err();
    let number = Some(PROTOCOL.to_string());
    let requests = ["POST /v1/jobs", "GET /v1/jobs/job-1/stream", "DELETE /v1/jobs/job-1"];
    assert_eq!(*seen.lock().unwrap(), requests.map(|request| format!("{request} {number:?}")));
}

#[tokio::test]
async fn a_program_of_another_version_is_named_before_its_answer_is_read() {
    let versions = concat!("and this program ", env!("CARGO_PKG_VERSION"), "; they do not understand each other.");
    let older = "HTTP/1.1 404 X\r\nx-rbee-protocol: 0\r\nx-rbee-version: 0.0.9\r\ncontent-length: 0\r\n\r\n";
    let message = format!("hive 'pc' is version 0.0.9 {versions} Update it with: rbee hive install pc");
    assert_eq!(answer_with(older).await.to_string(), message);
    let newer = "HTTP/1.1 418 X\r\nx-rbee-protocol: 99\r\nx-rbee-version: 9.9.9\r\ncontent-length: 0\r\n\r\n";
    let message = format!("hive 'pc' is version 9.9.9 {versions} Update this one.");
    assert_eq!(answer_with(newer).await.to_string(), message);
}

#[tokio::test]
async fn an_answer_of_another_kind_of_program_is_not_read() {
    let page = "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: 15\r\n\r\n<!doctype html>";
    let error = answer_with(page).await;
    assert!(
        matches!(&error, ClientError::Unreachable { cause, .. } if cause == "something else answers there (200 OK)"),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_server_that_is_not_there_is_unreachable() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let message = client(url.clone()).start(&json!({})).await.err().unwrap().to_string();
    assert!(message.starts_with(&format!("Could not reach hive 'pc' at {url}: ")), "{message}");
    assert!(message.contains("refused"), "{message}");
}

#[tokio::test(start_paused = true)]
async fn a_server_that_does_not_answer_is_unreachable_in_15_s() {
    let deletes = Arc::new(AtomicUsize::new(0));
    for answers_post in [false, true] {
        let deletes = deletes.clone();
        let client = raw_server(move |request, mut connection| {
            let deletes = deletes.clone();
            async move {
                match first_line(&request).as_str() {
                    "POST /v1/jobs" if answers_post => accept_job(&mut connection).await,
                    "DELETE /v1/jobs/job-1" => {
                        deletes.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => sleep(Duration::from_secs(3600)).await,
                }
            }
        })
        .await;
        let started = Instant::now();
        let error = client.start(&json!({})).await.err().unwrap();
        assert!(
            matches!(&error, ClientError::Unreachable { cause, .. } if cause == "no answer in 15 s"),
            "{error:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(16), "{:?}", started.elapsed());
        sleep(Duration::from_secs(1)).await;
    }
    // The job that was accepted is not left behind
    assert_eq!(deletes.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_silent_stream_is_lost_after_30_s() {
    let client = raw_server(|request, mut connection| async move {
        if request.starts_with("POST") {
            return accept_job(&mut connection).await;
        }
        open_stream(&mut connection).await;
        for _ in 0..5 {
            sleep(Duration::from_secs(20)).await;
            send(&mut connection, ":\n\n").await;
        }
        sleep(Duration::from_secs(3600)).await;
    })
    .await;
    let started = Instant::now();
    let error = client.start(&json!({})).await.unwrap().finish::<Value>(|_| {}).await.unwrap_err();
    assert_eq!(error, ClientError::ConnectionLost { name: "hive 'pc'".into() });
    let elapsed = started.elapsed().as_secs();
    assert!((129..=132).contains(&elapsed), "lost after {elapsed} s");
}
