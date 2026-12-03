//! Where a run stands on its project's trail: its phase as a share of the climb ([`super::terrain::Trail::at`]), so
//! the higher a hiker is, the further its run has got; and the milestones on every trail that mark where each phase
//! begins, so a hiker's height reads as a stage.

use trailhead_factory::RunPhase;

use crate::factory::project_of;

/// How far up the trail a run in `phase` stands, `0` the foot and `1` the summit. The summit is left for the merge
/// and the stretch below it for the gate.
pub fn distance(phase: RunPhase) -> f32 {
    match phase {
        RunPhase::Preparing { .. } => 0.06,
        RunPhase::Agent => 0.28,
        RunPhase::Checks => 0.5,
        RunPhase::Publishing => 0.66,
        RunPhase::Reviewing => 0.8,
    }
}

/// How far behind the one ahead of it a run in the same phase stands, so two never overlap.
const BEHIND: f32 = 0.035;

/// Where on the trail a hiker stands: its run's phase, or the gate, where a task whose run is over waits in review.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Station {
    Run(RunPhase),
    Gate,
}

impl Station {
    pub fn distance(self) -> f32 {
        match self {
            Station::Run(phase) => distance(phase),
            Station::Gate => GATE - GATE_AHEAD,
        }
    }
}

impl From<RunPhase> for Station {
    fn from(phase: RunPhase) -> Self {
        Station::Run(phase)
    }
}

/// How far below the gate a task waiting at it stands.
const GATE_AHEAD: f32 = 0.02;

/// A hiker on a trail: its task, the project whose peak it climbs, and how far along it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Hiker {
    pub key: String,
    pub project: String,
    pub distance: f32,
}

/// Each run as a hiker on its task's project's trail, at its phase's distance; runs on one trail in the same phase
/// stand one behind another in the order of their keys. A run whose key names no project has no trail to climb.
pub fn hikers<'a, S: Into<Station>>(runs: impl IntoIterator<Item = (&'a str, S)>) -> Vec<Hiker> {
    let distance = Station::distance;
    let mut runs: Vec<(&str, &str, Station)> =
        runs.into_iter().filter_map(|(key, at)| Some((project_of(key)?, key, at.into()))).collect();
    runs.sort_by(|a, b| a.0.cmp(b.0).then(distance(a.2).total_cmp(&distance(b.2))).then(a.1.cmp(b.1)));
    let mut out: Vec<Hiker> = Vec::with_capacity(runs.len());
    let mut behind = 0;
    for (i, (project, key, phase)) in runs.iter().enumerate() {
        let after = i.checked_sub(1).map(|j| runs[j]);
        let queued = after.is_some_and(|(p, _, before)| p == *project && distance(before) == distance(*phase));
        behind = if queued { behind + 1 } else { 0 };
        let distance = (distance(*phase) - BEHIND * behind as f32).max(0.0);
        out.push(Hiker { key: key.to_string(), project: project.to_string(), distance });
    }
    out
}

/// What a milestone on the trail is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Marker {
    /// A cairn of stones beside the trail.
    Cairn,
    /// The gate under the summit, where a task waits on a person.
    Gate,
    /// The flag on the summit, where a task is merged.
    Flag,
}

/// A milestone: where a stage of the climb begins, and what it is called when a person points at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Milestone {
    pub stage: &'static str,
    pub distance: f32,
    pub marker: Marker,
}

/// How far ahead of the spot its phase's hikers stand a cairn is set, so they wait at its foot rather than in it.
const CAIRN_AHEAD: f32 = 0.022;
/// Where the gate stands: between the last phase a run reaches and the summit.
pub const GATE: f32 = 0.9;

