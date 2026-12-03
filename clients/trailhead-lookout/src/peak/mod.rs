//! The trail map as a 3D mountain range (`docs/factory/ui.md#views`): a low-poly, flat-shaded peak for each project
//! shown, grown from a seed made from its key, each with a switchback trail wound up its face in the accent and
//! milestones beside it where each phase of a run begins; a hiker on its project's trail for each live run, as high as
//! its run's phase has got, labelled with its task; each peak labelled with its project. A filter over the map shows
//! or hides projects. The camera turns slowly round the range while nobody touches it; a drag orbits and the wheel
//! zooms. Clicking a hiker opens its task.
//!
//! The geometry ([`terrain`], [`range`], [`mesh`]), where a run stands ([`place`]), which projects are shown
//! ([`projects`]) and the orbit ([`orbit`]) are plain functions and state, tested without a window. Drawing is here
//! and in [`climb`], [`hikers`] and [`labels`]: on entering [`MapMode::Peak`] the scene is spawned (a 3D camera under the shell's
//! UI camera, a light, the ground and the roots the peaks and hikers stand under), on leaving it is despawned, and in
//! between it is updated in place: hiding a project despawns its peak and moves the others along.
//!
//! The 3D camera renders first (order `-1`), clearing to the sky; the shell's UI camera draws over it without
//! clearing while the peak is shown, so the window's UI stays on top and the sky shows wherever no node is drawn. The
//! map's panel lets the pointer through to the meshes under it ([`Pickable`] that doesn't block), and takes the drags
//! and wheel that land on it, not on a node above it, for the orbit.

mod climb;
mod hikers;
mod labels;
pub mod mesh;
pub mod orbit;
pub mod place;
pub mod projects;
pub mod range;
pub mod terrain;

use bevy::camera::{RenderTarget, Viewport};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::picking::mesh_picking::{MeshPickingCamera, MeshPickingPlugin, MeshPickingSettings};
use bevy::prelude::*;
use bevy::render::view::{DebandDither, Tonemapping};
use bevy::window::RequestRedraw;
use trailhead_ui::{Appearance, DRAG_THRESHOLD, ThemeColors};

use crate::board::View;
use crate::map::MapPanel;
use crate::widgets::{Token, token};

use orbit::Orbit;
use projects::{ProjectChoices, Shown};
use range::Frame;

pub use climb::{MilestoneHover, MilestoneOf, PeakOf};
pub use hikers::{HikerHover, HikerOf};

/// How the trail map is drawn: the 3D range, or the flat map of camps and waypoints it is replacing, kept until the
/// range shows everything the flat map does (TRAIL-1164..1170).
#[derive(SubStates, Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[source(View = View::Map)]
pub enum MapMode {
    #[default]
    Peak,
    Flat,
}

impl MapMode {
    pub const ALL: [MapMode; 2] = [MapMode::Peak, MapMode::Flat];

    pub fn label(self) -> &'static str {
        match self {
            MapMode::Peak => "Peak",
            MapMode::Flat => "Flat",
        }
    }
}

/// The valley floor reaches this far from the middle of the range, far enough that the haze hides its edge.
const GROUND_REACH: f32 = 600.0;
/// The haze starts and thickens to the sky's color at these multiples of the camera's framing distance, so the far
/// peaks fade a little and the ground's edge never shows.
const HAZE: (f32, f32) = (1.1, 3.2);
/// The light, by night and by day, in lux, and the sky's share of it in the shadows.
const MOONLIGHT: f32 = 2_800.0;
const SUNLIGHT: f32 = 9_000.0;
const NIGHT_AMBIENT: f32 = 380.0;
const DAY_AMBIENT: f32 = 700.0;
/// How brightly a hiker glows in its own color, as a headlamp would.
const HIKER_GLOW: f32 = 0.6;
/// How brightly the flag on a summit glows, so the accent reads by night.
const FLAG_GLOW: f32 = 0.35;
/// How brightly a parked hiker's flare burns.
const FLARE_GLOW: f32 = 1.0;

