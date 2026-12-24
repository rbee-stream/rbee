//! The CPU worker with an engine that needs no model: it repeats the last message. Used by tools/e2e.sh.

use clap::Parser;
use job_server::JobRegistry;
use llm_worker_rbee::backend::request_queue::{RequestQueue, TokenResponse};
use llm_worker_rbee::{args::CpuArgs, create_router, HttpServer};
use rbee_contract::Input;
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = CpuArgs::parse();
    anyhow::ensure!(std::path::Path::new(&args.model).is_file(), "no model file at {}", args.model);

    let (queue, mut requests) = RequestQueue::new();
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            let text = match request.input {
                Input::Prompt { prompt } => prompt,
                Input::Messages { messages } => messages.last().map(|m| m.content.clone()).unwrap_or_default(),
            };
            for token in ["You", " said: ", &text] {
                let _ = request.response_tx.send(TokenResponse::Token(token.to_string()));
            }
            let _ = request.response_tx.send(TokenResponse::Done);
        }
    });

    let router = create_router(Arc::new(queue), Arc::new(JobRegistry::new()), env_config::worker_api_token());
    HttpServer::new(env_config::worker_bind_addr(args.port), router).await?.run().await?;
    Ok(())
}
