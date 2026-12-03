//! The scenery round the range, as plain geometry from fixed seeds with no window: pines in stands on the lower
//! slopes and the valley floor, clear of every trail, path and camp; clouds drifting across above the range; the sun
//! by day or the moon by night; and stars.

use bevy::math::{Vec2, Vec3};

use super::range::Range;
use super::terrain::{self, HEIGHT, RADIUS};

/// The seed the scenery is grown from, so the same range always has the same woods and sky.
const SEED: u32 = 1169;
/// How far apart the places a pine might stand are, before each is nudged.
const TREE_STEP: f32 = 1.35;
/// Pines grow no higher up a slope than this share of a middling summit, nor on a slope steeper than this rise per
/// unit across.
const TREE_LINE: f32 = 0.3;
const STEEPEST: f32 = 0.9;
/// How far a pine keeps from a trail or a path, and from a camp's edge.
const TRAIL_ROOM: f32 = 1.0;
const CAMP_ROOM: f32 = 1.5;
/// How far in front of the range's feet the woods reach toward the camera; nearer, they would stand between it and
/// the camps.
const WOODS_FRONT: f32 = 2.5;

/// A pine: where its foot is, how tall it is as a share of a middling one, and how it is turned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    pub at: Vec3,
    pub size: f32,
    pub turn: f32,
}

fn unit(x: i32, z: i32, which: u32) -> f32 {
    terrain::trait_of(SEED.wrapping_add(which.wrapping_mul(7919)), x.wrapping_mul(92_821) ^ z)
}

/// Whether a stand of pines grows at `p`: in patches, so the woods have clearings.
fn in_a_stand(p: Vec2) -> bool {
    let cell = (p / 9.0).floor();
    let (x, z) = (cell.x as i32, cell.y as i32);
    let middle = (cell + Vec2::new(unit(x, z, 1), unit(x, z, 2))) * 9.0;
    p.distance(middle) < 3.0 + 4.5 * unit(x, z, 3)
}

/// The pines round `range`: on the valley floor and the lower slopes, in stands, kept off the trails, the paths in
/// `paths` and the camps in `camps` (each a middle and how far it reaches).
pub fn trees(range: &Range, paths: &[Vec<Vec3>], camps: &[(Vec2, f32)]) -> Vec<Tree> {
    if range.peaks.is_empty() {
        return Vec::new();
    }
    let half = range.width() / 2.0 + RADIUS * 0.6;
    let (back, front) = (-RADIUS * 1.3, range.front() + WOODS_FRONT);
    let worn: Vec<Vec2> = range
        .peaks
        .iter()
        .flat_map(|p| p.trail.points().iter().step_by(4).map(|q| p.world(*q)))
        .chain(paths.iter().flatten().copied())
        .map(|q| Vec2::new(q.x, q.z))
        .collect();
    let mut out = Vec::new();
    let (columns, rows) = ((2.0 * half / TREE_STEP) as i32, ((front - back) / TREE_STEP) as i32);
    for i in 0..=columns {
        for j in 0..=rows {
            let nudge = Vec2::new(unit(i, j, 4) - 0.5, unit(i, j, 5) - 0.5) * TREE_STEP * 0.9;
            let p = Vec2::new(-half + i as f32 * TREE_STEP, back + j as f32 * TREE_STEP) + nudge;
            if !in_a_stand(p) {
                continue;
            }
            let ground = range.height_at(p);
            let slope = (range.height_at(p + Vec2::X * 0.3) - ground)
                .abs()
                .max((range.height_at(p + Vec2::Y * 0.3) - ground).abs())
                / 0.3;
            let clear = worn.iter().all(|w| w.distance_squared(p) > TRAIL_ROOM * TRAIL_ROOM)
                && camps.iter().all(|(c, reach)| c.distance(p) > reach + CAMP_ROOM);
            if ground <= HEIGHT * TREE_LINE && slope <= STEEPEST && clear {
                let size = 0.75 + 0.6 * unit(i, j, 6);
                out.push(Tree { at: Vec3::new(p.x, ground, p.y), size, turn: unit(i, j, 7) * std::f32::consts::TAU });
            }
        }
    }
    out
}

/// A cloud: where it starts, how big it is, how fast it drifts along +x, and which of a few shapes it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cloud {
    pub at: Vec3,
    pub size: f32,
    pub speed: f32,
    pub shape: u32,
}

/// How many clouds are in the sky, and how many shapes they come in.
const CLOUDS: i32 = 9;
pub const CLOUD_SHAPES: u32 = 3;

/// The clouds over a range `width` across: spread over the sky above and behind it, each drifting slowly.
pub fn clouds(width: f32) -> Vec<Cloud> {
    let span = drift_span(width);
    (0..CLOUDS)
        .map(|i| {
            let x = -span / 2.0 + span * (i as f32 + unit(i, 0, 8)) / CLOUDS as f32;
            let z = -RADIUS * 2.5 + RADIUS * 2.2 * unit(i, 0, 9);
            let y = HEIGHT * (1.9 + 0.8 * unit(i, 0, 10));
            Cloud {
                at: Vec3::new(x, y, z),
                size: 1.0 + 0.8 * unit(i, 0, 11),
                speed: 0.35 + 0.5 * unit(i, 0, 12),
                shape: (unit(i, 0, 13) * CLOUD_SHAPES as f32) as u32 % CLOUD_SHAPES,
            }
        })
        .collect()
}

/// How far across the clouds drift before they come round again.
pub fn drift_span(width: f32) -> f32 {
    width + RADIUS * 8.0
}