/// The orbit the camera starts on: a little round from straight on to the trails' faces, a little above the feet;
/// how far back it stands is the range's framing.
const FIRST_YAW: f32 = 0.3;
const FIRST_PITCH: f32 = 0.36;

impl Default for Orbit {
    fn default() -> Self {
        Orbit::new(FIRST_YAW, FIRST_PITCH, Orbit::MIN_DISTANCE)
    }
}

/// Draws the trail map as the range while in [`MapMode::Peak`].
pub struct PeakUiPlugin;

impl Plugin for PeakUiPlugin {
    fn build(&self, app: &mut App) {
        // Mesh picking is a backend of Bevy's picking: where the app picks (the window, not a headless test), the
        // range's meshes are picked too.
        if app.is_plugin_added::<bevy::picking::PickingPlugin>() && !app.is_plugin_added::<MeshPickingPlugin>() {
            app.add_plugins(MeshPickingPlugin);
        }
        // Only the range's meshes, seen through its camera, are picked: never a mesh some other view draws.
        app.insert_resource(MeshPickingSettings { require_markers: true, ..default() })
            .add_sub_state::<MapMode>()
            .init_resource::<Orbit>()
            .init_resource::<Framing>()
            .init_resource::<ProjectChoices>()
            .init_resource::<Shown>()
            .init_resource::<climb::MilestoneHover>()
            .init_resource::<hikers::HikerHover>()
            .add_systems(Startup, projects::load_choices)
            .add_systems(OnEnter(MapMode::Peak), spawn_scene)
            .add_systems(OnExit(MapMode::Peak), despawn_scene)
            .add_observer(on_press)
            .add_observer(on_release)
            .add_observer(on_drag)
            .add_observer(on_scroll)
            .add_observer(projects::on_toggle)
            .add_systems(
                Update,
                (
                    (fit_camera, projects::pick, frame_camera, turn_camera, paint_scene).chain(),
                    (climb::sync_peaks, hikers::sync_hikers, hikers::walk_hikers, projects::sync_filter).chain(),
                    (labels::sync_labels, labels::write_words, labels::place_labels).chain(),
                )
                    .chain()
                    .run_if(in_state(MapMode::Peak)),
            );
    }
}

/// Everything the range spawned, despawned when it goes.
#[derive(Component)]
pub(crate) struct PeakPart;

/// The range's 3D camera.
#[derive(Component)]
struct PeakCamera;

#[derive(Component)]
struct PeakLight;

/// Where the camera looks and how far back it stands by default, from the range shown.
#[derive(Resource, Debug, Clone, Copy)]
pub struct Framing(pub Frame);

impl Default for Framing {
    fn default() -> Self {
        Framing(range::Range::default().frame())
    }
}

/// A material the scene paints from a token, and how brightly it glows in its own color.
struct Paint {
    tone: Token,
    handle: Handle<StandardMaterial>,
    glow: f32,
}

/// The materials and shapes the scene draws with, made once when it appears.
struct Look {
    ground: Handle<StandardMaterial>,
    rock: Handle<StandardMaterial>,
    snow: Handle<StandardMaterial>,
    trail: Handle<StandardMaterial>,
    hiker: Handle<StandardMaterial>,
    stone: Handle<StandardMaterial>,
    flag: Handle<StandardMaterial>,
    flare: Handle<StandardMaterial>,
    hiker_mesh: Handle<Mesh>,
    flare_mesh: Handle<Mesh>,
    cairn_mesh: Handle<Mesh>,
    gate_mesh: Handle<Mesh>,
    pole_mesh: Handle<Mesh>,
    flag_mesh: Handle<Mesh>,
}

/// What the scene keeps while it is shown: its materials, each with the token it is painted in, and its shapes.
#[derive(Resource)]
struct Scene3d {
    paints: Vec<Paint>,
    look: Look,
    /// How the shell's camera cleared before the range took the background, to put back.
    ui_clear: ClearColorConfig,
    /// Whether a press on the scene has become a drag, so its release opens no hiker.
    dragged: bool,
}

