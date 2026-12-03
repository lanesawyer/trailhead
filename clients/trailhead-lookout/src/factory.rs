//! The factory half of the ECS mirror (`docs/factory/ui.md#factory-status`): what only the control plane knows, from
//! the snapshot and stream it serves over `trailhead/ui/0`. Sandboxes (the campsites, idle ones too) and runs (their
//! phase, steps, spend and last tool) are entities; the control plane's own state and a short log of live activity
//! are in [`FactoryStatus`].
//!
//! Like Trailhead's own mirror, a snapshot replaces what a repo had and an event updates it, and an event no newer
//! than the repo's last is a duplicate. The stream numbers from 1 on every control plane boot, but each connection
//! starts with a snapshot, so a restarted control plane never mixes its numbers with its predecessor's.
//!
//! When the server can't be reached everything here stays as it was, and [`FactoryStatus::link`] says
//! [`FactoryLink::Unreachable`]. The control plane runs inside the server, so one that isn't running in a live server
//! (no repos, disabled, starting, stopped) says so in the status frame's `control`, which is [`FactoryLink::Control`].

use std::collections::{BTreeMap, HashMap, VecDeque};

use bevy::prelude::*;
use trailhead_factory::{
    ControlState, FactoryEvent, FactoryState, Grade, RunPhase, RunRecord, RunStatus, SandboxStatus, Sequenced, TaskKey,
    UsageWindow, Usd,
};
use trailhead_wire::ui::RepoSnapshot;

/// How many lines of live activity are kept.
const ACTIVITY: usize = 200;

/// What the net thread reports about the factory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactoryUpdate {
    /// Every repo's state, replacing what the mirror had. Always the first thing on a connection.
    Snapshot(Vec<RepoSnapshot>),
    Event {
        repo: String,
        event: Sequenced,
    },
    /// The server's control plane state, from the status frame ahead of its snapshot; `None` from a server that
    /// doesn't send one.
    Control(Option<FactoryState>),
    /// The server can't be reached: the mirror keeps its last state and says so.
    Unreachable,
    /// The control plane answered a request with "I don't know that": it is older than this Lookout. Carries the
    /// message to show.
    TooOld(String),
    /// The control plane refused the status request (this Lookout isn't allowed, or it serves no status). Carries the
    /// message to show, which says when the next try is.
    Refused(String),
    /// The control plane was dropped (a Connect that failed): forget everything heard from it, so the map doesn't
    /// show the old factory's state, and say it is unreachable.
    Reset,
}

/// A [`FactoryUpdate`] on its way to the mirror.
#[derive(Message, Debug, Clone)]
pub struct FactoryItem(pub FactoryUpdate);

/// A pooled sandbox: a campsite on the map.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Campsite {
    pub repo: String,
    pub status: SandboxStatus,
}

/// A run in flight.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub repo: String,
    pub status: RunStatus,
}

/// Whether the factory is being heard from.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum FactoryLink {
    /// Nothing heard yet.
    #[default]
    Unknown,
    /// Connected: the mirror is current.
    Running,
    /// Connected, but the server's control plane isn't running (disabled, no repos, still starting).
    Control(FactoryState),
    /// Not reachable. The mirror is the last state heard.
    Unreachable,
    /// Reachable, but older than this Lookout: it doesn't know the status request. The message says what to do.
    TooOld(String),
    /// The control plane refused the status request (this Lookout isn't allowed, or it serves no status). Carries the
    /// message to show, which says when the next try is.
    Refused(String),
}

/// One repo's control plane state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoState {
    pub control: ControlState,
    /// The repo's queue task keys, when the control plane reports them.
    pub queue: Vec<String>,
    /// Unix seconds and the message.
    pub last_error: Option<(i64, String)>,
    /// The grades whose gate wants a person; `None` when the factory didn't say.
    pub human_grades: Option<Vec<Grade>>,
    /// Why the merger is holding the repo's merges, when it is (a person's PR goes first).
    pub holding: Option<String>,
    /// The `[factory]` sections of the repo's file that changed since the server read them and wait for a restart.
    pub restart_for: Vec<String>,
    /// The subscription's usage windows, as this repo's control plane last heard them.
    pub usage: Vec<UsageWindow>,
}

#[cfg(test)]
impl RepoState {
    /// A control plane that is up, works the one `queue` task and wants a person for `human` grades; the rest empty.
    pub fn gated(queue: &str, human: Vec<Grade>) -> Self {
        Self {
            control: ControlState::Up,
            queue: vec![queue.into()],
            last_error: None,
            human_grades: Some(human),
            holding: None,
            restart_for: Vec::new(),
            usage: Vec::new(),
        }
    }
}

