//! The scene's materials and shapes, made once when the range appears: each material painted from a token by
//! [`super::paint_scene`], so night and day, the light theme and the desktop's accent reach the scene as they reach
//! the UI.

use bevy::prelude::*;

use super::camp::TentLook;
use super::{climb, mesh};
use crate::widgets::{Token, token};

/// A material the scene paints from a token, and how brightly it glows in its own color.
pub(super) struct Paint {
    pub tone: Token,
    pub handle: Handle<StandardMaterial>,
    pub glow: f32,
}

/// How brightly a hiker glows in its own color, as a headlamp would.
const HIKER_GLOW: f32 = 0.6;
/// How brightly the flag on a summit glows, so the accent reads by night.
const FLAG_GLOW: f32 = 0.35;
/// How brightly a parked hiker's flare burns, a lit tent's lantern shows through its canvas, and a campfire burns.
pub(super) const FLARE_GLOW: f32 = 1.0;
const LANTERN_GLOW: f32 = 0.7;
const FIRE_GLOW: f32 = 1.4;
/// How brightly a busy tent's open door shows its lantern.
const DOORWAY_GLOW: f32 = 1.5;
/// How brightly a beacon's lantern burns, at the middle of its pulse.
pub(super) const BEACON_GLOW: f32 = 1.3;
/// How much a hiker's gear glows in its own color, so it reads with the hiker's back to the light.
const GEAR_GLOW: f32 = 0.35;
/// How much a frosted tent glows, pale as rime, so it reads as frosted rather than gray.
const FROST_GLOW: f32 = 0.45;
/// How much the stones of a cairn and the gate glow in their own pale color, so they read by night.
const STONE_GLOW: f32 = 0.22;
/// How much a cloud glows in its own color, so its shaded side is still a cloud's.
const CLOUD_GLOW: f32 = 0.25;

/// The materials and shapes the scene draws with.
pub(super) struct Look {
    pub ground: Handle<StandardMaterial>,
    rocks: [Handle<StandardMaterial>; 3],
    pub snow: Handle<StandardMaterial>,
    pub trail: Handle<StandardMaterial>,
    pub hiker: Handle<StandardMaterial>,
    pub resting: Handle<StandardMaterial>,
    pub stone: Handle<StandardMaterial>,
    pub flag: Handle<StandardMaterial>,
    pub flare: Handle<StandardMaterial>,
    pub beacon: Handle<StandardMaterial>,
    pub fire: Handle<StandardMaterial>,
    pub pine: Handle<StandardMaterial>,
    pub trunk: Handle<StandardMaterial>,
    pub cloud: Handle<StandardMaterial>,
    pub orb: Handle<StandardMaterial>,
    pub star: Handle<StandardMaterial>,
    tents: [Handle<StandardMaterial>; 5],
    door: Handle<StandardMaterial>,
    lit_door: Handle<StandardMaterial>,
    pub gear: Handle<StandardMaterial>,
    pub window: Handle<StandardMaterial>,
    pub burst_ok: Handle<StandardMaterial>,
    pub burst_rework: Handle<StandardMaterial>,
    pub smoke: Handle<StandardMaterial>,
    pub lantern: Handle<StandardMaterial>,
    pub lodge_mesh: [Handle<Mesh>; 3],
    pub cabin_mesh: Handle<Mesh>,
    pub burst_mesh: Handle<Mesh>,
    pub hiker_mesh: Handle<Mesh>,
    pub gear_mesh: Handle<Mesh>,
    pub smoke_mesh: Handle<Mesh>,
    pub flare_mesh: Handle<Mesh>,
    pub post_mesh: Handle<Mesh>,
    pub glass_mesh: Handle<Mesh>,
    pub gate_lantern_mesh: Handle<Mesh>,
    pub cairn_mesh: Handle<Mesh>,
    pub gate_mesh: Handle<Mesh>,
    pub pole_mesh: Handle<Mesh>,
    pub flag_mesh: Handle<Mesh>,
    pub tent_mesh: Handle<Mesh>,
    pub door_mesh: Handle<Mesh>,
    pub poles_mesh: Handle<Mesh>,
    pub collapsed_mesh: Handle<Mesh>,
    pub ring_mesh: Handle<Mesh>,
    pub pennant_mesh: Handle<Mesh>,
    pub cloth_mesh: Handle<Mesh>,
    pub fire_mesh: Handle<Mesh>,
    pub logs_mesh: Handle<Mesh>,
}