/// Makes the scene's materials, each painted from its token by [`paint_scene`].
fn materials(materials: &mut Assets<StandardMaterial>) -> (Vec<Paint>, [Handle<StandardMaterial>; 8]) {
    let mut paints = Vec::new();
    let mut make = |tone: Token, glow: f32, unlit: bool| {
        let handle = materials.add(StandardMaterial {
            perceptual_roughness: 1.0,
            reflectance: 0.1,
            unlit,
            double_sided: false,
            ..default()
        });
        paints.push(Paint { tone, handle: handle.clone(), glow });
        handle
    };
    let handles = [
        make(token::PEAK_GROUND, 0.0, false),
        make(token::PEAK_ROCK, 0.0, false),
        make(token::PEAK_SNOW, 0.0, false),
        make(token::FILL_ACCENT, 0.0, true),
        make(token::AGENT, HIKER_GLOW, false),
        make(token::PEAK_CAIRN, 0.0, false),
        make(token::FILL_ACCENT, FLAG_GLOW, false),
        make(token::STATUS_WARN, FLARE_GLOW, true),
    ];
    (paints, handles)
}

fn spawn_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut store: ResMut<Assets<StandardMaterial>>,
    mut ui_camera: Query<&mut Camera, With<Camera2d>>,
) {
    let (paints, [ground, rock, snow, trail, hiker, stone, flag, flare]) = materials(&mut store);
    commands.spawn((
        Mesh3d(meshes.add(Circle::new(GROUND_REACH))),
        MeshMaterial3d(ground.clone()),
        Pickable::default(),
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
            .with_translation(Vec3::NEG_Y * 0.01),
        PeakPart,
    ));
    commands.spawn((
        Camera3d::default(),
        Camera { order: -1, ..default() },
        Tonemapping::None,
        DebandDither::Disabled,
        AmbientLight::default(),
        DistanceFog { falloff: FogFalloff::Linear { start: 0.0, end: 1.0 }, ..default() },
        MeshPickingCamera,
        PeakCamera,
        PeakPart,
    ));
    commands.spawn((
        DirectionalLight::default(),
        Transform::from_xyz(-1.0, 1.1, 0.7).looking_at(Vec3::ZERO, Vec3::Y),
        PeakLight,
        PeakPart,
    ));
    commands.spawn((Transform::default(), Visibility::default(), climb::RangeRoot, PeakPart));
    commands.spawn((Transform::default(), Visibility::default(), hikers::HikerRoot, PeakPart));

    let mut ui_clear = ClearColorConfig::Default;
    for mut camera in &mut ui_camera {
        ui_clear = std::mem::replace(&mut camera.clear_color, ClearColorConfig::None);
    }
    let look = Look {
        ground,
        rock,
        snow,
        trail,
        hiker,
        stone,
        flag,
        flare,
        hiker_mesh: meshes.add(mesh::hiker()),
        flare_mesh: meshes.add(mesh::flare()),
        cairn_mesh: meshes.add(mesh::cairn()),
        gate_mesh: meshes.add(mesh::gate(climb::GATE_SPAN)),
        pole_mesh: meshes.add(mesh::pole()),
        flag_mesh: meshes.add(mesh::flag()),
    };
    commands.insert_resource(Scene3d { paints, look, ui_clear, dragged: false });
}

fn despawn_scene(
    mut commands: Commands,
    parts: Query<Entity, With<PeakPart>>,
    scene: Option<Res<Scene3d>>,
    mut ui_camera: Query<&mut Camera, With<Camera2d>>,
) {
    for part in &parts {
        commands.entity(part).try_despawn();
    }
    if let Some(scene) = scene {
        for mut camera in &mut ui_camera {
            camera.clear_color = scene.ui_clear;
        }
        commands.remove_resource::<Scene3d>();
    }
}

