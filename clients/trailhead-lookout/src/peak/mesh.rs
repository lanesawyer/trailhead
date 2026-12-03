//! The scene's low-poly shapes, built in code: every one flat-shaded (three vertices to a triangle, one normal to a
//! facet), with only positions and normals, so any of them can be merged with any other into one mesh.

use bevy::asset::RenderAssetUsages;
use bevy::math::{Quat, Vec2, Vec3};
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};

use super::range::RangePeak;
use super::scenery::{Tree, puffs};
use super::terrain::{Band, Facets};

/// Triangles gathered for one mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solid {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

impl Solid {
    /// A triangle, wound counter-clockwise seen from the side it faces.
    pub fn triangle(&mut self, [a, b, c]: [Vec3; 3]) {
        let normal = (b - a).cross(c - a).normalize_or_zero();
        for p in [a, b, c] {
            self.positions.push(p.to_array());
            self.normals.push(normal.to_array());
        }
    }

    /// A cone of `sides` facets standing on `base`, `radius` across its foot and `height` tall, its foot closed.
    pub fn cone(&mut self, base: Vec3, radius: f32, height: f32, sides: u32, turn: f32) {
        let tip = base + Vec3::Y * height;
        let rim = ring(base, radius, sides, turn);
        for i in 0..rim.len() {
            let (a, b) = (rim[i], rim[(i + 1) % rim.len()]);
            self.triangle([b, a, tip]);
            self.triangle([a, b, base]);
        }
    }

    /// A gem of `sides` facets round its middle: a cone up and a shorter one down, from `middle`.
    pub fn gem(&mut self, middle: Vec3, radius: f32, up: f32, down: f32, sides: u32, turn: f32) {
        let rim = ring(middle, radius, sides, turn);
        let (top, bottom) = (middle + Vec3::Y * up, middle - Vec3::Y * down);
        for i in 0..rim.len() {
            let (a, b) = (rim[i], rim[(i + 1) % rim.len()]);
            self.triangle([b, a, top]);
            self.triangle([a, b, bottom]);
        }
    }

    /// A box from `low` to `high`, its sides square to the axes, turned by `turn` about the up axis through its foot.
    pub fn cuboid(&mut self, low: Vec3, high: Vec3, turn: f32) {
        let foot = Vec3::new((low.x + high.x) / 2.0, low.y, (low.z + high.z) / 2.0);
        let spin = Quat::from_rotation_y(turn);
        let at = |x: f32, y: f32, z: f32| foot + spin * (Vec3::new(x, y, z) - foot);
        let (x0, y0, z0, x1, y1, z1) = (low.x, low.y, low.z, high.x, high.y, high.z);
        let quads = [
            [at(x0, y1, z0), at(x0, y1, z1), at(x1, y1, z1), at(x1, y1, z0)],
            [at(x0, y0, z1), at(x1, y0, z1), at(x1, y1, z1), at(x0, y1, z1)],
            [at(x1, y0, z0), at(x0, y0, z0), at(x0, y1, z0), at(x1, y1, z0)],
            [at(x1, y0, z1), at(x1, y0, z0), at(x1, y1, z0), at(x1, y1, z1)],
            [at(x0, y0, z0), at(x0, y0, z1), at(x0, y1, z1), at(x0, y1, z0)],
        ];
        for [a, b, c, d] in quads {
            self.triangle([a, b, c]);
            self.triangle([a, c, d]);
        }
    }

    pub fn mesh(self) -> Mesh {
        let indices = (0..self.positions.len() as u32).collect();
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
            .with_inserted_indices(Indices::U32(indices))
    }
}

/// `sides` points round `middle` on the level, `radius` out, the first at `turn` radians.
fn ring(middle: Vec3, radius: f32, sides: u32, turn: f32) -> Vec<Vec3> {
    (0..sides)
        .map(|i| {
            let a = turn + i as f32 * std::f32::consts::TAU / sides as f32;
            middle + Vec3::new(a.cos(), 0.0, a.sin()) * radius
        })
        .collect()
}

