//! The range's peaks and the hikers on them, kept in step with the projects shown and the factory's runs.
//!
//! Each project's peak is one entity under [`RangeRoot`], keyed by its project, with its facets, trail and milestones
//! as children in its own frame; re-laying the range moves it, and only a project hidden or shown spawns or despawns
//! one. Each live run is a hiker under [`HikerRoot`], keyed by its task, moved in place when its run changes phase.

use bevy::prelude::*;
use trailhead_model::Task;
use trailhead_shell::mirror::Mirrored;

use super::place::{self, Hiker, Marker, Milestone};
use super::projects::Shown;
use super::range::RangePeak;
use super::terrain::Band;
use super::{Scene3d, mesh};
use crate::factory::Run;
use crate::inspector::{Selection, Subject};
use crate::widgets::Keyed;

/// The root the peaks stand under.
#[derive(Component)]
pub(super) struct RangeRoot;

/// The root the hikers stand under.
#[derive(Component)]
pub(super) struct HikerRoot;

/// A project's peak, for a test or a shot to find.
#[derive(Component)]
pub struct PeakOf(pub String);

/// A hiker, for its task.
#[derive(Component)]
pub struct HikerOf(pub String);

/// A milestone beside a trail, and the stage it marks.
#[derive(Component)]
pub(super) struct MilestoneOf(pub &'static str);

/// The milestone under the pointer: what it marks and where, for the labels to say.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub(super) struct MilestoneHover(pub Option<(&'static str, Vec3)>);

/// How far the gate's posts stand apart, astride the trail.
pub(super) const GATE_SPAN: f32 = 0.9;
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
    for (band, material) in [(Band::Ground, &look.ground), (Band::Rock, &look.rock), (Band::Snow, &look.snow)] {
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
            Marker::Gate => &[(&look.gate_mesh, &look.stone)],
            Marker::Flag => &[(&look.pole_mesh, &look.stone), (&look.flag_mesh, &look.flag)],
        };
        let marker = marker.id();
        for (shape, material) in shapes {
            let part = (Mesh3d((*shape).clone()), MeshMaterial3d((*material).clone()), Pickable::default());
            commands.spawn((part, ChildOf(marker)));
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

/// A run's hiker as drawn: where it stands and which way it faces, up the trail.
#[derive(Clone, PartialEq)]
pub(super) struct HikerModel {
    at: Vec3,
    facing: Quat,
}

/// Where each run's hiker stands in the world, on its project's trail, for the projects shown.
fn hiker_models(shown: &Shown, hikers: Vec<Hiker>) -> Vec<(String, HikerModel)> {
    hikers
        .into_iter()
        .filter_map(|Hiker { key, project, distance }| {
            let peak = shown.range.peak(&project)?;
            let ahead = peak.trail_at((distance + 0.004).min(1.0)) - peak.trail_at((distance - 0.004).max(0.0));
            let level = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::Z);
            Some((key, HikerModel { at: peak.trail_at(distance), facing: Quat::from_rotation_arc(Vec3::Z, level) }))
        })
        .collect()
}

/// Keeps a hiker on its project's trail for each live run, moved in place when its run changes phase or the range is
/// laid out again.
#[expect(clippy::too_many_arguments)]
pub(super) fn sync_hikers(
    runs: Query<&Run>,
    changed: Query<(), Changed<Run>>,
    mut removed: RemovedComponents<Run>,
    shown: Res<Shown>,
    scene: Res<Scene3d>,
    root: Query<Entity, With<HikerRoot>>,
    mut commands: Commands,
    mut drawn: Local<(Option<Entity>, Keyed<HikerModel>)>,
) {
    let Ok(root) = root.single() else { return };
    let fresh = drawn.0 != Some(root);
    if !(fresh || shown.is_changed() || !changed.is_empty() || removed.read().count() > 0) {
        return;
    }
    if fresh {
        drawn.1.forget();
        drawn.0 = Some(root);
    }
    let hikers = place::hikers(runs.iter().map(|r| (r.status.task.0.as_str(), r.status.phase)));
    let models = hiker_models(&shown, hikers);
    let (mesh, material) = (scene.look.hiker_mesh.clone(), scene.look.hiker.clone());
    drawn.1.sync(
        &mut commands,
        &[(root, models)],
        |c, key, h| {
            let hiker = (Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Pickable::default());
            let at = Transform::from_translation(h.at).with_rotation(h.facing);
            c.spawn((hiker, at, HikerOf(key.to_string()))).observe(open_hiker).id()
        },
        |c, e, h| {
            c.entity(e).insert(Transform::from_translation(h.at).with_rotation(h.facing));
        },
    );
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

/// The pointer over a milestone (or one of its parts): its stage is named beside it.
fn hover_milestone(
    over: On<PointerOver>,
    milestones: Query<(&MilestoneOf, &GlobalTransform)>,
    mut hover: ResMut<MilestoneHover>,
) {
    if let Ok((MilestoneOf(stage), at)) = milestones.get(over.event_target()) {
        hover.set_if_neq(MilestoneHover(Some((stage, at.translation()))));
    }
}

fn leave_milestone(out: On<PointerOut>, milestones: Query<&MilestoneOf>, mut hover: ResMut<MilestoneHover>) {
    if let Ok(MilestoneOf(stage)) = milestones.get(out.event_target())
        && hover.0.is_some_and(|(s, _)| s == *stage)
    {
        hover.set_if_neq(MilestoneHover(None));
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

    #[test]
    fn hikers_stand_on_their_projects_trail_and_none_for_a_project_not_shown() {
        let shown = Shown { rows: Vec::new(), range: Range::new(&["A".to_string(), "B".to_string()]) };
        let hikers =
            place::hikers([("A-1", trailhead_factory::RunPhase::Agent), ("C-1", trailhead_factory::RunPhase::Agent)]);
        let models = hiker_models(&shown, hikers);
        assert_eq!(models.len(), 1);
        let (key, model) = &models[0];
        assert_eq!(key, "A-1");
        let a = shown.range.peak("A").unwrap();
        assert!(model.at.distance(a.trail_at(place::distance(trailhead_factory::RunPhase::Agent))) < 1e-4);
    }
}
