#![allow(dead_code)]

use axum::{serve::ListenerExt, Router};
use rbee_contract::{JobError, JobEvent, PROTOCOL};
use rbee_jobs::{
    protocol_layer, routes, sse_events, Cancel, ClientError, JobClient, Jobs, RemoteJob,
};
use serde_json::{json, Value};
use std::future::Future;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The start of an answer with this status
pub fn head(status: &str) -> String {
    format!("HTTP/1.1 {status}\r\nx-rbee-protocol: {PROTOCOL}\r\nx-rbee-version: 0.0.0\r\nconnection: close\r\n")
}

pub async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    // A small packet must not wait for the acknowledgement of the last one: a paused clock runs away in the meantime.
    let listener = listener.tap_io(|connection| connection.set_nodelay(true).unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

/// A daemon whose every request is answered by `accept`
pub async fn daemon(
    jobs: &Jobs,
    accept: impl Fn(Value) -> Result<String, JobError> + Clone + Send + Sync + 'static,
) -> JobClient {
    client(serve(routes(jobs.clone(), accept).layer(protocol_layer("0.2.0"))).await)
}

pub fn client(base_url: String) -> JobClient {
    JobClient {
        http: JobClient::http(),
        base_url,
        token: None,
        name: "hive 'pc'".into(),
        update: "rbee hive install pc".into(),
        version: "0.2.0",
    }
}

/// A server of raw answers: `answer` gets each request's head and its connection.
pub async fn raw_server<F, W>(answer: W) -> JobClient
where
    F: Future<Output = ()> + Send + 'static,
    W: Fn(String, TcpStream) -> F + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut connection, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 8192];
            let read = connection.read(&mut request).await.unwrap();
            tokio::spawn(answer(
                String::from_utf8_lossy(&request[..read]).into_owned(),
                connection,
            ));
        }
    });
    client(url)
}

pub async fn send(connection: &mut TcpStream, text: &str) {
    connection.write_all(text.as_bytes()).await.unwrap();
}

pub async fn accept_job(connection: &mut TcpStream) {
    let body = json!({"job_id": "job-1", "sse_url": "/v1/jobs/job-1/stream"}).to_string();
    let length = body.len();
    send(
        connection,
        &format!("{}content-type: application/json\r\ncontent-length: {length}\r\n\r\n{body}", head("200 OK")),
    )
    .await;
}

pub async fn open_stream(connection: &mut TcpStream) {
    send(connection, &(head("200 OK") + "content-type: text/event-stream\r\n\r\n")).await;
}

/// Everything a stream gives, up to and with its end
pub async fn read_to_end(job: &mut RemoteJob) -> (Vec<JobEvent>, Result<(), ClientError>) {
    let mut events = Vec::new();
    loop {
        match job.next().await {
            Ok(Some(event)) => events.push(event),
            Ok(None) => return (events, Ok(())),
            Err(error) => return (events, Err(error)),
        }
    }
}

/// (id, event) of a job's stream as any reader gets them, after event `after`
pub async fn stream_of(client: &JobClient, id: &str, after: usize) -> Vec<(String, JobEvent)> {
    use futures::StreamExt;
    let url = format!("{}/v1/jobs/{id}/stream", client.base_url);
    let answer =
        client.http.get(url).header("last-event-id", after.to_string()).send().await.unwrap();
    assert_eq!(answer.status(), 200);
    let events = sse_events(answer).map(|event| event.unwrap());
    events.map(|event| (event.id, serde_json::from_str(&event.data).unwrap())).collect().await
}

pub async fn delete(client: &JobClient, id: &str) -> (u16, Value) {
    let answer =
        client.http.delete(format!("{}/v1/jobs/{id}", client.base_url)).send().await.unwrap();
    (answer.status().as_u16(), answer.json().await.unwrap())
}

pub fn ended(cancel: Option<Cancel>) -> JobEvent {
    match cancel {
        Some(Cancel::Ended(end)) => end,
        other => panic!("not ended: {other:?}"),
    }
}

pub fn progress(message: &str) -> JobEvent {
    JobEvent::Progress { message: message.into(), percent: None }
}

pub fn token(text: &str) -> JobEvent {
    JobEvent::Token { text: text.into() }
}

pub fn result(value: Value) -> JobEvent {
    JobEvent::Result { value }
}