/// The facets of one band, as a mesh of their own, so each band wears its token's material.
pub fn band(facets: &Facets, band: Band) -> Mesh {
    let mut solid = Solid::default();
    for (i, b) in facets.bands.iter().enumerate() {
        if *b == band {
            solid.positions.extend_from_slice(&facets.positions[3 * i..3 * i + 3]);
            solid.normals.extend_from_slice(&facets.normals[3 * i..3 * i + 3]);
        }
    }
    solid.mesh()
}

/// How far above the ground a ribbon is drawn, so it doesn't flicker into the facets.
const LIFT: f32 = 0.05;

/// A ribbon `width` across along `points`, lying on the ground `height` gives under it: a trail on a peak, or a path
/// across the valley.
pub fn ribbon(points: &[Vec3], width: f32, height: impl Fn(Vec2) -> f32) -> Mesh {
    strip(points, width, height, |_| true)
}

/// How many steps of a path a dash and the gap after it each take.
pub const DASH: usize = 2;

/// A dashed ribbon along `points` on the valley floor: a path between a camp and a trail, drawn lighter than a trail
/// so the climbs stay what the eye follows.
pub fn dashes(points: &[Vec3], width: f32, height: impl Fn(Vec2) -> f32) -> Mesh {
    strip(points, width, height, |i| (i / DASH).is_multiple_of(2))
}

/// The quads of a ribbon along `points` for each step `keep` keeps.
fn strip(points: &[Vec3], width: f32, height: impl Fn(Vec2) -> f32, keep: impl Fn(usize) -> bool) -> Mesh {
    let mut solid = Solid::default();
    let mut edges: Vec<[Vec3; 2]> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        let ahead = points[(i + 1).min(points.len() - 1)] - points[i.saturating_sub(1)];
        let side = Vec3::new(-ahead.z, 0.0, ahead.x).normalize_or_zero() * width / 2.0;
        edges.push([*p - side, *p + side].map(|e| {
            let ground = height(Vec2::new(e.x, e.z)).max(p.y);
            Vec3::new(e.x, ground + LIFT, e.z)
        }));
    }
    for (i, w) in edges.windows(2).enumerate() {
        if !keep(i) {
            continue;
        }
        let ([a, b], [c, d]) = (w[0], w[1]);
        solid.triangle([a, b, c]);
        solid.triangle([b, d, c]);
    }
    // Lit as if level, so a trail reads as one even line however the slope under it turns.
    solid.normals.fill([0.0, 1.0, 0.0]);
    solid.mesh()
}

/// A project's trail, in its peak's own frame.
pub fn trail(peak: &RangePeak) -> Mesh {
    ribbon(peak.trail.points(), TRAIL_WIDTH, |p| peak.peak.height_at(p))
}

pub const TRAIL_WIDTH: f32 = 0.16;

/// How tall a hiker stands, to the top of its hat.
pub const HIKER_HEIGHT: f32 = 1.17;

/// A hiker, facing +z on the origin: a body like a cloak and a head, in the hiker's own color; and its gear, in
/// another: a wide-brimmed hat, a pack with a bedroll on its back, and a walking pole in its right hand.
pub fn hiker() -> (Mesh, Mesh) {
    let mut body = Solid::default();
    body.cone(Vec3::ZERO, 0.3, 0.82, 6, 0.0);
    body.gem(Vec3::Y * 0.86, 0.17, 0.19, 0.1, 6, 0.3);
    let mut gear = Solid::default();
    // The hat: a flat brim and a low crown.
    gear.gem(Vec3::Y * 0.98, 0.3, 0.03, 0.02, 8, 0.2);
    gear.cone(Vec3::Y * 0.99, 0.15, 0.18, 6, 0.5);
    // The pack, standing a little proud of the back, and the bedroll across its top.
    gear.cuboid(Vec3::new(-0.18, 0.28, -0.36), Vec3::new(0.18, 0.7, -0.13), 0.0);
    gear.cuboid(Vec3::new(-0.24, 0.7, -0.33), Vec3::new(0.24, 0.8, -0.2), 0.0);
    // The pole, from the ground ahead to the hand, leaning back into it.
    let (foot, hand) = (Vec3::new(0.38, 0.0, 0.2), Vec3::new(0.32, 0.95, 0.02));
    let across = Vec3::new(0.03, 0.0, 0.0);
    let ahead = Vec3::new(0.0, 0.0, 0.03);
    gear.triangle([foot - across, foot + across, hand + across]);
    gear.triangle([foot - across, hand + across, hand - across]);
    gear.triangle([foot + ahead, foot - ahead, hand - ahead]);
    gear.triangle([foot + ahead, hand - ahead, hand + ahead]);
    (body.mesh(), gear.mesh())
}

