//! The basecamps on the valley floor in front of the range, as plain geometry with no window: one camp for each
//! compute target the factory's sandboxes run on, a tent in it for each sandbox, and a path from the camp to the
//! foot of each trail its sandboxes work, where the climb begins.
//!
//! A target is shared: one pool of sandboxes on, say, Sprites serves every repo the factory works there, and through
//! them several projects. So a camp stands under the projects it serves, as near the middle of their trails' feet
//! as the other camps leave room for, and sends a path to each. A project a camp serves is one whose repo (its
//! `factory` metadata) one of the camp's sandboxes was made for, or whose task one of them holds.

use std::collections::{BTreeMap, BTreeSet};

use bevy::math::{Vec2, Vec3};
use trailhead_factory::{RunPhase, RunStatus, SandboxState, SandboxStatus};

use super::range::Range;
use super::terrain::RADIUS;
use crate::factory::project_of;

/// What a camp is called when its sandboxes name no target: the factory's default compute.
pub const DEFAULT_TARGET: &str = "sandboxes";
/// How far in front of the range's feet the camps stand.
const OUT_FRONT: f32 = 4.5;
/// How far apart neighbouring tents stand, and how many stand in a row before the next row starts behind it.
const TENT_SPACING: f32 = 1.5;
const TENTS_A_ROW: usize = 4;
/// The least room between two camps, in world units.
const CAMPS_APART: f32 = 3.0;
/// How much room a campfire takes round it.
const FIRE_ROOM: f32 = 0.5;
/// How many points a path from a camp to a trail's foot is drawn with.
const PATH_STEPS: usize = 60;

/// How a tent looks, from its sandbox's state and its run's phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TentLook {
    /// Idle: dark, nobody in it.
    Dark,
    /// Busy with a run: lit from inside.
    Lit,
    /// Busy, its run still preparing the sandbox: frosted, waking up.
    Frosted,
    /// Paused for a parked task, waiting on an answer.
    Waiting,
    /// Broken, waiting to be replaced: fallen in.
    Broken,
}

impl TentLook {
    pub fn of(state: SandboxState, phase: Option<RunPhase>) -> Self {
        match state {
            SandboxState::Idle => TentLook::Dark,
            SandboxState::Busy if matches!(phase, Some(RunPhase::Preparing { .. })) => TentLook::Frosted,
            SandboxState::Busy => TentLook::Lit,
            SandboxState::Paused => TentLook::Waiting,
            SandboxState::Broken => TentLook::Broken,
        }
    }
}

/// A sandbox as a tent.
#[derive(Clone, Debug, PartialEq)]
pub struct Tent {
    /// `repo/name`, the same for the sandbox's life.
    pub key: String,
    pub name: String,
    pub state: SandboxState,
    pub look: TentLook,
    /// The task it is held for.
    pub task: Option<String>,
    /// Where it stands, from the middle of its camp.
    pub at: Vec2,
}

/// A compute target's camp.
#[derive(Clone, Debug, PartialEq)]
pub struct Camp {
    pub target: String,
    /// Its middle, on the valley floor.
    pub at: Vec2,
    pub tents: Vec<Tent>,
    /// The projects shown whose trails it sends a path to, in the range's order.
    pub serves: Vec<String>,
}

impl Camp {
    /// How far its tents and its fire reach from its middle.
    pub fn reach(&self) -> f32 {
        let tents = self.tents.iter().map(|t| t.at.length()).fold(0.0, f32::max) + TENT_SPACING / 2.0;
        tents.max(self.fire().length() + FIRE_ROOM)
    }

    /// Where its campfire burns, from its middle: in front of its first row of tents, toward the camera.
    pub fn fire(&self) -> Vec2 {
        let front = self.tents.iter().map(|t| t.at.y).fold(0.0, f32::max);
        Vec2::new(0.0, front + TENT_SPACING * 0.9)
    }

