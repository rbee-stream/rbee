//! The CPU worker with an engine that needs no model: it repeats the last message. Used by tools/e2e.sh.

use clap::Parser;
use llm_worker_rbee::backend::request_queue::RequestQueue;
use llm_worker_rbee::settings::Settings;
use llm_worker_rbee::{args::CpuArgs, create_router, HttpServer};
use rbee_contract::Input;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = CpuArgs::parse();
    let settings = Settings::from_env(args.port)?;
    anyhow::ensure!(std::path::Path::new(&args.model).is_file(), "no model file at {}", args.model);

    let (queue, mut requests) = RequestQueue::new();
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            request.answer(|input, _, ctx| {
                let text = match input {
                    Input::Prompt { prompt } => prompt,
                    Input::Messages { messages } => messages.last().map(|m| m.content.clone()).unwrap_or_default(),
                };
                ["You", " said: ", &text].into_iter().for_each(|token| ctx.token(token));
                Ok(())
            });
        }
    });

    let router = create_router(queue, settings.token);
    HttpServer::new(settings.addr, router).await?.run().await?;
    Ok(())
}
