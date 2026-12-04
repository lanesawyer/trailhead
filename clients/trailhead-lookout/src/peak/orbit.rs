//! The camera's orbit round the range: where it is, how a drag and the wheel move it, how far it may stand back and
//! wander, and the slow turn while nobody touches it. Plain state, moved by the scene's observers and tested without a window.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

/// Radians of turn per UI pixel dragged.
const DRAG_TURN: f32 = 0.006;
/// How much nearer one line of the wheel brings the camera, as a share of its distance.
const ZOOM_STEP: f32 = 0.1;
/// How far back the wheel takes the camera, as a multiple of the distance it frames the range from. With [`ROAM`] it
/// keeps the camera inside the sky: the sun, moon and stars hang further out than the two together.
pub const FAR: f32 = 1.4;
/// How far what the camera looks at may be moved from the range's middle, as a multiple of the framing distance.
pub const ROAM: f32 = 0.6;
const _: () =
    assert!(FAR + ROAM < super::scenery::ORB_AWAY, "the sun and stars hang beyond the furthest the camera goes");
/// Ground moved per UI pixel of a panning drag, as a share of the camera's distance: about what keeps the ground
/// under the pointer.
const PAN_PER_PIXEL: f32 = 0.0011;
/// One turn round the peak while untouched takes this many seconds.
const TURN_SECONDS: f32 = 150.0;
/// After a drag or a zoom, the turn waits this long before it starts again.
const RESUME_AFTER: f32 = 4.0;

/// The camera's place on its orbit, looking at the peak.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    /// Round the peak, in radians: `0` looks from +z.
    pub yaw: f32,
    /// Above the ground, in radians.
    pub pitch: f32,
    /// From what it looks at, in world units.
    pub distance: f32,
    /// How far what it looks at has been moved over the ground (x and z) from the range's middle.
    pub pan: Vec2,
    /// The furthest back the wheel takes it, and the furthest [`pan`](Self::pan) goes, both from the framing.
    far: f32,
    roam: f32,
    /// When a person last moved it, in seconds of the app's clock; it stays still until [`RESUME_AFTER`] has passed.
    touched: Option<f32>,
    /// Whether a button is held down on the scene, which holds the turn.
    held: bool,
}

impl Orbit {
    pub const MIN_PITCH: f32 = 0.08;
    pub const MAX_PITCH: f32 = 1.25;
    pub const MIN_DISTANCE: f32 = 9.0;
    pub const MAX_DISTANCE: f32 = 160.0;

    /// Where it starts: three quarters on to the trail's face, a little above it.
    pub fn new(yaw: f32, pitch: f32, distance: f32) -> Self {
        let mut orbit = Orbit {
            yaw: yaw.rem_euclid(TAU),
            pitch: pitch.clamp(Self::MIN_PITCH, Self::MAX_PITCH),
            distance,
            pan: Vec2::ZERO,
            far: Self::MAX_DISTANCE,
            roam: 0.0,
            touched: None,
            held: false,
        };
        orbit.frame(distance);
        orbit
    }

    /// Stands back `distance` over the range's middle to take in what it looks at, as when the range shown changes.
    /// From then the wheel takes it no further back than [`FAR`] times that, and a pan no further than [`ROAM`].
    pub fn frame(&mut self, distance: f32) {
        self.distance = distance.clamp(Self::MIN_DISTANCE, Self::MAX_DISTANCE);
        self.far = (self.distance * FAR).min(Self::MAX_DISTANCE);
        self.roam = self.distance * ROAM;
        self.pan = Vec2::ZERO;
    }

    /// The furthest back the wheel takes it.
    pub fn far(&self) -> f32 {
        self.far
    }

    /// The furthest what it looks at moves from the range's middle.
    pub fn roam(&self) -> f32 {
        self.roam
    }

    /// A button pressed (or let go) on the scene: the turn holds while it is down.
    pub fn hold(&mut self, held: bool, now: f32) {
        self.held = held;
        self.touched = Some(now);
    }