/// Keeps the 3D camera drawing where the UI camera does (the window, or a shot's image) and only in the map's panel,
/// so the range stands in the middle of what is left beside the sidebar.
fn fit_camera(
    ui_camera: Query<Ref<RenderTarget>, (With<Camera2d>, Without<PeakCamera>)>,
    mut camera: Query<(Entity, &mut Camera, Ref<PeakCamera>), Without<Camera2d>>,
    panel: Query<(&ComputedNode, &UiGlobalTransform), With<MapPanel>>,
    mut commands: Commands,
) {
    let Ok((entity, mut camera, marker)) = camera.single_mut() else { return };
    if let Ok(target) = ui_camera.single()
        && (target.is_changed() || marker.is_added())
    {
        commands.entity(entity).insert(RenderTarget::clone(&target));
    }
    let Ok((node, at)) = panel.single() else { return };
    let Some(room) = camera.physical_target_size() else { return };
    let corner = (at.translation - node.size / 2.0).max(Vec2::ZERO).as_uvec2().min(room);
    let size = node.size.as_uvec2().min(room - corner);
    if size.x == 0 || size.y == 0 {
        return;
    }
    let viewport = Viewport { physical_position: corner, physical_size: size, ..default() };
    if camera.viewport.as_ref().is_none_or(|v| v.physical_position != corner || v.physical_size != size) {
        camera.viewport = Some(viewport);
    }
}

/// Stands the camera back to take in the range when the peaks shown change, and sets the haze by how far back it
/// is.
fn frame_camera(
    shown: Res<Shown>,
    mut orbit: ResMut<Orbit>,
    mut framing: ResMut<Framing>,
    mut fog: Query<(&mut DistanceFog, Ref<PeakCamera>)>,
    mut framed: Local<Option<Vec<String>>>,
) {
    let keys = shown.keys();
    let fresh = fog.iter().any(|(_, marker)| marker.is_added());
    if framed.as_ref() == Some(&keys) && !fresh {
        return;
    }
    let frame = shown.range.frame();
    if framed.as_ref() != Some(&keys) {
        orbit.frame(frame.distance);
        framing.0 = frame;
    }
    *framed = Some(keys);
    for (mut haze, _) in &mut fog {
        haze.falloff = FogFalloff::Linear { start: frame.distance * HAZE.0, end: frame.distance * HAZE.1 };
    }
}

/// Turns the camera slowly while untouched, unless the desktop asks for less motion, and puts it where the orbit
/// says. While it may turn it asks for every frame, since the window otherwise draws only on input.
fn turn_camera(
    time: Res<Time>,
    appearance: Res<Appearance>,
    framing: Res<Framing>,
    mut orbit: ResMut<Orbit>,
    mut camera: Query<&mut Transform, With<PeakCamera>>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let now = time.elapsed_secs();
    if !appearance.reduce_motion() {
        orbit.turn(time.delta_secs(), now);
        redraw.write(RequestRedraw);
    }
    let wanted = orbit.transform(framing.0.look_at);
    for mut transform in &mut camera {
        transform.set_if_neq(wanted);
    }
}