/// A line of live activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub repo: String,
    pub seq: u64,
    pub line: String,
}

#[derive(Resource, Debug, Default)]
pub struct FactoryStatus {
    pub link: FactoryLink,
    /// What the last status frame said of the server's control plane.
    pub control: Option<FactoryState>,
    pub repos: BTreeMap<String, RepoState>,
}

/// The live activity lines, newest last, at most [`ACTIVITY`] of them. Apart from [`FactoryStatus`] because a line
/// arrives with every tool call, and what reads the status (the board, the inspector, the sidebar, the forms)
/// would all run again for each one.
#[derive(Resource, Debug, Default)]
pub struct FactoryActivity(pub VecDeque<Activity>);

/// The project a key belongs to: `TRAIL` for `TRAIL-102`; none when nothing precedes the dash.
pub fn project_of(key: &str) -> Option<&str> {
    key.rsplit_once('-').map(|(project, _)| project).filter(|p| !p.is_empty())
}

impl FactoryStatus {
    /// What the map shows beside the factory: why it isn't running, or that the server can't be reached.
    pub fn label(&self) -> String {
        match &self.link {
            FactoryLink::Unknown => "factory: connecting".into(),
            FactoryLink::Running => "factory running".into(),
            FactoryLink::Control(state) => format!("factory {}", state.label()),
            FactoryLink::Unreachable => "unreachable".into(),
            FactoryLink::TooOld(why) | FactoryLink::Refused(why) => why.clone(),
        }
    }

    /// The grades whose gate wants a person, as the factory says: every repo's, or the default table's (3 and 4) until
    /// a repo has said. A repo that says none need a person is believed.
    pub fn human_grades(&self) -> Vec<Grade> {
        let said: Vec<&Vec<Grade>> = self.repos.values().filter_map(|r| r.human_grades.as_ref()).collect();
        if said.is_empty() {
            return Grade::ALL.into_iter().filter(|g| g.get() >= 3).collect();
        }
        Grade::ALL.into_iter().filter(|g| said.iter().any(|r| r.contains(g))).collect()
    }

    /// [`Self::human_grades`] for a task in `project`: the repos whose queue tasks are in that project say, since its
    /// tasks go to those repos' gates. When none of them has said (or no repo works the project, or it isn't known),
    /// every repo's.
    pub fn human_grades_for(&self, project: Option<&str>) -> Vec<Grade> {
        let in_project = |key: &String| project.is_some() && project_of(key) == project;
        let said: Vec<&Vec<Grade>> = self
            .repos
            .values()
            .filter(|r| r.queue.iter().any(in_project))
            .filter_map(|r| r.human_grades.as_ref())
            .collect();
        if said.is_empty() {
            return self.human_grades();
        }
        Grade::ALL.into_iter().filter(|g| said.iter().any(|r| r.contains(g))).collect()
    }

    /// The queue tasks the factory works, as its repos report them, each once.
    pub fn queues(&self) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        for key in self.repos.values().flat_map(|r| &r.queue) {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        keys
    }

    /// What a person should know of each repo's factory beyond its state: why its merger is holding merges, and
    /// that its settings changed in the file and wait for a restart.
    pub fn holds(&self) -> Vec<String> {
        let mut said = Vec::new();
        for (repo, s) in &self.repos {
            if let Some(why) = &s.holding {
                said.push(format!("{repo}: holding merges: {why}"));
            }
            if !s.restart_for.is_empty() {
                said.push(format!("{repo}: {}", trailhead_factory::status::restart_needed(&s.restart_for)));
            }
        }
        said
    }

    /// The subscription's usage windows by name. The readings are host-wide, so every repo should carry the same; where
    /// one lags, the reading for the latest reset wins, then the fuller one.
    pub fn usage(&self) -> Vec<UsageWindow> {
        let mut by_window: BTreeMap<&str, &UsageWindow> = BTreeMap::new();
        for w in self.repos.values().flat_map(|r| &r.usage) {
            let newer = |had: &&UsageWindow| (w.resets_at, w.used_percent) > (had.resets_at, had.used_percent);
            if by_window.get(w.window.as_str()).is_none_or(newer) {
                by_window.insert(&w.window, w);
            }
        }
        by_window.into_values().cloned().collect()
    }