    /// A drag of `delta` UI pixels: across turns round the peak, down tips the camera up over it.
    pub fn drag(&mut self, delta: Vec2, now: f32) {
        self.yaw = (self.yaw - delta.x * DRAG_TURN).rem_euclid(TAU);
        self.pitch = (self.pitch + delta.y * DRAG_TURN).clamp(Self::MIN_PITCH, Self::MAX_PITCH);
        self.touched = Some(now);
    }

    /// A panning drag of `delta` UI pixels: the ground goes with the pointer, so what the camera looks at moves the
    /// other way, across and into the view, more the further back the camera stands.
    pub fn pan_by(&mut self, delta: Vec2, now: f32) {
        let across = Vec2::new(self.yaw.cos(), -self.yaw.sin());
        let into = Vec2::new(-self.yaw.sin(), -self.yaw.cos());
        let moved = (into * delta.y - across * delta.x) * self.distance * PAN_PER_PIXEL;
        self.pan = (self.pan + moved).clamp_length_max(self.roam);
        self.touched = Some(now);
    }

    /// `lines` of the wheel: forward comes nearer.
    pub fn zoom(&mut self, lines: f32, now: f32) {
        let factor = (1.0 - ZOOM_STEP).powf(lines);
        self.distance = (self.distance * factor).clamp(Self::MIN_DISTANCE, self.far);
        self.touched = Some(now);
    }

    /// Whether it turns by itself at `now`: not while held, nor soon after a person moved it.
    pub fn turning(&self, now: f32) -> bool {
        !self.held && self.touched.is_none_or(|t| now - t >= RESUME_AFTER)
    }

    /// Turns it on by `seconds` if it is [`turning`](Self::turning); says whether it did.
    pub fn turn(&mut self, seconds: f32, now: f32) -> bool {
        if !self.turning(now) {
            return false;
        }
        self.yaw = (self.yaw + seconds * TAU / TURN_SECONDS).rem_euclid(TAU);
        true
    }

