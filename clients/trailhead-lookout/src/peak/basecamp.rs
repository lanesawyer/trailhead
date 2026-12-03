//! The basecamps drawn: a camp for each compute target in front of the range, with a campfire, a tent for each
//! sandbox (dark while idle, lit while busy, frosted while its run prepares, amber while paused on a question, fallen
//! in when broken) and a path from the camp to the foot of each trail it serves. Camps are keyed by target, tents by
//! sandbox and paths by camp and project, all updated in place from the factory's mirror. Clicking a tent opens the
//! task it holds; pointing at one names its sandbox.

use bevy::prelude::*;
use trailhead_model::Task;
use trailhead_shell::mirror::Mirrored;

use super::camp::{self, Camp, Input, TentLook};
use super::climb::PointedAt;
use super::projects::Shown;
use super::{Scene3d, mesh};
use crate::factory::{Campsite, Run};
use crate::inspector::{Selection, Subject};
use crate::widgets::Keyed;

/// The root the camps stand under.
#[derive(Component)]
pub(super) struct CampRoot;

/// The root the paths from the camps lie under.
#[derive(Component)]
pub(super) struct PathRoot;

/// A camp's fire, moved forward as its rows of tents grow.
#[derive(Component)]
pub(super) struct CampFire;

/// A tent, and the task its sandbox holds.
#[derive(Component)]
pub struct TentOf {
    pub sandbox: String,
    pub task: Option<String>,
}

/// The camps as they are now, for the labels.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct Camps(pub Vec<Camp>);

/// Keeps [`Camps`] from the factory's sandboxes and runs and the range shown.
pub(super) fn pick_camps(
    campsites: Query<&Campsite>,
    runs: Query<&Run>,
    projects: Query<&Mirrored<trailhead_model::Project>>,
    shown: Res<Shown>,
    mut camps: ResMut<Camps>,
) {
    let sandboxes: Vec<(&str, &trailhead_factory::SandboxStatus)> =
        campsites.iter().map(|c| (c.repo.as_str(), &c.status)).collect();
    let runs: Vec<&trailhead_factory::RunStatus> = runs.iter().map(|r| &r.status).collect();
    let repos: Vec<(String, String)> =
        projects.iter().filter_map(|p| Some((p.0.key.clone(), p.0.repo()?.repo))).collect();
    let repos: Vec<(&str, &str)> = repos.iter().map(|(k, r)| (k.as_str(), r.as_str())).collect();
    let next = camp::camps(&shown.range, Input { sandboxes: &sandboxes, runs: &runs, repos: &repos });
    if camps.0 != next {
        camps.0 = next;
    }
}

/// A tent as drawn: where it stands in its camp and how it looks.
#[derive(Clone, PartialEq)]
pub(super) struct TentModel {
    at: Vec2,
    look: TentLook,
    name: String,
    task: Option<String>,
}

/// How far over a broken tent has fallen, in radians.
const FALLEN: f32 = 1.15;

/// A tent's place in its camp, a little turned by where it stands so a camp doesn't look drilled, and fallen in when
/// its sandbox is broken.
fn tent_pose(model: &TentModel) -> Transform {
    let turn = (model.at.x * 1.7 + model.at.y * 0.9).sin() * 0.25;
    let pose = Transform::from_xyz(model.at.x, 0.0, model.at.y).with_rotation(Quat::from_rotation_y(turn));
    if model.look == TentLook::Broken {
        // Blown over onto one side, its canvas sagging.
        let fallen = Quat::from_rotation_y(turn + 0.6) * Quat::from_rotation_z(FALLEN);
        pose.with_rotation(fallen).with_scale(Vec3::new(1.0, 0.7, 1.0))
    } else {
        pose
    }
}

/// What [`sync_camps`] has drawn: the camps by target, the holder of each camp's tents, the tents by sandbox and the
/// paths by camp and project.
#[derive(Default)]
pub(super) struct Drawn {
    root: Option<Entity>,
    camps: Keyed<[Vec2; 2]>,
    holders: std::collections::HashMap<String, Entity>,
    tents: Keyed<TentModel>,
    paths: Keyed<Vec<Vec3>>,
}

