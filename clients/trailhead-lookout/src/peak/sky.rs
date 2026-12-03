//! The scenery drawn: the woods (one mesh of foliage and one of trunks, made again only when the range or its camps
//! move), the clouds drifting across, the sun by day or the moon by night, and the stars by night. The clouds drift
//! on `Time`, so a shot can stop them, and not at all while the desktop asks for less motion.

use bevy::prelude::*;
use trailhead_ui::Appearance;

use super::basecamp::Camps;
use super::orbit::Orbit;
use super::projects::Shown;
use super::scenery::{self, CLOUD_SHAPES, Cloud};
use super::{Framing, PeakLight, PeakPart, Scene3d, camp, hikers, mesh, resort};
use crate::widgets::Keyed;

/// One of the woods' two meshes.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Woods {
    Foliage,
    Trunks,
}

/// The root the clouds float under.
#[derive(Component)]
pub(super) struct CloudRoot;

/// The sun or the moon.
#[derive(Component)]
pub(super) struct Orb;

#[derive(Component)]
pub(super) struct Stars;

/// The shapes clouds come in, made once.
#[derive(Default)]
pub(super) struct CloudShapes(Vec<Handle<Mesh>>);

/// Spawns the sky's parts: the sun or moon, the stars, and the root the clouds float under.
pub(super) fn spawn_sky(commands: &mut Commands, meshes: &mut Assets<Mesh>, scene: &Scene3d) {
    let look = &scene.look;
    let orb = (Mesh3d(meshes.add(mesh::orb())), MeshMaterial3d(look.orb.clone()));
    commands.spawn((orb, Orb, PeakPart));
    let stars = (Mesh3d(meshes.add(mesh::stars(&scenery::stars()))), MeshMaterial3d(look.star.clone()));
    commands.spawn((stars, Stars, Visibility::Hidden, PeakPart));
    commands.spawn((Transform::default(), Visibility::default(), CloudRoot, PeakPart));
}

/// Grows the woods when the range first shows, and again when it or its camps move, keeping clear of every trail,
/// path and camp: the same two entities, given new meshes.
pub(super) fn sync_woods(
    shown: Res<Shown>,
    camps: Res<Camps>,
    woods: Query<(Entity, &Woods)>,
    scene: Res<Scene3d>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
) {
    let fresh = woods.is_empty();
    if !(fresh || shown.is_changed() || camps.is_changed()) {
        return;
    }
    let paths = camps.0.iter().flat_map(|c| c.serves.iter().filter_map(|p| camp::path(&shown.range, c, p)));
    let lines = shown.range.peaks.iter().map(hikers::queue_line);
    let paths: Vec<Vec<Vec3>> = paths.chain(lines).collect();
    let mut clearings = camp::clearing(&camps.0);
    if !shown.range.peaks.is_empty() {
        clearings.push((resort::resort_at(&shown.range), resort::RESORT_ROOM));
    }
    let trees = scenery::trees(&shown.range, &paths, &clearings);
    if trees.is_empty() {
        return;
    }
    let (foliage, trunks) = mesh::forest(&trees);
    let (foliage, trunks) = (meshes.add(foliage), meshes.add(trunks));
    if fresh {
        let look = &scene.look;
        let parts = [(Woods::Foliage, foliage, look.pine.clone()), (Woods::Trunks, trunks, look.trunk.clone())];
        for (part, made, material) in parts {
            commands.spawn((Mesh3d(made), MeshMaterial3d(material), part, PeakPart));
        }
        return;
    }
    for (entity, part) in &woods {
        let made = if *part == Woods::Foliage { foliage.clone() } else { trunks.clone() };
        commands.entity(entity).insert(Mesh3d(made));
    }
}

