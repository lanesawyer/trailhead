//! The hikers: one on its project's trail for each live run, as high as its run's phase has got; one for each task
//! the factory parked on a question, stopped at the agent's cairn with a flare over it that shows across the range;
//! and one for each task of the factory's in review with no run going, waiting at the gate under the summit, with a
//! beacon over it when what it waits on is a person. Each is keyed by its task under [`HikerRoot`]; a change of phase moves its target, and it walks there along
//! its trail rather than jumping, unless the desktop asks for less motion. Clicking one opens its task; pointing at
//! one says more about its run.

use bevy::prelude::*;
use bevy::window::RequestRedraw;
use trailhead_factory::RunPhase;
use trailhead_model::{Status, Task};
use trailhead_shell::mirror::Mirrored;
use trailhead_ui::Appearance;

use super::Scene3d;
use super::place::{self, Hiker, Station};
use super::projects::Shown;
use super::range::RangePeak;
use crate::factory::{FactoryStatus, Run, factory_ran};
use crate::inspector::{Selection, Subject};
use crate::widgets::Keyed;

/// The root the hikers stand under.
#[derive(Component)]
pub(super) struct HikerRoot;

/// A hiker, for its task.
#[derive(Component)]
pub struct HikerOf(pub String);

/// Where a hiker is headed: its project's trail, how far up, and what it waits on, if anything.
#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct ClimbTo {
    project: String,
    distance: f32,
    pub waits: Waits,
}

/// What a hiker waits on, which its label says and its light shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Waits {
    /// Nothing: its run is going.
    #[default]
    No,
    /// An answer to its question: parked, with a flare.
    Answer,
    /// A person's review at the gate, with a beacon.
    Person,
    /// The factory's own review or merge, at the gate.
    Review,
    /// The merge of its approved pull request, at the gate.
    Merge,
}

impl Waits {
    /// Whether it carries a light, and which.
    fn light(self) -> Option<Light> {
        match self {
            Waits::Answer => Some(Light::Flare),
            Waits::Person => Some(Light::Beacon),
            Waits::No | Waits::Review | Waits::Merge => None,
        }
    }
}

/// A light over a hiker: a flare for a question, a beacon for a person's review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Light {
    Flare,
    Beacon,
}

/// How far up its trail a hiker stands now, on its way to its [`ClimbTo`].
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(super) struct ClimbAt(f32);

/// A hiker's light, shown while it waits on a person.
#[derive(Component)]
pub(super) struct Flare;

/// The hiker under the pointer, by task, whose label says more.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct HikerHover(pub Option<String>);

/// How quickly a hiker closes on where it is headed: most of the way in about a second.
const PACE: f32 = 3.0;
/// Closer than this share of the climb, a hiker has arrived.
const ARRIVED: f32 = 0.0005;

/// Where a hiker `distance` up `peak`'s trail stands in the world, facing up the trail.
pub fn hiker_pose(peak: &RangePeak, distance: f32) -> Transform {
    let ahead = peak.trail_at((distance + 0.004).min(1.0)) - peak.trail_at((distance - 0.004).max(0.0));
    let level = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::Z);
    Transform::from_translation(peak.trail_at(distance)).with_rotation(Quat::from_rotation_arc(Vec3::Z, level))
}

/// Where each hiker is headed, for the projects shown: the runs by phase, and the tasks waiting with no run going,
/// the parked ones at the agent's spot and the ones in review at the gate.
fn targets(shown: &Shown, runs: &[(&str, RunPhase)], waiting: &[(&str, Waits)]) -> Vec<(String, ClimbTo)> {
    let station = |w: Waits| if w == Waits::Answer { Station::Run(RunPhase::Agent) } else { Station::Gate };
    let all = runs.iter().map(|(k, p)| (*k, Station::Run(*p))).chain(waiting.iter().map(|(k, w)| (*k, station(*w))));
    place::hikers(all)
        .into_iter()
        .filter(|h| shown.range.peak(&h.project).is_some())
        .map(|Hiker { key, project, distance }| {
            let waits = waiting.iter().find(|(k, _)| *k == key).map_or(Waits::No, |(_, w)| *w);
            (key, ClimbTo { project, distance, waits })
        })
        .collect()
}

