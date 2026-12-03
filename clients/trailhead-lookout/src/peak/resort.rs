//! The summit, the gondolas and the resort (TRAIL-1168): a lodge with a gondola station on the valley floor at the
//! range's left end, and the last few tasks the factory merged standing in front of it. A merge seen while the range
//! is open raises its project's summit flag, then the task rides a cabin down a cable from that summit to the station
//! and joins the others; under `reduce_motion` it is simply there. The cable is strung only for the ride, since a
//! cable from every summit would cross the whole range. The geometry is plain functions, tested without a window; the
//! lodge is moved in place, a guest is keyed by its task, and a cabin and its cable live only for the ride.

use bevy::prelude::*;
use trailhead_model::Task;
use trailhead_shell::mirror::Mirrored;
use trailhead_ui::Appearance;

use super::climb::{PointedAt, SummitFlag};
use super::hikers::{HikerOf, open_hiker};
use super::mesh::{self, FLAG_TOP};
use super::projects::Shown;
use super::queue;
use super::range::Range;
use super::terrain::RADIUS;
use super::{PeakPart, Scene3d};
use crate::widgets::Keyed;

/// Where the gondola station's deck stands from the middle of the lodge.
pub const STATION: Vec3 = Vec3::new(2.6, 3.0, -0.8);
/// How long a merged task's flag takes to rise, and then its ride down, in seconds.
pub const FLAG_SECS: f32 = 1.2;
pub const RIDE_SECS: f32 = 5.0;
/// How far a summit flag is lowered before it is raised.
const FLAG_DROP: f32 = 0.9;
/// How far the cable sags, as a share of its length.
const SAG: f32 = 0.05;
/// The points a cable is drawn with.
const CABLE_STEPS: usize = 24;

/// How far round the lodge the woods keep clear.
pub const RESORT_ROOM: f32 = 4.5;

/// Where the resort's lodge stands: on the valley floor in front of the left end of the range, clear of the first
/// trail's foot and its queue; on the left, since the camera starts a little round to the right and looks across.
pub fn resort_at(range: &Range) -> Vec2 {
    let left = range.peaks.iter().map(|p| p.spot.center.x).fold(f32::MAX, f32::min).min(0.0);
    Vec2::new(left - RADIUS * 0.85, range.front() + 3.0)
}

/// The cable from a summit's flagpole down to the station, sagging between them.
pub fn cable(summit: Vec3, station: Vec3) -> Vec<Vec3> {
    let from = summit + Vec3::Y * FLAG_TOP;
    let sag = from.distance(station) * SAG;
    (0..=CABLE_STEPS)
        .map(|i| {
            let t = i as f32 / CABLE_STEPS as f32;
            from.lerp(station, t) - Vec3::Y * sag * 4.0 * t * (1.0 - t)
        })
        .collect()
}

/// The point `share` of the way along `points`.
pub fn along(points: &[Vec3], share: f32) -> Vec3 {
    let f = share.clamp(0.0, 1.0) * (points.len() - 1) as f32;
    let i = (f.floor() as usize).min(points.len() - 2);
    points[i].lerp(points[i + 1], f - i as f32)
}

/// Where the `place`th newest guest stands, from the middle of the lodge: in a row in front of its door.
pub fn guest_spot(place: usize) -> Vec2 {
    let middle = (queue::RESORT_HOLDS as f32 - 1.0) / 2.0;
    Vec2::new((place as f32 - middle) * 0.9, 2.0 + (place % 2) as f32 * 0.35)
}

/// How far along a merge's show is, `age` seconds in: how far its flag has risen, how far its cabin has come down,
/// and whether it is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RideClock {
    pub flag: f32,
    pub ride: f32,
    pub done: bool,
}

pub fn ride_clock(age: f32) -> RideClock {
    let flag = (age / FLAG_SECS).clamp(0.0, 1.0);
    let t = ((age - FLAG_SECS) / RIDE_SECS).clamp(0.0, 1.0);
    // Eased in and out, as a cabin leaves its station and slows into the next.
    let ride = t * t * (3.0 - 2.0 * t);
    RideClock { flag, ride, done: age >= FLAG_SECS + RIDE_SECS }
}

/// The resort: its lodge, which moves as the range does.
#[derive(Component)]
pub(super) struct ResortRoot;

/// The holder of the resort's guests, under the lodge.
#[derive(Component)]
pub(super) struct GuestRoot;

/// A task merged lately, standing at the resort.
#[derive(Component)]
pub(super) struct Guest;

/// A cabin riding a merged task down to the resort.
#[derive(Component)]
pub(super) struct Cabin;

/// A merge being shown: the task, its project, and when its flag began to rise. Public so a shot can set a ride
/// partway down.
#[derive(Clone, Debug, PartialEq)]
pub struct Ride {
    pub key: String,
    pub project: String,
    pub started: f32,
    /// Its cabin and the cable it rides, there only for the ride.
    cabin: Option<[Entity; 2]>,
}

