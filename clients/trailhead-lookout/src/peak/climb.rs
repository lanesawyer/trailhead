//! The range's peaks, kept in step with the projects shown.
//!
//! Each project's peak is one entity under [`RangeRoot`], keyed by its project, with its facets, trail and milestones
//! as children in its own frame; re-laying the range moves it, and only a project hidden or shown spawns or despawns
//! one.

use bevy::prelude::*;

use super::basecamp::lamp;
use super::place::{self, Marker, Milestone};
use super::projects::Shown;
use super::range::RangePeak;
use super::terrain::Band;
use super::{Scene3d, mesh};
use crate::widgets::{Keyed, token};

/// The root the peaks stand under.
#[derive(Component)]
pub(super) struct RangeRoot;

/// A project's peak, for a test or a shot to find.
#[derive(Component)]
pub struct PeakOf(pub String);

/// A milestone beside a trail, and the stage it marks.
#[derive(Component)]
pub struct MilestoneOf(pub &'static str);

/// The flag on a project's summit, raised when one of its tasks is merged.
#[derive(Component)]
pub struct SummitFlag(pub String);

/// What is under the pointer that a label names (a milestone's stage, a tent's sandbox), and where it stands.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct PointedAt(pub Option<(String, Vec3)>);

/// How far the gate's posts stand apart, astride the trail.
pub(super) const GATE_SPAN: f32 = 0.9;
/// How brightly the gate's lantern lights the ground round it by night, in lumens.
const GATE_LAMP: f32 = 6_000.0;
/// How far beside the trail a cairn stands.
const CAIRN_ASIDE: f32 = 0.5;

/// Where a milestone stands in its peak's own frame, and which way it is turned: a cairn beside the trail on the side
/// toward the camera, the gate astride it, the flag on the summit.
pub fn milestone_place(peak: &RangePeak, milestone: &Milestone) -> Transform {
    let at = |d: f32| peak.trail.at(d);
    let ahead = at((milestone.distance + 0.004).min(1.0)) - at((milestone.distance - 0.004).max(0.0));
    let mut side = Vec3::new(-ahead.z, 0.0, ahead.x).normalize_or(Vec3::Z);
    if side.z < 0.0 {
        side = -side;
    }
    let on = at(milestone.distance);
    match milestone.marker {
        Marker::Cairn => {
            let p = on + side * CAIRN_ASIDE;
            Transform::from_translation(Vec3::new(p.x, peak.peak.height_at(Vec2::new(p.x, p.z)), p.z))
        }
        Marker::Gate => Transform::from_translation(on).with_rotation(Quat::from_rotation_arc(Vec3::X, side)),
        Marker::Flag => Transform::from_translation(peak.peak.summit()),
    }
}

/// Spawns a project's peak: its facets by band, its trail and its milestones, under one entity at its place.
fn spawn_peak(commands: &mut Commands, meshes: &mut Assets<Mesh>, scene: &Scene3d, peak: &RangePeak) -> Entity {
    let look = &scene.look;
    let at = Vec3::new(peak.spot.center.x, 0.0, peak.spot.center.y);
    let root =
        commands.spawn((Transform::from_translation(at), Visibility::default(), PeakOf(peak.spot.key.clone()))).id();
    let facets = peak.peak.facets();
    let rock = look.rock(peak.spot.seed);
    for (band, material) in [(Band::Ground, &look.ground), (Band::Rock, &rock), (Band::Snow, &look.snow)] {
        let facets = Mesh3d(meshes.add(mesh::band(&facets, band)));
        commands.spawn((facets, MeshMaterial3d(material.clone()), Pickable::default(), ChildOf(root)));
    }
    let trail = Mesh3d(meshes.add(mesh::trail(peak)));
    commands.spawn((trail, MeshMaterial3d(look.trail.clone()), ChildOf(root)));
    for milestone in place::milestones() {
        let placed = milestone_place(peak, &milestone);
        let mut marker = commands.spawn((placed, Visibility::default(), MilestoneOf(milestone.stage), ChildOf(root)));
        marker.observe(hover_milestone).observe(leave_milestone);
        let shapes: &[(&Handle<Mesh>, &Handle<StandardMaterial>)] = match milestone.marker {
            Marker::Cairn => &[(&look.cairn_mesh, &look.stone)],
            Marker::Gate => &[(&look.gate_mesh, &look.stone), (&look.gate_lantern_mesh, &look.lantern)],
            Marker::Flag => &[(&look.pole_mesh, &look.stone), (&look.flag_mesh, &look.flag)],
        };
        let marker = marker.id();
        if milestone.marker == Marker::Gate {
            let light = lamp(mesh::gate_lantern_at(GATE_SPAN), GATE_LAMP, 2.5, token::PEAK_FIRE);
            commands.spawn((light, ChildOf(marker)));
        }
        for (shape, material) in shapes {
            let part = (Mesh3d((*shape).clone()), MeshMaterial3d((*material).clone()), Pickable::default());
            let mut part = commands.spawn((part, Transform::default(), ChildOf(marker)));
            if *shape == &look.flag_mesh {
                part.insert(SummitFlag(peak.spot.key.clone()));
            }
        }
    }
    root
}

/// Keeps a peak for each project shown, at its place in the range.
pub(super) fn sync_peaks(
    shown: Res<Shown>,
    scene: Res<Scene3d>,
    root: Query<Entity, With<RangeRoot>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut drawn: Local<(Option<Entity>, Keyed<Vec2>)>,
) {
    let Ok(root) = root.single() else { return };
    let fresh = drawn.0 != Some(root);
    if !(fresh || shown.is_changed()) {
        return;
    }
    if fresh {
        drawn.1.forget();
        drawn.0 = Some(root);
    }
    let wanted: Vec<(String, Vec2)> = shown.range.peaks.iter().map(|p| (p.spot.key.clone(), p.spot.center)).collect();
    drawn.1.sync(
        &mut commands,
        &[(root, wanted)],
        |c, key, _| match shown.range.peak(key) {
            Some(peak) => spawn_peak(c, &mut meshes, &scene, peak),
            None => c.spawn((Transform::default(), Visibility::Hidden)).id(),
        },
        |c, e, center| {
            c.entity(e).insert(Transform::from_xyz(center.x, 0.0, center.y));
        },
    );
}

/// The pointer over a milestone (or one of its parts): its stage is named beside it.
fn hover_milestone(
    over: On<PointerOver>,
    milestones: Query<(&MilestoneOf, &GlobalTransform)>,
    mut hover: ResMut<PointedAt>,
) {
    if let Ok((MilestoneOf(stage), at)) = milestones.get(over.event_target()) {
        hover.set_if_neq(PointedAt(Some((stage.to_string(), at.translation()))));
    }
}

fn leave_milestone(out: On<PointerOut>, milestones: Query<&MilestoneOf>, mut hover: ResMut<PointedAt>) {
    if let Ok(MilestoneOf(stage)) = milestones.get(out.event_target())
        && hover.0.as_ref().is_some_and(|(s, _)| s == stage)
    {
        hover.set_if_neq(PointedAt(None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peak::range::Range;

    #[test]
    fn every_milestone_stands_on_or_beside_its_trail_on_the_ground() {
        let range = Range::new(&["TRAIL".to_string()]);
        let peak = &range.peaks[0];
        for m in place::milestones() {
            let at = milestone_place(peak, &m).translation;
            let trail = peak.trail.at(m.distance);
            let ground = peak.peak.height_at(Vec2::new(at.x, at.z));
            match m.marker {
                Marker::Cairn => {
                    let aside = Vec2::new(at.x - trail.x, at.z - trail.z).length();
                    assert!((aside - CAIRN_ASIDE).abs() < 1e-3, "{} stands beside the trail", m.stage);
                    assert!((at.y - ground).abs() < 1e-3, "{} stands on the ground", m.stage);
                    assert!(at.z > trail.z - 1e-3, "{} stands on the side toward the camera", m.stage);
                }
                Marker::Gate => assert!(at.distance(trail) < 1e-3),
                Marker::Flag => assert!(at.distance(peak.peak.summit()) < 1e-3),
            }
        }
    }
}