/// Paints the materials, the light and the sky from their tokens when the scene appears and when the theme changes:
/// night under the moon in the dark theme, day under the sun in the light.
fn paint_scene(
    colors: ThemeColors,
    appearance: Res<Appearance>,
    scene: Res<Scene3d>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut light: Query<(&mut DirectionalLight, Ref<PeakLight>)>,
    mut camera: Query<(&mut Camera, &mut AmbientLight, &mut DistanceFog), With<PeakCamera>>,
) {
    let fresh = light.iter().any(|(_, marker)| marker.is_added());
    if !(fresh || colors.is_changed() || scene.is_added()) {
        return;
    }
    for paint in &scene.paints {
        if let Some(mut material) = materials.get_mut(&paint.handle) {
            material.base_color = colors.color(&paint.tone);
            material.emissive = colors.color(&paint.tone).to_linear() * paint.glow;
        }
    }
    let (sun, ambient) = if appearance.is_dark() { (MOONLIGHT, NIGHT_AMBIENT) } else { (SUNLIGHT, DAY_AMBIENT) };
    for (mut light, _) in &mut light {
        light.color = colors.color(&token::PEAK_LIGHT);
        light.illuminance = sun;
    }
    for (mut camera, mut sky, mut haze) in &mut camera {
        camera.clear_color = ClearColorConfig::Custom(colors.color(&token::PEAK_SKY));
        haze.color = colors.color(&token::PEAK_SKY);
        sky.color = colors.color(&token::PEAK_SKY);
        sky.brightness = ambient;
    }
}

/// Whether a pointer event is the map panel's own, not one bubbling up from a node over it.
fn on_panel(target: Entity, original: Entity, panels: &Query<(), With<MapPanel>>) -> bool {
    target == original && panels.contains(target)
}

fn on_press(
    press: On<PointerPress>,
    panels: Query<(), With<MapPanel>>,
    time: Res<Time>,
    mut orbit: ResMut<Orbit>,
    scene: Option<ResMut<Scene3d>>,
) {
    if let Some(mut scene) = scene
        && on_panel(press.event_target(), press.entity, &panels)
    {
        scene.dragged = false;
        orbit.hold(true, time.elapsed_secs());
    }
}

fn on_release(
    release: On<PointerRelease>,
    panels: Query<(), With<MapPanel>>,
    time: Res<Time>,
    mut orbit: ResMut<Orbit>,
) {
    if on_panel(release.event_target(), release.entity, &panels) {
        orbit.hold(false, time.elapsed_secs());
    }
}

/// A drag on the scene orbits the camera; once it has gone [`DRAG_THRESHOLD`] it is no longer a click.
fn on_drag(
    drag: On<PointerDrag>,
    panels: Query<(), With<MapPanel>>,
    time: Res<Time>,
    ui_scale: Res<UiScale>,
    mut orbit: ResMut<Orbit>,
    scene: Option<ResMut<Scene3d>>,
) {
    let Some(mut scene) = scene else { return };
    if drag.button != PointerButton::Primary || !on_panel(drag.event_target(), drag.entity, &panels) {
        return;
    }
    let scale = ui_scale.0.max(f32::EPSILON);
    if drag.distance.length() / scale >= DRAG_THRESHOLD {
        scene.dragged = true;
    }
    orbit.drag(drag.delta / scale, time.elapsed_secs());
}

/// The wheel on the scene zooms.
fn on_scroll(
    scroll: On<PointerScroll>,
    panels: Query<(), With<MapPanel>>,
    per_line: Res<bevy::input::mouse::MouseScrollPixelsPerLine>,
    time: Res<Time>,
    mut orbit: ResMut<Orbit>,
    scene: Option<Res<Scene3d>>,
) {
    if scene.is_none() || !on_panel(scroll.event_target(), scroll.entity, &panels) {
        return;
    }
    let lines = scroll.to_lines(&per_line).y;
    orbit.zoom(lines, time.elapsed_secs());
}

