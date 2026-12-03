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
use super::basecamp::lamp;
use super::look::{BEACON_GLOW, FLARE_GLOW};
use super::mesh;
use super::place::{self, Hiker, Station};
use super::projects::Shown;
use super::range::RangePeak;
use crate::factory::{FactoryStatus, Run, factory_ran};
use crate::inspector::{Selection, Subject};
use crate::widgets::{Keyed, token};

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

/// A part of a hiker's light (the flare's smoke or fire, the beacon's post or lantern, or the light either casts),
/// shown while the hiker waits on what lights it.
#[derive(Component)]
pub(super) struct LightPart(Light);

/// How fast a hiker's step bobs it, in radians a second, and how high.
const BOB_RATE: f32 = 11.0;
const BOB: f32 = 0.06;
/// How brightly a flare and a beacon light the ground round them by night, in lumens, and how far.
const FLARE_LAMP: f32 = 60_000.0;
const BEACON_LAMP: f32 = 14_000.0;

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
            c.spawn((
                Mesh3d(look.gear_mesh.clone()),
                MeshMaterial3d(look.gear.clone()),
                Pickable::IGNORE,
                ChildOf(hiker),
            ));
            spawn_lights(c, look, hiker, to.waits);
            hiker
        },
        |c, e, to| {
            c.entity(e).insert(to.clone());
        },
    );
}

/// Spawns a hiker's lights, each part shown only while it waits on what lights it: a flare's smoke and fire, a
/// beacon's post and lantern, and the light each casts by night.
fn spawn_lights(c: &mut Commands, look: &super::Look, hiker: Entity, waits: Waits) {
    let parts = [
        (Light::Flare, &look.smoke_mesh, &look.smoke),
        (Light::Flare, &look.flare_mesh, &look.flare),
        (Light::Beacon, &look.post_mesh, &look.stone),
        (Light::Beacon, &look.glass_mesh, &look.beacon),
    ];
    for (light, shape, material) in parts {
        let part = (Mesh3d(shape.clone()), MeshMaterial3d(material.clone()), Pickable::IGNORE);
        c.spawn((part, LightPart(light), light_shown(waits, light), ChildOf(hiker)));
    }
    let lamps = [
        (Light::Flare, Vec3::Y * mesh::FLARE_HEIGHT, FLARE_LAMP, 9.0, token::STATUS_WARN),
        (Light::Beacon, mesh::BEACON_LAMP, BEACON_LAMP, 3.0, token::PEAK_BEACON),
    ];
    for (light, at, lumens, reach, tone) in lamps {
        c.spawn((lamp(at, lumens, reach, tone), LightPart(light), light_shown(waits, light), ChildOf(hiker)));
    }
}

/// Whether a part of `light` shows on a hiker that waits on `waits`.
fn light_shown(waits: Waits, light: Light) -> Visibility {
    if waits.light() == Some(light) { Visibility::Inherited } else { Visibility::Hidden }
}

/// How high a walking hiker's step lifts it `seconds` into its walk: nothing while it stands, or under less motion.
pub fn bob(walking: bool, seconds: f32) -> f32 {
    if walking { BOB * (seconds * BOB_RATE).sin().abs() } else { 0.0 }
}

/// Pulses the beacons' lanterns and makes the flares flicker, on `Time`, unless the desktop asks for less motion.
pub(super) fn pulse_lights(
    time: Res<Time>,
    appearance: Res<Appearance>,
    scene: Res<Scene3d>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if appearance.reduce_motion() {
        return;
    }
    let t = time.elapsed_secs();
    let beacon = BEACON_GLOW * (1.0 + 0.45 * (t * 2.4).sin());
    let flare = FLARE_GLOW * (1.0 + 0.2 * (t * 13.0).sin() + 0.1 * (t * 29.0).sin());
    for (handle, glow) in [(&scene.look.beacon, beacon), (&scene.look.flare, flare)] {
        if let Some(mut material) = materials.get_mut(handle) {
            material.emissive = material.base_color.to_linear() * glow;
        }
    }
}

/// Walks each hiker along its trail toward where it is headed, bobbing as it steps, stands it there in the world as
/// the range is laid out now, and shows its light while it waits on what lights it.
pub(super) fn walk_hikers(
    time: Res<Time>,
    appearance: Res<Appearance>,
    shown: Res<Shown>,
    mut hikers: Query<(&ClimbTo, &mut ClimbAt, &mut Transform, &Children)>,
    mut lights: Query<(&LightPart, &mut Visibility)>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let step = 1.0 - (-PACE * time.delta_secs()).exp();
    for (to, mut at, mut transform, children) in &mut hikers {
        let gap = to.distance - at.0;
        let still = appearance.reduce_motion() || gap.abs() < ARRIVED;
        let next = if still { to.distance } else { at.0 + gap * step };
        if next != at.0 {
            at.0 = next;
            redraw.write(RequestRedraw);
        }
        if let Some(peak) = shown.range.peak(&to.project) {
            let mut pose = hiker_pose(peak, at.0);
            pose.translation.y += bob(!still, time.elapsed_secs());
            transform.set_if_neq(pose);
        }
        for child in children {
            if let Ok((LightPart(light), mut visibility)) = lights.get_mut(*child) {
                visibility.set_if_neq(light_shown(to.waits, *light));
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

    #[test]
    fn a_hikers_light_shows_only_while_it_waits_on_what_lights_it_and_it_bobs_only_while_walking() {
        assert_eq!(light_shown(Waits::Answer, Light::Flare), Visibility::Inherited);
        assert_eq!(light_shown(Waits::Answer, Light::Beacon), Visibility::Hidden);
        assert_eq!(light_shown(Waits::Person, Light::Beacon), Visibility::Inherited);
        assert_eq!(light_shown(Waits::No, Light::Flare), Visibility::Hidden);
        assert_eq!(bob(false, 0.3), 0.0);
        let lifts: Vec<f32> = (0..20).map(|i| bob(true, i as f32 * 0.05)).collect();
        assert!(lifts.iter().all(|l| (0.0..=BOB).contains(l)) && lifts.iter().any(|l| *l > BOB / 2.0));
    }
}