/// A cairn: a few stones stacked, each smaller and a little turned from the one under it.
pub fn cairn() -> Mesh {
    let mut solid = Solid::default();
    let mut at = 0.0;
    for (i, size) in [0.34_f32, 0.27, 0.21, 0.15].into_iter().enumerate() {
        let tall = size * 0.62;
        solid.gem(Vec3::Y * (at + tall * 0.45), size, tall * 0.55, tall * 0.45, 5, i as f32 * 0.9);
        at += tall;
    }
    solid.mesh()
}

/// The gate: two posts and a beam over the trail, `span` apart, facing along z.
pub fn gate(span: f32) -> Mesh {
    let mut solid = Solid::default();
    let (post, high) = (0.09, 1.25);
    for x in [-span / 2.0, span / 2.0] {
        solid.cuboid(Vec3::new(x - post, 0.0, -post), Vec3::new(x + post, high, post), 0.0);
    }
    solid.cuboid(Vec3::new(-span / 2.0 - 0.22, high, -0.1), Vec3::new(span / 2.0 + 0.22, high + 0.16, 0.1), 0.0);
    solid.mesh()
}

/// A flagpole standing on the origin.
pub fn pole() -> Mesh {
    let mut solid = Solid::default();
    solid.cuboid(Vec3::new(-0.04, 0.0, -0.04), Vec3::new(0.04, FLAG_TOP, 0.04), 0.0);
    solid.mesh()
}

/// How tall the summit's flagpole stands.
pub const FLAG_TOP: f32 = 1.5;

/// The flag on its pole, flying along +x, seen from both sides.
pub fn flag() -> Mesh {
    let mut solid = Solid::default();
    let (top, low, out) = (FLAG_TOP, FLAG_TOP - 0.5, 0.75);
    let [a, b, c] = [Vec3::new(0.0, top, 0.0), Vec3::new(0.0, low, 0.0), Vec3::new(out, (top + low) / 2.0, 0.08)];
    solid.triangle([a, b, c]);
    solid.triangle([a, c, b]);
    solid.mesh()
}

/// A tent's size: half its width at the foot, its ridge's height, and how far its door and back stand from its middle.
const TENT: (f32, f32, f32, f32) = (0.58, 0.9, 0.62, -0.62);

/// A ridge tent's canvas: its sides bowed out a little at the eaves (a flysheet over the frame), and its back closed,
/// its door end toward +z, standing on the origin. The door itself is [`tent_door`], in its own color.
pub fn tent() -> Mesh {
    let mut solid = Solid::default();
    let (half, high, front, back) = TENT;
    let ridge = |z: f32| Vec3::new(0.0, high, z);
    // The canvas bows out halfway down, so a side reads as cloth over poles rather than a plank.
    let eave = |x: f32, z: f32| Vec3::new(x * 0.62, high * 0.42, z);
    let foot = |x: f32, z: f32| Vec3::new(x, 0.0, z);
    for x in [-half, half] {
        let (r0, r1) = (ridge(front + 0.08), ridge(back));
        let (e0, e1) = (eave(x, front), eave(x, back));
        let (f0, f1) = (foot(x, front), foot(x, back));
        let quads = [[r0, r1, e1, e0], [e0, e1, f1, f0]];
        for [a, b, c, d] in quads {
            if x < 0.0 {
                solid.triangle([a, b, c]);
                solid.triangle([a, c, d]);
            } else {
                solid.triangle([a, c, b]);
                solid.triangle([a, d, c]);
            }
        }
    }
    // The ends: the door's gable and the back.
    for (z, out) in [(front, 1.0_f32), (back, -1.0)] {
        let top = if out > 0.0 { ridge(front + 0.08) } else { ridge(back) };
        let points = [foot(-half, z), eave(-half, z), top, eave(half, z), foot(half, z)];
        for w in 1..points.len() - 1 {
            let [a, b, c] = [points[0], points[w], points[w + 1]];
            if out > 0.0 { solid.triangle([a, c, b]) } else { solid.triangle([a, b, c]) }
        }
    }
    solid.mesh()
}