#[cfg(test)]
mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::pointer::{Location, PointerId};
    use serde_json::json;
    use trailhead_shell::fixture::{self, sid};
    use trailhead_shell::mirror::Mirrored;

    use super::*;
    use crate::inspector::{Selection, Subject};

    fn pointer() -> bevy::picking::events::Pointer {
        let location = Location { target: NormalizedRenderTarget::None { width: 1, height: 1 }, position: Vec2::ZERO };
        bevy::picking::events::Pointer::new(PointerId::Mouse, location)
    }

    fn hit() -> HitData {
        HitData::new(Entity::PLACEHOLDER, 0.0, None, None)
    }

    struct Scene {
        app: App,
        panel: Entity,
        toggle: Entity,
        hiker: Entity,
    }

    fn scene() -> Scene {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Selection>()
            .init_resource::<Orbit>()
            .init_resource::<UiScale>()
            .add_observer(on_press)
            .add_observer(on_release)
            .add_observer(on_drag);
        let (paints, [ground, rock, snow, trail, hiker, stone, flag, flare]) =
            materials(&mut Assets::<StandardMaterial>::default());
        let look = Look {
            ground,
            rock,
            snow,
            trail,
            hiker,
            stone,
            flag,
            flare,
            hiker_mesh: Handle::default(),
            flare_mesh: Handle::default(),
            cairn_mesh: Handle::default(),
            gate_mesh: Handle::default(),
            pole_mesh: Handle::default(),
            flag_mesh: Handle::default(),
        };
        app.insert_resource(Scene3d { paints, look, ui_clear: ClearColorConfig::Default, dragged: false });
        let task = fixture::task(json!({"id": "t3", "key": "TRAIL-3", "title": "climb", "status": "in_progress"}));
        app.world_mut().spawn(Mirrored(task));
        let panel = app.world_mut().spawn(MapPanel).id();
        let toggle = app.world_mut().spawn(ChildOf(panel)).id();
        let hiker = app.world_mut().spawn(HikerOf("TRAIL-3".into())).observe(hikers::open_hiker).id();
        Scene { app, panel, toggle, hiker }
    }

    impl Scene {
        fn click(&mut self) -> Option<Subject> {
            self.app.world_mut().resource_mut::<Selection>().0 = None;
            let click = PointerClick {
                entity: self.hiker,
                pointer: pointer(),
                button: PointerButton::Primary,
                hit: hit(),
                duration: std::time::Duration::ZERO,
                count: 1,
            };
            self.app.world_mut().trigger(click);
            self.app.world_mut().flush();
            self.app.world().resource::<Selection>().0.clone()
        }

        fn press(&mut self) {
            let press = PointerPress {
                entity: self.panel,
                pointer: pointer(),
                button: PointerButton::Primary,
                hit: hit(),
                count: 1,
            };
            self.app.world_mut().trigger(press);
        }

        fn drag(&mut self, on: Entity, distance: Vec2) {
            let drag = PointerDrag {
                entity: on,
                pointer: pointer(),
                button: PointerButton::Primary,
                distance,
                delta: distance,
            };
            self.app.world_mut().trigger(drag);
        }
    }

    #[test]
    fn a_click_on_a_hiker_opens_its_task() {
        let mut scene = scene();
        assert_eq!(scene.click(), Some(Subject::Task(sid("t3"))));
    }

    #[test]
    fn a_press_that_became_a_drag_orbits_and_opens_nothing_but_a_shaking_hand_still_clicks() {
        let mut scene = scene();
        let before = *scene.app.world().resource::<Orbit>();
        scene.press();
        scene.drag(scene.panel, Vec2::new(DRAG_THRESHOLD / 2.0, 0.0));
        assert!(scene.click().is_some(), "under the threshold it is still a click");
        scene.press();
        scene.drag(scene.panel, Vec2::new(DRAG_THRESHOLD * 8.0, 0.0));
        assert_ne!(scene.app.world().resource::<Orbit>().yaw, before.yaw, "the drag turned the camera");
        assert_eq!(scene.click(), None, "the release that ends a drag opens no task");
        scene.press();
        assert!(scene.click().is_some(), "the next press is a click again");
    }

    #[test]
    fn a_drag_on_a_control_over_the_scene_leaves_the_camera_alone() {
        let mut scene = scene();
        let before = *scene.app.world().resource::<Orbit>();
        scene.drag(scene.toggle, Vec2::new(200.0, 50.0));
        assert_eq!(*scene.app.world().resource::<Orbit>(), before);
        scene.drag(scene.panel, Vec2::new(200.0, 50.0));
        assert_ne!(*scene.app.world().resource::<Orbit>(), before);
    }
}
