//! The hikers: one on its project's trail for each live run, as high as its run's phase has got, and one for each
//! task the factory parked on a question, stopped at the agent's cairn with a flare over it that shows across the
//! range. Each is keyed by its task under [`HikerRoot`]; a change of phase moves its target, and it walks there along
//! its trail rather than jumping, unless the desktop asks for less motion. Clicking one opens its task; pointing at
//! one says more about its run.

use bevy::prelude::*;
use bevy::window::RequestRedraw;
use trailhead_factory::RunPhase;
use trailhead_model::{Status, Task};
use trailhead_shell::mirror::Mirrored;
use trailhead_ui::Appearance;

use super::Scene3d;
use super::place::{self, Hiker};
use super::projects::Shown;
use super::range::RangePeak;
use crate::factory::{Run, factory_ran};
use crate::inspector::{Selection, Subject};
use crate::widgets::Keyed;

/// The root the hikers stand under.
#[derive(Component)]
pub(super) struct HikerRoot;

/// A hiker, for its task.
#[derive(Component)]
pub struct HikerOf(pub String);

/// Where a hiker is headed: its project's trail, how far up, and whether it is parked on a question.
#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct ClimbTo {
    project: String,
    distance: f32,
    pub parked: bool,
}

/// How far up its trail a hiker stands now, on its way to its [`ClimbTo`].
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(super) struct ClimbAt(f32);

/// A parked hiker's flare.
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

/// Where each hiker is headed, for the projects shown: the runs by phase, and the parked tasks at the agent's spot.
fn targets(shown: &Shown, runs: &[(&str, RunPhase)], parked: &[&str]) -> Vec<(String, ClimbTo)> {
    let all = runs.iter().copied().chain(parked.iter().map(|k| (*k, RunPhase::Agent)));
    place::hikers(all)
        .into_iter()
        .filter(|h| shown.range.peak(&h.project).is_some())
        .map(|Hiker { key, project, distance }| {
            let parked = parked.contains(&key.as_str());
            (key, ClimbTo { project, distance, parked })
        })
        .collect()
}

/// The tasks the factory parked on a question with no run going: `needs_input`, once the factory has run them.
pub(super) fn parked<'a>(tasks: impl Iterator<Item = &'a Task>, runs: &[&str]) -> Vec<&'a str> {
    let mut keys: Vec<&str> = tasks
        .filter(|t| t.status == Status::NeedsInput && factory_ran(t) && !runs.contains(&t.key.as_str()))
        .map(|t| t.key.as_str())
        .collect();
    keys.sort_unstable();
    keys
}

/// Keeps a hiker for each live run and parked task, with its target moved in place when its run changes phase.
#[expect(clippy::too_many_arguments)]
pub(super) fn sync_hikers(
    runs: Query<&Run>,
    tasks: Query<Ref<Mirrored<Task>>>,
    changed: Query<(), Changed<Run>>,
    mut removed: (RemovedComponents<Run>, RemovedComponents<Mirrored<Task>>),
    shown: Res<Shown>,
    scene: Res<Scene3d>,
    root: Query<Entity, With<HikerRoot>>,
    mut commands: Commands,
    mut drawn: Local<(Option<Entity>, Keyed<ClimbTo>)>,
) {
    let Ok(root) = root.single() else { return };
    let fresh = drawn.0 != Some(root);
    let tasks_changed = tasks.iter().any(|t| t.is_changed()) || removed.1.read().count() > 0;
    if !(fresh || shown.is_changed() || !changed.is_empty() || removed.0.read().count() > 0 || tasks_changed) {
        return;
    }
    if fresh {
        drawn.1.forget();
        drawn.0 = Some(root);
    }
    let runs: Vec<(&str, RunPhase)> = runs.iter().map(|r| (r.status.task.0.as_str(), r.status.phase)).collect();
    let running: Vec<&str> = runs.iter().map(|r| r.0).collect();
    let parked = parked(tasks.iter().map(|t| &t.into_inner().0), &running);
    let wanted = targets(&shown, &runs, &parked);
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
            let shown = if to.parked { Visibility::Inherited } else { Visibility::Hidden };
            let flare = (Mesh3d(look.flare_mesh.clone()), MeshMaterial3d(look.flare.clone()), Flare, shown);
            c.spawn((flare, Pickable::IGNORE, ChildOf(hiker)));
            hiker
        },
        |c, e, to| {
            c.entity(e).insert(to.clone());
        },
    );
}

/// Walks each hiker along its trail toward where it is headed, stands it there in the world as the range is laid
/// out now, and lights its flare while it is parked.
pub(super) fn walk_hikers(
    time: Res<Time>,
    appearance: Res<Appearance>,
    shown: Res<Shown>,
    mut hikers: Query<(&ClimbTo, &mut ClimbAt, &mut Transform, &Children)>,
    mut flares: Query<&mut Visibility, With<Flare>>,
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
        let lit = if to.parked { Visibility::Inherited } else { Visibility::Hidden };
        for child in children {
            if let Ok(mut flare) = flares.get_mut(*child) {
                flare.set_if_neq(lit);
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
        let wanted = targets(&shown, &[("A-1", RunPhase::Agent), ("C-1", RunPhase::Agent)], &["B-2"]);
        let keys: Vec<&str> = wanted.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["A-1", "B-2"]);
        assert_eq!(
            wanted[0].1,
            ClimbTo { project: "A".into(), distance: place::distance(RunPhase::Agent), parked: false }
        );
        assert!(wanted[1].1.parked, "a parked task's hiker carries the flare");
        let a = shown.range.peak("A").unwrap();
        let pose = hiker_pose(a, wanted[0].1.distance);
        assert!(pose.translation.distance(a.trail_at(wanted[0].1.distance)) < 1e-4);
    }

    #[test]
    fn a_task_is_parked_when_the_factory_ran_it_it_waits_on_an_answer_and_no_run_is_going() {
        let task = |key: &str, status: &str, ran: bool| {
            let metadata = if ran { json!({"factory": {"attempt": 1}}) } else { json!({}) };
            fixture::task(json!({"key": key, "status": status, "metadata": metadata}))
        };
        let tasks = [
            task("A-1", "needs_input", true),
            task("A-2", "needs_input", false),
            task("A-3", "in_progress", true),
            task("A-4", "needs_input", true),
        ];
        assert_eq!(parked(tasks.iter(), &["A-4"]), ["A-1"]);
    }
}