/// The factory's tasks waiting with no run going, and on what: parked on a question (`needs_input`), in review on a
/// person (a grade whose gate wants one, `human`) or on the factory's own review, or approved and merging.
pub(super) fn waiting<'a>(
    tasks: impl Iterator<Item = &'a Task>,
    runs: &[&str],
    human: impl Fn(&Task) -> bool,
) -> Vec<(&'a str, Waits)> {
    let mut keys: Vec<(&str, Waits)> = tasks
        .filter(|t| factory_ran(t) && !runs.contains(&t.key.as_str()))
        .filter_map(|t| {
            let waits = match t.status {
                Status::NeedsInput => Waits::Answer,
                Status::InReview if human(t) => Waits::Person,
                Status::InReview => Waits::Review,
                Status::Approved => Waits::Merge,
                _ => return None,
            };
            Some((t.key.as_str(), waits))
        })
        .collect();
    keys.sort_unstable_by(|a, b| a.0.cmp(b.0));
    keys
}

/// Whether `task`'s grade wants a person at the gate, by its project's repos' gates.
pub(super) fn wants_a_person(factory: &FactoryStatus, task: &Task) -> bool {
    let project = crate::factory::project_of(task.key.as_str());
    task.grade.is_some_and(|g| factory.human_grades_for(project).contains(&g))
}

/// Keeps a hiker for each live run and parked task, with its target moved in place when its run changes phase.
#[expect(clippy::too_many_arguments)]
pub(super) fn sync_hikers(
    runs: Query<&Run>,
    tasks: Query<Ref<Mirrored<Task>>>,
    changed: Query<(), Changed<Run>>,
    mut removed: (RemovedComponents<Run>, RemovedComponents<Mirrored<Task>>),
    (shown, factory): (Res<Shown>, Res<FactoryStatus>),
    scene: Res<Scene3d>,
    root: Query<Entity, With<HikerRoot>>,
    mut commands: Commands,
    mut drawn: Local<(Option<Entity>, Keyed<ClimbTo>)>,
) {
    let Ok(root) = root.single() else { return };
    let fresh = drawn.0 != Some(root);
    let tasks_changed = tasks.iter().any(|t| t.is_changed()) || removed.1.read().count() > 0 || factory.is_changed();
    if !(fresh || shown.is_changed() || !changed.is_empty() || removed.0.read().count() > 0 || tasks_changed) {
        return;
    }
    if fresh {
        drawn.1.forget();
        drawn.0 = Some(root);
    }
    let runs: Vec<(&str, RunPhase)> = runs.iter().map(|r| (r.status.task.0.as_str(), r.status.phase)).collect();
    let running: Vec<&str> = runs.iter().map(|r| r.0).collect();
    let waiting = waiting(tasks.iter().map(|t| &t.into_inner().0), &running, |t| wants_a_person(&factory, t));
    let wanted = targets(&shown, &runs, &waiting);
    let look = &scene.look;
    drawn.1.sync(
        &mut commands,
        &[(root, wanted)],
        |c, key, to| {
            let pose = shown.range.peak(&to.project).map(|p| hiker_pose(p, to.distance)).unwrap_or_default();
            let body = (Mesh3d(look.hiker_mesh.clone()), MeshMaterial3d(look.hiker.clone()), Pickable::default());
            let mut hiker = c.spawn((body, pose, HikerOf(key.to_string()), to.clone(), ClimbAt(to.distance)));
            hiker.observe(open_hiker).observe(hover_hiker).observe(leave_hiker);
            let hiker = hiker.id();
            let (shown, material) = light_look(look, to.waits);
            let flare = (Mesh3d(look.flare_mesh.clone()), MeshMaterial3d(material), Flare, shown);
            c.spawn((flare, Pickable::IGNORE, ChildOf(hiker)));
            hiker
        },
        |c, e, to| {
            c.entity(e).insert(to.clone());
        },
    );
}

/// Whether a hiker's light shows, and in what: the flare's warning for a question, the accent for a person's review.
fn light_look(look: &super::Look, waits: Waits) -> (Visibility, Handle<StandardMaterial>) {
    match waits.light() {
        Some(Light::Flare) => (Visibility::Inherited, look.flare.clone()),
        Some(Light::Beacon) => (Visibility::Inherited, look.beacon.clone()),
        None => (Visibility::Hidden, look.flare.clone()),
    }
}

/// Walks each hiker along its trail toward where it is headed, stands it there in the world as the range is laid
/// out now, and shows its light while it waits on a person.
pub(super) fn walk_hikers(
    time: Res<Time>,
    appearance: Res<Appearance>,
    (shown, scene): (Res<Shown>, Res<Scene3d>),
    mut hikers: Query<(&ClimbTo, &mut ClimbAt, &mut Transform, &Children)>,
    mut lights: Query<(&mut Visibility, &mut MeshMaterial3d<StandardMaterial>), With<Flare>>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let step = 1.0 - (-PACE * time.delta_secs()).exp();
    for (to, mut at, mut transform, children) in &mut hikers {
        let gap = to.distance - at.0;
        let next = if appearance.reduce_motion() || gap.abs() < ARRIVED { to.distance } else { at.0 + gap * step };
        if next != at.0 {
            at.0 = next;
            redraw.write(RequestRedraw);
        }
        if let Some(peak) = shown.range.peak(&to.project) {
            transform.set_if_neq(hiker_pose(peak, at.0));
        }
        let (shown, material) = light_look(&scene.look, to.waits);
        for child in children {
            if let Ok((mut visibility, mut worn)) = lights.get_mut(*child) {
                visibility.set_if_neq(shown);
                if worn.0 != material {
                    worn.0 = material.clone();
                }
            }
        }
    }
}