/// Keeps a camp for each target, a tent for each sandbox in it and a path from each camp to each trail it serves.
#[expect(clippy::too_many_arguments)]
pub(super) fn sync_camps(
    camps: Res<Camps>,
    shown: Res<Shown>,
    scene: Res<Scene3d>,
    roots: (Query<Entity, With<CampRoot>>, Query<Entity, With<PathRoot>>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut drawn: Local<Drawn>,
    mut hearths: Query<(&ChildOf, &mut Transform), With<CampFire>>,
) {
    let (Ok(root), Ok(path_root)) = (roots.0.single(), roots.1.single()) else { return };
    let fresh = drawn.root != Some(root);
    if !(fresh || camps.is_changed()) {
        return;
    }
    if fresh {
        *drawn = Drawn { root: Some(root), ..default() };
    }
    let Drawn { camps: camp_entities, tents: tent_entities, paths: path_entities, holders, .. } = &mut *drawn;
    let look = &scene.look;
    let wanted: Vec<(String, [Vec2; 2])> = camps.0.iter().map(|c| (c.target.clone(), [c.at, c.fire()])).collect();
    camp_entities.sync(
        &mut commands,
        &[(root, wanted)],
        |c, target, [at, fire]| {
            let camp = c.spawn((Transform::from_xyz(at.x, 0.0, at.y), Visibility::default())).id();
            // The tents stand under a holder of their own, which holds nothing else.
            let holder = c.spawn((Transform::default(), Visibility::default(), ChildOf(camp))).id();
            holders.insert(target.to_string(), holder);
            let flame = (Mesh3d(look.fire_mesh.clone()), MeshMaterial3d(look.fire.clone()));
            let logs = (Mesh3d(look.logs_mesh.clone()), MeshMaterial3d(look.stone.clone()));
            let place = Transform::from_xyz(fire.x, 0.0, fire.y);
            let hearth = c.spawn((place, Visibility::default(), CampFire, ChildOf(camp))).id();
            c.spawn((flame, ChildOf(hearth)));
            c.spawn((logs, ChildOf(hearth)));
            camp
        },
        |c, e, [at, _]| {
            c.entity(e).insert(Transform::from_xyz(at.x, 0.0, at.y));
        },
    );
    for (camp, mut place) in &mut hearths {
        if let Some(c) = camps.0.iter().find(|c| camp_entities.entity(&c.target) == Some(camp.parent())) {
            place.set_if_neq(Transform::from_xyz(c.fire().x, 0.0, c.fire().y));
        }
    }
    let tents: Vec<(Entity, Vec<(String, TentModel)>)> = camps
        .0
        .iter()
        .filter_map(|c| {
            let camp = *holders.get(&c.target)?;
            let tents = c.tents.iter().map(|t| {
                let model = TentModel { at: t.at, look: t.look, name: t.name.clone(), task: t.task.clone() };
                (t.key.clone(), model)
            });
            Some((camp, tents.collect()))
        })
        .collect();
    tent_entities.sync(
        &mut commands,
        &tents,
        |c, _, t| {
            let tent = (Mesh3d(look.tent_mesh.clone()), MeshMaterial3d(look.tent(t.look)), Pickable::default());
            let of = TentOf { sandbox: t.name.clone(), task: t.task.clone() };
            c.spawn((tent, tent_pose(t), of)).observe(open_tent).observe(point_tent).observe(leave_tent).id()
        },
        |c, e, t| {
            let of = TentOf { sandbox: t.name.clone(), task: t.task.clone() };
            c.entity(e).insert((tent_pose(t), MeshMaterial3d(look.tent(t.look)), of));
        },
    );
    let paths: Vec<(String, Vec<Vec3>)> = camps
        .0
        .iter()
        .flat_map(|c| c.serves.iter().map(move |p| (c, p)))
        .filter_map(|(c, p)| Some((format!("{}/{p}", c.target), camp::path(&shown.range, c, p)?)))
        .collect();
    // Both a new path and a moved one make a mesh.
    let meshes = std::cell::RefCell::new(&mut *meshes);
    let ribbon = |points: &[Vec3]| Mesh3d(meshes.borrow_mut().add(mesh::ribbon(points, mesh::TRAIL_WIDTH, |_| 0.0)));
    path_entities.sync(
        &mut commands,
        &[(path_root, paths)],
        |c, _, points| c.spawn((ribbon(points), MeshMaterial3d(look.trail.clone()))).id(),
        |c, e, points| {
            c.entity(e).insert(ribbon(points));
        },
    );
}

/// A click on a tent opens the task its sandbox holds, unless the press became a drag.
fn open_tent(
    click: On<PointerClick>,
    tents: Query<&TentOf>,
    tasks: Query<&Mirrored<Task>>,
    scene: Option<Res<Scene3d>>,
    mut selection: ResMut<Selection>,
) {
    if click.button != PointerButton::Primary || scene.is_none_or(|s| s.dragged) {
        return;
    }
    let Ok(TentOf { task: Some(key), .. }) = tents.get(click.entity) else { return };
    if let Some(task) = tasks.iter().find(|t| t.0.key.as_str() == key) {
        selection.0 = Some(Subject::Task(task.0.id.to_string()));
    }
}

/// What the pointer on a tent names: its sandbox, and the task it holds.
pub fn tent_words(tent: &TentOf) -> String {
    match &tent.task {
        Some(task) => format!("{} · {task}", tent.sandbox),
        None => tent.sandbox.clone(),
    }
}

fn point_tent(over: On<PointerOver>, tents: Query<(&TentOf, &GlobalTransform)>, mut pointed: ResMut<PointedAt>) {
    if let Ok((tent, at)) = tents.get(over.event_target()) {
        pointed.set_if_neq(PointedAt(Some((tent_words(tent), at.translation()))));
    }
}

fn leave_tent(out: On<PointerOut>, tents: Query<&TentOf>, mut pointed: ResMut<PointedAt>) {
    if let Ok(tent) = tents.get(out.event_target())
        && pointed.0.as_ref().is_some_and(|(words, _)| *words == tent_words(tent))
    {
        pointed.set_if_neq(PointedAt(None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_tent_has_fallen_in_and_the_rest_stand() {
        let model = |look| TentModel { at: Vec2::new(1.5, 0.0), look, name: "s".into(), task: None };
        assert_eq!(tent_pose(&model(TentLook::Lit)).scale, Vec3::ONE);
        let fallen = tent_pose(&model(TentLook::Broken));
        assert!((fallen.rotation * Vec3::Y).y < 0.5, "it lies on its side");
    }

    #[test]
    fn the_pointer_on_a_tent_names_its_sandbox_and_task() {
        let tent = TentOf { sandbox: "trail-3-a1".into(), task: Some("TRAIL-3".into()) };
        assert_eq!(tent_words(&tent), "trail-3-a1 · TRAIL-3");
        assert_eq!(tent_words(&TentOf { sandbox: "pool-1".into(), task: None }), "pool-1");
    }
}
