//! The hikers: one on its project's trail for each live run, as high as its run's phase has got; one for each task
//! the factory parked on a question, stopped at the agent's cairn with a flare over it that shows across the range;
//! and one for each task of the factory's in review with no run going, waiting at the gate under the summit, with a
//! beacon over it when what it waits on is a person. Each is keyed by its task under [`HikerRoot`]; a change of phase moves its target, and it walks there along
//! its trail rather than jumping, unless the desktop asks for less motion. Clicking one opens its task; pointing at
//! one says more about its run.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::RequestRedraw;
use trailhead_factory::RunPhase;
use trailhead_model::{Dependency, Status, Task};
use trailhead_shell::mirror::Mirrored;
use trailhead_ui::Appearance;

use super::basecamp::lamp;
use super::look::{BEACON_GLOW, FLARE_GLOW};
use super::mesh;
use super::place::{self, Hiker, Station};
use super::projects::Shown;
use super::queue;
use super::range::RangePeak;
use super::{PeakPart, Scene3d};
use crate::factory::{Campsite, FactoryStatus, Run, factory_ran};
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
    /// Whether its run is in review on the ridge, where a verdict lands.
    reviewing: bool,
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
    /// Its turn: ready, in the factory's queue at its trail's foot, this many ahead of it.
    Queued(usize),
}