/// The merges being shown now.
#[derive(Resource, Debug, Default)]
pub struct Rides(pub Vec<Ride>);

/// Spawns the lodge, the guests' holder and the cables' root.
pub(super) fn spawn_resort(commands: &mut Commands, scene: &Scene3d) {
    let look = &scene.look;
    let lodge = commands.spawn((Transform::default(), Visibility::default(), ResortRoot, PeakPart)).id();
    let parts =
        [(&look.lodge_mesh[0], &look.trunk), (&look.lodge_mesh[1], &look.gear), (&look.lodge_mesh[2], &look.window)];
    for (shape, material) in parts {
        commands.spawn((Mesh3d(shape.clone()), MeshMaterial3d(material.clone()), ChildOf(lodge)));
    }
    commands.spawn((Transform::default(), Visibility::default(), GuestRoot, ChildOf(lodge)));
}

/// What [`sync_resort`] has drawn: the guests' holder, the merges it last saw, and the guests by task.
type DrawnGuests = (Option<Entity>, Option<Vec<String>>, Keyed<usize>);

/// Keeps the lodge at the range's left end and a guest for each of the last merges; a merge seen while the range is
/// open starts a ride, unless the desktop asks for less motion.
pub(super) fn sync_resort(
    tasks: Query<Ref<Mirrored<Task>>>,
    (shown, scene, time, appearance): (Res<Shown>, Res<Scene3d>, Res<Time>, Res<Appearance>),
    mut lodge: Query<&mut Transform, With<ResortRoot>>,
    roots: Query<Entity, With<GuestRoot>>,
    mut rides: ResMut<Rides>,
    mut commands: Commands,
    mut drawn: Local<DrawnGuests>,
) {
    let Ok(guests) = roots.single() else { return };
    let fresh = drawn.0 != Some(guests);
    if !(fresh || shown.is_changed() || tasks.iter().any(|t| t.is_changed())) {
        return;
    }
    if fresh {
        *drawn = (Some(guests), None, Keyed::default());
    }
    let at = resort_at(&shown.range);
    for mut place in &mut lodge {
        place.set_if_neq(Transform::from_xyz(at.x, 0.0, at.y));
    }
    let look = &scene.look;
    let all: Vec<&Task> = tasks.iter().map(|t| &t.into_inner().0).collect();
    let merged = queue::resort(&all);
    if let Some(before) = &drawn.1
        && !appearance.reduce_motion()
    {
        let fresh: Vec<&String> =
            merged.iter().filter(|k| !before.contains(k) && !rides.0.iter().any(|r| &r.key == *k)).collect();
        for key in fresh {
            let Some(project) = crate::factory::project_of(key) else { continue };
            if shown.range.peak(project).is_some() {
                let ride =
                    Ride { key: key.clone(), project: project.into(), started: time.elapsed_secs(), cabin: None };
                rides.0.push(ride);
            }
        }
    }
    drawn.1 = Some(merged.clone());
    let wanted: Vec<(String, usize)> = merged.into_iter().enumerate().map(|(i, k)| (k, i)).collect();
    drawn.2.sync(
        &mut commands,
        &[(guests, wanted)],
        |c, key, place| {
            let body = (Mesh3d(look.hiker_mesh.clone()), MeshMaterial3d(look.resting.clone()), Pickable::default());
            let mut guest = c.spawn((body, guest_pose(*place), HikerOf(key.to_string()), Guest));
            let guest = guest.observe(open_hiker).observe(point_guest).observe(leave_guest).id();
            c.spawn((
                Mesh3d(look.gear_mesh.clone()),
                MeshMaterial3d(look.gear.clone()),
                Pickable::IGNORE,
                ChildOf(guest),
            ));
            guest
        },
        |c, e, place| {
            c.entity(e).insert(guest_pose(*place));
        },
    );
}

/// A guest at its place in front of the lodge, facing out.
fn guest_pose(place: usize) -> Transform {
    let at = guest_spot(place);
    Transform::from_xyz(at.x, 0.0, at.y)
}

