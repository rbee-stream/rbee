//! The worker's HTTP side with an engine that needs no model

use llm_worker_rbee::backend::request_queue::RequestQueue;
use llm_worker_rbee::create_router;
use rbee_contract::{ErrorCode, Input, JobEvent};
use rbee_jobs::{Cancel, ClientError, JobClient};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A worker that repeats the prompt. "wait" makes it wait for the cancel and then take a second to stop; "break"
/// makes it fail. The list has the prompts that reached the engine.
async fn worker(token: &str) -> (JobClient, Arc<Mutex<Vec<String>>>) {
    let (queue, mut requests) = RequestQueue::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        while let Some(request) = requests.blocking_recv() {
            request.answer(|input, config, ctx| {
                let Input::Prompt { prompt } = input else { panic!("not a prompt") };
                log.lock().unwrap().push(prompt.clone());
                ctx.token(format!("{prompt} {}", config.max_tokens));
                anyhow::ensure!(prompt != "break", "The model broke");
                while prompt == "wait" && !ctx.cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if prompt == "wait" {
                    std::thread::sleep(Duration::from_secs(1));
                    log.lock().unwrap().push("stopped".into());
                    anyhow::bail!("cancelled");
                }
                Ok(())
            });
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = JobClient {
        http: JobClient::http(),
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        token: (!token.is_empty()).then(|| token.to_string()),
        name: "worker".into(),
        update: "update".into(),
        version: "test",
    };
    let router = create_router(queue, token.to_string());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (client, seen)
}

fn infer(prompt: &str) -> Value {
    json!({"operation": "infer", "model": "m", "prompt": prompt, "max_tokens": 3})
}

async fn answer(client: &JobClient, prompt: &str) -> (Vec<JobEvent>, Result<(), ClientError>) {
    let mut events = Vec::new();
    let end = client.start(&infer(prompt)).await.unwrap().finish(|event| events.push(event)).await;
    (events, end)
}

fn text(text: &str) -> JobEvent {
    JobEvent::Token { text: text.into() }
}

#[tokio::test]
async fn a_failed_answer_fails_its_job_and_not_the_next() {
    let (client, _) = worker("").await;
    let (events, end) = answer(&client, "break").await;
    assert_eq!(events, [text("break 3")]);
    let Err(ClientError::Failed(error)) = end else { panic!("{end:?}") };
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::Internal, "The model broke"));
    assert_eq!(answer(&client, "hello").await, (vec![text("hello 3")], Ok(())));
}

#[tokio::test]
async fn a_cancelled_job_leaves_the_engine_free() {
    let (client, seen) = worker("").await;
    let mut running = client.start(&infer("wait")).await.unwrap();
    assert_eq!(running.next().await.unwrap(), Some(text("wait 3")));
    let mut waiting = client.start(&infer("never")).await.unwrap();

    // The one that waits ends at once, the one that runs when the engine has let go of it
    assert_eq!(waiting.cancel().await.unwrap(), Cancel::Ended(JobEvent::Cancelled));
    assert_eq!(*seen.lock().unwrap(), ["wait"]);
    assert_eq!(running.cancel().await.unwrap(), Cancel::Ended(JobEvent::Cancelled));
    assert_eq!(*seen.lock().unwrap(), ["wait", "stopped"]);

    assert_eq!(answer(&client, "hello").await, (vec![text("hello 3")], Ok(())));
    assert_eq!(*seen.lock().unwrap(), ["wait", "stopped", "hello"]);
}

#[tokio::test]
async fn a_wrong_request_or_token_is_refused_with_its_reason() {
    let (client, _) = worker("secret").await;
    assert_eq!(answer(&client, "hello").await.1, Ok(()));

    let refused = |error: ClientError| match error {
        ClientError::Refused { status, message, .. } => (status, message),
        other => panic!("{other:?}"),
    };
    let (status, message) =
        refused(client.start(&json!({"operation": "infer"})).await.err().unwrap());
    assert_eq!(status, 400);
    assert!(message.contains("model"), "{message}");

    for (token, reason) in
        [(None, "requires RBEE_TOKEN"), (Some("wrong".to_string()), "not this worker's RBEE_TOKEN")]
    {
        let stranger = JobClient { token, ..client.clone() };
        let (status, message) = refused(stranger.start(&infer("hello")).await.err().unwrap());
        assert_eq!(status, 401);
        assert!(message.contains(reason), "{message}");
    }
    let other_scheme = client.http.post(format!("{}/v1/jobs", client.base_url)).basic_auth("secret", Some("secret"));
    assert_eq!(other_scheme.json(&infer("hello")).send().await.unwrap().status(), 401);
}
