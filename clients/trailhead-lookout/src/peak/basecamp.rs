//! The basecamps drawn: a camp for each compute target in front of the range, with a campfire, a tent for each
//! sandbox (dark while idle, lit while busy, frosted while its run prepares, amber while paused on a question, fallen
//! in when broken) and a path from the camp to the foot of each trail it serves. Camps are keyed by target, tents by
//! sandbox and paths by camp and project, all updated in place from the factory's mirror. Clicking a tent opens the
//! task it holds; pointing at one names its sandbox.

use bevy::prelude::*;
use trailhead_model::Task;
use trailhead_shell::mirror::Mirrored;
use trailhead_ui::{Appearance, ThemeColors};

use super::camp::{self, Camp, Input, TentLook};
use super::climb::PointedAt;
use super::projects::Shown;
use super::{Scene3d, mesh};
use crate::factory::{Campsite, Run};
use crate::inspector::{Selection, Subject};
use crate::widgets::{Keyed, Token, token};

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
    pub look: TentLook,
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

/// A tent's place in its camp, a little turned by where it stands so a camp doesn't look drilled.
fn tent_pose(model: &TentModel) -> Transform {
    let turn = (model.at.x * 1.7 + model.at.y * 0.9).sin() * 0.25;
    Transform::from_xyz(model.at.x, 0.0, model.at.y).with_rotation(Quat::from_rotation_y(turn))
}

/// How wide a path across the valley is drawn: narrower than a trail.
const PATH_WIDTH: f32 = 0.12;

/// A tent's door flap.
#[derive(Component)]
pub(super) struct TentDoor;

/// A tent's poles, which a fallen one has lost.
#[derive(Component)]
pub(super) struct TentPoles;

/// A light that burns by night only, this bright (in lumens): a campfire's, or a busy tent's lantern.
#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct Lamp(pub f32, pub Token);

/// How brightly a campfire and a busy tent's lantern light the ground round them by night, and how far.
const FIRE_LAMP: f32 = 90_000.0;
const FIRE_REACH: f32 = 7.0;
const LANTERN_LAMP: f32 = 9_000.0;
const LANTERN_REACH: f32 = 2.2;

/// How bright a tent's lantern is for a tent that looks as `look` says: burning while it is busy or waiting.
fn lantern(look: TentLook) -> f32 {
    match look {
        TentLook::Lit => LANTERN_LAMP,
        TentLook::Waiting => LANTERN_LAMP * 0.4,
        TentLook::Dark | TentLook::Frosted | TentLook::Broken => 0.0,
    }
}

/// A lamp's light, out until [`light_lamps`] lights it.
pub(super) fn lamp(at: Vec3, lumens: f32, reach: f32, tone: Token) -> (PointLight, Transform, Lamp) {
    let light = PointLight { intensity: 0.0, range: reach, shadow_maps_enabled: false, ..default() };
    (light, Transform::from_translation(at), Lamp(lumens, tone))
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
            let place = Transform::from_xyz(fire.x, 0.0, fire.y);
            let hearth = c.spawn((place, Visibility::default(), CampFire, ChildOf(camp))).id();
            // The pennant stands to the left of the front row of tents.
            let pennant = Transform::from_xyz(-3.0, 0.0, -1.1);
            for (shape, material, at) in [
                (&look.fire_mesh, &look.fire, Transform::default()),
                (&look.logs_mesh, &look.trunk, Transform::default()),
                (&look.ring_mesh, &look.stone, Transform::default()),
                (&look.pennant_mesh, &look.trunk, pennant),
                (&look.cloth_mesh, &look.flag, pennant),
            ] {
                c.spawn((Mesh3d(shape.clone()), MeshMaterial3d(material.clone()), at, ChildOf(hearth)));
            }
            c.spawn((lamp(Vec3::Y * 0.8, FIRE_LAMP, FIRE_REACH, token::PEAK_FIRE), ChildOf(hearth)));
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
            let tent = (canvas(look, t.look), MeshMaterial3d(look.tent(t.look)), Pickable::default());
            let of = TentOf { sandbox: t.name.clone(), task: t.task.clone(), look: t.look };
            let tent =
                c.spawn((tent, tent_pose(t), of)).observe(open_tent).observe(point_tent).observe(leave_tent).id();
            let door = (Mesh3d(look.door_mesh.clone()), MeshMaterial3d(look.door(TentLook::Dark).unwrap_or_default()));
            c.spawn((door, TentDoor, Pickable::default(), ChildOf(tent)));
            let poles = (Mesh3d(look.poles_mesh.clone()), MeshMaterial3d(look.trunk.clone()));
            c.spawn((poles, TentPoles, ChildOf(tent)));
            c.spawn((lamp(Vec3::new(0.0, 0.4, 0.2), 0.0, LANTERN_REACH, token::PEAK_TENT_LIT), ChildOf(tent)));
            tent
        },
        |c, e, t| {
            let of = TentOf { sandbox: t.name.clone(), task: t.task.clone(), look: t.look };
            c.entity(e).insert((tent_pose(t), canvas(look, t.look), MeshMaterial3d(look.tent(t.look)), of));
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
    let ribbon = |points: &[Vec3]| Mesh3d(meshes.borrow_mut().add(mesh::dashes(points, PATH_WIDTH, |_| 0.0)));
    path_entities.sync(
        &mut commands,
        &[(path_root, paths)],
        |c, _, points| c.spawn((ribbon(points), MeshMaterial3d(look.trail.clone()))).id(),
        |c, e, points| {
            c.entity(e).insert(ribbon(points));
        },
    );
}