impl Waits {
    /// Whether it carries a light, and which.
    fn light(self) -> Option<Light> {
        match self {
            Waits::Answer => Some(Light::Flare),
            Waits::Person => Some(Light::Beacon),
            Waits::No | Waits::Review | Waits::Merge | Waits::Queued(_) => None,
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

/// How far apart, in world units, the tasks in a trail's queue stand, and the share of the climb that stands for, so
/// a place in line is a distance below the foot (negative) and a hiker walks from its place up onto the trail.
const QUEUE_APART: f32 = 0.95;
const QUEUE_SHARE: f32 = 0.04;

/// How far "up" its trail the task `place` in its queue stands: below the foot, out along the valley.
pub fn queue_distance(place: usize) -> f32 {
    -((place + 1) as f32) * QUEUE_SHARE
}

/// Where a trail's queue stands, for the woods to keep clear of.
pub fn queue_line(peak: &RangePeak) -> Vec<Vec3> {
    (0..=queue::QUEUE_SHOWN).map(|i| hiker_pose(peak, queue_distance(i)).translation).collect()
}

/// Where a hiker `distance` up `peak`'s trail stands in the world, facing up the trail; below the foot (a negative
/// distance), in its queue on the valley floor, out from the foot away from the peak, facing the foot.
pub fn hiker_pose(peak: &RangePeak, distance: f32) -> Transform {
    if distance < 0.0 {
        let foot = peak.trail_at(0.0);
        let center = Vec3::new(peak.spot.center.x, 0.0, peak.spot.center.y);
        let out = Vec3::new(foot.x - center.x, 0.0, foot.z - center.z).normalize_or(Vec3::Z);
        let mut at = foot + out * (-distance / QUEUE_SHARE * QUEUE_APART);
        at.y = peak.peak.height_at(Vec2::new(at.x - center.x, at.z - center.z));
        return Transform::from_translation(at).with_rotation(Quat::from_rotation_arc(Vec3::Z, -out));
    }
    let ahead = peak.trail_at((distance + 0.004).min(1.0)) - peak.trail_at((distance - 0.004).max(0.0));
    let level = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::Z);
    Transform::from_translation(peak.trail_at(distance)).with_rotation(Quat::from_rotation_arc(Vec3::Z, level))
}

/// Where each hiker is headed, for the projects shown: the runs by phase; the tasks waiting with no run going, the
/// parked ones at the agent's spot and the ones in review at the gate; and the queue at each trail's foot.
fn targets(
    shown: &Shown,
    runs: &[(&str, RunPhase)],
    waiting: &[(&str, Waits)],
    queued: &[(String, usize)],
) -> Vec<(String, ClimbTo)> {
    let station = |w: Waits| if w == Waits::Answer { Station::Run(RunPhase::Agent) } else { Station::Gate };
    let all = runs.iter().map(|(k, p)| (*k, Station::Run(*p))).chain(waiting.iter().map(|(k, w)| (*k, station(*w))));
    let climbing = place::hikers(all).into_iter().map(|Hiker { key, project, distance }| {
        let waits = waiting.iter().find(|(k, _)| *k == key).map_or(Waits::No, |(_, w)| *w);
        let reviewing = runs.iter().any(|(k, p)| *k == key && *p == RunPhase::Reviewing);
        (key, ClimbTo { project, distance, waits, reviewing })
    });
    let in_line = queued.iter().filter_map(|(key, place)| {
        let project = crate::factory::project_of(key)?.to_string();
        Some((
            key.clone(),
            ClimbTo { project, distance: queue_distance(*place), waits: Waits::Queued(*place), reviewing: false },
        ))
    });
    climbing.chain(in_line).filter(|(_, to)| shown.range.peak(&to.project).is_some()).collect()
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

/// A run or a sandbox changed.
type RunsChanged = Or<(Changed<Run>, Changed<Campsite>)>;

/// What went from the mirrors that the hikers are made from.
type Removed<'w, 's> = (
    RemovedComponents<'w, 's, Run>,
    RemovedComponents<'w, 's, Mirrored<Task>>,
    RemovedComponents<'w, 's, Mirrored<Dependency>>,
);

/// What [`sync_hikers`] has drawn: the root, the hikers by task, and where each was headed last, to tell a verdict
/// from.
type DrawnHikers = (Option<Entity>, Keyed<ClimbTo>, Vec<(String, ClimbTo)>);

/// What the hikers are made from: the factory's runs and sandboxes, and the tasks and their dependencies.
#[derive(SystemParam)]
pub(super) struct Mirrors<'w, 's> {
    runs: Query<'w, 's, &'static Run>,
    campsites: Query<'w, 's, &'static Campsite>,
    tasks: Query<'w, 's, Ref<'static, Mirrored<Task>>>,
    dependencies: Query<'w, 's, Ref<'static, Mirrored<Dependency>>>,
    changed: Query<'w, 's, (), RunsChanged>,
    removed: Removed<'w, 's>,
    factory: Res<'w, FactoryStatus>,
}

impl Mirrors<'_, '_> {
    /// Whether anything the hikers are made from changed since the last frame.
    fn changed(&mut self) -> bool {
        let removed = self.removed.0.read().count() + self.removed.1.read().count() + self.removed.2.read().count();
        removed > 0
            || !self.changed.is_empty()
            || self.factory.is_changed()
            || self.tasks.iter().any(|t| t.is_changed())
            || self.dependencies.iter().any(|d| d.is_changed())
    }
}

/// Keeps a hiker for each live run, parked or reviewed task and task in a queue, with its target moved in place when
/// its run changes phase.
pub(super) fn sync_hikers(
    mut mirrors: Mirrors,
    shown: Res<Shown>,
    scene: Res<Scene3d>,
    root: Query<Entity, With<HikerRoot>>,
    mut commands: Commands,
    mut drawn: Local<DrawnHikers>,
    time: Res<Time>,
) {
    let Ok(root) = root.single() else { return };
    let fresh = drawn.0 != Some(root);
    if !(mirrors.changed() || fresh || shown.is_changed()) {
        return;
    }
    if fresh {
        drawn.1.forget();
        drawn.0 = Some(root);
    }
    let factory = &mirrors.factory;
    let runs: Vec<(&str, RunPhase)> = mirrors.runs.iter().map(|r| (r.status.task.0.as_str(), r.status.phase)).collect();
    let running: Vec<&str> = runs.iter().map(|r| r.0).collect();
    let tasks: Vec<&Task> = mirrors.tasks.iter().map(|t| &t.into_inner().0).collect();
    let waiting = waiting(tasks.iter().copied(), &running, |t| wants_a_person(factory, t));
    let held = mirrors.campsites.iter().filter_map(|c| c.status.task.as_ref().map(|t| t.0.as_str()));
    let busy: Vec<&str> = running.iter().copied().chain(held).collect();
    let dependencies: Vec<&Dependency> = mirrors.dependencies.iter().map(|d| &d.into_inner().0).collect();
    let queued = queue::queue(&tasks, &dependencies, &factory.queues(), &busy);
    let wanted = targets(&shown, &runs, &waiting, &queued);
    let look = &scene.look;
    if !fresh {
        for (key, before) in &drawn.2 {
            let after = wanted.iter().find(|(k, _)| k == key).map(|(_, to)| to);
            let (Some(verdict), Some(peak)) = (verdict(before, after), shown.range.peak(&before.project)) else {
                continue;
            };
            let at = hiker_pose(peak, before.distance).translation + Vec3::Y * BURST_OVER;
            let material = if verdict == Verdict::Approved { &look.burst_ok } else { &look.burst_rework };
            let burst = (Mesh3d(look.burst_mesh.clone()), MeshMaterial3d(material.clone()), Pickable::IGNORE);
            let started = time.elapsed_secs();
            commands.spawn((burst, Transform::from_translation(at), Burst { started, at }, PeakPart));
        }
    }
    drawn.2.clone_from(&wanted);
    drawn.1.sync(
        &mut commands,
        &[(root, wanted)],
        |c, key, to| {
            let pose = shown.range.peak(&to.project).map(|p| hiker_pose(p, to.distance)).unwrap_or_default();
            let body = (Mesh3d(look.hiker_mesh.clone()), MeshMaterial3d(body(look, to.waits)), Pickable::default());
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
            c.entity(e).insert((to.clone(), MeshMaterial3d(body(look, to.waits))));
        },
    );
}

/// What a review on the ridge came to: on to the gate, or back down the trail to rework.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Approved,
    Rework,
}

/// The verdict a hiker's move says, if it says one: from review on the ridge up to the gate is an approval, and back
/// down the trail (a rework's run, or into the queue again) is changes requested. Anything else, or a hiker gone
/// from the range, says nothing the mirrors can tell.
pub(super) fn verdict(before: &ClimbTo, after: Option<&ClimbTo>) -> Option<Verdict> {
    let after = after.filter(|_| before.reviewing)?;
    if matches!(after.waits, Waits::Person | Waits::Review | Waits::Merge) {
        Some(Verdict::Approved)
    } else if !after.reviewing && after.distance < before.distance {
        Some(Verdict::Rework)
    } else {
        None
    }
}

/// How high over a hiker its verdict bursts, how long the burst lasts, and how big it grows.
const BURST_OVER: f32 = 1.9;
const BURST_SECS: f32 = 1.6;
const BURST_GROWS: (f32, f32) = (0.7, 1.8);

/// A verdict bursting on the ridge where the hiker heard it.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct Burst {
    started: f32,
    at: Vec3,
}

/// How big a burst is `age` seconds in: growing from the start (so it shows at once, and in a still shot), then
/// shrinking away at the end; `None` once it is over. Under less motion it holds its size until it goes.
pub fn burst_size(age: f32, still: bool) -> Option<f32> {
    if age >= BURST_SECS {
        return None;
    }
    let t = (age / BURST_SECS).clamp(0.0, 1.0);
    if still {
        return Some(BURST_GROWS.0);
    }
    let grown = BURST_GROWS.0 + (BURST_GROWS.1 - BURST_GROWS.0) * (1.0 - (1.0 - t).powi(3));
    Some(if t > 0.75 { grown * (1.0 - t) / 0.25 } else { grown })
}

/// Grows each burst and turns it to face the camera, on `Time`, and ends it once it is over.
pub(super) fn play_bursts(
    time: Res<Time>,
    appearance: Res<Appearance>,
    (orbit, framing): (Res<super::orbit::Orbit>, Res<super::Framing>),
    mut bursts: Query<(Entity, &Burst, &mut Transform)>,
    mut commands: Commands,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let facing = orbit.transform(framing.0.look_at).rotation;
    for (entity, burst, mut place) in &mut bursts {
        let Some(size) = burst_size(time.elapsed_secs() - burst.started, appearance.reduce_motion()) else {
            commands.entity(entity).try_despawn();
            continue;
        };
        place.set_if_neq(Transform::from_translation(burst.at).with_rotation(facing).with_scale(Vec3::splat(size)));
        redraw.write(RequestRedraw);
    }
}

/// What a hiker wears: its headlamp's glow on the trail, none while it waits its turn in a queue.
fn body(look: &super::Look, waits: Waits) -> Handle<StandardMaterial> {
    if matches!(waits, Waits::Queued(_)) { look.resting.clone() } else { look.hiker.clone() }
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
        let queued = [("A-9".to_string(), 0), ("C-9".to_string(), 0)];
        let wanted = targets(&shown, &[("A-1", RunPhase::Agent), ("C-1", RunPhase::Agent)], &waiting, &queued);
        let keys: Vec<&str> = wanted.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["A-1", "B-2", "B-3", "A-9"]);
        assert_eq!(wanted[3].1.waits, Waits::Queued(0));
        assert!(wanted[3].1.distance < 0.0, "in line below the foot");
        let agent = place::distance(RunPhase::Agent);
        assert_eq!(wanted[0].1, ClimbTo { project: "A".into(), distance: agent, waits: Waits::No, reviewing: false });
        assert_eq!((wanted[1].1.distance, wanted[1].1.waits), (agent, Waits::Answer), "parked at the agent's spot");
        assert_eq!((wanted[2].1.distance, wanted[2].1.waits), (Station::Gate.distance(), Waits::Person));
        let a = shown.range.peak("A").unwrap();
        let pose = hiker_pose(a, wanted[0].1.distance);
        assert!(pose.translation.distance(a.trail_at(wanted[0].1.distance)) < 1e-4);
    }

    #[test]
    fn a_review_moving_up_to_the_gate_is_an_approval_and_back_down_is_a_rework() {
        let at =
            |distance: f32, waits: Waits, reviewing: bool| ClimbTo { project: "A".into(), distance, waits, reviewing };
        let ridge = at(0.8, Waits::No, true);
        assert_eq!(verdict(&ridge, Some(&at(0.88, Waits::Person, false))), Some(Verdict::Approved));
        assert_eq!(verdict(&ridge, Some(&at(0.88, Waits::Merge, false))), Some(Verdict::Approved));
        assert_eq!(verdict(&ridge, Some(&at(0.28, Waits::No, false))), Some(Verdict::Rework));
        assert_eq!(verdict(&ridge, Some(&at(queue_distance(0), Waits::Queued(0), false))), Some(Verdict::Rework));
        assert_eq!(verdict(&ridge, Some(&ridge)), None, "still in review");
        assert_eq!(verdict(&ridge, None), None, "gone: the mirrors don't say why");
        assert_eq!(verdict(&at(0.28, Waits::No, false), Some(&at(0.5, Waits::No, false))), None, "not on the ridge");
    }

    #[test]
    fn a_burst_shows_at_once_grows_and_goes_and_holds_still_under_less_motion() {
        assert_eq!(burst_size(0.0, false), Some(BURST_GROWS.0));
        let middle = burst_size(BURST_SECS * 0.6, false).unwrap();
        assert!(middle > BURST_GROWS.0, "it grows");
        assert!(burst_size(BURST_SECS * 0.95, false).unwrap() < middle, "and shrinks away");
        assert_eq!(burst_size(BURST_SECS, false), None);
        assert_eq!(burst_size(BURST_SECS * 0.6, true), Some(BURST_GROWS.0));
        assert_eq!(burst_size(BURST_SECS, true), None);
    }

    #[test]
    fn a_queue_stands_in_line_out_from_the_foot_facing_it_and_joins_the_trail_without_a_jump() {
        let shown = shown(&["A"]);
        let a = shown.range.peak("A").unwrap();
        let foot = a.trail_at(0.0);
        let places: Vec<Transform> = (0..4).map(|i| hiker_pose(a, queue_distance(i))).collect();
        for (i, w) in places.windows(2).enumerate() {
            let gap = w[0].translation.distance(w[1].translation);
            assert!((gap - QUEUE_APART).abs() < 0.2, "{i}: {gap}");
            assert!(w[1].translation.distance(foot) > w[0].translation.distance(foot), "further back in line");
        }
        let facing = places[0].rotation * Vec3::Z;
        assert!(facing.dot((foot - places[0].translation).normalize()) > 0.9, "facing the foot");
        let just_below = hiker_pose(a, -1e-4).translation;
        assert!(just_below.distance(foot) < 0.01, "the line runs into the trail's foot");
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