/// A tent's door: the open flap on its front gable, a little proud of the canvas so it never flickers into it.
pub fn tent_door() -> Mesh {
    let mut solid = Solid::default();
    let (_, high, front, _) = TENT;
    let z = front + 0.015;
    solid.triangle([Vec3::new(-0.27, 0.0, z), Vec3::new(0.27, 0.0, z), Vec3::new(0.0, high * 0.7, z)]);
    solid.mesh()
}

/// A tent's poles, standing a little proud of its ridge at each end.
pub fn tent_poles() -> Mesh {
    let mut solid = Solid::default();
    let (_, high, front, back) = TENT;
    for z in [front + 0.08, back] {
        solid.cuboid(Vec3::new(-0.03, high - 0.1, z - 0.03), Vec3::new(0.03, high + 0.16, z + 0.03), 0.0);
    }
    solid.mesh()
}

/// A tent fallen in: its canvas slumped in a low heap, one pole still standing askew out of it.
pub fn collapsed_tent() -> Mesh {
    let mut solid = Solid::default();
    solid.gem(Vec3::new(0.0, 0.02, 0.0), 0.62, 0.32, 0.02, 5, 0.4);
    solid.gem(Vec3::new(0.3, 0.02, -0.25), 0.36, 0.22, 0.02, 4, 1.1);
    let (foot, top) = (Vec3::new(-0.2, 0.0, 0.25), Vec3::new(-0.55, 0.62, 0.42));
    let side = (top - foot).cross(Vec3::Y).normalize() * 0.035;
    let (a, b) = (foot - side, foot + side);
    solid.triangle([a, b, top + side]);
    solid.triangle([a, top + side, top - side]);
    solid.triangle([b, a, top - side]);
    solid.triangle([b, top - side, top + side]);
    solid.mesh()
}

/// A campfire's flame: a tall gem of fire and a smaller one leaning out of it, over its logs.
pub fn flame() -> Mesh {
    let mut solid = Solid::default();
    solid.gem(Vec3::Y * 0.3, 0.2, 0.5, 0.14, 5, 0.2);
    solid.gem(Vec3::new(0.12, 0.22, 0.06), 0.12, 0.3, 0.1, 4, 0.9);
    solid.mesh()
}

/// A campfire's logs, a few laid in a star round the middle, and the log beside it to sit on.
pub fn logs() -> Mesh {
    let mut solid = Solid::default();
    for i in 0..4 {
        solid.cuboid(Vec3::new(-0.06, 0.0, -0.38), Vec3::new(0.06, 0.1, 0.38), i as f32 * 0.8);
    }
    solid.cuboid(Vec3::new(0.75, 0.0, -0.45), Vec3::new(0.95, 0.2, 0.45), 0.5);
    solid.mesh()
}

/// The ring of stones round a campfire.
pub fn fire_ring() -> Mesh {
    let mut solid = Solid::default();
    for i in 0..9 {
        let a = i as f32 * std::f32::consts::TAU / 9.0;
        let at = Vec3::new(a.cos(), 0.0, a.sin()) * 0.5;
        solid.gem(at + Vec3::Y * 0.05, 0.1, 0.07, 0.05, 4, a);
    }
    solid.mesh()
}

/// How tall a camp's pennant pole stands.
pub const PENNANT_TOP: f32 = 2.1;

/// A camp's pennant: a pole with a long triangle of cloth flying from its top along +x, seen from both sides.
pub fn pennant() -> (Mesh, Mesh) {
    let mut pole = Solid::default();
    pole.cuboid(Vec3::new(-0.035, 0.0, -0.035), Vec3::new(0.035, PENNANT_TOP, 0.035), 0.0);
    let mut cloth = Solid::default();
    let (top, low) = (PENNANT_TOP - 0.02, PENNANT_TOP - 0.38);
    let [a, b, c] =
        [Vec3::new(0.0, top, 0.0), Vec3::new(0.0, low, 0.0), Vec3::new(0.85, (top + low) / 2.0 - 0.04, 0.1)];
    cloth.triangle([a, b, c]);
    cloth.triangle([a, c, b]);
    (pole.mesh(), cloth.mesh())
}

