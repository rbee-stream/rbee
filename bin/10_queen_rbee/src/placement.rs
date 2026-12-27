//! The choice of the worker for an inference

use rbee_contract::{
    resolve, ErrorCode, JobError, MachineState, MachineStatus, NoSingleModel, WorkerInfo, WorkerKind, WorkerState,
};
use std::collections::{BTreeSet, HashMap};

/// A worker. Its id is unique only on its machine.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Target {
    pub(crate) machine: String,
    pub(crate) worker: String,
}

/// Requests of this queen that each worker serves now. A hive tells its own count only later.
pub(crate) type InFlight = HashMap<Target, u32>;

/// What an inference asks for
#[derive(Debug, Clone, Copy)]
pub(crate) struct Want<'a> {
    pub(crate) model: &'a str,
    pub(crate) machine: Option<&'a str>,
    pub(crate) worker: Option<&'a str>,
}

/// What an inference was sent to without an answer
#[derive(Debug, Default)]
pub(crate) struct Excluded {
    /// Machines with all their workers
    pub(crate) machines: Vec<String>,
    pub(crate) workers: Vec<Target>,
}

impl Excluded {
    fn contains(&self, target: &Target) -> bool {
        self.machines.contains(&target.machine) || self.workers.contains(target)
    }
}

/// Why no worker can take an inference
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoWorker {
    /// No worker runs for the model
    NotRunning,
    Loading,
    /// These machines are not connected, each with the reason, and the others have no worker for the model
    Offline(Vec<String>),
    /// The machine or worker that was asked for is not there or serves another model, as told
    NoMatch(String),
    /// Workers serve these files of the repository that was asked for
    Several(Vec<String>),
}

impl NoWorker {
    pub(crate) fn error(self, Want { model, machine, .. }: Want) -> JobError {
        let on = machine.map(|name| format!(" on '{name}'")).unwrap_or_default();
        let (code, message) = match self {
            Self::NotRunning => (ErrorCode::NotFound, format!("No worker runs for model '{model}'{on}")),
            Self::Loading => (ErrorCode::Unavailable, format!("The worker for model '{model}'{on} is still loading it")),
            Self::Offline(machines) => {
                let machines = machines.join(", ");
                let message = format!("No connected machine has a worker for model '{model}'. Not connected: {machines}");
                (ErrorCode::Unavailable, message)
            }
            Self::NoMatch(message) => (ErrorCode::NotFound, message),
            Self::Several(files) => {
                let files = files.join(", ");
                (ErrorCode::InvalidRequest, format!("Workers serve several files of '{model}'{on}. Ask for one of: {files}"))
            }
        };
        JobError::new(code, message)
    }
}

/// The text workers of the machines that are connected
fn workers<'a>(
    machines: impl IntoIterator<Item = &'a MachineStatus>,
) -> impl Iterator<Item = (Target, &'a WorkerInfo)> {
    let of_machine = |machine: &'a MachineStatus| {
        let workers = match &machine.state {
            MachineState::Online { snapshot, .. } => &snapshot.workers[..],
            MachineState::Connecting | MachineState::Offline { .. } => &[],
        };
        workers.iter().map(|worker| (Target { machine: machine.name.clone(), worker: worker.id.clone() }, worker))
    };
    machines.into_iter().flat_map(of_machine).filter(|(_, worker)| worker.kind == WorkerKind::Llm)
}

/// The models that a worker can answer with now
pub(crate) fn models(machines: &[MachineStatus]) -> BTreeSet<&str> {
    let ready = workers(machines).filter(|(_, worker)| worker.state == WorkerState::Ready);
    ready.map(|(_, worker)| worker.model.as_str()).collect()
}