/// Raises the summit flags and rides the cabins down their cables, on `Time`; hides a guest until its cabin arrives,
/// and ends a ride once it has.
#[expect(clippy::too_many_arguments)]
pub(super) fn ride_gondolas(
    time: Res<Time>,
    (shown, scene): (Res<Shown>, Res<Scene3d>),
    mut rides: ResMut<Rides>,
    mut flags: Query<(&SummitFlag, &mut Transform), Without<Cabin>>,
    mut cabins: Query<&mut Transform, With<Cabin>>,
    mut guests: Query<(&HikerOf, &mut Visibility), With<Guest>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut redraw: MessageWriter<bevy::window::RequestRedraw>,
) {
    let now = time.elapsed_secs();
    let station = {
        let at = resort_at(&shown.range);
        Vec3::new(at.x, 0.0, at.y) + STATION
    };
    for (SummitFlag(project), mut place) in &mut flags {
        let raising = rides.0.iter().filter(|r| &r.project == project).map(|r| ride_clock(now - r.started).flag);
        let flag = raising.fold(1.0, f32::min);
        place.set_if_neq(Transform::from_xyz(0.0, -(1.0 - flag) * FLAG_DROP, 0.0));
    }
    rides.0.retain_mut(|ride| {
        let clock = ride_clock(now - ride.started);
        let peak = shown.range.peak(&ride.project).filter(|_| !clock.done);
        let Some(peak) = peak else {
            // The ride is over: its cabin and cable go with it.
            if let Some([cabin, wire]) = ride.cabin.take() {
                commands.entity(cabin).try_despawn();
                commands.entity(wire).try_despawn();
            }
            return false;
        };
        let line = cable(peak.summit(), station);
        let at = along(&line, clock.ride);
        match ride.cabin.and_then(|[c, _]| cabins.get_mut(c).ok()) {
            Some(mut place) => {
                place.set_if_neq(Transform::from_translation(at));
            }
            None => {
                let look = &scene.look;
                let body = (Mesh3d(look.cabin_mesh.clone()), MeshMaterial3d(look.flag.clone()));
                let cabin = commands.spawn((body, Transform::from_translation(at), Cabin, PeakPart)).id();
                let wire = (Mesh3d(meshes.add(mesh::cable(&line))), MeshMaterial3d(look.trunk.clone()));
                let wire = commands.spawn((wire, PeakPart)).id();
                ride.cabin = Some([cabin, wire]);
            }
        }
        redraw.write(bevy::window::RequestRedraw);
        true
    });
    for (HikerOf(key), mut seen) in &mut guests {
        let riding = rides.0.iter().any(|r| &r.key == key);
        seen.set_if_neq(if riding { Visibility::Hidden } else { Visibility::Inherited });
    }
}

/// What the pointer on a guest at the resort names.
fn point_guest(over: On<PointerOver>, guests: Query<(&HikerOf, &GlobalTransform)>, mut pointed: ResMut<PointedAt>) {
    if let Ok((HikerOf(key), at)) = guests.get(over.event_target()) {
        pointed.set_if_neq(PointedAt(Some((format!("{key} · merged"), at.translation()))));
    }
}

fn leave_guest(out: On<PointerOut>, guests: Query<&HikerOf>, mut pointed: ResMut<PointedAt>) {
    if let Ok(HikerOf(key)) = guests.get(out.event_target())
        && pointed.0.as_ref().is_some_and(|(words, _)| *words == format!("{key} · merged"))
    {
        pointed.set_if_neq(PointedAt(None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range() -> Range {
        Range::new(&["BDE", "OPS", "TRAIL"].map(String::from))
    }

    #[test]
    fn the_resort_stands_past_the_ranges_left_end_on_the_valley_floor() {
        let range = range();
        let at = resort_at(&range);
        let left = range.peaks.iter().map(|p| p.spot.center.x).fold(f32::MAX, f32::min);
        assert!(at.x < left && at.y > range.front() - RADIUS * 0.5);
        assert!(range.height_at(at) < 0.05, "on the floor, not a flank");
    }

    #[test]
    fn a_cable_runs_from_each_summits_flag_down_to_the_station_and_sags_between() {
        let range = range();
        let station = Vec3::new(30.0, 3.0, 12.0);
        let summit = range.peak("BDE").unwrap().summit();
        let points = cable(summit, station);
        assert!(points[0].distance(summit + Vec3::Y * FLAG_TOP) < 1e-4);
        assert!(points.last().unwrap().distance(station) < 1e-4);
        let middle = along(&points, 0.5);
        assert!(middle.y < (points[0].y + station.y) / 2.0, "it sags");
        assert!(along(&points, 0.0).distance(points[0]) < 1e-4 && along(&points, 1.0).distance(station) < 1e-4);
    }

    #[test]
    fn a_merge_raises_the_flag_first_then_rides_down_and_ends() {
        let start = ride_clock(0.0);
        assert_eq!((start.flag, start.ride, start.done), (0.0, 0.0, false));
        let raised = ride_clock(FLAG_SECS);
        assert_eq!((raised.flag, raised.ride), (1.0, 0.0), "the ride starts once the flag is up");
        let halfway = ride_clock(FLAG_SECS + RIDE_SECS / 2.0);
        assert!((halfway.ride - 0.5).abs() < 1e-4);
        assert!(ride_clock(FLAG_SECS + RIDE_SECS).done);
    }

    #[test]
    fn the_guests_stand_apart_in_front_of_the_lodge() {
        let spots: Vec<Vec2> = (0..queue::RESORT_HOLDS).map(guest_spot).collect();
        for (i, a) in spots.iter().enumerate() {
            assert!(a.y > 1.5, "in front of the door");
            for b in &spots[i + 1..] {
                assert!(a.distance(*b) > 0.7);
            }
        }
    }
}