    /// The control plane's state for the map, repo by repo.
    pub fn controls(&self) -> impl Iterator<Item = (&str, String)> {
        self.repos.iter().map(|(repo, s)| (repo.as_str(), trailhead_factory::status::control_label(&s.control)))
    }
}

/// Which entity holds what.
#[derive(Resource, Default, Debug)]
pub struct FactoryMirror {
    campsites: HashMap<(String, String), (Entity, SandboxStatus)>,
    runs: HashMap<(String, TaskKey), (Entity, RunStatus)>,
    /// Each repo's last event applied, or its snapshot's.
    seqs: HashMap<String, u64>,
}

impl FactoryMirror {
    pub fn campsite(&self, repo: &str, name: &str) -> Option<Entity> {
        self.campsites.get(&(repo.to_string(), name.to_string())).map(|(e, _)| *e)
    }

    /// The number of the last event applied for `repo`, or its snapshot's.
    pub fn seq(&self, repo: &str) -> Option<u64> {
        self.seqs.get(repo).copied()
    }

    pub fn run(&self, repo: &str, task: &str) -> Option<Entity> {
        self.runs.get(&(repo.to_string(), TaskKey(task.to_string()))).map(|(e, _)| *e)
    }

    fn set_campsite(&mut self, commands: &mut Commands, repo: &str, status: SandboxStatus) {
        let key = (repo.to_string(), status.name.clone());
        let component = Campsite { repo: repo.to_string(), status: status.clone() };
        match self.campsites.get_mut(&key) {
            Some((_, have)) if *have == status => {}
            Some((entity, have)) => {
                commands.entity(*entity).insert(component);
                *have = status;
            }
            None => {
                let entity = commands.spawn(component).id();
                self.campsites.insert(key, (entity, status));
            }
        }
    }

    fn set_run(&mut self, commands: &mut Commands, repo: &str, status: RunStatus) {
        let key = (repo.to_string(), status.task.clone());
        let component = Run { repo: repo.to_string(), status: status.clone() };
        match self.runs.get_mut(&key) {
            Some((_, have)) if *have == status => {}
            Some((entity, have)) => {
                commands.entity(*entity).insert(component);
                *have = status;
            }
            None => {
                let entity = commands.spawn(component).id();
                self.runs.insert(key, (entity, status));
            }
        }
    }

    /// Changes a run we know of, if we do. Events about one we missed the start of wait for its next phase.
    fn update_run(&mut self, commands: &mut Commands, repo: &str, task: &TaskKey, change: impl FnOnce(&mut RunStatus)) {
        if let Some((_, have)) = self.runs.get(&(repo.to_string(), task.clone())) {
            let mut next = have.clone();
            change(&mut next);
            self.set_run(commands, repo, next);
        }
    }

    fn apply_snapshot(&mut self, commands: &mut Commands, status: &mut FactoryStatus, snapshot: RepoSnapshot) {
        let RepoSnapshot { repo, snapshot } = snapshot;
        let campsites: Vec<_> = self.campsites.keys().filter(|(r, _)| *r == repo).cloned().collect();
        for key in campsites {
            if !snapshot.sandboxes.iter().any(|s| s.name == key.1)
                && let Some((e, _)) = self.campsites.remove(&key)
            {
                commands.entity(e).despawn();
            }
        }
        let runs: Vec<_> = self.runs.keys().filter(|(r, _)| *r == repo).cloned().collect();
        for key in runs {
            if !snapshot.runs.iter().any(|r| r.task == key.1)
                && let Some((e, _)) = self.runs.remove(&key)
            {
                commands.entity(e).despawn();
            }
        }
        for sandbox in snapshot.sandboxes {
            self.set_campsite(commands, &repo, sandbox);
        }
        for run in snapshot.runs {
            self.set_run(commands, &repo, run);
        }
        self.seqs.insert(repo.clone(), snapshot.seq);
        status.repos.insert(
            repo,
            RepoState {
                control: snapshot.control,
                last_error: snapshot.last_error,
                human_grades: snapshot.human_grades,
                holding: snapshot.holding,
                restart_for: snapshot.restart_for,
                usage: snapshot.usage,
                queue: snapshot.queue.into_iter().map(|k| k.0).collect(),
            },
        );
    }