impl Look {
    pub fn new(materials: &mut Assets<StandardMaterial>, meshes: &mut Assets<Mesh>) -> (Look, Vec<Paint>) {
        let mut paints = Vec::new();
        let mut make = |tone: Token, glow: f32, unlit: bool| {
            let handle =
                materials.add(StandardMaterial { perceptual_roughness: 1.0, reflectance: 0.1, unlit, ..default() });
            paints.push(Paint { tone, handle: handle.clone(), glow });
            handle
        };
        let (walls, roof, windows) = mesh::lodge(super::resort::STATION);
        let lodge = [walls, roof, windows];
        let (hiker, gear) = mesh::hiker();
        let (smoke, fire) = mesh::flare();
        let (post, glass) = mesh::beacon();
        let (pennant, cloth) = mesh::pennant();
        let (pennant, cloth) = (meshes.add(pennant), meshes.add(cloth));
        let look = Look {
            ground: make(token::PEAK_GROUND, 0.0, false),
            rocks: [
                make(token::PEAK_ROCK, 0.0, false),
                make(token::PEAK_ROCK_WARM, 0.0, false),
                make(token::PEAK_ROCK_DARK, 0.0, false),
            ],
            snow: make(token::PEAK_SNOW, 0.0, false),
            trail: make(token::FILL_ACCENT, 0.0, true),
            hiker: make(token::AGENT, HIKER_GLOW, false),
            resting: make(token::AGENT, HIKER_GLOW * 0.25, false),
            stone: make(token::PEAK_CAIRN, STONE_GLOW, false),
            flag: make(token::FILL_ACCENT, FLAG_GLOW, false),
            flare: make(token::STATUS_WARN, FLARE_GLOW, true),
            beacon: make(token::PEAK_BEACON, BEACON_GLOW, true),
            gear: make(token::PEAK_GEAR, GEAR_GLOW, false),
            window: make(token::PEAK_TENT_LIT, DOORWAY_GLOW, true),
            burst_ok: make(token::STATUS_OK, FLARE_GLOW * 1.4, true),
            burst_rework: make(token::STATUS_DANGER, FLARE_GLOW * 1.4, true),
            smoke: make(token::PEAK_CLOUD, CLOUD_GLOW, false),
            lantern: make(token::PEAK_FIRE, FIRE_GLOW, true),
            fire: make(token::PEAK_FIRE, FIRE_GLOW, true),
            pine: make(token::PEAK_PINE, 0.0, false),
            trunk: make(token::PEAK_TRUNK, 0.0, false),
            cloud: make(token::PEAK_CLOUD, CLOUD_GLOW, false),
            orb: make(token::PEAK_ORB, 1.0, true),
            star: make(token::PEAK_STAR, 1.0, true),
            tents: [
                make(token::PEAK_TENT, 0.0, false),
                make(token::PEAK_TENT_LIT, LANTERN_GLOW, false),
                make(token::PEAK_FROST, FROST_GLOW, false),
                make(token::STATUS_WARN, LANTERN_GLOW * 0.6, false),
                make(token::STATUS_DANGER, 0.0, false),
            ],
            door: make(token::PEAK_TENT_DOOR, 0.0, false),
            lit_door: make(token::PEAK_TENT_LIT, DOORWAY_GLOW, true),
            lodge_mesh: lodge.map(|m| meshes.add(m)),
            cabin_mesh: meshes.add(mesh::cabin()),
            burst_mesh: meshes.add(mesh::burst()),
            hiker_mesh: meshes.add(hiker),
            gear_mesh: meshes.add(gear),
            smoke_mesh: meshes.add(smoke),
            flare_mesh: meshes.add(fire),
            post_mesh: meshes.add(post),
            glass_mesh: meshes.add(glass),
            gate_lantern_mesh: meshes.add(mesh::gate_lantern(climb::GATE_SPAN)),
            cairn_mesh: meshes.add(mesh::cairn()),
            gate_mesh: meshes.add(mesh::gate(climb::GATE_SPAN)),
            pole_mesh: meshes.add(mesh::pole()),
            flag_mesh: meshes.add(mesh::flag()),
            tent_mesh: meshes.add(mesh::tent()),
            fire_mesh: meshes.add(mesh::flame()),
            logs_mesh: meshes.add(mesh::logs()),
            door_mesh: meshes.add(mesh::tent_door()),
            poles_mesh: meshes.add(mesh::tent_poles()),
            collapsed_mesh: meshes.add(mesh::collapsed_tent()),
            ring_mesh: meshes.add(mesh::fire_ring()),
            pennant_mesh: pennant,
            cloth_mesh: cloth,
        };
        // The sun, moon and stars are far beyond the haze, which would hide them in the sky's color.
        for far in [&look.orb, &look.star] {
            if let Some(mut material) = materials.get_mut(far) {
                material.fog_enabled = false;
            }
        }
        (look, paints)
    }

    /// The rock a peak grown from `seed` is made of.
    pub fn rock(&self, seed: u32) -> Handle<StandardMaterial> {
        self.rocks[(seed / 7 % 3) as usize].clone()
    }

    /// The canvas of a tent that looks as `look` says.
    pub fn tent(&self, look: TentLook) -> Handle<StandardMaterial> {
        let i = match look {
            TentLook::Dark => 0,
            TentLook::Lit => 1,
            TentLook::Frosted => 2,
            TentLook::Waiting => 3,
            TentLook::Broken => 4,
        };
        self.tents[i].clone()
    }

    /// The door of a tent that looks as `look` says: lit from inside while it is busy; a fallen tent has none.
    pub fn door(&self, look: TentLook) -> Option<Handle<StandardMaterial>> {
        match look {
            TentLook::Lit => Some(self.lit_door.clone()),
            TentLook::Broken => None,
            TentLook::Dark | TentLook::Frosted | TentLook::Waiting => Some(self.door.clone()),
        }
    }
}
