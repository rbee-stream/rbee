//! Follows the state of the hive on each machine of the list

use anyhow::Result;
use futures::{pin_mut, StreamExt};
use rbee_contract::{ErrorCode, JobError, MachineState, MachineStatus, QueenSnapshot};
use rbee_daemon::{machines::find, Address, Machine};
use rbee_jobs::{ClientError, JobClient};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::sleep;

/// How often the list is read again
const RELOAD: Duration = Duration::from_secs(5);
/// Pauses in seconds between tries to reach a machine; the last one stays
const PAUSES: [u64; 5] = [1, 2, 5, 10, 30];

/// A machine of the list, and what the queen knows of it now
pub(crate) struct Known {
    machine: Machine,
    state: MachineState,
}

/// The machines of the list, by name
pub(crate) type KnownMachines = BTreeMap<String, Known>;

/// Follows the machines of a list that can change, each with one task
#[derive(Clone)]
pub struct Machines {
    http: reqwest::Client,
    load: Arc<dyn Fn() -> Result<Vec<Machine>> + Send + Sync>,
    known: Arc<watch::Sender<KnownMachines>>,
}

impl Machines {
    /// Follow the machines that `load` gives, now and later. An error when it can not read them now.
    pub fn follow(load: impl Fn() -> Result<Vec<Machine>> + Send + Sync + 'static) -> Result<Self> {
        let machines = Self { http: JobClient::http(), load: Arc::new(load), known: Default::default() };
        let start = |machine: Machine| (machine.name.clone(), machines.start(machine));
        let tasks = (machines.load)()?.into_iter().map(start).collect();
        tokio::spawn(machines.clone().keep_up(tasks));
        Ok(machines)
    }

    /// What is known now, and a sign of each change
    pub(crate) fn watch(&self) -> watch::Receiver<KnownMachines> {
        self.known.subscribe()
    }

    pub(crate) fn snapshot(&self) -> QueenSnapshot {
        snapshot(&self.known.borrow())
    }

    /// Client for the hive of a machine that is on the list now, also when it was not reached yet: the request to it
    /// then tells why.
    pub(crate) fn client(&self, name: &str) -> Result<JobClient, JobError> {
        let list = (self.load)().map_err(|error| JobError::new(ErrorCode::Internal, format!("{error:#}")))?;
        self.client_of(&find(list, name)?)
    }

    /// Client for the hive of a machine that the queen follows
    pub(crate) fn followed_client(&self, name: &str) -> Result<JobClient, JobError> {
        let list = self.known.borrow().values().map(|known| known.machine.clone()).collect();
        self.client_of(&find(list, name)?)
    }

    fn client_of(&self, machine: &Machine) -> Result<JobClient, JobError> {
        let Address { url, token } = machine.address()?;
        Ok(JobClient {
            http: self.http.clone(),
            base_url: url,
            token,
            name: format!("hive '{}'", machine.name),
            update: format!("rbee hive install {}", machine.name),
            version: crate::VERSION,
        })
    }

    /// Read the list again and again, and let `tasks` be those of its machines.
    async fn keep_up(self, mut tasks: HashMap<String, JoinHandle<()>>) {
        let mut problem = String::new();
        loop {
            sleep(RELOAD).await;
            let list = match (self.load)() {
                Ok(list) => list,
                Err(error) => {
                    let error = format!("{error:#}");
                    if error != problem {
                        tracing::warn!("The list of machines can not be read, so the last one stays: {error}");
                        problem = error;
                    }
                    continue;
                }
            };
            problem.clear();
            let same = |known: &Known| list.contains(&known.machine);
            let changed: Vec<String> =
                self.known.borrow().iter().filter(|(_, known)| !same(known)).map(|(name, _)| name.clone()).collect();
            for name in changed {
                if let Some(task) = tasks.remove(&name) {
                    task.abort();
                    // It can still be at work until it has ended.
                    let _ = task.await;
                }
                if !list.iter().any(|machine| machine.name == name) {
                    tracing::info!("'{name}' is no longer on the list");
                    self.known.send_modify(|known| drop(known.remove(&name)));
                }
            }
            for machine in list {
                if !tasks.contains_key(&machine.name) {
                    tasks.insert(machine.name.clone(), self.start(machine));
                }
            }
        }
    }

    /// The task of a machine, which is known from now on
    fn start(&self, machine: Machine) -> JoinHandle<()> {
        let name = machine.name.clone();
        let client = self.client_of(&machine).ok();
        let state = match client {
            Some(_) => MachineState::Connecting,
            None => MachineState::Offline { reason: "not running".into() },
        };
        self.known.send_modify(|known| drop(known.insert(name.clone(), Known { machine, state })));
        let machines = self.clone();
        tokio::spawn(async move {
            if let Some(client) = client {
                machines.follow_hive(&name, client).await;
            }
        })
    }

    /// Follow the state of a hive, and connect again whenever that breaks.
    async fn follow_hive(&self, name: &str, hive: JobClient) {
        let mut tries = 0;
        loop {
            let online = |state| {
                tries = 0;
                self.update(name, state);
            };
            let reason = read_states(&hive, online).await;
            self.update(name, MachineState::Offline { reason });
            sleep(Duration::from_secs(PAUSES[tries.min(PAUSES.len() - 1)])).await;
            tries += 1;
        }
    }

    fn update(&self, name: &str, state: MachineState) {
        self.known.send_if_modified(|known| {
            let Some(known) = known.get_mut(name).filter(|known| known.state != state) else { return false };
            match (&known.state, &state) {
                (MachineState::Online { .. }, MachineState::Online { .. }) => {}
                (_, MachineState::Offline { reason }) => tracing::warn!("'{name}' is offline: {reason}"),
                _ => tracing::info!("'{name}' is online"),
            }
            known.state = state;
            true
        });
    }
}

pub(crate) fn snapshot(known: &KnownMachines) -> QueenSnapshot {
    let status = |Known { machine, state }: &Known| MachineStatus {
        name: machine.name.clone(),
        url: machine.url.clone(),
        source: machine.source,
        state: state.clone(),
    };
    QueenSnapshot { machines: known.values().map(status).collect() }
}

/// Give each state that the hive sends to `online`. Returns why it sends no more.
async fn read_states(hive: &JobClient, mut online: impl FnMut(MachineState)) -> String {
    let (version, events) = match hive.events("/v1/state/stream").await {
        Ok(answer) => answer,
        Err(error) => return reason(error, hive.token.is_some()),
    };
    pin_mut!(events);
    while let Some(event) = events.next().await {
        let data = match event {
            Ok(event) => event.data,
            Err(error) => return error.to_string(),
        };
        match serde_json::from_str(&data) {
            Ok(snapshot) => online(MachineState::Online { version: version.clone(), snapshot }),
            Err(error) => return format!("sent a state that can not be read: {error}"),
        }
    }
    "closed the connection".into()
}

/// Why a hive can not be followed. The name and address of the machine stand beside it.
fn reason(error: ClientError, showed_token: bool) -> String {
    match error {
        ClientError::Refused { status: 401, .. } if showed_token => "refused the token".into(),
        ClientError::Refused { status: 401, .. } => "asks for a token".into(),
        ClientError::Refused { status, message, .. } => format!("refused the request ({status}): {message}"),
        ClientError::Unreachable { cause, .. } => cause,
        error => error.to_string(),
    }
}

#[cfg(test)]
mod tests;