    /// The camera's transform, looking from its orbit at `middle` moved by its [`pan`](Self::pan).
    pub fn transform(&self, middle: Vec3) -> Transform {
        let (yaw, pitch) = (self.yaw, self.pitch.min(PI / 2.0));
        let target = middle + Vec3::new(self.pan.x, 0.0, self.pan.y);
        let eye = target + self.distance * Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos());
        Transform::from_translation(eye).looking_at(target, Vec3::Y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orbit() -> Orbit {
        Orbit::new(0.5, 0.4, 24.0)
    }

    #[test]
    fn a_drag_turns_it_and_tips_it_but_never_under_the_ground_or_over_the_top() {
        let mut o = orbit();
        o.drag(Vec2::new(100.0, 0.0), 0.0);
        let off = (o.yaw - (0.5 - 0.6)).rem_euclid(TAU);
        assert!(off.min(TAU - off) < 1e-4, "turned by 0.6 radians: {}", o.yaw);
        o.drag(Vec2::new(0.0, 10_000.0), 0.0);
        assert_eq!(o.pitch, Orbit::MAX_PITCH);
        o.drag(Vec2::new(0.0, -10_000.0), 0.0);
        assert_eq!(o.pitch, Orbit::MIN_PITCH);
        assert!((0.0..TAU).contains(&o.yaw));
    }

    #[test]
    fn the_wheel_zooms_within_bounds() {
        let mut o = orbit();
        o.zoom(1.0, 0.0);
        assert!(o.distance < 24.0);
        o.zoom(100.0, 0.0);
        assert_eq!(o.distance, Orbit::MIN_DISTANCE);
        o.zoom(-100.0, 0.0);
        assert_eq!(o.distance, 24.0 * FAR, "no further back than the framing allows");
        o.frame(Orbit::MAX_DISTANCE);
        o.zoom(-100.0, 0.0);
        assert_eq!(o.distance, Orbit::MAX_DISTANCE);
        assert_eq!(Orbit::new(0.0, 9.0, 1.0), Orbit::new(0.0, Orbit::MAX_PITCH, Orbit::MIN_DISTANCE));
    }

    #[test]
    fn a_pan_moves_the_ground_with_the_pointer_whichever_way_the_camera_faces() {
        for yaw in [0.0, 0.5, 2.0, 4.0] {
            let mut o = Orbit::new(yaw, 0.4, 24.0);
            let before = o.transform(Vec3::ZERO);
            o.pan_by(Vec2::new(40.0, 0.0), 0.0);
            let moved = o.transform(Vec3::ZERO).translation - before.translation;
            assert!(moved.dot(*before.right()) < -0.5, "dragged right, the camera goes left: {moved}");
            assert!(moved.y.abs() < 1e-4 && moved.dot(*before.forward()).abs() < 1e-3, "and only across: {moved}");
            o.pan_by(Vec2::new(-40.0, 40.0), 0.0);
            let moved = o.transform(Vec3::ZERO).translation - before.translation;
            let into = Vec3::new(before.forward().x, 0.0, before.forward().z).normalize();
            assert!(moved.dot(into) > 0.5, "dragged down, the camera goes on into the view: {moved}");
            assert_eq!(o.transform(Vec3::ZERO).rotation, before.rotation, "a pan turns nothing");
        }
    }

    #[test]
    fn a_pan_goes_no_further_than_the_framing_allows_and_a_new_framing_starts_over_the_middle() {
        let mut o = orbit();
        o.pan_by(Vec2::new(1e6, -1e6), 0.0);
        assert!((o.pan.length() - 24.0 * ROAM).abs() < 1e-3, "{}", o.pan);
        assert!(!o.turning(1.0), "a pan holds the turn as a drag does");
        o.frame(30.0);
        assert_eq!(o.pan, Vec2::ZERO);
    }

    #[test]
    fn panned_and_zoomed_as_far_as_they_go_the_camera_is_still_inside_the_sky() {
        let mut o = orbit();
        o.zoom(-100.0, 0.0);
        for yaw in [0.0, 1.0, 3.0, 5.0] {
            o.yaw = yaw;
            o.pan_by(Vec2::new(-1e6, 1e6), 0.0);
            let out = o.transform(Vec3::ZERO).translation.length();
            assert!(out <= 24.0 * (FAR + ROAM) + 1e-3, "{out}");
        }
    }

    #[test]
    fn it_turns_slowly_until_touched_and_again_after_a_pause() {
        let mut o = orbit();
        assert!(o.turn(1.0, 0.0));
        let turned = o.yaw - 0.5;
        assert!(turned > 0.0 && turned < 0.1, "a slow turn: {turned} radians a second");
        o.drag(Vec2::new(5.0, 0.0), 10.0);
        let yaw = o.yaw;
        assert!(!o.turn(1.0, 11.0));
        assert_eq!(o.yaw, yaw);
        assert!(o.turn(1.0, 10.0 + RESUME_AFTER));
    }

    #[test]
    fn a_held_button_holds_the_turn_however_long() {
        let mut o = orbit();
        o.hold(true, 0.0);
        assert!(!o.turning(1000.0));
        o.hold(false, 1000.0);
        assert!(!o.turning(1001.0));
        assert!(o.turning(1000.0 + RESUME_AFTER));
    }

    #[test]
    fn the_camera_looks_at_the_target_from_its_distance() {
        let o = orbit();
        let target = Vec3::new(0.0, 2.0, 0.0);
        let t = o.transform(target);
        assert!((t.translation.distance(target) - 24.0).abs() < 1e-3);
        assert!(t.translation.y > target.y, "above the target");
        assert!((t.forward().dot((target - t.translation).normalize()) - 1.0).abs() < 1e-4);
    }
}