/// The milestones every trail has, foot to summit: a cairn where each phase of a run begins, the gate and the summit.
pub fn milestones() -> Vec<Milestone> {
    let cairn = |stage, phase| Milestone { stage, distance: distance(phase) + CAIRN_AHEAD, marker: Marker::Cairn };
    vec![
        cairn("Preparing the sandbox", RunPhase::Preparing { cold: false }),
        cairn("The agent at work", RunPhase::Agent),
        cairn("Checks", RunPhase::Checks),
        cairn("Publishing the pull request", RunPhase::Publishing),
        cairn("Review", RunPhase::Reviewing),
        Milestone { stage: "The gate: waiting on a person", distance: GATE, marker: Marker::Gate },
        Milestone { stage: "The summit: merged", distance: 1.0, marker: Marker::Flag },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peak::terrain::{FACE, Peak, SEED, Trail};

    const PHASES: [RunPhase; 6] = [
        RunPhase::Preparing { cold: true },
        RunPhase::Preparing { cold: false },
        RunPhase::Agent,
        RunPhase::Checks,
        RunPhase::Publishing,
        RunPhase::Reviewing,
    ];

    #[test]
    fn each_phase_stands_higher_than_the_one_before_and_below_the_summit() {
        let trail = Trail::new(&Peak::new(SEED), FACE);
        let heights: Vec<f32> = PHASES.iter().map(|p| trail.at(distance(*p)).y).collect();
        assert_eq!(heights[0], heights[1], "a cold start prepares where a warm one does");
        assert!(heights[1..].windows(2).all(|w| w[1] > w[0]), "{heights:?}");
        assert!(PHASES.iter().all(|p| (0.0..1.0).contains(&distance(*p))));
        assert!(heights[5] < trail.at(1.0).y);
    }

    #[test]
    fn runs_in_one_phase_stand_in_line_behind_each_other() {
        let hikers = hikers([("T-9", RunPhase::Agent), ("T-2", RunPhase::Checks), ("T-1", RunPhase::Agent)]);
        let at = |key: &str| hikers.iter().find(|h| h.key == key).unwrap().distance;
        assert_eq!(at("T-1"), distance(RunPhase::Agent));
        assert!(at("T-9") < at("T-1") && at("T-9") > distance(RunPhase::Preparing { cold: false }));
        assert_eq!(at("T-2"), distance(RunPhase::Checks));
        let keys: Vec<&str> = hikers.iter().map(|h| h.key.as_str()).collect();
        assert_eq!(keys, ["T-1", "T-9", "T-2"]);
    }

    #[test]
    fn each_project_climbs_its_own_trail_and_lines_up_only_behind_its_own() {
        let hikers = hikers([
            ("A-1", RunPhase::Agent),
            ("B-1", RunPhase::Agent),
            ("A-2", RunPhase::Agent),
            ("-3", RunPhase::Agent),
        ]);
        let at = |key: &str| hikers.iter().find(|h| h.key == key).unwrap();
        assert_eq!((at("A-1").project.as_str(), at("A-1").distance), ("A", distance(RunPhase::Agent)));
        assert_eq!((at("B-1").project.as_str(), at("B-1").distance), ("B", distance(RunPhase::Agent)));
        assert!(at("A-2").distance < at("A-1").distance);
        assert_eq!(hikers.len(), 3, "a key with no project has no trail");
    }

    #[test]
    fn a_cairn_stands_just_above_each_phases_hikers_and_the_gate_and_flag_above_them_all() {
        let marks = milestones();
        let d: Vec<f32> = marks.iter().map(|m| m.distance).collect();
        assert!(d.windows(2).all(|w| w[1] > w[0]), "foot to summit: {d:?}");
        for phase in PHASES {
            let cairn = marks.iter().find(|m| m.distance > distance(phase)).unwrap();
            assert!(cairn.distance - distance(phase) < BEHIND, "{phase:?}'s cairn is just above where it stands");
        }
        assert_eq!(marks.last().unwrap().marker, Marker::Flag);
        assert_eq!(marks.last().unwrap().distance, 1.0);
    }

    #[test]
    fn a_task_at_the_gate_stands_above_every_phase_and_below_the_gate() {
        let at = Station::Gate.distance();
        assert!(PHASES.iter().all(|p| distance(*p) < at - BEHIND), "clear of the last phase's line");
        assert!(at < GATE);
        let line = hikers([("A-1", Station::Gate), ("A-2", Station::Gate), ("A-3", Station::Run(RunPhase::Agent))]);
        assert_eq!(line.iter().filter(|h| h.distance >= at - BEHIND * 1.5).count(), 2, "both wait at the gate");
    }

    #[test]
    fn a_long_line_stops_at_the_foot() {
        let many: Vec<String> = (0..10).map(|i| format!("T-{i}")).collect();
        let hikers = hikers(many.iter().map(|k| (k.as_str(), RunPhase::Preparing { cold: false })));
        assert!(hikers.iter().all(|h| h.distance >= 0.0));
    }
}