/// Keeps a cloud for each the sky has over a range as wide as the one shown.
pub(super) fn sync_clouds(
    shown: Res<Shown>,
    scene: Res<Scene3d>,
    root: Query<Entity, With<CloudRoot>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut drawn: Local<(Option<Entity>, Keyed<Cloud>, CloudShapes)>,
) {
    let Ok(root) = root.single() else { return };
    let fresh = drawn.0 != Some(root);
    if !(fresh || shown.is_changed()) {
        return;
    }
    if fresh {
        drawn.1.forget();
        drawn.0 = Some(root);
        drawn.2 = CloudShapes((0..CLOUD_SHAPES).map(|s| meshes.add(mesh::cloud(s))).collect());
    }
    let (_, keyed, shapes) = &mut *drawn;
    let wanted: Vec<(String, Cloud)> =
        scenery::clouds(shown.range.width()).into_iter().enumerate().map(|(i, c)| (format!("cloud/{i}"), c)).collect();
    let material = scene.look.cloud.clone();
    keyed.sync(
        &mut commands,
        &[(root, wanted)],
        |c, _, cloud| {
            let shape = Mesh3d(shapes.0[cloud.shape as usize].clone());
            let at = Transform::from_translation(cloud.at).with_scale(Vec3::splat(cloud.size));
            c.spawn((shape, MeshMaterial3d(material.clone()), at, Drifting(*cloud))).id()
        },
        |c, e, cloud| {
            c.entity(e).insert(Drifting(*cloud));
        },
    );
}

/// A cloud as it started, which [`drift_clouds`] works out where it is now from.
#[derive(Component, Clone, Copy)]
pub(super) struct Drifting(Cloud);

/// How near the camera a cloud may drift, as a share of how far back the camera stands, before it is hidden: nearer,
/// it would fill the view, as from above the range on the far side.
const CLOUD_CLEARANCE: f32 = 0.55;

/// Moves each cloud to where it has drifted by now, unless the desktop asks for less motion, and hides one that has
/// come too near the camera.
pub(super) fn drift_clouds(
    time: Res<Time>,
    appearance: Res<Appearance>,
    (shown, orbit, framing): (Res<Shown>, Res<Orbit>, Res<Framing>),
    mut clouds: Query<(&Drifting, &mut Transform, &mut Visibility)>,
) {
    let seconds = if appearance.reduce_motion() { 0.0 } else { time.elapsed_secs() };
    let span = scenery::drift_span(shown.range.width());
    let eye = orbit.transform(framing.0.look_at).translation;
    for (Drifting(cloud), mut at, mut seen) in &mut clouds {
        let here = scenery::drifted(cloud, seconds, span);
        at.set_if_neq(Transform::from_translation(here).with_scale(Vec3::splat(cloud.size)));
        let near = here.distance(eye) < orbit.distance * CLOUD_CLEARANCE;
        seen.set_if_neq(if near { Visibility::Hidden } else { Visibility::Inherited });
    }
}

/// Turns the light to come from the sun or moon.
pub(super) fn aim_light(mut light: Query<&mut Transform, With<PeakLight>>) {
    let shining = Transform::default().looking_to(-scenery::light_from(), Vec3::Y);
    for mut light in &mut light {
        light.set_if_neq(shining);
    }
}

/// Hangs the sun or moon in the sky over the range, and shows the stars by night.
pub(super) fn place_sky(
    framing: Res<Framing>,
    appearance: Res<Appearance>,
    mut orb: Query<&mut Transform, (With<Orb>, Without<Stars>)>,
    mut stars: Query<(&mut Transform, &mut Visibility), With<Stars>>,
) {
    let frame = framing.0;
    let toward = scenery::ORB_FROM.normalize();
    let at = frame.look_at + toward * frame.distance * scenery::ORB_AWAY;
    let wanted = Transform::from_translation(at)
        .looking_to(-toward, Vec3::Y)
        .with_scale(Vec3::splat(frame.distance * scenery::ORB_SIZE));
    for mut orb in &mut orb {
        orb.set_if_neq(wanted);
    }
    let dome =
        Transform::from_translation(frame.look_at).with_scale(Vec3::splat(frame.distance * scenery::ORB_AWAY * 1.1));
    let night = if appearance.is_dark() { Visibility::Inherited } else { Visibility::Hidden };
    for (mut at, mut shown) in &mut stars {
        at.set_if_neq(dome);
        shown.set_if_neq(night);
    }
}