/// The woods: every pine's two tiers of foliage in one mesh, and every trunk in another, so the whole forest is two
/// draws.
pub fn forest(trees: &[Tree]) -> (Mesh, Mesh) {
    let (mut foliage, mut trunks) = (Solid::default(), Solid::default());
    for t in trees {
        let k = t.size;
        foliage.cone(t.at + Vec3::Y * 0.3 * k, 0.62 * k, 1.0 * k, 6, t.turn);
        foliage.cone(t.at + Vec3::Y * 0.82 * k, 0.44 * k, 0.85 * k, 6, t.turn + 0.5);
        let half = 0.07 * k;
        trunks.cuboid(t.at - Vec3::new(half, 0.0, half), t.at + Vec3::new(half, 0.36 * k, half), t.turn);
    }
    (foliage.mesh(), trunks.mesh())
}

/// A cloud of the shape `shape`: its puffs, each a flattened gem, around the origin.
pub fn cloud(shape: u32) -> Mesh {
    let mut solid = Solid::default();
    for (i, (middle, size)) in puffs(shape).into_iter().enumerate() {
        solid.gem(middle, size, size * 0.62, size * 0.3, 7, i as f32 * 0.7);
    }
    solid.mesh()
}

/// The sun or the moon: a round face of eighteen sides, a unit across, toward +z and seen from either side.
pub fn orb() -> Mesh {
    let mut solid = Solid::default();
    let sides = 18;
    let rim = |i: u32| {
        let a = i as f32 * std::f32::consts::TAU / sides as f32;
        Vec3::new(a.cos(), a.sin(), 0.0)
    };
    for i in 0..sides {
        let (a, b) = (rim(i), rim(i + 1));
        solid.triangle([Vec3::ZERO, a, b]);
        solid.triangle([Vec3::ZERO, b, a]);
    }
    solid.mesh()
}

/// The stars, each a tiny gem at its point on a dome a unit round.
pub fn stars(points: &[Vec3]) -> Mesh {
    let mut solid = Solid::default();
    for (i, p) in points.iter().enumerate() {
        let size = 0.004 + 0.004 * ((i * 7919) % 13) as f32 / 13.0;
        solid.gem(*p, size, size, size, 4, i as f32);
    }
    solid.mesh()
}

/// How high a parked hiker's flare burns over it.
pub const FLARE_HEIGHT: f32 = 6.0;

/// A flare fired from a parked hiker: its trail of smoke, puffs rising and drifting a little as they go, and the
/// burning star at its top, with spikes of light, to be seen across the range.
pub fn flare() -> (Mesh, Mesh) {
    let mut smoke = Solid::default();
    let base = HIKER_HEIGHT + 0.25;
    let puffs = 11;
    for i in 0..puffs {
        let t = i as f32 / puffs as f32;
        let at = Vec3::new((t * 5.0).sin() * 0.18 * t, base + (FLARE_HEIGHT - 0.45 - base) * t, 0.0);
        let size = 0.12 + 0.16 * t;
        smoke.gem(at, size, size, size, 5, i as f32);
    }
    let mut fire = Solid::default();
    let top = Vec3::Y * FLARE_HEIGHT;
    fire.gem(top, 0.34, 0.34, 0.34, 6, 0.0);
    for (a, b) in [(Vec3::X, Vec3::Z), (Vec3::Y, Vec3::X), (Vec3::Z, Vec3::Y)] {
        // A thin flat spike each way along `a`, seen from both sides.
        let (reach, thin) = (a * 0.85, b * 0.06);
        for d in [reach, -reach] {
            fire.triangle([top - thin, top + thin, top + d]);
            fire.triangle([top + thin, top - thin, top + d]);
        }
    }
    (smoke.mesh(), fire.mesh())
}

/// How tall the post a beacon hangs from stands.
pub const BEACON_TOP: f32 = 1.9;