    /// `status` is only borrowed mutably by the events that change it, so the rest (every step and tool call)
    /// don't mark it changed.
    fn apply_event<'s>(
        &mut self,
        commands: &mut Commands,
        status: &'s mut ResMut<FactoryStatus>,
        activity: &mut FactoryActivity,
        repo: &str,
        event: Sequenced,
    ) {
        // Without a snapshot there is nothing to apply an event to; the first thing on a connection is one.
        let Some(seq) = self.seqs.get_mut(repo).filter(|_| status.repos.contains_key(repo)) else { return };
        if event.seq <= *seq {
            return;
        }
        *seq = event.seq;
        // An event from a newer control plane says nothing worth logging; its number still counted above.
        if matches!(event.event, FactoryEvent::Unknown) {
            return;
        }
        let line = event.event.line();
        let state = |status: &'s mut ResMut<FactoryStatus>| status.repos.get_mut(repo).expect("checked above");
        match event.event {
            FactoryEvent::Control { control } => state(status).control = control,
            FactoryEvent::Error { message } => state(status).last_error = Some((unix_now(), message)),
            FactoryEvent::Holding { holding } => state(status).holding = holding,
            FactoryEvent::RestartNeeded { sections } => state(status).restart_for = sections,
            FactoryEvent::Usage { usage } => state(status).usage = usage,
            FactoryEvent::Unknown => unreachable!("returned above"),
            FactoryEvent::SandboxChanged { sandbox } => self.set_campsite(commands, repo, sandbox),
            FactoryEvent::SandboxGone { name } => {
                if let Some((entity, _)) = self.campsites.remove(&(repo.to_string(), name)) {
                    commands.entity(entity).despawn();
                }
            }
            FactoryEvent::RunPhase { task, phase } => self.run_phase(commands, repo, task, phase),
            FactoryEvent::RunEnded { task } => {
                if let Some((entity, _)) = self.runs.remove(&(repo.to_string(), task)) {
                    commands.entity(entity).despawn();
                }
            }
            FactoryEvent::Step { task, step, spend } => self.update_run(commands, repo, &task, |r| {
                r.steps = step;
                r.spend = spend;
            }),
            FactoryEvent::ToolCall { task, name, .. } => self.update_run(commands, repo, &task, |r| {
                r.tool_calls += 1;
                r.last_tool = Some(name);
            }),
        }
        activity.0.push_back(Activity { repo: repo.to_string(), seq: event.seq, line });
        while activity.0.len() > ACTIVITY {
            activity.0.pop_front();
        }
    }

    fn run_phase(&mut self, commands: &mut Commands, repo: &str, task: TaskKey, phase: RunPhase) {
        let have = self.runs.get(&(repo.to_string(), task.clone())).map(|(_, r)| r.clone());
        let status = match have {
            Some(run) => RunStatus { phase, phase_started: unix_now(), ..run },
            None => RunStatus {
                task,
                phase,
                sandbox: None,
                steps: 0,
                tool_calls: 0,
                spend: Usd::ZERO,
                last_tool: None,
                started: unix_now(),
                phase_started: unix_now(),
            },
        };
        self.set_run(commands, repo, status);
    }
}

/// Whether the factory has taken `task` up: started a run on it (even one that failed before its agent started) or
/// opened its PR. Its metadata alone doesn't say so: the control plane also marks a queued task it skipped for having
/// no grade, which is how work done by hand is filed under a queue task (TRAIL-1159).
pub fn factory_ran(task: &trailhead_model::Task) -> bool {
    RunRecord::of(task)
        .is_ok_and(|run| run.attempt.is_some() || run.sandbox.is_some() || run.retries.is_some() || run.pr.is_some())
}

/// A task's pull request, where its code host serves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrLink {
    /// `owner/name#12`.
    pub label: String,
    /// The PR's page, as the code host gave it: Lookout never builds one, so any code host works.
    pub url: String,
}

