//! The range: one peak per project shown, side by side across the camera's view, as plain geometry with no window.
//!
//! Each project's peak is grown from a seed made from its key ([`seed_of`]), so a project keeps its peak from one run
//! to the next and whatever else is shown. Where it stands is its place in the row: hiding a project closes the gap,
//! and the rest move along without changing shape. Every trail climbs the face toward the camera, turned a little each
//! way by its seed, so the range reads as a row of faces with their trails on them.

use bevy::math::{Vec2, Vec3};

use super::terrain::{self, Peak, RADIUS, Trail};

/// How far apart neighbouring summits stand, in radii: their feet overlap, as a range's do.
const SPACING: f32 = 1.45;
/// How far every other peak stands back from the row, in radii, so the range isn't a straight line.
const STAGGER: f32 = 0.28;
/// How far a peak's trail may turn from facing the camera, either way, in radians.
const FACE_TURN: f32 = 0.3;
/// The share of a lone peak's height the camera looks at, so the summits sit above the middle.
const LOOK_HEIGHT: f32 = 0.32;
/// How far in front of the summits the camera looks, so the valley in front, where the camps are, is in view.
const LOOK_FORWARD: f32 = 0.6;
/// How far past its middle the resort reaches, for the framing to take it in.
const RESORT_REACH: f32 = 3.5;
/// The least the camera stands back, and how much of the range's width it stands back to take it all in.
const NEAREST_FRAME: f32 = 38.0;
const FRAME_PER_WIDTH: f32 = 0.8;

/// A seed for the project `key`: FNV-1a over its bytes, so it is the same on every machine and every run.
pub fn seed_of(key: &str) -> u32 {
    key.bytes().fold(0x811C_9DC5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// Where one project's peak stands, and which way its trail faces.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub key: String,
    pub seed: u32,
    /// Its summit's place on the ground.
    pub center: Vec2,
    /// The bearing its trail climbs, in radians from +x toward +z.
    pub face: f32,
}

/// The projects' peaks in a row along x, in the order given, centered on the origin, every other one stood back.
pub fn layout(keys: &[String]) -> Vec<Spot> {
    let middle = (keys.len() as f32 - 1.0) / 2.0;
    keys.iter()
        .enumerate()
        .map(|(i, key)| {
            let seed = seed_of(key);
            let back = if i % 2 == 1 { -STAGGER * RADIUS } else { 0.0 };
            let turn = (terrain::trait_of(seed, 4) * 2.0 - 1.0) * FACE_TURN;
            Spot {
                key: key.clone(),
                seed,
                center: Vec2::new((i as f32 - middle) * SPACING * RADIUS, back),
                face: terrain::FACE + turn,
            }
        })
        .collect()
}

/// One peak of the range, with its trail, in its own frame.
#[derive(Clone, Debug, PartialEq)]
pub struct RangePeak {
    pub spot: Spot,
    pub peak: Peak,
    pub trail: Trail,
}

impl RangePeak {
    pub fn new(spot: Spot) -> Self {
        let peak = Peak::new(spot.seed);
        let trail = Trail::new(&peak, spot.face);
        RangePeak { spot, peak, trail }
    }

    /// Where a point of the peak's own frame is in the world.
    pub fn world(&self, local: Vec3) -> Vec3 {
        local + Vec3::new(self.spot.center.x, 0.0, self.spot.center.y)
    }

    /// The point `share` of the way up its trail, in the world.
    pub fn trail_at(&self, share: f32) -> Vec3 {
        self.world(self.trail.at(share))
    }

    pub fn summit(&self) -> Vec3 {
        self.world(self.peak.summit())
    }
}

/// The whole range, and where the camera stands back to take it in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Range {
    pub peaks: Vec<RangePeak>,
}

/// What the camera looks at and how far back it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub look_at: Vec3,
    pub distance: f32,
}

impl Range {
    /// The range for `keys`, in order.
    pub fn new(keys: &[String]) -> Self {
        Range { peaks: layout(keys).into_iter().map(RangePeak::new).collect() }
    }

    pub fn peak(&self, key: &str) -> Option<&RangePeak> {
        self.peaks.iter().find(|p| p.spot.key == key)
    }

    /// The ground's height at `p`: the highest of the peaks over it, the valley floor where none is.
    pub fn height_at(&self, p: Vec2) -> f32 {
        self.peaks.iter().map(|k| k.peak.height_at(p - k.spot.center)).fold(0.0, f32::max)
    }

    /// Whether the ground stands between `from` and `to`.
    pub fn hides(&self, from: Vec3, to: Vec3) -> bool {
        const STEPS: usize = 96;
        (1..STEPS).any(|i| {
            let p = from.lerp(to, i as f32 / STEPS as f32);
            p.y < self.height_at(Vec2::new(p.x, p.z))
        })
    }

