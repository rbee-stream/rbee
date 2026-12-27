//! The MCP server: an AI assistant on this computer can do here what a person does with `rbee`, except starting and
//! stopping this queen.
//!
//! All work is a job of the queen. A call answers when its job ends, or tells after [`PATIENCE`] how to go on waiting:
//! clients give up on a call after a minute or so, and a download takes longer.

use crate::QueenState;
use axum::{
    body::Body,
    extract::{ConnectInfo, Request},
    response::Response,
    routing::{any, MethodRouter},
};
use futures::{pin_mut, StreamExt};
use rbee_contract::{
    AccessCode, Backend, ChatMessage, Finish, InferReport, InferRequest, Input, JobEvent, Refusal, Role, Sampling,
};
use rbee_control::{hives, models, workers};
use rbee_daemon::Access;
use rbee_jobs::{refusal, Cancel, JobCtx, Jobs, Policy};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, Implementation, ProgressNotificationParam, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{schemars, tool, tool_handler, tool_router, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{sleep_until, Instant};

/// How long a call waits for its job
const PATIENCE: Duration = Duration::from_secs(45);

const INSTRUCTIONS: &str = "rbee runs language models on this person's own machines. This is its queen, which knows all \
machines. Each machine has a hive, which has the models that were downloaded there and the workers that run. A worker \
has one model on one device, and only a model with a worker that is ready can answer.

Call `status` first. To use a new model: `download_model`, then `start_worker`, then `ask`. To use a new machine: \
`install_hive`, for which ssh from this computer to it must work without a password. `localhost` is this computer.

Long work goes on when a call ends before it does. The answer then has a job id for `wait_for_job`.";

/// The MCP server of one queen
#[derive(Clone)]
pub(crate) struct Mcp {
    state: QueenState,
    jobs: Jobs,
}

/// Answers requests of programs on this computer. Its tools start programs on every machine that ssh reaches, so a key
/// that was given to another computer to use the models does not open it.
pub(crate) fn mcp_server(access: Access, state: QueenState, jobs: Jobs) -> MethodRouter {
    // Without sessions. It takes only a name of loopback in Host.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_cancellation_token(state.stopping.clone());
    let mcp = Mcp { state, jobs };
    let server = StreamableHttpService::new(move || Ok(mcp.clone()), Arc::new(NeverSessionManager::default()), config);
    any(|request: Request| async move {
        check_caller(&access, &request)?;
        Ok::<_, Response>(server.handle(request).await.map(Body::new))
    })
}

fn check_caller(access: &Access, request: &Request) -> Result<(), Response> {
    access.refuse_websites(request.headers())?;
    let caller = request.extensions().get::<ConnectInfo<SocketAddr>>();
    if caller.is_some_and(|ConnectInfo(address)| address.ip().to_canonical().is_loopback()) {
        return Ok(());
    }
    let message = "The MCP server of a queen is only for programs on its own computer, which use http://localhost.";
    Err(refusal(Refusal::new(AccessCode::HostNotAllowed, message)))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OnMachine {
    /// Name of the machine in `status`. `localhost` is this computer
    machine: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewMachine {
    /// Name of the machine in `status`, or its name for ssh (see `ssh_machines`)
    machine: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddMachine {
    /// The name that it gets
    machine: String,
    /// Address of its hive, such as http://192.168.1.100:7835
    url: String,
    /// Its name for ssh, when that is another one
    ssh: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DownloadModel {
    /// Name of the machine in `status`. `localhost` is this computer
    machine: String,
    /// A repository of GGUF files on Hugging Face, `org/repo`, or one file there, `org/repo:file.gguf`
    model: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeleteModel {
    /// Name of the machine in `status`. `localhost` is this computer
    machine: String,
    /// Id of the model in `status`
    model: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StartWorker {
    /// Name of the machine in `status`. `localhost` is this computer
    machine: String,
    /// Id of a model that is on that machine
    model: String,
    /// The kind of device: `cuda`, `metal`, `rocm` or `cpu`. Left out, the hive chooses the best that the machine has
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    backend: Option<Backend>,
    /// `index` of the device in `status`, among those of its backend. Needs `backend`
    device: Option<u32>,
    /// Most tokens of a prompt and its answer together. More takes more memory
    context: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StopWorker {
    /// Name of the machine in `status`. `localhost` is this computer
    machine: String,
    /// Id of the worker in `status`
    worker_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WorkerProgram {
    /// Name of the machine in `status`. `localhost` is this computer
    machine: String,
    /// `cuda`, `metal`, `rocm` or `cpu`
    #[schemars(with = "String")]
    backend: Backend,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Ask {
    /// Id of a model that has a ready worker
    model: String,
    prompt: String,
    /// What the model must keep to in its answer
    system: Option<String>,
    /// Only a worker on this machine may answer
    machine: Option<String>,
    /// Only this worker may answer
    worker_id: Option<String>,
    max_tokens: Option<u32>,
    temperature: Option<f32>,
    top_p: Option<f32>,
    top_k: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OfJob {
    /// From the answer of a call that ended before its work
    job_id: String,
}

type Call = RequestContext<RoleServer>;

#[tool_router]
impl Mcp {
    #[tool(
        description = "All machines with their devices, models, workers and worker programs, as they are now",
        annotations(read_only_hint = true)
    )]
    async fn status(&self) -> CallToolResult {
        self.state.machines.look_again().await;
        result(&self.state.machines.snapshot())
    }

    #[tool(
        description = "The names in the ssh settings of this computer of machines that rbee does not use yet",
        annotations(read_only_hint = true)
    )]
    fn ssh_machines() -> CallToolResult {
        hives::unlisted_hosts().map_or_else(|error| failed(format!("{error:#}")), |names| result(&names))
    }

    #[tool(
        description = "Download a model to a machine. Goes on with a download that was cut off",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn download_model(
        &self,
        Parameters(DownloadModel { machine, model }): Parameters<DownloadModel>,
        call: Call,
    ) -> CallToolResult {
        self.run(call, |job| async move {
            models::download(&machine, model, job.cancel.cancelled(), &mut |text| job.progress(text)).await
        })
        .await
    }

    #[tool(description = "Delete a model from a machine, or end its download", annotations(destructive_hint = true))]
    async fn delete_model(
        &self,
        Parameters(DeleteModel { machine, model }): Parameters<DeleteModel>,
        call: Call,
    ) -> CallToolResult {
        self.run(call, |_| async move { models::remove(&machine, model).await }).await
    }

    #[tool(
        description = "Start a worker, which loads a model that is on the machine and can then answer. It runs until \
                       `stop_worker`, also after a restart of its hive",
        annotations(destructive_hint = false)
    )]
    async fn start_worker(&self, Parameters(worker): Parameters<StartWorker>, call: Call) -> CallToolResult {
        let StartWorker { machine, model, backend, device, context } = worker;
        self.run(call, move |job| async move {
            let cancelled = job.cancel.cancelled();
            workers::spawn(&machine, model, backend, device, context, cancelled, &mut |text| job.progress(text)).await
        })
        .await
    }

    #[tool(
        description = "Stop a worker, which frees its memory. Takes one that failed off the list",
        annotations(destructive_hint = true)
    )]
    async fn stop_worker(
        &self,
        Parameters(StopWorker { machine, worker_id }): Parameters<StopWorker>,
        call: Call,
    ) -> CallToolResult {
        self.run(call, |_| async move { workers::stop(&machine, worker_id).await }).await
    }

    #[tool(
        description = "Download the worker program for a kind of device. `start_worker` does this by itself",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn install_worker_program(
        &self,
        Parameters(WorkerProgram { machine, backend }): Parameters<WorkerProgram>,
        call: Call,
    ) -> CallToolResult {
        self.run(call, move |job| async move {
            workers::install(&machine, backend, job.cancel.cancelled(), &mut |text| job.progress(text)).await
        })
        .await
    }

    #[tool(description = "Delete the worker program for a kind of device", annotations(destructive_hint = true))]
    async fn delete_worker_program(
        &self,
        Parameters(WorkerProgram { machine, backend }): Parameters<WorkerProgram>,
        call: Call,
    ) -> CallToolResult {
        self.run(call, move |_| async move { workers::uninstall(&machine, backend).await }).await
    }

    #[tool(
        description = "Let a model answer. It knows only this prompt, not what was asked before",
        annotations(read_only_hint = true)
    )]
    async fn ask(&self, Parameters(ask): Parameters<Ask>, call: Call) -> CallToolResult {
        let Ask { model, prompt, system, machine, worker_id, max_tokens, temperature, top_p, top_k } = ask;
        let system = system.map(|content| ChatMessage { role: Role::System, content });
        let messages = system.into_iter().chain([ChatMessage { role: Role::User, content: prompt }]).collect();
        let sampling = Sampling { max_tokens, temperature, top_p, top_k, ..Default::default() };
        let request = InferRequest { model, input: Input::Messages { messages }, sampling };
        let state = self.state.clone();
        self.run(call, |job| async move {
            let machine = machine.map(|name| hives::own_name(&name)).transpose()?;
            let on_event = |event| crate::job_router::tell(&job, event);
            Ok(state.infer(request, machine.as_deref(), worker_id.as_deref(), &job.cancel, on_event).await?)
        })
        .await
    }

    #[tool(
        description = "Install a hive on another machine over ssh, or update the one that it has, and start it. The \
                       machine is in `status` after that",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn install_hive(&self, Parameters(NewMachine { machine }): Parameters<NewMachine>, call: Call) -> CallToolResult {
        self.change(call, |job| async move {
            hives::install_and_start(&machine, None, &mut |text| job.progress(text)).await
        })
        .await
    }

    #[tool(
        description = "Start the hive of a machine, over ssh when it is another one. Puts the machine in `status`",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn start_hive(&self, Parameters(NewMachine { machine }): Parameters<NewMachine>, call: Call) -> CallToolResult {
        self.change(call, |job| async move {
            hives::start(&machine, &mut |text| job.progress(text)).await
        })
        .await
    }

    #[tool(description = "Stop the hive of a machine and its workers", annotations(destructive_hint = true))]
    async fn stop_hive(&self, Parameters(OnMachine { machine }): Parameters<OnMachine>, call: Call) -> CallToolResult {
        self.change(call, |job| async move {
            hives::stop(&machine, &mut |text| job.progress(text)).await
        })
        .await
    }

    #[tool(
        description = "Stop the hive of a machine and start it with its settings of now. Its workers start again too, \
                       with other ids",
        annotations(destructive_hint = true)
    )]
    async fn restart_hive(&self, Parameters(OnMachine { machine }): Parameters<OnMachine>, call: Call) -> CallToolResult {
        self.change(call, |job| async move {
            hives::restart(&machine, &mut |text| job.progress(text)).await
        })
        .await
    }

    #[tool(
        description = "Ask a machine itself, over ssh when it is another one, whether its hive runs, where, and where \
                       its log is. For a machine that is offline in `status`",
        annotations(read_only_hint = true)
    )]
    async fn hive_status(&self, Parameters(NewMachine { machine }): Parameters<NewMachine>, call: Call) -> CallToolResult {
        self.change(call, |_| async move { hives::status(&machine).await }).await
    }

    #[tool(
        description = "Stop the hive of a machine, remove its program and take the machine off the list. The answer is \
                       what stays there, such as its models",
        annotations(destructive_hint = true)
    )]
    async fn uninstall_hive(&self, Parameters(OnMachine { machine }): Parameters<OnMachine>, call: Call) -> CallToolResult {
        self.change(call, |job| async move {
            hives::uninstall(&machine, &mut |text| job.progress(text)).await
        })
        .await
    }

    #[tool(
        description = "The code with which the person can use the hive of a machine from the website rbee.stream",
        annotations(read_only_hint = true)
    )]
    async fn pairing_code(&self, Parameters(OnMachine { machine }): Parameters<OnMachine>, call: Call) -> CallToolResult {
        self.change(call, |_| async move { hives::pairing_code(&machine).await }).await
    }

    #[tool(
        description = "Put a machine on the list whose hive has no token. For one with a token the person runs \
                       `rbee hive add` in a terminal, which asks for it. `start_hive` needs neither when ssh works",
        annotations(destructive_hint = false)
    )]
    async fn add_machine(
        &self,
        Parameters(AddMachine { machine, url, ssh }): Parameters<AddMachine>,
        call: Call,
    ) -> CallToolResult {
        self.change(call, |_| async move {
            // It would lose its token.
            if hives::list()?.iter().any(|listed| listed.name == machine) {
                anyhow::bail!("'{machine}' is on the list already. Take it off first with `remove_machine`");
            }
            hives::add(&machine, &url, ssh, None).map(drop)
        })
        .await
    }

    #[tool(
        description = "Take a machine off the list. Changes nothing on the machine",
        annotations(destructive_hint = true)
    )]
    async fn remove_machine(&self, Parameters(OnMachine { machine }): Parameters<OnMachine>, call: Call) -> CallToolResult {
        self.change(call, |_| async move { hives::remove(&machine).map(drop) }).await
    }

    #[tool(
        description = "Go on waiting for work that was not done when its call ended",
        annotations(read_only_hint = true)
    )]
    async fn wait_for_job(&self, Parameters(OfJob { job_id }): Parameters<OfJob>, call: Call) -> CallToolResult {
        // The end of this call is not that of the job.
        tokio::select! {
            answer = self.wait(&job_id, &call) => answer,
            () = call.ct.cancelled() => failed("Cancelled"),
        }
    }

    #[tool(description = "Stop work that goes on", annotations(destructive_hint = true))]
    async fn cancel_job(&self, Parameters(OfJob { job_id }): Parameters<OfJob>, call: Call) -> CallToolResult {
        match self.jobs.cancel(&job_id).await {
            None => unknown_job(&job_id),
            Some(Cancel::Cancelling) => said("It is stopping"),
            Some(Cancel::Ended(JobEvent::Cancelled)) => said("Stopped"),
            // It ended by itself before that.
            Some(Cancel::Ended(_)) => self.wait(&job_id, &call).await,
        }
    }
}