/// A beacon beside a hiker waiting on a person: a post with an arm, and the lantern hanging from it, its glass the
/// beacon's light and its cap and frame the post's.
pub fn beacon() -> (Mesh, Mesh) {
    let mut post = Solid::default();
    let at = Vec3::new(0.55, 0.0, 0.0);
    post.cuboid(at + Vec3::new(-0.045, 0.0, -0.045), at + Vec3::new(0.045, BEACON_TOP, 0.045), 0.0);
    post.cuboid(at + Vec3::new(-0.3, BEACON_TOP - 0.06, -0.035), at + Vec3::new(0.045, BEACON_TOP, 0.035), 0.0);
    let hang = at + Vec3::new(-0.26, BEACON_TOP - 0.62, 0.0);
    post.cone(hang + Vec3::Y * 0.44, 0.2, 0.16, 6, 0.26);
    post.cuboid(hang - Vec3::new(0.15, 0.02, 0.15), hang + Vec3::new(0.15, 0.04, 0.15), 0.0);
    let mut glass = Solid::default();
    glass.gem(hang + Vec3::Y * 0.22, 0.16, 0.22, 0.2, 6, 0.26);
    (post.mesh(), glass.mesh())
}

/// Where a beacon's lantern hangs, for its light.
pub const BEACON_LAMP: Vec3 = Vec3::new(0.29, BEACON_TOP - 0.4, 0.0);

/// Where the gate's lantern hangs: off the outside of its post toward the camera.
pub fn gate_lantern_at(span: f32) -> Vec3 {
    Vec3::new(span / 2.0 + 0.2, 1.0, 0.0)
}

/// The small lantern hung off the gate's post, burning by night.
pub fn gate_lantern(span: f32) -> Mesh {
    let mut solid = Solid::default();
    solid.gem(gate_lantern_at(span), 0.12, 0.15, 0.13, 6, 0.0);
    solid.mesh()
}

/// The resort's lodge, standing on the origin facing +z, and the gondola station beside it, `station` from its middle:
/// its log walls and the station's tower, its roof, and its windows.
pub fn lodge(station: Vec3) -> (Mesh, Mesh, Mesh) {
    let mut walls = Solid::default();
    let (half, deep, high) = (1.5, 1.1, 1.3);
    walls.cuboid(Vec3::new(-half, 0.0, -deep), Vec3::new(half, high, deep), 0.0);
    // The station: four legs and a deck the cables come in to.
    let foot = Vec3::new(station.x, 0.0, station.z);
    for (x, z) in [(-0.4, -0.4), (0.4, -0.4), (-0.4, 0.4), (0.4, 0.4)] {
        let leg = foot + Vec3::new(x, 0.0, z);
        walls.cuboid(leg - Vec3::new(0.06, 0.0, 0.06), leg + Vec3::new(0.06, station.y, 0.06), 0.0);
    }
    walls.cuboid(foot + Vec3::new(-0.6, station.y - 0.1, -0.6), foot + Vec3::new(0.6, station.y + 0.05, 0.6), 0.0);
    let mut roof = Solid::default();
    let (eave, ridge) = (half + 0.25, high + 1.0);
    let corner = |x: f32, z: f32| Vec3::new(x, high, z);
    let top = |z: f32| Vec3::new(0.0, ridge, z);
    let (front, back) = (deep + 0.3, -deep - 0.3);
    roof.triangle([corner(-eave, front), corner(eave, front), top(front)]);
    roof.triangle([corner(eave, back), corner(-eave, back), top(back)]);
    roof.triangle([corner(-eave, back), corner(-eave, front), top(front)]);
    roof.triangle([corner(-eave, back), top(front), top(back)]);
    roof.triangle([corner(eave, front), corner(eave, back), top(back)]);
    roof.triangle([corner(eave, front), top(back), top(front)]);
    roof.cone(foot + Vec3::Y * (station.y + 0.05), 0.75, 0.55, 4, std::f32::consts::FRAC_PI_4);
    let mut windows = Solid::default();
    for x in [-0.9, 0.0, 0.9] {
        windows.cuboid(Vec3::new(x - 0.22, 0.45, deep), Vec3::new(x + 0.22, 0.95, deep + 0.03), 0.0);
    }
    (walls.mesh(), roof.mesh(), windows.mesh())
}