/// Where a cloud is `seconds` after it started: drifted along +x, coming round again at the far side.
pub fn drifted(cloud: &Cloud, seconds: f32, span: f32) -> Vec3 {
    let x = (cloud.at.x + span / 2.0 + cloud.speed * seconds).rem_euclid(span) - span / 2.0;
    Vec3::new(x, cloud.at.y, cloud.at.z)
}

/// The puffs one cloud of `shape` is made of: each a middle and a size, flattened when drawn.
pub fn puffs(shape: u32) -> Vec<(Vec3, f32)> {
    let count = 4 + shape as i32;
    (0..count)
        .map(|i| {
            let t = i as f32 / (count - 1) as f32 - 0.5;
            let lift = (1.0 - (2.0 * t).powi(2)) * 0.6 + unit(i, shape as i32, 14) * 0.3;
            let across = t * (3.2 + shape as f32 * 0.6);
            let deep = (unit(i, shape as i32, 15) - 0.5) * 1.2;
            (Vec3::new(across, lift, deep), 0.9 + 0.6 * (1.0 - (2.0 * t).abs()) + 0.2 * unit(i, shape as i32, 16))
        })
        .collect()
}

/// Which way the sun or moon is from what the camera looks at, fixed in the world: low over the range's left
/// shoulder, behind it, so from the first view it hangs in the sky over the peaks, and the light comes from where it
/// is (see [`light_from`]).
pub const ORB_FROM: Vec3 = Vec3::new(-0.78, 0.16, -0.6);
/// How high the light stands over the horizon, in radians, on the bearing of the sun or moon.
const LIGHT_RISE: f32 = 0.85;

/// Which way the light comes from: from the sun or moon's bearing, but higher in the sky than its disc is hung, so the
/// faces toward the camera still catch it. With no shadows, the eye reads the light by which side of each peak is
/// bright, and that side faces the disc.
pub fn light_from() -> Vec3 {
    let level = Vec3::new(ORB_FROM.x, 0.0, ORB_FROM.z).normalize();
    (level * LIGHT_RISE.cos() + Vec3::Y * LIGHT_RISE.sin()).normalize()
}
/// How far away it hangs and how big it is, as multiples of the camera's framing distance.
pub const ORB_AWAY: f32 = 2.2;
pub const ORB_SIZE: f32 = 0.085;

/// The stars: points on the dome of the sky, above the haze, a fixed scatter.
pub fn stars() -> Vec<Vec3> {
    (0..320)
        .filter_map(|i| {
            let bearing = unit(i, 0, 17) * std::f32::consts::TAU;
            let rise = 0.06 + unit(i, 0, 18).powf(1.8) * 1.4;
            (rise < std::f32::consts::FRAC_PI_2)
                .then(|| Vec3::new(rise.cos() * bearing.cos(), rise.sin(), rise.cos() * bearing.sin()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range() -> Range {
        Range::new(&["BDE", "OPS", "TRAIL"].map(String::from))
    }

    #[test]
    fn pines_grow_low_on_gentle_ground_and_keep_off_the_trails_and_camps() {
        let range = range();
        let camp = (Vec2::new(0.0, range.front() + 4.5), 3.0);
        let path = vec![Vec3::new(-20.0, 0.0, 14.0), Vec3::new(20.0, 0.0, 14.0)];
        let trees = trees(&range, std::slice::from_ref(&path), &[camp]);
        assert!(trees.len() > 150, "a range has woods: {}", trees.len());
        for t in &trees {
            let p = Vec2::new(t.at.x, t.at.z);
            assert!(t.at.y <= HEIGHT * TREE_LINE + 1e-4);
            assert!((t.at.y - range.height_at(p)).abs() < 1e-4, "on the ground");
            assert!(p.distance(camp.0) > camp.1 + CAMP_ROOM);
            assert!(path.iter().all(|q| Vec2::new(q.x, q.z).distance(p) > TRAIL_ROOM));
            for peak in &range.peaks {
                for q in peak.trail.points().iter().step_by(4) {
                    let q = peak.world(*q);
                    assert!(Vec2::new(q.x, q.z).distance(p) > TRAIL_ROOM, "{p} is on a trail");
                }
            }
        }
        assert_eq!(super::trees(&range, &[path], &[camp]), trees, "the same woods every time");
        assert!(super::trees(&Range::default(), &[], &[]).is_empty());
    }

    #[test]
    fn clouds_drift_along_and_come_round_again_and_stand_above_the_peaks() {
        let span = drift_span(60.0);
        for cloud in clouds(60.0) {
            assert!(cloud.at.y > HEIGHT * 1.3 * 1.3, "above the tallest summit");
            let later = drifted(&cloud, 10.0, span);
            let moved = later.x - drifted(&cloud, 0.0, span).x;
            assert!(moved > 0.0 || moved < -span / 2.0, "along +x, or round again");
            for t in [0.0, 100.0, 10_000.0] {
                assert!(drifted(&cloud, t, span).x.abs() <= span / 2.0 + 1e-3);
            }
        }
    }

    #[test]
    fn the_light_comes_from_where_the_sun_or_moon_is() {
        let level = |v: Vec3| Vec2::new(v.x, v.z).normalize();
        assert!(level(light_from()).dot(level(ORB_FROM)) > 0.999, "the same bearing");
        assert!(light_from().y > ORB_FROM.normalize().y, "higher, so the faces toward the camera are lit");
        assert!((light_from().length() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_stars_are_above_the_horizon_and_on_the_dome() {
        let stars = stars();
        assert!(stars.len() > 100);
        assert!(stars.iter().all(|s| s.y > 0.05 && (s.length() - 1.0).abs() < 1e-4));
    }
}