    /// How wide the range is across, foot to foot.
    pub fn width(&self) -> f32 {
        let xs = self.peaks.iter().map(|p| p.spot.center.x);
        let (low, high) = xs.fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
        if self.peaks.is_empty() { 0.0 } else { high - low + 2.0 * RADIUS }
    }

    /// The front of the range's feet, toward the camera.
    pub fn front(&self) -> f32 {
        self.peaks.iter().map(|p| p.spot.center.y).fold(0.0, f32::max) + RADIUS
    }

    /// Where the camera looks and how far back it stands to take in every peak.
    /// The resort at the left end is taken in too.
    pub fn frame(&self) -> Frame {
        let (mut low, mut high) = (-self.width() / 2.0, self.width() / 2.0);
        if !self.peaks.is_empty() {
            high = self.peaks.iter().map(|p| p.spot.center.x).fold(f32::MIN, f32::max) + RADIUS;
            low = low.min(super::resort::resort_at(self).x - RESORT_REACH);
        }
        Frame {
            look_at: Vec3::new((low + high) / 2.0, terrain::HEIGHT * LOOK_HEIGHT, RADIUS * LOOK_FORWARD),
            distance: ((high - low) * FRAME_PER_WIDTH).max(NEAREST_FRAME),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn a_projects_seed_is_its_own_and_the_same_every_time() {
        assert_eq!(seed_of("TRAIL"), seed_of("TRAIL"));
        assert_ne!(seed_of("TRAIL"), seed_of("OPS"));
        // Pinned, so a change to the hash (which would regrow every peak) is a choice, not an accident.
        assert_eq!(seed_of("TRAIL"), 0x2193_9EE3);
    }

    #[test]
    fn a_projects_peak_keeps_its_shape_whatever_else_is_shown() {
        let alone = Range::new(&keys(&["TRAIL"]));
        let many = Range::new(&keys(&["BDE", "OPS", "TRAIL", "TUG"]));
        let a = alone.peak("TRAIL").unwrap();
        let b = many.peak("TRAIL").unwrap();
        assert_eq!(a.peak, b.peak);
        assert_eq!(a.trail, b.trail);
        assert_ne!(many.peak("OPS").unwrap().peak, b.peak, "each project its own peak");
    }

    #[test]
    fn the_peaks_stand_in_a_row_centered_on_the_origin_and_hiding_one_closes_the_gap() {
        let four = layout(&keys(&["A", "B", "C", "D"]));
        let xs: Vec<f32> = four.iter().map(|s| s.center.x).collect();
        assert!(xs.windows(2).all(|w| (w[1] - w[0] - SPACING * RADIUS).abs() < 1e-4), "{xs:?}");
        assert!((xs.iter().sum::<f32>()).abs() < 1e-3, "centered: {xs:?}");
        assert!(four[1].center.y < four[0].center.y, "every other one stands back");
        let three = layout(&keys(&["A", "C", "D"]));
        assert_eq!(three[1].key, "C");
        assert!((three[1].center.x - three[0].center.x - SPACING * RADIUS).abs() < 1e-4);
    }

    #[test]
    fn every_trail_faces_the_camera_give_or_take_a_little() {
        for spot in layout(&keys(&["A", "B", "C", "D", "E", "F", "G"])) {
            assert!((spot.face - terrain::FACE).abs() <= FACE_TURN, "{spot:?}");
        }
    }

    #[test]
    fn no_trail_runs_under_a_neighbours_flank() {
        let range = Range::new(&keys(&["AB", "APPS", "BDE", "HYF", "TRAIL", "TUG"]));
        for p in &range.peaks {
            for point in p.trail.points() {
                let world = p.world(*point);
                let ground = range.height_at(Vec2::new(world.x, world.z));
                assert!(ground - world.y < 1e-3, "{}'s trail at {world} is under {ground}", p.spot.key);
            }
        }
    }

    #[test]
    fn the_camera_stands_back_further_for_a_wider_range() {
        let one = Range::new(&keys(&["A"])).frame();
        let five = Range::new(&keys(&["A", "B", "C", "D", "E"])).frame();
        assert_eq!(one.distance, NEAREST_FRAME);
        assert!(five.distance > one.distance * 1.5);
        assert_eq!(Range::default().width(), 0.0);
    }

    #[test]
    fn a_peak_in_front_hides_what_is_behind_it() {
        let range = Range::new(&keys(&["A", "B", "C"]));
        let b = range.peak("B").unwrap();
        let behind = b.world(Vec3::new(0.0, 0.5, -RADIUS * 0.7));
        let eye = Vec3::new(b.spot.center.x, 3.0, 60.0);
        assert!(range.hides(eye, behind));
        assert!(!range.hides(eye, b.trail_at(0.5) + Vec3::Y * 0.3));
    }
}