/// The PR the factory opened for `task` (the merged one once it merged), if it has one with a page.
pub fn pr_link(task: &trailhead_model::Task) -> Option<PrLink> {
    let run = RunRecord::of(task).ok()?;
    let pr = run.merged.map(|m| m.pr).or(run.pr)?;
    (!pr.url.is_empty())
        .then(|| PrLink { label: format!("{}/{}#{}", pr.repo.owner, pr.repo.name, pr.number), url: pr.url })
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

pub fn apply_factory(
    mut items: MessageReader<FactoryItem>,
    mut mirror: ResMut<FactoryMirror>,
    mut status: ResMut<FactoryStatus>,
    mut activity: ResMut<FactoryActivity>,
    mut commands: Commands,
) {
    for FactoryItem(update) in items.read() {
        match update.clone() {
            FactoryUpdate::Snapshot(repos) => {
                let link = match status.control.clone() {
                    Some(state) if state != FactoryState::Running => FactoryLink::Control(state),
                    _ => FactoryLink::Running,
                };
                set_link(&mut status, link);
                // A repo the control plane no longer serves goes with it.
                let gone: Vec<_> =
                    status.repos.keys().filter(|r| !repos.iter().any(|s| &s.repo == *r)).cloned().collect();
                for repo in gone {
                    status.repos.remove(&repo);
                    mirror.seqs.remove(&repo);
                    mirror.campsites.retain(|(r, _), (e, _)| {
                        let keep = *r != repo;
                        if !keep {
                            commands.entity(*e).despawn();
                        }
                        keep
                    });
                    mirror.runs.retain(|(r, _), (e, _)| {
                        let keep = *r != repo;
                        if !keep {
                            commands.entity(*e).despawn();
                        }
                        keep
                    });
                }
                for repo in repos {
                    mirror.apply_snapshot(&mut commands, &mut status, repo);
                }
            }
            FactoryUpdate::Event { repo, event } => {
                mirror.apply_event(&mut commands, &mut status, &mut activity, &repo, event);
            }
            FactoryUpdate::Control(state) => {
                if status.control != state {
                    status.control = state;
                }
            }
            FactoryUpdate::Reset => {
                for (_, (e, _)) in mirror.campsites.drain() {
                    commands.entity(e).despawn();
                }
                for (_, (e, _)) in mirror.runs.drain() {
                    commands.entity(e).despawn();
                }
                mirror.seqs.clear();
                if !status.repos.is_empty() {
                    status.repos.clear();
                }
                if status.control.is_some() {
                    status.control = None;
                }
                if !activity.0.is_empty() {
                    activity.0.clear();
                }
                set_link(&mut status, FactoryLink::Unreachable);
            }
            FactoryUpdate::Unreachable => set_link(&mut status, FactoryLink::Unreachable),
            FactoryUpdate::TooOld(why) => set_link(&mut status, FactoryLink::TooOld(why)),
            FactoryUpdate::Refused(why) => set_link(&mut status, FactoryLink::Refused(why)),
        }
    }
}

/// Sets the link only when it differs, so hearing the same thing again doesn't mark the status changed.
fn set_link(status: &mut ResMut<FactoryStatus>, link: FactoryLink) {
    if status.link != link {
        status.link = link;
    }
}

/// Keeps the factory mirror from [`FactoryItem`] messages.
pub struct FactoryPlugin;

impl Plugin for FactoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FactoryMirror>()
            .init_resource::<FactoryStatus>()
            .init_resource::<FactoryActivity>()
            .add_message::<FactoryItem>()
            .add_systems(PreUpdate, apply_factory);
    }
}

#[cfg(test)]
mod tests {
    use trailhead_factory::{FactorySnapshot, SandboxState};

    use super::*;
    #[test]
    fn a_pr_link_is_the_code_hosts_own_url_and_the_merged_one_once_merged() {
        let pr = |n: u64| serde_json::json!({"repo": {"owner": "o", "name": "r"}, "number": n, "url": format!("https://host/o/r/-/merge_requests/{n}")});
        let with = |factory| trailhead_shell::fixture::task(serde_json::json!({"metadata": {"factory": factory}}));
        assert_eq!(pr_link(&with(serde_json::json!({"attempt": 1}))), None);
        let open = pr_link(&with(serde_json::json!({"pr": pr(4)}))).unwrap();
        assert_eq!(open, PrLink { label: "o/r#4".into(), url: "https://host/o/r/-/merge_requests/4".into() });
        let merged = with(serde_json::json!({"pr": pr(4), "merged": {"by": "merger", "pr": pr(5)}}));
        assert_eq!(pr_link(&merged).unwrap().label, "o/r#5");
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_plugins(FactoryPlugin);
        app
    }

    fn sandbox(name: &str, state: SandboxState) -> SandboxStatus {
        SandboxStatus { name: name.into(), target: None, state, task: None, role: None, warm: false, own: false }
    }

    fn snapshot(seq: u64, sandboxes: Vec<SandboxStatus>) -> FactoryUpdate {
        let snapshot = FactorySnapshot {
            control: ControlState::Up,
            last_error: None,
            sandboxes,
            runs: vec![],
            holding: None,
            restart_for: Vec::new(),
            targets: Vec::new(),
            human_grades: None,
            queue: Vec::new(),
            usage: Vec::new(),
            seq,
        };
        FactoryUpdate::Snapshot(vec![RepoSnapshot { repo: "o/r".into(), snapshot }])
    }