    /// What its label says: the target and how many of its sandboxes are at work.
    pub fn words(&self) -> String {
        let busy = self.tents.iter().filter(|t| t.state == SandboxState::Busy).count();
        format!("{} · {busy} of {} at work", self.target, self.tents.len())
    }
}

/// Everything the camps are made from, as the mirrors hold it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input<'a> {
    /// Each sandbox with the repo whose factory made it.
    pub sandboxes: &'a [(&'a str, &'a SandboxStatus)],
    pub runs: &'a [&'a RunStatus],
    /// Each project with the repo it is built in, where it names one.
    pub repos: &'a [(&'a str, &'a str)],
}

/// Where each tent of a camp of `count` stands from its middle: rows of [`TENTS_A_ROW`], each row centered, the next
/// row behind it, toward the range.
fn pitch(index: usize, count: usize) -> Vec2 {
    let row = index / TENTS_A_ROW;
    let in_row = (count - row * TENTS_A_ROW).min(TENTS_A_ROW);
    let column = index % TENTS_A_ROW;
    let x = (column as f32 - (in_row as f32 - 1.0) / 2.0) * TENT_SPACING;
    let rows = count.div_ceil(TENTS_A_ROW);
    let z = ((rows as f32 - 1.0) / 2.0 - row as f32) * TENT_SPACING;
    Vec2::new(x, z)
}

/// The camps for the sandboxes in `input`, by target, each under the trails it serves on `range`.
pub fn camps(range: &Range, input: Input) -> Vec<Camp> {
    let phase_of = |name: &str| input.runs.iter().find(|r| r.sandbox.as_deref() == Some(name)).map(|r| r.phase);
    let mut by_target: BTreeMap<String, Vec<(&str, &SandboxStatus)>> = BTreeMap::new();
    for (repo, sandbox) in input.sandboxes {
        let target = sandbox.target.clone().unwrap_or_else(|| DEFAULT_TARGET.to_string());
        by_target.entry(target).or_default().push((repo, sandbox));
    }
    let shown: Vec<&str> = range.peaks.iter().map(|p| p.spot.key.as_str()).collect();
    let mut camps: Vec<Camp> = by_target
        .into_iter()
        .map(|(target, mut sandboxes)| {
            sandboxes.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
            let repos: BTreeSet<&str> = sandboxes.iter().map(|s| s.0).collect();
            let held: BTreeSet<&str> =
                sandboxes.iter().filter_map(|s| s.1.task.as_ref().and_then(|t| project_of(&t.0))).collect();
            let serves: Vec<String> = shown
                .iter()
                .filter(|p| held.contains(*p) || input.repos.iter().any(|(k, r)| k == *p && repos.contains(r)))
                .map(|p| p.to_string())
                .collect();
            let count = sandboxes.len();
            let tents = sandboxes
                .into_iter()
                .enumerate()
                .map(|(i, (repo, s))| Tent {
                    key: format!("{repo}/{}", s.name),
                    name: s.name.clone(),
                    state: s.state,
                    look: TentLook::of(s.state, phase_of(&s.name)),
                    task: s.task.as_ref().map(|t| t.0.clone()),
                    at: pitch(i, count),
                })
                .collect();
            Camp { target, at: Vec2::ZERO, tents, serves }
        })
        .collect();
    place(range, &mut camps);
    camps
}