#[tool_handler]
impl ServerHandler for Mcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("rbee", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

impl Mcp {
    /// Do `work` as a job and answer with its end, or with its id when that takes long. The end of the call before that
    /// cancels it.
    async fn run<T, F, W>(&self, call: Call, work: W) -> CallToolResult
    where
        T: Serialize,
        F: Future<Output = anyhow::Result<T>> + Send + 'static,
        W: FnOnce(JobCtx) -> F + Send + 'static,
    {
        let id = match self.jobs.start(Policy::ToEnd, work) {
            Ok(id) => id,
            Err(error) => return failed(error),
        };
        tokio::select! {
            answer = self.wait(&id, &call) => answer,
            () = call.ct.cancelled() => {
                self.jobs.cancel(&id).await;
                failed("Cancelled")
            }
        }
    }

    /// [`Mcp::run`] for work on a hive or the list, which does not look at a cancel itself. `status` knows of the change
    /// after it.
    async fn change<T, F, W>(&self, call: Call, work: W) -> CallToolResult
    where
        T: Serialize + Send,
        F: Future<Output = anyhow::Result<T>> + Send + 'static,
        W: FnOnce(JobCtx) -> F + Send + 'static,
    {
        let machines = self.state.machines.clone();
        self.run(call, |job| async move {
            let cancel = job.cancel.clone();
            let done = cancel.run_until_cancelled(work(job)).await;
            machines.look_again().await;
            done.unwrap_or_else(|| anyhow::bail!("Cancelled"))
        })
        .await
    }

    async fn wait(&self, id: &str, call: &Call) -> CallToolResult {
        let Some(events) = self.jobs.events(id, 0) else { return unknown_job(id) };
        pin_mut!(events);
        let late = sleep_until(Instant::now() + PATIENCE);
        pin_mut!(late);
        let (mut text, mut newest, mut value) = (String::new(), String::new(), Value::Null);
        loop {
            let event = tokio::select! {
                event = events.next() => event,
                () = &mut late => {
                    let newest = if newest.is_empty() { newest } else { format!(" Its last news: {newest}.") };
                    return said(format!(
                        "This goes on.{newest} Call `wait_for_job` with the job_id {id} for its end, or `cancel_job` to \
                         stop it."
                    ));
                }
            };
            match event {
                Some((number, JobEvent::Progress { message, percent })) => {
                    newest = match percent {
                        Some(percent) => format!("{message} ({percent:.0}%)"),
                        None => message,
                    };
                    tell(call, number, &newest).await;
                }
                Some((_, JobEvent::Token { text: more })) => text += &more,
                Some((_, JobEvent::Result { value: result })) => value = result,
                Some((_, JobEvent::Done)) => return done(text, value),
                Some((_, JobEvent::Failed(error))) => return failed(error),
                Some((_, JobEvent::Cancelled)) | None => return failed("Cancelled"),
            }
        }
    }
}

/// Tell a client that asked for it what goes on. `number` must rise.
async fn tell(call: &Call, number: usize, message: &str) {
    let Some(token) = call.meta.get_progress_token() else { return };
    let news = ProgressNotificationParam::new(token, number as f64).with_message(message);
    // One that does not listen any more ends the call.
    let _ = call.peer.notify_progress(news).await;
}

/// The answer of a job: the text that a model gave, or else its result
fn done(text: String, value: Value) -> CallToolResult {
    match serde_json::from_value::<InferReport>(value.clone()) {
        Ok(InferReport { finish: Finish::Length, completion_tokens, .. }) => CallToolResult::success(vec![
            ContentBlock::text(text),
            ContentBlock::text(format!("(Cut off after {completion_tokens} tokens. More are possible with max_tokens)")),
        ]),
        Ok(_) => said(text),
        Err(_) => match value {
            Value::Null => said("Done"),
            Value::String(text) => said(text),
            value => result(&value),
        },
    }
}

fn result(value: &impl Serialize) -> CallToolResult {
    serde_json::to_string(value).map_or_else(failed, said)
}

fn said(text: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text)])
}

fn failed(why: impl ToString) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(why.to_string())])
}

fn unknown_job(id: &str) -> CallToolResult {
    failed(format!("The queen has no job {id}. It keeps one for 10 minutes after its end."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_docs_have_every_tool_and_no_other() {
        let page = include_str!("../../../../frontend/apps/user-docs/app/mcp/page.md");
        let rows = page.lines().filter_map(|line| line.strip_prefix("| `")?.split_once('`'));
        let mut documented: Vec<&str> = rows.map(|(name, _)| name).collect();
        documented.sort_unstable();
        let tools = Mcp::tool_router().list_all();
        let mut tools: Vec<&str> = tools.iter().map(|tool| &*tool.name).collect();
        tools.sort_unstable();
        assert_eq!(documented, tools);
    }
}