/// The ready worker for what is wanted that has the fewest requests, of those one that is not asleep, and then the first
/// by name. One that could not wake up for its last request comes after all others. The `excluded`
/// ones are left out.
pub(crate) fn choose(
    machines: &[MachineStatus],
    in_flight: &InFlight,
    want: Want,
    excluded: &Excluded,
) -> Result<Target, NoWorker> {
    let asked: Vec<&MachineStatus> =
        machines.iter().filter(|machine| want.machine.is_none_or(|name| name == machine.name)).collect();
    if let (Some(name), []) = (want.machine, &asked[..]) {
        let known: Vec<&str> = machines.iter().map(|machine| machine.name.as_str()).collect();
        return Err(NoWorker::NoMatch(format!("The queen has no machine '{name}'. It has: {}", known.join(", "))));
    }
    let asked_for = |target: &Target| want.worker.is_none_or(|id| id == target.worker) && !excluded.contains(target);
    let workers: Vec<(Target, &WorkerInfo)> =
        workers(asked.iter().copied()).filter(|(target, _)| asked_for(target)).collect();
    let in_state = |state| workers.iter().filter(move |(_, worker)| worker.state == state);
    let model_in = |state| resolve(want.model, in_state(state).map(|(_, worker)| worker.model.as_str()));

    match model_in(WorkerState::Ready) {
        Ok(model) => {
            let load = |(target, worker): &&(Target, &WorkerInfo)| {
                let requests = in_flight.get(target).copied().unwrap_or(0).max(worker.active);
                (worker.reason.is_some(), requests, worker.asleep, target.clone())
            };
            let serving = in_state(WorkerState::Ready).filter(|(_, worker)| worker.model == model);
            if let Some((target, _)) = serving.min_by_key(load) {
                return Ok(target.clone());
            }
        }
        Err(NoSingleModel::Several(files)) => return Err(NoWorker::Several(files)),
        Err(NoSingleModel::NotFound) => {}
    }
    if model_in(WorkerState::Starting) != Err(NoSingleModel::NotFound) {
        return Err(NoWorker::Loading);
    }
    if let (Some(id), Some((_, worker))) = (want.worker, workers.first()) {
        return Err(NoWorker::NoMatch(match worker.state {
            WorkerState::Ready | WorkerState::Starting => {
                format!("Worker '{id}' serves '{}' and not '{}'", worker.model, want.model)
            }
            WorkerState::Stopping => format!("Worker '{id}' is stopping"),
            WorkerState::Failed => format!("Worker '{id}' has failed"),
        }));
    }
    let offline = offline(&asked);
    if !offline.is_empty() {
        return Err(NoWorker::Offline(offline));
    }
    Err(match want.worker {
        Some(id) => NoWorker::NoMatch(format!("No machine has a worker '{id}'")),
        None => NoWorker::NotRunning,
    })
}