/// Stands each camp in front of the range, under the middle of the feet of the trails it serves (the middle of the
/// range when it serves none shown), then pushes neighbours apart along the row until none overlaps another.
fn place(range: &Range, camps: &mut [Camp]) {
    let z = range.front() + OUT_FRONT;
    for camp in camps.iter_mut() {
        let feet: Vec<f32> = camp.serves.iter().filter_map(|p| range.peak(p)).map(|p| p.trail_at(0.0).x).collect();
        let x = if feet.is_empty() { 0.0 } else { feet.iter().sum::<f32>() / feet.len() as f32 };
        camp.at = Vec2::new(x, z);
    }
    camps.sort_by(|a, b| a.at.x.total_cmp(&b.at.x).then(a.target.cmp(&b.target)));
    // Each pass parts every pair that overlaps by half the overlap each way, which keeps them centered where they
    // were; a few passes settle any number of camps a factory has.
    for _ in 0..64 {
        let mut moved = false;
        for i in 1..camps.len() {
            let room = camps[i - 1].reach() + camps[i].reach() + CAMPS_APART;
            let short = room - (camps[i].at.x - camps[i - 1].at.x);
            if short > 1e-4 {
                camps[i - 1].at.x -= short / 2.0;
                camps[i].at.x += short / 2.0;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// How high another peak's flank may rise under a path before it is moved out onto the valley floor.
const OFF_THE_FLANK: f32 = 0.05;
/// How far a path wanders either way of its line, as a share of its length, and at most.
const WANDER: (f32, f32) = (0.06, 1.4);

/// The path from a camp to the foot of `project`'s trail: from the camp's edge on that side, out across the valley
/// floor in front of the feet and in to where the trail starts from the front, wandering gently either way, and
/// moved out onto the floor wherever it would climb another peak's flank.
pub fn path(range: &Range, camp: &Camp, project: &str) -> Option<Vec<Vec3>> {
    let peak = range.peak(project)?;
    let foot = peak.trail_at(0.0);
    let end = Vec2::new(foot.x, foot.z);
    let toward = (end - camp.at).normalize_or(Vec2::NEG_Y);
    let start = camp.at + toward * (camp.reach() + 0.3);
    let length = (end - start).length();
    // Leaves the camp toward the trail, and comes in to the foot from the valley in front of it.
    let leave = start + toward * length * 0.35;
    let arrive = end + Vec2::Y * (length * 0.3).min(RADIUS * 0.5);
    let side = Vec2::new(-toward.y, toward.x);
    let wander = (length * WANDER.0).min(WANDER.1);
    let phase = (super::range::seed_of(project) % 628) as f32 / 100.0;
    let mut plan: Vec<Vec2> = (0..=PATH_STEPS)
        .map(|i| {
            let t = i as f32 / PATH_STEPS as f32;
            let u = 1.0 - t;
            let p = start * u * u * u + leave * 3.0 * u * u * t + arrive * 3.0 * u * t * t + end * t * t * t;
            p + side * wander * (t * std::f32::consts::TAU * 1.5 + phase).sin() * (4.0 * t * u)
        })
        .collect();
    let others = |p: Vec2| {
        range
            .peaks
            .iter()
            .filter(|k| k.spot.key != project)
            .map(|k| k.peak.height_at(p - k.spot.center))
            .fold(0.0, f32::max)
    };
    // Off any other peak's flank, out toward the camera; then smoothed, the ends kept, so no step kinks; and off
    // once more, since smoothing can draw a point back in.
    let off = |plan: &mut [Vec2]| {
        let last = plan.len() - 1;
        for p in &mut plan[1..last] {
            for _ in 0..80 {
                if others(*p) <= OFF_THE_FLANK {
                    break;
                }
                p.y += 0.25;
            }
        }
    };
    for _ in 0..3 {
        off(&mut plan);
        let was = plan.clone();
        for i in 1..plan.len() - 1 {
            plan[i] = (was[i - 1] + was[i] * 2.0 + was[i + 1]) / 4.0;
        }
    }
    off(&mut plan);
    Some(plan.into_iter().map(|p| Vec3::new(p.x, range.height_at(p), p.y)).collect())
}

/// How far from the middle of the range the camps can reach, for the scenery to keep clear of.
pub fn clearing(camps: &[Camp]) -> Vec<(Vec2, f32)> {
    camps.iter().map(|c| (c.at, c.reach() + RADIUS * 0.08)).collect()
}

#[cfg(test)]
mod tests {
    use trailhead_factory::TaskKey;

    use super::*;

    fn sandbox(name: &str, target: Option<&str>, state: SandboxState, task: Option<&str>) -> SandboxStatus {
        SandboxStatus {
            name: name.into(),
            target: target.map(Into::into),
            state,
            task: task.map(|t| TaskKey(t.into())),
            role: None,
            warm: true,
            own: false,
        }
    }

    fn run(task: &str, sandbox: &str, phase: RunPhase) -> RunStatus {
        RunStatus {
            task: TaskKey(task.into()),
            phase,
            sandbox: Some(sandbox.into()),
            steps: 0,
            tool_calls: 0,
            spend: trailhead_factory::Usd::ZERO,
            last_tool: None,
            started: 0,
            phase_started: 0,
        }
    }

    fn range() -> Range {
        Range::new(&["BDE", "OPS", "TRAIL"].map(String::from))
    }

    #[test]
    fn a_tent_looks_as_its_sandbox_is() {
        assert_eq!(TentLook::of(SandboxState::Idle, None), TentLook::Dark);
        assert_eq!(TentLook::of(SandboxState::Busy, Some(RunPhase::Preparing { cold: true })), TentLook::Frosted);
        assert_eq!(TentLook::of(SandboxState::Busy, Some(RunPhase::Agent)), TentLook::Lit);
        assert_eq!(TentLook::of(SandboxState::Busy, None), TentLook::Lit);
        assert_eq!(TentLook::of(SandboxState::Paused, None), TentLook::Waiting);
        assert_eq!(TentLook::of(SandboxState::Broken, None), TentLook::Broken);
    }

    #[test]
    fn a_camp_per_target_serving_the_projects_its_sandboxes_were_made_for_or_hold() {
        let s = [
            sandbox("t-1", Some("sprites"), SandboxState::Busy, Some("TRAIL-1")),
            sandbox("t-2", Some("sprites"), SandboxState::Idle, None),
            sandbox("o-1", Some("sprites"), SandboxState::Paused, Some("OPS-1")),
            sandbox("b-1", Some("docker"), SandboxState::Busy, Some("BDE-3")),
            sandbox("x-1", None, SandboxState::Idle, None),
        ];
        let sandboxes =
            [("o/trailhead", &s[0]), ("o/trailhead", &s[1]), ("o/ops", &s[2]), ("o/bde", &s[3]), ("o/x", &s[4])];
        let r = run("TRAIL-1", "t-1", RunPhase::Preparing { cold: false });
        let runs = [&r];
        let repos = [("TRAIL", "o/trailhead"), ("BDE", "o/bde")];
        let camps = camps(&range(), Input { sandboxes: &sandboxes, runs: &runs, repos: &repos });
        let by = |t: &str| camps.iter().find(|c| c.target == t).unwrap();
        assert_eq!(camps.len(), 3);
        assert_eq!(by("sprites").serves, ["OPS", "TRAIL"]);
        assert_eq!(by("docker").serves, ["BDE"]);
        assert!(by(DEFAULT_TARGET).serves.is_empty(), "a repo no project shown names serves none");
        let looks: Vec<TentLook> = by("sprites").tents.iter().map(|t| t.look).collect();
        assert_eq!(looks, [TentLook::Waiting, TentLook::Frosted, TentLook::Dark], "by repo, then name");
        assert_eq!(by("sprites").words(), "sprites · 1 of 3 at work");
    }

    #[test]
    fn camps_stand_in_front_of_the_range_under_their_trails_and_never_overlap() {
        let range = range();
        let many: Vec<SandboxStatus> = (0..9)
            .map(|i| sandbox(&format!("s-{i}"), Some(["a", "b", "c"][i % 3]), SandboxState::Idle, None))
            .collect();
        let sandboxes: Vec<(&str, &SandboxStatus)> = many.iter().map(|s| ("o/trailhead", s)).collect();
        let camps = camps(&range, Input { sandboxes: &sandboxes, runs: &[], repos: &[("TRAIL", "o/trailhead")] });
        let trail = range.peak("TRAIL").unwrap().trail_at(0.0);
        for c in &camps {
            let back = c.tents.iter().map(|t| t.at.y).fold(f32::MAX, f32::min) - TENT_SPACING / 2.0;
            assert!(c.at.y + back > range.front(), "{} stands clear in front of the feet", c.target);
            assert!(c.fire().y > c.tents.iter().map(|t| t.at.y).fold(f32::MIN, f32::max), "its fire is out front");
        }
        for w in camps.windows(2) {
            assert!(w[1].at.x - w[0].at.x >= w[0].reach() + w[1].reach() + CAMPS_APART - 1e-3, "{w:?}");
        }
        let middle = camps.iter().map(|c| c.at.x).sum::<f32>() / camps.len() as f32;
        assert!((middle - trail.x).abs() < 1e-3, "together they stand under TRAIL's trail");
    }

    #[test]
    fn tents_stand_in_rows_without_touching() {
        for count in 1..12 {
            let at: Vec<Vec2> = (0..count).map(|i| pitch(i, count)).collect();
            for (i, a) in at.iter().enumerate() {
                for b in &at[i + 1..] {
                    assert!(a.distance(*b) >= TENT_SPACING - 1e-4, "{count}: {a} and {b}");
                }
            }
            let middle = at.iter().copied().sum::<Vec2>() / count as f32;
            assert!(middle.x.abs() < 1e-3, "{count} centered across: {middle}");
        }
    }

    #[test]
    fn a_path_runs_from_the_camps_edge_to_the_foot_of_the_trail_on_the_ground() {
        let range = range();
        let s = sandbox("t-1", Some("sprites"), SandboxState::Idle, Some("TRAIL-1"));
        let camps = camps(&range, Input { sandboxes: &[("o/trailhead", &s)], runs: &[], repos: &[] });
        let points = path(&range, &camps[0], "TRAIL").unwrap();
        let foot = range.peak("TRAIL").unwrap().trail_at(0.0);
        assert!(points.last().unwrap().distance(foot) < 1e-3);
        let start = points[0];
        assert!((Vec2::new(start.x, start.z).distance(camps[0].at) - camps[0].reach() - 0.3).abs() < 1e-3);
        for p in &points {
            assert!((p.y - range.height_at(Vec2::new(p.x, p.z))).abs() < 1e-4);
        }
        assert_eq!(path(&range, &camps[0], "NONE"), None);
    }

    #[test]
    fn a_path_to_a_far_trail_keeps_off_the_other_peaks_flanks_and_wanders() {
        let range = Range::new(&["AB", "BDE", "HYF", "OPS", "TRAIL"].map(String::from));
        let s = sandbox("t-1", Some("sprites"), SandboxState::Idle, Some("AB-1"));
        let mut camps = camps(&range, Input { sandboxes: &[("o/x", &s)], runs: &[], repos: &[] });
        // Stood under the far end of the range, so its path crosses the valley under every other peak.
        camps[0].at.x = range.peak("TRAIL").unwrap().spot.center.x;
        let points = path(&range, &camps[0], "AB").unwrap();
        for p in &points {
            let others = range
                .peaks
                .iter()
                .filter(|k| k.spot.key != "AB")
                .map(|k| k.peak.height_at(Vec2::new(p.x, p.z) - k.spot.center))
                .fold(0.0, f32::max);
            assert!(others <= OFF_THE_FLANK + 1e-4, "{p} climbs another peak's flank: {others}");
        }
        let (a, b) = (points[0], *points.last().unwrap());
        let line = (b - a).normalize();
        let off = points.iter().map(|p| (*p - a).reject_from_normalized(line).length()).fold(0.0, f32::max);
        assert!(off > 0.5, "it isn't one straight sweep: {off}");
    }
}