    fn event(seq: u64, event: FactoryEvent) -> FactoryUpdate {
        FactoryUpdate::Event { repo: "o/r".into(), event: Sequenced { seq, event } }
    }

    fn send(app: &mut App, updates: impl IntoIterator<Item = FactoryUpdate>) {
        for update in updates {
            app.world_mut().write_message(FactoryItem(update));
        }
        app.update();
    }

    fn campsites(app: &mut App) -> Vec<(String, SandboxState)> {
        let world = app.world_mut();
        let mut all: Vec<_> =
            world.query::<&Campsite>().iter(world).map(|c| (c.status.name.clone(), c.status.state)).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    fn runs(app: &mut App) -> Vec<RunStatus> {
        let world = app.world_mut();
        world.query::<&Run>().iter(world).map(|r| r.status.clone()).collect()
    }

    #[test]
    fn campsites_include_idle_ones_and_follow_the_stream() {
        let mut app = app();
        send(&mut app, [snapshot(3, vec![sandbox("a", SandboxState::Idle), sandbox("b", SandboxState::Busy)])]);
        assert_eq!(campsites(&mut app), [("a".into(), SandboxState::Idle), ("b".into(), SandboxState::Busy)]);

        let changed = FactoryEvent::SandboxChanged { sandbox: sandbox("a", SandboxState::Busy) };
        send(&mut app, [event(4, changed), event(5, FactoryEvent::SandboxGone { name: "b".into() })]);
        assert_eq!(campsites(&mut app), [("a".into(), SandboxState::Busy)]);
        assert!(app.world().resource::<FactoryMirror>().campsite("o/r", "a").is_some());
        assert_eq!(app.world().resource::<FactoryMirror>().seq("o/r"), Some(5));
    }

    #[test]
    fn duplicates_and_old_events_are_ignored() {
        let mut app = app();
        send(&mut app, [snapshot(3, vec![sandbox("a", SandboxState::Idle)])]);
        // At or before the snapshot's number: the snapshot already includes it.
        let stale = FactoryEvent::SandboxChanged { sandbox: sandbox("a", SandboxState::Broken) };
        send(&mut app, [event(3, stale)]);
        assert_eq!(campsites(&mut app), [("a".into(), SandboxState::Idle)]);
        assert!(app.world().resource::<FactoryActivity>().0.is_empty());
    }

    #[test]
    fn unknown_events_advance_the_sequence_but_stay_out_of_the_activity_log() {
        let mut app = app();
        send(&mut app, [snapshot(3, vec![])]);
        send(&mut app, [event(4, FactoryEvent::Unknown)]);
        assert!(app.world().resource::<FactoryActivity>().0.is_empty());
        assert_eq!(app.world().resource::<FactoryMirror>().seq("o/r"), Some(4));
    }

    #[test]
    fn a_run_goes_through_its_phases_and_shows_live_activity() {
        let mut app = app();
        let task = TaskKey("TRAIL-1".into());
        send(&mut app, [snapshot(0, vec![])]);
        let phase = |seq, phase| event(seq, FactoryEvent::RunPhase { task: task.clone(), phase });
        send(&mut app, [phase(1, RunPhase::Preparing { cold: true }), phase(2, RunPhase::Agent)]);
        let tool = FactoryEvent::ToolCall { task: task.clone(), name: "Bash".into(), detail: None };
        let step = FactoryEvent::Step { task: task.clone(), step: 1, spend: Usd::ZERO };
        send(&mut app, [event(3, tool), event(4, step)]);

        let [run] = &runs(&mut app)[..] else { panic!("one run") };
        assert_eq!((run.phase, run.steps, run.tool_calls), (RunPhase::Agent, 1, 1));
        assert_eq!(run.last_tool.as_deref(), Some("Bash"));
        assert_eq!(app.world().resource::<FactoryActivity>().0.len(), 4);

        send(&mut app, [event(5, FactoryEvent::RunEnded { task })]);
        assert!(runs(&mut app).is_empty());
    }

    #[derive(Resource, Default)]
    struct StatusChanges(usize);

    fn count_status_changes(status: Res<FactoryStatus>, mut changes: ResMut<StatusChanges>) {
        if status.is_changed() {
            changes.0 += 1;
        }
    }

    #[test]
    fn a_tool_call_or_a_step_leaves_the_status_unchanged_for_what_reads_it() {
        let mut app = app();
        app.init_resource::<StatusChanges>().add_systems(Update, count_status_changes);
        let task = TaskKey("TRAIL-1".into());
        send(&mut app, [snapshot(0, vec![])]);
        send(&mut app, [event(1, FactoryEvent::RunPhase { task: task.clone(), phase: RunPhase::Agent })]);
        let changes = |app: &App| app.world().resource::<StatusChanges>().0;
        let before = changes(&app);

        let tool = FactoryEvent::ToolCall { task: task.clone(), name: "Bash".into(), detail: None };
        send(&mut app, [event(2, tool), event(3, FactoryEvent::Step { task, step: 1, spend: Usd::ZERO })]);
        assert_eq!(changes(&app), before, "only the activity log and the run moved");
        assert_eq!(app.world().resource::<FactoryActivity>().0.len(), 3);

        send(&mut app, [event(4, FactoryEvent::Holding { holding: Some("a person's PR goes first".into()) })]);
        assert_eq!(changes(&app), before + 1, "what the merger holds is status");
    }

    #[test]
    fn a_snapshot_replaces_a_repos_state_even_with_lower_numbers() {
        let mut app = app();
        send(&mut app, [snapshot(9, vec![sandbox("a", SandboxState::Idle), sandbox("b", SandboxState::Idle)])]);
        // The control plane restarted: the numbers start over, and the sandboxes are what its reconcile found.
        send(&mut app, [snapshot(1, vec![sandbox("b", SandboxState::Busy)])]);
        assert_eq!(campsites(&mut app), [("b".into(), SandboxState::Busy)]);
        let hold = FactoryEvent::Holding { holding: Some("#306 has auto-merge on but CI failed".into()) };
        send(&mut app, [event(2, hold)]);
        assert_eq!(
            app.world().resource::<FactoryStatus>().holds(),
            ["o/r: holding merges: #306 has auto-merge on but CI failed"]
        );
        send(&mut app, [event(3, FactoryEvent::Holding { holding: None })]);
        assert!(app.world().resource::<FactoryStatus>().holds().is_empty());
        send(&mut app, [event(4, FactoryEvent::RestartNeeded { sections: vec!["profiles".into()] })]);
        let said = app.world().resource::<FactoryStatus>().holds();
        assert!(said[0].starts_with("o/r: restart the server to apply the changed [factory] settings (profiles)"));
        send(&mut app, [event(5, FactoryEvent::RestartNeeded { sections: Vec::new() })]);
        assert!(app.world().resource::<FactoryStatus>().holds().is_empty());
        let err = FactoryEvent::Error { message: "boom".into() };
        send(&mut app, [event(6, err)]);
        assert_eq!(app.world().resource::<FactoryStatus>().repos["o/r"].last_error.as_ref().unwrap().1, "boom");
    }

    #[test]
    fn human_grades_come_from_the_snapshots_and_default_to_the_table_before_one() {
        let mut app = app();
        let g = |n| Grade::new(n).unwrap();
        assert_eq!(app.world().resource::<FactoryStatus>().human_grades(), [g(3), g(4)]);
        let FactoryUpdate::Snapshot(mut repos) = snapshot(1, vec![]) else { unreachable!() };
        // A snapshot that doesn't say keeps the table.
        assert_eq!(repos[0].snapshot.human_grades, None);
        send(&mut app, [FactoryUpdate::Snapshot(repos.clone())]);
        assert_eq!(app.world().resource::<FactoryStatus>().human_grades(), [g(3), g(4)]);
        repos[0].snapshot.human_grades = Some(vec![g(2), g(4)]);
        send(&mut app, [FactoryUpdate::Snapshot(repos.clone())]);
        assert_eq!(app.world().resource::<FactoryStatus>().human_grades(), [g(2), g(4)]);
        repos[0].snapshot.human_grades = Some(Vec::new());
        send(&mut app, [FactoryUpdate::Snapshot(repos)]);
        assert!(app.world().resource::<FactoryStatus>().human_grades().is_empty());
        // One repo that says and one that doesn't: only the one that said counts.
        let FactoryUpdate::Snapshot(mut two) = snapshot(1, vec![]) else { unreachable!() };
        two[0].snapshot.human_grades = Some(vec![g(2)]);
        let silent = two[0].snapshot.clone();
        two.push(RepoSnapshot { repo: "o/other".into(), snapshot: FactorySnapshot { human_grades: None, ..silent } });
        let mut app = self::app();
        send(&mut app, [FactoryUpdate::Snapshot(two)]);
        assert_eq!(app.world().resource::<FactoryStatus>().human_grades(), [g(2)]);
    }

    #[test]
    fn a_task_is_labelled_from_the_gates_of_the_repo_that_works_its_project() {
        let g = |n| Grade::new(n).unwrap();
        let repo = crate::factory::RepoState::gated;
        let mut status = FactoryStatus::default();
        status.repos.insert("o/a".into(), repo("TRAIL-102", vec![g(3), g(4)]));
        status.repos.insert("o/b".into(), repo("OTHER-1", vec![g(2), g(4)]));
        assert_eq!(status.human_grades_for(Some("TRAIL")), [g(3), g(4)]);
        assert_eq!(status.human_grades_for(Some("OTHER")), [g(2), g(4)]);
        // A project no repo works gets every repo's.
        assert_eq!(status.human_grades_for(Some("NONE")), [g(2), g(3), g(4)]);
        assert_eq!(status.human_grades_for(None), [g(2), g(3), g(4)]);
        // A queue key with no project prefix belongs to no project, not to the empty one.
        status.repos.insert("o/c".into(), repo("-5", vec![g(2)]));
        assert_eq!(status.human_grades_for(Some("")), [g(2), g(3), g(4)]);
        assert_eq!(project_of("-5"), None);
        assert_eq!(project_of("TRAIL-5"), Some("TRAIL"));
        status.repos.remove("o/c");
        // A project whose repo hasn't said gets what the others say.
        status.repos.get_mut("o/b").unwrap().human_grades = None;
        assert_eq!(status.human_grades_for(Some("OTHER")), [g(3), g(4)]);
    }

    #[test]
    fn a_control_plane_that_is_not_running_is_shown_until_it_is() {
        let mut app = app();
        let off = FactoryState::Starting { reason: Some("keyring locked".into()) };
        send(&mut app, [FactoryUpdate::Control(Some(off.clone())), snapshot(1, vec![])]);
        let status = app.world().resource::<FactoryStatus>();
        assert_eq!(status.link, FactoryLink::Control(off));
        assert_eq!(status.label(), "factory starting: keyring locked");
        send(&mut app, [FactoryUpdate::Control(Some(FactoryState::Running)), snapshot(2, vec![])]);
        assert_eq!(app.world().resource::<FactoryStatus>().link, FactoryLink::Running);
        // A server that sends no state is taken to be running.
        send(&mut app, [FactoryUpdate::Control(None), snapshot(3, vec![])]);
        assert_eq!(app.world().resource::<FactoryStatus>().link, FactoryLink::Running);
    }

    #[test]
    fn an_unreachable_server_keeps_the_last_known_state_and_says_so() {
        let mut app = app();
        send(&mut app, [snapshot(3, vec![sandbox("a", SandboxState::Idle)])]);
        assert_eq!(app.world().resource::<FactoryStatus>().label(), "factory running");
        send(&mut app, [FactoryUpdate::Unreachable]);
        assert_eq!(app.world().resource::<FactoryStatus>().label(), "unreachable");
        assert_eq!(campsites(&mut app), [("a".into(), SandboxState::Idle)]);
        // Back again: the new snapshot makes it current.
        send(&mut app, [snapshot(1, vec![])]);
        assert_eq!(app.world().resource::<FactoryStatus>().label(), "factory running");
        assert!(campsites(&mut app).is_empty());
    }

    #[test]
    fn a_reset_forgets_the_old_factory() {
        let mut app = app();
        send(&mut app, [snapshot(3, vec![sandbox("a", SandboxState::Idle)])]);
        assert_eq!(campsites(&mut app).len(), 1);
        send(&mut app, [FactoryUpdate::Reset]);
        let status = app.world().resource::<FactoryStatus>();
        assert_eq!(status.label(), "unreachable");
        assert!(status.repos.is_empty());
        assert!(campsites(&mut app).is_empty());
        // A later snapshot starts afresh, whatever its sequence.
        send(&mut app, [snapshot(1, vec![sandbox("b", SandboxState::Idle)])]);
        assert_eq!(campsites(&mut app), [("b".into(), SandboxState::Idle)]);
    }

    #[test]
    fn a_factory_too_old_says_so_instead_of_stopped() {
        let mut app = app();
        send(&mut app, [FactoryUpdate::TooOld("reinstall it".into())]);
        assert_eq!(app.world().resource::<FactoryStatus>().label(), "reinstall it");
    }

    #[test]
    fn a_refused_request_shows_why_and_when_it_is_tried_again() {
        let mut app = app();
        send(&mut app, [FactoryUpdate::Refused("not allowed; trying again in 8 s".into())]);
        assert_eq!(app.world().resource::<FactoryStatus>().label(), "not allowed; trying again in 8 s");
    }
}