/// A click on a hiker opens its task, unless the press became a drag that orbited the camera.
pub(super) fn open_hiker(
    click: On<PointerClick>,
    hikers: Query<&HikerOf>,
    tasks: Query<&Mirrored<Task>>,
    scene: Option<Res<Scene3d>>,
    mut selection: ResMut<Selection>,
) {
    if click.button != PointerButton::Primary || scene.is_none_or(|s| s.dragged) {
        return;
    }
    let Ok(HikerOf(key)) = hikers.get(click.entity) else { return };
    if let Some(task) = tasks.iter().find(|t| t.0.key.as_str() == key) {
        selection.0 = Some(Subject::Task(task.0.id.to_string()));
    }
}

fn hover_hiker(over: On<PointerOver>, hikers: Query<&HikerOf>, mut hover: ResMut<HikerHover>) {
    if let Ok(HikerOf(key)) = hikers.get(over.event_target()) {
        hover.set_if_neq(HikerHover(Some(key.clone())));
    }
}

fn leave_hiker(out: On<PointerOut>, hikers: Query<&HikerOf>, mut hover: ResMut<HikerHover>) {
    if let Ok(HikerOf(key)) = hikers.get(out.event_target())
        && hover.0.as_ref() == Some(key)
    {
        hover.set_if_neq(HikerHover(None));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use trailhead_shell::fixture;

    use super::*;
    use crate::peak::range::Range;

    fn shown(keys: &[&str]) -> Shown {
        Shown { rows: Vec::new(), range: Range::new(&keys.iter().map(|k| k.to_string()).collect::<Vec<_>>()) }
    }

    #[test]
    fn hikers_head_up_their_projects_trail_and_none_for_a_project_not_shown() {
        let shown = shown(&["A", "B"]);
        let waiting = [("B-2", Waits::Answer), ("B-3", Waits::Person)];
        let wanted = targets(&shown, &[("A-1", RunPhase::Agent), ("C-1", RunPhase::Agent)], &waiting);
        let keys: Vec<&str> = wanted.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["A-1", "B-2", "B-3"]);
        let agent = place::distance(RunPhase::Agent);
        assert_eq!(wanted[0].1, ClimbTo { project: "A".into(), distance: agent, waits: Waits::No });
        assert_eq!((wanted[1].1.distance, wanted[1].1.waits), (agent, Waits::Answer), "parked at the agent's spot");
        assert_eq!((wanted[2].1.distance, wanted[2].1.waits), (Station::Gate.distance(), Waits::Person));
        let a = shown.range.peak("A").unwrap();
        let pose = hiker_pose(a, wanted[0].1.distance);
        assert!(pose.translation.distance(a.trail_at(wanted[0].1.distance)) < 1e-4);
    }

    #[test]
    fn the_factorys_tasks_wait_on_an_answer_a_person_a_review_or_a_merge_once_their_run_is_over() {
        let task = |key: &str, status: &str, ran: bool| {
            let metadata = if ran { json!({"factory": {"attempt": 1}}) } else { json!({}) };
            fixture::task(json!({"key": key, "status": status, "metadata": metadata}))
        };
        let tasks = [
            task("A-1", "needs_input", true),
            task("A-2", "needs_input", false),
            task("A-3", "in_progress", true),
            task("A-4", "needs_input", true),
            task("A-5", "in_review", true),
            task("A-6", "in_review", true),
            task("A-7", "approved", true),
            task("A-8", "done", true),
        ];
        let human = |t: &Task| t.key.as_str() == "A-5";
        let got = waiting(tasks.iter(), &["A-4"], human);
        assert_eq!(
            got,
            [("A-1", Waits::Answer), ("A-5", Waits::Person), ("A-6", Waits::Review), ("A-7", Waits::Merge)]
        );
        assert_eq!(Waits::Answer.light(), Some(Light::Flare));
        assert_eq!(Waits::Person.light(), Some(Light::Beacon));
        assert_eq!(Waits::Review.light(), None);
    }
}
