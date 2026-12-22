//! Prepares that fail on one task after another: the factory's environment is broken (a tool that no longer installs,
//! a dead network, a base branch that doesn't build), not the tasks. The factory then pauses, tells the person once,
//! and tries one task at a time until a prepare passes, instead of parking the queue task by task (TRAIL-1484).

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

use trailhead_factory::{Error, Task, TaskKey};

use crate::timing::backoff;

/// How many different tasks have to fail to prepare, with no good prepare between them, to blame the environment.
const TASKS_TO_PAUSE: usize = 3;

/// The wait before the first task tried during an outage, doubling with each up to [`MAX_PROBE_WAIT`].
const FIRST_PROBE_WAIT: Duration = Duration::from_secs(5 * 60);
const MAX_PROBE_WAIT: Duration = Duration::from_secs(30 * 60);

/// An outage that started or ended, for the next pass to tell the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OutageChange {
    /// So many tasks in a row failed to prepare, the last with this error.
    Started { tasks: usize, error: String },
    /// A prepare passed, or the factory has just started, so a notice from before a restart is stale.
    Ended,
}

/// In memory: a restart starts the count again.
pub(crate) struct Outage(Mutex<State>);

struct State {
    /// The tasks whose prepares failed since one last passed.
    failed: HashSet<TaskKey>,
    paused: Option<Paused>,
    change: Option<OutageChange>,
}

struct Paused {
    probes: u32,
    next_probe: Instant,
    last_probed: Option<TaskKey>,
}

impl Default for Outage {
    fn default() -> Outage {
        Outage(Mutex::new(State { failed: HashSet::new(), paused: None, change: Some(OutageChange::Ended) }))
    }
}

impl Outage {
    /// Whether the environment is taken to be broken, so a failure is not held against its task.
    pub(crate) fn on(&self) -> bool {
        self.0.lock().unwrap().paused.is_some()
    }

    pub(crate) fn prepare_failed(&self, key: &TaskKey, error: &Error) {
        // A host short of a resource is waited out on its own, and a stop on purpose isn't a failure.
        if matches!(error, Error::Unavailable(_) | Error::Cancelled) {
            return;
        }
        let mut state = self.0.lock().unwrap();
        state.failed.insert(key.clone());
        let tasks = state.failed.len();
        if state.paused.is_none() && tasks >= TASKS_TO_PAUSE {
            tracing::error!(tasks, "prepare failed on one task after another; starting one at a time until it passes");
            state.paused = Some(Paused { probes: 0, next_probe: Instant::now() + FIRST_PROBE_WAIT, last_probed: None });
            state.change = Some(OutageChange::Started { tasks, error: error.to_string() });
        }
    }

    pub(crate) fn prepare_passed(&self) {
        let mut state = self.0.lock().unwrap();
        state.failed.clear();
        if state.paused.take().is_some() {
            tracing::info!("a prepare passed; starting runs as usual again");
            state.change = Some(OutageChange::Ended);
        }
    }

    /// Whether nothing may start now: an outage is on and its next try isn't due.
    pub(crate) fn holds_all(&self) -> bool {
        self.0.lock().unwrap().paused.as_ref().is_some_and(|p| Instant::now() < p.next_probe)
    }

    /// Puts the task tried last behind the others, so one that fails for its own reasons isn't the only one tried.
    pub(crate) fn rotate(&self, tasks: &mut [Task]) {
        let state = self.0.lock().unwrap();
        if let Some(last) = state.paused.as_ref().and_then(|p| p.last_probed.as_ref()) {
            tasks.sort_by_key(|t| t.key == *last);
        }
    }

    /// Notes that `key` is being tried during an outage. The next try is timed from here, not from how this one ends,
    /// so one that never gets as far as a prepare can't hold the queue for good.
    pub(crate) fn probing(&self, key: &TaskKey) {
        if let Some(paused) = &mut self.0.lock().unwrap().paused {
            paused.probes += 1;
            paused.next_probe = Instant::now() + backoff(paused.probes + 1, FIRST_PROBE_WAIT, MAX_PROBE_WAIT);
            paused.last_probed = Some(key.clone());
        }
    }

    pub(crate) fn take_change(&self) -> Option<OutageChange> {
        self.0.lock().unwrap().change.take()
    }
}
