//! Calls the function for a command and prints what it gives

use anyhow::{Context, Result};
use nix::sys::termios::{tcgetattr, tcsetattr, LocalFlags, SetArg};
use rbee_contract::{
    ChatMessage, Finish, InferReport, InferRequest, Input, QueenRequest, QueenSnapshot, Role, Sampling,
};
use rbee_daemon::{Status, STOPPED};
use serde::Serialize;
use serde_json::json;
use std::io::{self, stderr, stdin, stdout, BufRead, IsTerminal, Write};
use std::process::ExitCode;
use tokio::signal::unix::{signal, SignalKind};

use super::text;
use super::{Command, HiveAction, ModelAction, QueenAction, WorkerAction};
use crate::{hives, infer, models, queen, workers, Tell};

#[tokio::main]
pub(crate) async fn run(command: Command, json: bool) -> Result<ExitCode> {
    tracing_subscriber::fmt().with_writer(stderr).with_env_filter(crate::log_filter("warn")?).init();
    let show = Show { json };
    match command {
        Command::Status => {
            let state = queen::machines().await?;
            show.result(&state, text::machines)?;
            if needs_worker(&state) {
                tell("No connected machine has a worker. Start one with: rbee worker spawn --model <model>");
            }
        }
        Command::Queen { action } => return queen(action, show).await,
        Command::Hive { action } => return hive(action, show).await,
        Command::Worker { hive_id, action } => worker(&hive_id, action, show).await?,
        Command::Model { hive_id, action } => model(&hive_id, action, show).await?,
        Command::Infer { hive_id, model, prompt, max_tokens, temperature, top_p, top_k, worker_id } => {
            let sampling = Sampling { max_tokens, temperature, top_p, top_k, ..Default::default() };
            let request = InferRequest { model, input: question(prompt), sampling };
            let request = QueenRequest::Infer { request, hive_id, worker_id };
            let mut answer = Answer { json, text: String::new(), out: stdout() };
            let outcome = infer::infer(request, interrupted(), |text| answer.add(text), &mut tell).await;
            answer.end(outcome, &mut tell)?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A question gets the form in which the model learned to answer one.
fn question(text: String) -> Input {
    Input::Messages { messages: vec![ChatMessage { role: Role::User, content: text }] }
}

async fn queen(action: QueenAction, show: Show) -> Result<ExitCode> {
    match action {
        QueenAction::Start => show.status(&queen::start(&mut tell).await?),
        QueenAction::Restart => show.status(&queen::restart(&mut tell).await?),
        QueenAction::Status => show.status(&queen::status().await?),
        QueenAction::Stop => queen::stop(&mut tell).await.map(|()| ExitCode::SUCCESS),
    }
}

async fn hive(action: HiveAction, show: Show) -> Result<ExitCode> {
    match action {
        HiveAction::List => show.result(&hives::list()?, |machines| text::listed(machines))?,
        HiveAction::Add { name, url, ssh } => {
            let token = read_token().await?;
            let with = if token.is_some() { "with" } else { "without" };
            let did = if hives::add(&name, &url, ssh, token)? { "Changed" } else { "Added" };
            tell(&format!("{did} '{name}', {with} a token. `rbee status` tells whether the queen reaches it."));
        }
        HiveAction::Remove { name } => {
            hives::remove(&name)?;
            tell(&format!("Removed '{name}'"));
        }
        HiveAction::Start { name } => show.result(&hives::start(&name, &mut tell).await?, text::running)?,
        HiveAction::Stop { name } => hives::stop(&name, &mut tell).await?,
        HiveAction::Restart { name } => match hives::restart(&name, &mut tell).await? {
            Some(running) => show.result(&running, text::running)?,
            None => tell(&format!("It runs again. `rbee hive start {name}` puts it on the list")),
        },
        HiveAction::Status { name } => return show.status(&hives::status(&name).await?),
        HiveAction::PairCode { name } => {
            let code = hives::pairing_code(&name).await?;
            show.result(&json!({ "code": code }), |_| code.clone())?;
        }
        HiveAction::Install { name, binary, start: true } => {
            let running = hives::install_and_start(&name, binary.as_deref(), &mut tell).await?;
            show.result(&running, text::running)?;
        }
        HiveAction::Install { name, binary, start: false } => {
            let (version, runs) = hives::install(&name, binary.as_deref(), &mut tell).await?;
            show.result(&json!({ "version": version, "runs": runs }), |_| format!("'{name}' has {version}"))?;
            tell(&match runs {
                true => "Its hive runs again, with this version".to_string(),
                false => format!("Start it with: rbee hive start {name}"),
            });
        }
        HiveAction::Uninstall { name } => {
            let left = hives::uninstall(&name, &mut tell).await?;
            tell(&format!("'{name}' has no rbee-hive any more"));
            if !left.is_empty() {
                tell(&format!("These stay on '{name}'. Remove them there when you do not need them:"));
            }
            show.result(&json!({ "left": left }), |_| left.join("\n"))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

async fn worker(hive: &str, action: WorkerAction, show: Show) -> Result<()> {
    match action {
        WorkerAction::Installed => show.result(&workers::installed(hive).await?, |list| text::programs(&list.workers)),
        WorkerAction::Install { backend } => {
            let program = workers::install(hive, backend, interrupted(), &mut tell).await?;
            show.result(&program, |program| text::programs(std::slice::from_ref(program)))
        }
        WorkerAction::Remove { backend } => {
            workers::uninstall(hive, backend).await?;
            tell(&format!("Removed the {backend} worker"));
            Ok(())
        }
        WorkerAction::Spawn { model, worker, device, context } => {
            let spawned = workers::spawn(hive, model, worker, device, context, interrupted(), &mut tell).await?;
            show.result(&spawned, |spawned| spawned.worker_id.clone())
        }
        WorkerAction::List => show.result(&workers::list(hive).await?, |list| text::workers(&list.workers)),
        WorkerAction::Stop { worker_id } => {
            workers::stop(hive, worker_id.clone()).await?;
            tell(&format!("Stopped {worker_id}"));
            Ok(())
        }
    }
}

async fn model(hive: &str, action: ModelAction, show: Show) -> Result<()> {
    match action {
        ModelAction::Download { model } => {
            let model = models::download(hive, model, interrupted(), &mut tell).await?;
            show.result(&model, |model| text::models(std::slice::from_ref(model)))
        }
        ModelAction::List => show.result(&models::list(hive).await?, |list| text::models(&list.models)),
        ModelAction::Get { id } => {
            show.result(&models::get(hive, &id).await?, |model| text::models(std::slice::from_ref(model)))
        }
        ModelAction::Remove { id } => {
            models::remove(hive, id.clone()).await?;
            tell(&format!("Removed {id}"));
            Ok(())
        }
    }
}

/// For everything that is not a result
fn tell(text: &str) {
    // Nobody reads it when it can not be written.
    let _ = writeln!(stderr(), "{text}");
}

/// The form of the results
#[derive(Clone, Copy)]
struct Show {
    json: bool,
}

impl Show {
    fn result<T: Serialize>(self, result: &T, text: impl FnOnce(&T) -> String) -> Result<()> {
        let text = if self.json { serde_json::to_string_pretty(result)? } else { text(result) };
        if !text.is_empty() {
            writeln!(stdout(), "{text}")?;
        }
        Ok(())
    }

    /// Has the exit code that the daemon's own command gives.
    fn status(self, status: &Status) -> Result<ExitCode> {
        self.result(status, text::status)?;
        Ok(match status {
            Status::Stopped => ExitCode::from(STOPPED as u8),
            Status::Running { .. } | Status::Starting { .. } => ExitCode::SUCCESS,
        })
    }
}

/// Prints an answer: at once, or as JSON when it is complete
struct Answer<Out> {
    json: bool,
    text: String,
    out: Out,
}

impl<Out: Write> Answer<Out> {
    fn add(&mut self, text: &str) -> io::Result<()> {
        self.text += text;
        if self.json {
            return Ok(());
        }
        write!(self.out, "{text}")?;
        self.out.flush()
    }

    fn end(mut self, outcome: Result<InferReport>, tell: Tell<'_>) -> Result<()> {
        let unfinished = !self.json && !self.text.is_empty() && !self.text.ends_with('\n');
        let line_ended = if unfinished { writeln!(self.out) } else { Ok(()) };
        let InferReport { finish, prompt_tokens, completion_tokens } = outcome?;
        line_ended?;
        if self.json {
            let answer = json!({
                "text": self.text,
                "finish": finish,
                "prompt_tokens": prompt_tokens,
                "completion_tokens": completion_tokens,
            });
            writeln!(self.out, "{answer:#}")?;
        } else if finish == Finish::Length {
            tell(&format!("The answer was cut off after {completion_tokens} tokens. More are possible with --max-tokens"));
        }
        Ok(())
    }
}

/// Completes at Ctrl+C. The next one ends this program without waiting for the cancel.
async fn interrupted() {
    if tokio::signal::ctrl_c().await.is_err() {
        return std::future::pending().await;
    }
    tell("\nCancelling");
    tokio::spawn(async {
        let _ = tokio::signal::ctrl_c().await;
        std::process::exit(130);
    });
}

/// Whether the machines that the queen reaches have no worker. What runs on the others is not known.
fn needs_worker(state: &QueenSnapshot) -> bool {
    let online: Vec<_> = state.machines.iter().filter_map(text::online).collect();
    !online.is_empty() && online.iter().all(|snapshot| snapshot.workers.is_empty())
}

/// The first line of stdin; `None` when that is empty. At a terminal it asks, and does not show what is typed.
async fn read_token() -> Result<Option<String>> {
    let input = stdin();
    if !input.is_terminal() {
        return first_line(input.lock());
    }
    // They would end this program with a terminal that shows nothing.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut quit = signal(SignalKind::quit())?;
    let mut terminate = signal(SignalKind::terminate())?;
    write!(stderr(), "Token of the hive (empty when it has none): ")?;
    let shown = tcgetattr(&input)?;
    let mut hidden = shown.clone();
    hidden.local_flags.remove(LocalFlags::ECHO);
    tcsetattr(&input, SetArg::TCSAFLUSH, &hidden)?;
    let typed = tokio::task::spawn_blocking(|| first_line(stdin().lock()));
    let token = tokio::select! {
        token = typed => Ok(token?),
        _ = interrupt.recv() => Err(SignalKind::interrupt()),
        _ = quit.recv() => Err(SignalKind::quit()),
        _ = terminate.recv() => Err(SignalKind::terminate()),
    };
    tcsetattr(&input, SetArg::TCSAFLUSH, &shown)?;
    writeln!(stderr())?;
    // The end of the runtime would wait for the line.
    token.unwrap_or_else(|signal| std::process::exit(128 + signal.as_raw_value()))
}

fn first_line(mut input: impl BufRead) -> Result<Option<String>> {
    let mut line = String::new();
    input.read_line(&mut line).context("Could not read the token")?;
    Ok(Some(line.trim().to_string()).filter(|token| !token.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::tests::working;
    use rbee_contract::{Backend, HiveSnapshot, MachineSource, MachineState, MachineStatus, WorkerInfo, WorkerKind};
    use rbee_contract::{ErrorCode, JobError, WorkerState};
    use rbee_jobs::JobCtx;
    use serde_json::Value;
    use std::future::Future;

    /// What `rbee infer` prints on stdout and what it tells, for an answer with this `work`
    async fn answer<F>(json: bool, work: fn(JobCtx) -> F) -> (String, Vec<String>, Result<()>)
    where
        F: Future<Output = Result<Value>> + Send + 'static,
    {
        let queen = working(work).await;
        let (mut out, mut told) = (Vec::new(), Vec::new());
        let mut tell = |text: &str| told.push(text.to_string());
        let mut answer = Answer { json, text: String::new(), out: &mut out };
        let never = std::future::pending();
        let outcome = infer::infer_with(&queen, QueenRequest::Other, never, |text| answer.add(text), &mut tell).await;
        let outcome = answer.end(outcome, &mut tell);
        (String::from_utf8(out).unwrap(), told, outcome)
    }

    #[tokio::test]
    async fn an_answer_is_only_its_text_on_stdout() {
        let work = |ctx: JobCtx| async move {
            ctx.progress("Waiting for a worker");
            ctx.token("Hello,");
            ctx.token(" world");
            Ok(json!({"finish": "length", "prompt_tokens": 1, "completion_tokens": 2}))
        };
        let (out, told, outcome) = answer(false, work).await;
        outcome.unwrap();
        assert_eq!(out, "Hello, world\n");
        assert_eq!(told[0], "Waiting for a worker");
        assert!(told[1].contains("after 2 tokens"), "{told:?}");

        let (out, ..) = answer(true, work).await;
        let expected = json!({"text": "Hello, world", "finish": "length", "prompt_tokens": 1, "completion_tokens": 2});
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), expected);
    }

    #[tokio::test]
    async fn a_broken_answer_is_an_error_after_its_text() {
        let work = |ctx: JobCtx| async move {
            ctx.token("partial");
            Err(JobError::new(ErrorCode::Internal, "the worker crashed").into())
        };
        let (out, _, outcome) = answer(false, work).await;
        assert_eq!(out, "partial\n");
        assert_eq!(outcome.unwrap_err().to_string(), "the worker crashed");
        let (out, ..) = answer(true, work).await;
        assert_eq!(out, "");
    }

    #[tokio::test]
    async fn an_answer_that_can_not_be_written_is_cancelled_and_an_error() {
        /// Takes this many bytes, as a pipe whose reader ends
        struct Closes(usize);
        impl Write for Closes {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0 = self.0.checked_sub(bytes.len()).ok_or(io::ErrorKind::BrokenPipe)?;
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let queen = working(|ctx: JobCtx| async move {
            ctx.token("Hello,");
            ctx.token(" world\n");
            ctx.cancel.cancelled().await;
            anyhow::bail!("stopped")
        })
        .await;
        let mut answer = Answer { json: false, text: String::new(), out: Closes(8) };
        let mut told = tell;
        let never = std::future::pending();
        let work = infer::infer_with(&queen, QueenRequest::Other, never, |text| answer.add(text), &mut told);
        let outcome = tokio::time::timeout(std::time::Duration::from_secs(10), work).await.expect("it goes on");
        assert_eq!(format!("{:#}", answer.end(outcome, &mut tell).unwrap_err()), "Could not write the answer: broken pipe");
    }

    #[test]
    fn a_question_is_a_message_of_the_user() {
        let sent = serde_json::to_value(question("Why?".into())).unwrap();
        assert_eq!(sent, json!({"messages": [{"role": "user", "content": "Why?"}]}));
    }

    #[test]
    fn a_token_is_one_line() {
        assert_eq!(first_line(&b" made-up \nmore"[..]).unwrap().as_deref(), Some("made-up"));
        assert_eq!(first_line(&b"\n"[..]).unwrap(), None);
        assert_eq!(first_line(&b""[..]).unwrap(), None);
    }

    #[test]
    fn a_worker_is_missed_only_on_machines_that_are_reached() {
        let needs = |states: &[MachineState]| {
            let machine = |state: &MachineState| MachineStatus {
                name: "gpu".into(),
                url: None,
                source: MachineSource::File,
                state: state.clone(),
            };
            needs_worker(&QueenSnapshot { machines: states.iter().map(machine).collect() })
        };
        let online = |workers| MachineState::Online {
            version: "0.2.0".into(),
            snapshot: HiveSnapshot { devices: Vec::new(), models: Vec::new(), workers, installed: Vec::new() },
        };
        let worker = WorkerInfo {
            id: "cpu0-7f3a".into(),
            kind: WorkerKind::Llm,
            backend: Backend::Cpu,
            device: 0,
            model: "m".into(),
            state: WorkerState::Ready,
            active: 0,
            job_id: None,
            reason: None,
        };
        let offline = MachineState::Offline { reason: "refused the token".into() };
        assert!(!needs(&[]));
        assert!(!needs(&[MachineState::Connecting, offline.clone()]));
        assert!(needs(&[offline, online(Vec::new())]));
        assert!(!needs(&[online(Vec::new()), online(vec![worker])]));
    }
}
