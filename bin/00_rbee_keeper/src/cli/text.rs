//! Results as text for people

use rbee_contract::{
    HiveSnapshot, InstalledWorker, MachineSource, MachineState, MachineStatus, ModelInfo, ModelState, QueenSnapshot,
    WorkerInfo, WorkerState,
};
use rbee_daemon::Status;

use rbee_control::hives::{ListedMachine, Running};

/// Columns as wide as their longest text, two spaces apart
fn table(rows: impl IntoIterator<Item = Vec<String>>) -> String {
    let rows: Vec<Vec<String>> = rows.into_iter().collect();
    let width = |column| rows.iter().filter_map(|row| row.get(column)).map(|text: &String| text.chars().count()).max();
    let line = |row: &Vec<String>| {
        let cells = row.iter().enumerate().map(|(column, text)| format!("{text:0$}", width(column).unwrap_or(0)));
        cells.collect::<Vec<_>>().join("  ").trim_end().to_string()
    };
    rows.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn with_header(header: &[&str], rows: impl Iterator<Item = Vec<String>>) -> String {
    let header = header.iter().map(|name| name.to_string()).collect();
    table(std::iter::once(header).chain(rows))
}

pub(super) fn status(status: &Status) -> String {
    let row = |name: &str, value: String| vec![name.to_string(), value];
    match status {
        Status::Stopped => "stopped".into(),
        Status::Starting { pid } => table([row("state", "starting".into()), row("process", pid.to_string())]),
        Status::Running { pid, url, port: _, bind, version, supervised, log } => {
            let by = if *supervised { " (by systemd)" } else { "" };
            let rows = [
                row("state", "running".into()),
                row("address", url.clone()),
                row("listens on", bind.to_string()),
                row("version", version.clone()),
                row("process", format!("{pid}{by}")),
            ];
            table(rows.into_iter().chain(log.clone().map(|log| row("log", log))))
        }
    }
}

pub(super) fn running(Running { url, code, log }: &Running) -> String {
    let log = log.as_ref().map(|log| format!("\nIts log: {log}")).unwrap_or_default();
    format!("The hive runs on {url}\nPairing code for a browser: {code}{log}")
}

pub(super) fn listed(machines: &[ListedMachine]) -> String {
    let row = |machine: &ListedMachine| {
        vec![
            machine.name.clone(),
            or_dash(machine.url.as_deref()),
            or_dash(machine.ssh.as_deref()),
            if machine.has_token { "yes" } else { "no" }.to_string(),
            match machine.source {
                MachineSource::File => "rbee hive add",
                MachineSource::Environment => "RBEE_HIVES",
                MachineSource::Local => "this machine",
            }
            .to_string(),
        ]
    };
    with_header(&["MACHINE", "ADDRESS", "SSH", "TOKEN", "FROM"], machines.iter().map(row))
}

/// What the queen knows of a machine that it reaches
pub(super) fn online(machine: &MachineStatus) -> Option<&HiveSnapshot> {
    match &machine.state {
        MachineState::Online { snapshot, .. } => Some(snapshot),
        MachineState::Connecting | MachineState::Offline { .. } => None,
    }
}

pub(super) fn machines(QueenSnapshot { machines }: &QueenSnapshot) -> String {
    let row = |machine: &MachineStatus| {
        let (state, detail) = match &machine.state {
            MachineState::Connecting => ("connecting", String::new()),
            MachineState::Online { version, .. } => ("online", format!("version {version}")),
            MachineState::Offline { reason } => ("offline", reason.clone()),
        };
        vec![machine.name.clone(), or_dash(machine.url.as_deref()), state.to_string(), detail]
    };
    let mut text = with_header(&["MACHINE", "ADDRESS", "STATE", ""], machines.iter().map(row));
    let workers: Vec<_> = machines
        .iter()
        .filter_map(|machine| Some((machine, online(machine)?)))
        .flat_map(|(machine, snapshot)| snapshot.workers.iter().map(|worker| (machine.name.clone(), worker)))
        .map(|(name, worker)| [vec![name], worker_row(worker)].concat())
        .collect();
    if !workers.is_empty() {
        text += "\n\n";
        text += &with_header(&["MACHINE", "WORKER", "STATE", "ANSWERS", "MODEL", ""], workers.into_iter());
    }
    text
}

pub(super) fn workers(workers: &[WorkerInfo]) -> String {
    with_header(&["WORKER", "STATE", "ANSWERS", "MODEL", ""], workers.iter().map(worker_row))
}

fn worker_row(worker: &WorkerInfo) -> Vec<String> {
    let state = match worker.state {
        WorkerState::Starting => "starting",
        WorkerState::Ready if worker.asleep && worker.active > 0 => "waking up",
        WorkerState::Ready if worker.asleep => "asleep",
        WorkerState::Ready => "ready",
        WorkerState::Stopping => "stopping",
        WorkerState::Failed => "failed",
    };
    let reason = worker.reason.clone().unwrap_or_default();
    vec![worker.id.clone(), state.into(), worker.active.to_string(), worker.model.clone(), reason]
}

pub(super) fn programs(programs: &[InstalledWorker]) -> String {
    let row = |program: &InstalledWorker| {
        vec![program.backend.to_string(), program.version.clone(), megabytes(program.size), program.path.clone()]
    };
    with_header(&["BACKEND", "VERSION", "SIZE", "FILE"], programs.iter().map(row))
}

pub(super) fn models(models: &[ModelInfo]) -> String {
    let row = |model: &ModelInfo| {
        let state = match (model.state, model.percent) {
            (ModelState::Ready, _) => "ready".to_string(),
            (ModelState::Downloading, None) => "downloading".into(),
            (ModelState::Downloading, Some(percent)) => format!("downloading ({percent:.0}%)"),
            (ModelState::Partial, percent) => format!("stopped at {:.0}%", percent.unwrap_or(0.0)),
        };
        let size = if model.size == 0 { "-".into() } else { megabytes(model.size) };
        vec![model.id.clone(), size, state, model.used_by.join(", ")]
    };
    with_header(&["MODEL", "SIZE", "STATE", "WORKERS"], models.iter().map(row))
}

fn or_dash(text: Option<&str>) -> String {
    text.unwrap_or("-").to_string()
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::{Backend, WorkerKind};

    #[test]
    fn a_machine_has_one_line_and_so_has_each_worker() {
        let machine = |name: &str, state| MachineStatus {
            name: name.into(),
            url: (name != "localhost").then(|| format!("http://{name}:1")),
            source: MachineSource::File,
            state,
        };
        let worker = |id: &str, state, reason: Option<&str>| WorkerInfo {
            id: id.into(),
            kind: WorkerKind::Llm,
            backend: Backend::Cpu,
            device: 0,
            model: "org/repo:a.gguf".into(),
            state,
            asleep: false,
            active: 2,
            job_id: None,
            reason: reason.map(String::from),
        };
        let workers = vec![
            worker("cpu0-1", WorkerState::Ready, None),
            worker("cpu0-22", WorkerState::Failed, Some("no memory")),
            WorkerInfo { asleep: true, active: 0, ..worker("cpu0-3", WorkerState::Ready, None) },
            WorkerInfo { asleep: true, ..worker("cpu0-4", WorkerState::Ready, None) },
        ];
        let snapshot = HiveSnapshot { devices: Vec::new(), models: Vec::new(), workers, installed: Vec::new() };
        let mut state = QueenSnapshot {
            machines: vec![
                machine("gpu", MachineState::Online { version: "0.2.0".into(), snapshot }),
                machine("localhost", MachineState::Offline { reason: "not running".into() }),
            ],
        };
        let expected = "\
MACHINE    ADDRESS       STATE
gpu        http://gpu:1  online   version 0.2.0
localhost  -             offline  not running

MACHINE  WORKER   STATE      ANSWERS  MODEL
gpu      cpu0-1   ready      2        org/repo:a.gguf
gpu      cpu0-22  failed     2        org/repo:a.gguf  no memory
gpu      cpu0-3   asleep     0        org/repo:a.gguf
gpu      cpu0-4   waking up  2        org/repo:a.gguf";
        assert_eq!(machines(&state), expected);
        state.machines.remove(0);
        assert_eq!(machines(&state).lines().count(), 2);
    }

    #[test]
    fn a_model_tells_its_size_and_how_far_its_download_is() {
        let model = |id: &str, size, state, percent| ModelInfo {
            id: id.into(),
            name: String::new(),
            size,
            state,
            percent,
            job_id: None,
            used_by: vec!["cpu0-1".into(), "cpu0-2".into()],
        };
        let models = [
            model("a/b:c", 400_000_001, ModelState::Ready, None),
            model("a/d", 0, ModelState::Downloading, Some(49.6)),
            model("a/e:f", 2_000_000, ModelState::Partial, Some(87.5)),
        ];
        let expected = "\
MODEL  SIZE    STATE              WORKERS
a/b:c  401 MB  ready              cpu0-1, cpu0-2
a/d    -       downloading (50%)  cpu0-1, cpu0-2
a/e:f  2 MB    stopped at 88%     cpu0-1, cpu0-2";
        assert_eq!(super::models(&models), expected);
    }
}