/// The machines that are not connected, each with the reason. Empty when none of them can have a worker: workers end
/// with their hive, so a machine whose hive does not run counts only when no other is connected.
fn offline(machines: &[&MachineStatus]) -> Vec<String> {
    let reason = |machine: &MachineStatus| match &machine.state {
        MachineState::Online { .. } => None,
        MachineState::Connecting => Some("connecting".to_string()),
        MachineState::Offline { reason } => Some(reason.clone()),
    };
    let offline: Vec<&&MachineStatus> = machines.iter().filter(|machine| reason(machine).is_some()).collect();
    if offline.len() < machines.len() && offline.iter().all(|machine| machine.url.is_none()) {
        return Vec::new();
    }
    offline.iter().filter_map(|machine| Some(format!("{} ({})", machine.name, reason(machine)?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::{Backend, HiveSnapshot, MachineSource};

    const LLAMA: Want = Want { model: "llama", machine: None, worker: None };

    fn worker(id: &str, model: &str, active: u32) -> WorkerInfo {
        WorkerInfo {
            id: id.into(),
            kind: WorkerKind::Llm,
            backend: Backend::Cpu,
            device: 0,
            model: model.into(),
            state: WorkerState::Ready,
            asleep: false,
            active,
            job_id: None,
            reason: None,
        }
    }

    fn in_state(state: WorkerState, id: &str) -> WorkerInfo {
        WorkerInfo { state, ..worker(id, "llama", 0) }
    }

    fn machine(name: &str, state: MachineState) -> MachineStatus {
        MachineStatus { name: name.into(), url: Some("http://gpu".into()), source: MachineSource::File, state }
    }

    fn online(name: &str, workers: Vec<WorkerInfo>) -> MachineStatus {
        let snapshot = HiveSnapshot { devices: vec![], models: vec![], workers, installed: vec![] };
        machine(name, MachineState::Online { version: "0.2.0".into(), snapshot })
    }

    fn offline(name: &str, reason: &str) -> MachineStatus {
        machine(name, MachineState::Offline { reason: reason.into() })
    }

    fn target(machine: &str, worker: &str) -> Target {
        Target { machine: machine.into(), worker: worker.into() }
    }

    fn found(machines: &[MachineStatus], want: Want) -> Result<Target, NoWorker> {
        choose(machines, &InFlight::new(), want, &Excluded::default())
    }

    #[test]
    fn the_worker_with_the_fewest_requests_is_chosen_and_then_the_first_by_name() {
        let machines = [
            online("b", vec![worker("w", "llama", 0), worker("v", "llama", 0)]),
            online("a", vec![worker("w", "llama", 1), worker("u", "other", 0)]),
        ];
        let with = |counts: &[(Target, u32)], excluded: &[Target]| {
            let excluded = Excluded { workers: excluded.to_vec(), ..Default::default() };
            choose(&machines, &counts.iter().cloned().collect(), LLAMA, &excluded)
        };
        assert_eq!(with(&[], &[]), Ok(target("b", "v")));
        // Requests of this queen that a hive did not tell yet; ids are unique only within a machine
        assert_eq!(with(&[(target("b", "v"), 1)], &[]), Ok(target("b", "w")));
        // A request is not counted twice, and a tie goes by the name of the machine first
        let all = [(target("b", "v"), 1), (target("b", "w"), 1), (target("a", "w"), 1)];
        assert_eq!(with(&all, &[]), Ok(target("a", "w")));
        assert_eq!(with(&[], &[target("b", "v")]), Ok(target("b", "w")));
        assert_eq!(with(&[], &[target("b", "v"), target("b", "w")]), Ok(target("a", "w")));
        assert_eq!(with(&[], &[target("b", "v"), target("b", "w"), target("a", "w")]), Err(NoWorker::NotRunning));

        let without_b = Excluded { machines: vec!["b".into()], ..Default::default() };
        assert_eq!(choose(&machines, &InFlight::new(), LLAMA, &without_b), Ok(target("a", "w")));
    }

    #[test]
    fn a_worker_that_is_asleep_is_chosen_after_an_idle_one_and_before_a_busy_one() {
        let asleep = || WorkerInfo { asleep: true, ..worker("a", "llama", 0) };
        let with = |other| [online("m", vec![asleep(), other])];
        assert_eq!(found(&with(worker("b", "llama", 0)), LLAMA), Ok(target("m", "b")));
        assert_eq!(found(&with(worker("b", "llama", 1)), LLAMA), Ok(target("m", "a")));
        assert_eq!(models(&[online("m", vec![asleep()])]), BTreeSet::from(["llama"]));
        // After a busy one too when its last wake failed, but it is still tried
        let failed = || WorkerInfo { reason: Some("out of memory".into()), ..asleep() };
        assert_eq!(found(&[online("m", vec![failed(), worker("b", "llama", 9)])], LLAMA), Ok(target("m", "b")));
        assert_eq!(found(&[online("m", vec![failed()])], LLAMA), Ok(target("m", "a")));
    }

    #[test]
    fn a_machine_or_worker_that_was_asked_for_is_taken_or_refused() {
        let machines = [
            online("a", vec![worker("w", "llama", 0), worker("x", "other", 0)]),
            online("b", vec![worker("w", "llama", 5), in_state(WorkerState::Failed, "f")]),
            online("c", vec![]),
        ];
        let ask = |machine: Option<&'static str>, worker| found(&machines, Want { machine, worker, ..LLAMA });
        assert_eq!(ask(Some("b"), None), Ok(target("b", "w")));
        assert_eq!(ask(Some("b"), Some("w")), Ok(target("b", "w")));
        assert_eq!(ask(None, Some("w")), Ok(target("a", "w")));
        assert_eq!(ask(Some("c"), None), Err(NoWorker::NotRunning));
        for (machine, worker, reason) in [
            (Some("d"), None, "The queen has no machine 'd'. It has: a, b, c"),
            (Some("c"), Some("w"), "No machine has a worker 'w'"),
            (None, Some("x"), "Worker 'x' serves 'other' and not 'llama'"),
            (None, Some("f"), "Worker 'f' has failed"),
        ] {
            assert_eq!(ask(machine, worker), Err(NoWorker::NoMatch(reason.into())));
        }
    }

    #[test]
    fn only_a_ready_worker_is_chosen() {
        let unready = [WorkerState::Starting, WorkerState::Stopping, WorkerState::Failed];
        for (state, reason) in unready.into_iter().zip([NoWorker::Loading, NoWorker::NotRunning, NoWorker::NotRunning]) {
            let mut machines = vec![online("a", vec![in_state(state, "w")])];
            assert_eq!(found(&machines, LLAMA), Err(reason), "{state:?}");
            assert_eq!(models(&machines), BTreeSet::new());
            machines.push(online("b", vec![worker("w", "llama", 9)]));
            assert_eq!(found(&machines, LLAMA), Ok(target("b", "w")), "{state:?}");
            assert_eq!(models(&machines), BTreeSet::from(["llama"]));
        }
        assert_eq!(found(&[online("a", vec![in_state(WorkerState::Starting, "w")])], Want { model: "x", ..LLAMA }), Err(NoWorker::NotRunning));
    }

    #[test]
    fn a_machine_that_is_not_connected_is_told_when_it_can_have_the_worker() {
        let lost = offline("c", "no data for 30 s");
        let serving = online("a", vec![worker("w", "llama", 0)]);
        assert_eq!(found(&[serving.clone(), lost.clone()], LLAMA), Ok(target("a", "w")));
        let on_c = Want { machine: Some("c"), ..LLAMA };
        let told = || vec!["c (no data for 30 s)".to_string()];
        assert_eq!(found(&[serving, lost.clone()], on_c), Err(NoWorker::Offline(told())));

        let connecting = machine("b", MachineState::Connecting);
        let both = ["b (connecting)".to_string(), told().remove(0)];
        assert_eq!(found(&[online("a", vec![]), connecting, lost], LLAMA), Err(NoWorker::Offline(both.into())));

        // No hive, so no workers
        let stopped = MachineStatus { url: None, ..offline("localhost", "not running") };
        assert_eq!(found(&[online("a", vec![]), stopped.clone()], LLAMA), Err(NoWorker::NotRunning));
        assert_eq!(found(&[stopped], LLAMA), Err(NoWorker::Offline(vec!["localhost (not running)".into()])));
        assert_eq!(found(&[], LLAMA), Err(NoWorker::NotRunning));
    }

    #[test]
    fn a_repository_finds_its_only_running_file() {
        let q4 = online("a", vec![worker("w", "org/repo:q4.gguf", 0), worker("x", "org/repo:q4.gguf", 0)]);
        let ask = |machines: &[MachineStatus], model: &'static str| found(machines, Want { model, ..LLAMA });
        assert_eq!(ask(std::slice::from_ref(&q4), "org/repo"), Ok(target("a", "w")));
        assert_eq!(ask(std::slice::from_ref(&q4), "hf:org/repo:q4.gguf"), Ok(target("a", "w")));

        let machines = [q4, online("b", vec![worker("w", "org/repo:q8.gguf", 0)])];
        let files = ["org/repo:q4.gguf".to_string(), "org/repo:q8.gguf".to_string()];
        assert_eq!(ask(&machines, "org/repo"), Err(NoWorker::Several(files.into())));
        assert_eq!(ask(&machines, "org/repo:q8.gguf"), Ok(target("b", "w")));
        // Only one of them on the machine that was asked for
        let on_b = Want { model: "org/repo", machine: Some("b"), worker: None };
        assert_eq!(found(&machines, on_b), Ok(target("b", "w")));
    }

    #[test]
    fn a_client_may_try_again_only_when_that_can_help() {
        for (reason, status) in [
            (NoWorker::NotRunning, 404),
            (NoWorker::NoMatch("x".into()), 404),
            (NoWorker::Several(vec![]), 400),
            (NoWorker::Loading, 503),
            (NoWorker::Offline(vec![]), 503),
        ] {
            assert_eq!(reason.clone().error(LLAMA).code.http_status(), status, "{reason:?}");
        }
    }
}