/// A gondola's cabin, hanging from the cable at the origin: its hanger and its car.
pub fn cabin() -> Mesh {
    let mut solid = Solid::default();
    solid.cuboid(Vec3::new(-0.03, -0.45, -0.03), Vec3::new(0.03, 0.0, 0.03), 0.0);
    solid.cuboid(Vec3::new(-0.32, -1.05, -0.26), Vec3::new(0.32, -0.45, 0.26), 0.0);
    solid.mesh()
}

/// A cable through `points`, a thin line seen from any side: two crossed strips along each step.
pub fn cable(points: &[Vec3]) -> Mesh {
    let mut solid = Solid::default();
    let thick = 0.035;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let along = (b - a).normalize_or(Vec3::X);
        let side = along.cross(Vec3::Y).normalize_or(Vec3::Z) * thick;
        let up = side.cross(along).normalize_or(Vec3::Y) * thick;
        for d in [side, up] {
            solid.triangle([a - d, a + d, b + d]);
            solid.triangle([a - d, b + d, b - d]);
            solid.triangle([a + d, a - d, b + d]);
            solid.triangle([b + d, a - d, b - d]);
        }
    }
    solid.mesh()
}

/// A verdict's burst: eight spikes of light round a bright middle, flat to the camera's side (it is turned to face it).
pub fn burst() -> Mesh {
    let mut solid = Solid::default();
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let (out, across) = (Vec3::new(a.cos(), a.sin(), 0.0), Vec3::new(-a.sin(), a.cos(), 0.0));
        let reach = if i % 2 == 0 { 1.0 } else { 0.65 };
        let (base, tip) = (out * 0.22, out * reach);
        solid.triangle([base - across * 0.08, base + across * 0.08, tip]);
        solid.triangle([base + across * 0.08, base - across * 0.08, tip]);
    }
    solid.gem(Vec3::ZERO, 0.2, 0.2, 0.2, 6, 0.0);
    solid.mesh()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_of(build: impl FnOnce(&mut Solid)) -> Solid {
        let mut solid = Solid::default();
        build(&mut solid);
        solid
    }

    #[test]
    fn every_shape_is_whole_triangles_with_unit_normals() {
        let shapes = [
            solid_of(|s| s.cone(Vec3::ZERO, 1.0, 2.0, 6, 0.0)),
            solid_of(|s| s.gem(Vec3::ZERO, 1.0, 1.0, 0.5, 5, 0.3)),
            solid_of(|s| s.cuboid(Vec3::ZERO, Vec3::ONE, 0.7)),
        ];
        for solid in shapes {
            assert_eq!(solid.positions.len() % 3, 0);
            assert_eq!(solid.positions.len(), solid.normals.len());
            for n in &solid.normals {
                assert!((Vec3::from_array(*n).length() - 1.0).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn a_cones_sides_face_out_and_its_foot_faces_down() {
        let solid = solid_of(|s| s.cone(Vec3::ZERO, 1.0, 2.0, 6, 0.0));
        for (i, n) in solid.normals.iter().enumerate().step_by(3) {
            let n = Vec3::from_array(*n);
            let middle = (Vec3::from_array(solid.positions[i])
                + Vec3::from_array(solid.positions[i + 1])
                + Vec3::from_array(solid.positions[i + 2]))
                / 3.0;
            let out = Vec3::new(middle.x, 0.0, middle.z);
            assert!(n.dot(out) > 0.0 || n.y < -0.99, "facet {i} faces in: {n}");
        }
    }

    #[test]
    fn a_boxs_faces_face_out() {
        let solid = solid_of(|s| s.cuboid(Vec3::ZERO, Vec3::ONE, 0.0));
        let centre = Vec3::splat(0.5);
        for i in (0..solid.positions.len()).step_by(3) {
            let n = Vec3::from_array(solid.normals[i]);
            let p = Vec3::from_array(solid.positions[i]);
            assert!(n.dot(p - centre) > 0.0, "facet at {p} faces in: {n}");
        }
    }

    #[test]
    fn a_ribbon_lies_on_the_ground_under_it() {
        let points: Vec<Vec3> = (0..10).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
        let mesh = ribbon(&points, 0.2, |p| p.x * 0.1);
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("positions")
        };
        assert_eq!(positions.len(), 9 * 6);
        for p in positions {
            assert!((p[1] - (p[0] * 0.1 + LIFT)).abs() < 1e-4, "{p:?} lies on the ground");
        }
    }
}
