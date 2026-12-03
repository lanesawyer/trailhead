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
const FLARE_GLOW: f32 = 1.0;
const LANTERN_GLOW: f32 = 0.7;
const FIRE_GLOW: f32 = 1.4;
/// How much a cloud glows in its own color, so its shaded side is still a cloud's.
const CLOUD_GLOW: f32 = 0.25;

/// The materials and shapes the scene draws with.
pub(super) struct Look {
    pub ground: Handle<StandardMaterial>,
    pub rock: Handle<StandardMaterial>,
    pub snow: Handle<StandardMaterial>,
    pub trail: Handle<StandardMaterial>,
    pub hiker: Handle<StandardMaterial>,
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
    pub hiker_mesh: Handle<Mesh>,
    pub flare_mesh: Handle<Mesh>,
    pub cairn_mesh: Handle<Mesh>,
    pub gate_mesh: Handle<Mesh>,
    pub pole_mesh: Handle<Mesh>,
    pub flag_mesh: Handle<Mesh>,
    pub tent_mesh: Handle<Mesh>,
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
        let look = Look {
            ground: make(token::PEAK_GROUND, 0.0, false),
            rock: make(token::PEAK_ROCK, 0.0, false),
            snow: make(token::PEAK_SNOW, 0.0, false),
            trail: make(token::FILL_ACCENT, 0.0, true),
            hiker: make(token::AGENT, HIKER_GLOW, false),
            stone: make(token::PEAK_CAIRN, 0.0, false),
            flag: make(token::FILL_ACCENT, FLAG_GLOW, false),
            flare: make(token::STATUS_WARN, FLARE_GLOW, true),
            beacon: make(token::FILL_ACCENT, FLARE_GLOW, true),
            fire: make(token::PEAK_FIRE, FIRE_GLOW, true),
            pine: make(token::PEAK_PINE, 0.0, false),
            trunk: make(token::PEAK_TRUNK, 0.0, false),
            cloud: make(token::PEAK_CLOUD, CLOUD_GLOW, false),
            orb: make(token::PEAK_ORB, 1.0, true),
            star: make(token::PEAK_STAR, 1.0, true),
            tents: [
                make(token::PEAK_TENT, 0.0, false),
                make(token::PEAK_TENT_LIT, LANTERN_GLOW, false),
                make(token::PEAK_FROST, 0.15, false),
                make(token::STATUS_WARN, LANTERN_GLOW * 0.6, false),
                make(token::STATUS_DANGER, 0.0, false),
            ],
            hiker_mesh: meshes.add(mesh::hiker()),
            flare_mesh: meshes.add(mesh::flare()),
            cairn_mesh: meshes.add(mesh::cairn()),
            gate_mesh: meshes.add(mesh::gate(climb::GATE_SPAN)),
            pole_mesh: meshes.add(mesh::pole()),
            flag_mesh: meshes.add(mesh::flag()),
            tent_mesh: meshes.add(mesh::tent()),
            fire_mesh: meshes.add(mesh::flame()),
            logs_mesh: meshes.add(mesh::logs()),
        };
        // The sun, moon and stars are far beyond the haze, which would hide them in the sky's color.
        for far in [&look.orb, &look.star] {
            if let Some(mut material) = materials.get_mut(far) {
                material.fog_enabled = false;
            }
        }
        (look, paints)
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
}