/// A tent's canvas: pitched, or slumped in a heap when it has fallen in.
fn canvas(look: &super::Look, tent: TentLook) -> Mesh3d {
    Mesh3d(if tent == TentLook::Broken { look.collapsed_mesh.clone() } else { look.tent_mesh.clone() })
}

/// Dresses each tent whose look changed: its door's color (a lantern's glow while busy), its poles, its lantern.
pub(super) fn dress_tents(
    scene: Res<Scene3d>,
    tents: Query<(&TentOf, &Children), Changed<TentOf>>,
    mut doors: Query<(&mut MeshMaterial3d<StandardMaterial>, &mut Visibility), With<TentDoor>>,
    mut poles: Query<&mut Visibility, (With<TentPoles>, Without<TentDoor>)>,
    mut lamps: Query<&mut Lamp>,
) {
    for (tent, children) in &tents {
        for child in children {
            if let Ok((mut worn, mut shown)) = doors.get_mut(*child) {
                match scene.look.door(tent.look) {
                    Some(material) => {
                        if worn.0 != material {
                            worn.0 = material;
                        }
                        shown.set_if_neq(Visibility::Inherited);
                    }
                    None => {
                        shown.set_if_neq(Visibility::Hidden);
                    }
                }
            }
            if let Ok(mut shown) = poles.get_mut(*child) {
                shown.set_if_neq(if tent.look == TentLook::Broken {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                });
            }
            if let Ok(mut lamp) = lamps.get_mut(*child) {
                let lumens = lantern(tent.look);
                if lamp.0 != lumens {
                    lamp.0 = lumens;
                }
            }
        }
    }
}

/// Lights every lamp by night, to its brightness, and puts them all out by day.
pub(super) fn light_lamps(
    appearance: Res<Appearance>,
    colors: ThemeColors,
    mut lamps: Query<(Ref<Lamp>, &mut PointLight)>,
) {
    let night = appearance.is_dark();
    for (lamp, mut light) in &mut lamps {
        if !(lamp.is_changed() || colors.is_changed() || appearance.is_changed()) {
            continue;
        }
        light.intensity = if night { lamp.0 } else { 0.0 };
        light.color = colors.color(&lamp.1);
    }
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
    fn a_tents_lantern_burns_while_it_is_busy_and_dimmer_while_it_waits() {
        assert_eq!(lantern(TentLook::Lit), LANTERN_LAMP);
        assert!(lantern(TentLook::Waiting) > 0.0 && lantern(TentLook::Waiting) < LANTERN_LAMP);
        for out in [TentLook::Dark, TentLook::Frosted, TentLook::Broken] {
            assert_eq!(lantern(out), 0.0, "{out:?}");
        }
    }

    #[test]
    fn the_pointer_on_a_tent_names_its_sandbox_and_task() {
        let tent = TentOf { sandbox: "trail-3-a1".into(), task: Some("TRAIL-3".into()), look: TentLook::Lit };
        assert_eq!(tent_words(&tent), "trail-3-a1 · TRAIL-3");
        assert_eq!(tent_words(&TentOf { sandbox: "pool-1".into(), task: None, look: TentLook::Dark }), "pool-1");
    }
}
