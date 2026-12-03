//! The words over the range: each peak's project over its summit, each hiker's task and spend beside it (more of its
//! run while the pointer is on it, and that it waits on an answer when parked), and the stage a milestone marks while
//! the pointer is on it. Kit text in chips, in a layer over the map's panel, placed each
//! frame from the camera; a chip that would land on one already placed moves up clear of it, so labels never pile on
//! each other.

use bevy::prelude::*;
use trailhead_factory::RunStatus;
use trailhead_ui::set_text;

use super::basecamp::Camps;
use super::climb::PointedAt;
use super::hikers::{ClimbTo, HikerHover, HikerOf, Waits};
use super::mesh::{FLAG_TOP, HIKER_HEIGHT};
use super::orbit::Orbit;
use super::projects::Shown;
use super::{Framing, PeakCamera, PeakPart};
use crate::factory::Run;
use crate::map::MapPanel;
use crate::widgets::{Keyed, Size, Surface, TextTone, Token, size, space, status_tone, text_toned, token};
use trailhead_model::Status;

/// The layer over the scene the labels are placed in.
#[derive(Component)]
pub(super) struct LabelLayer;

/// Where a label points, how it sits by that point, and which labels it gives way to: lower ranks are placed first.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(super) struct LabelAt {
    at: Vec3,
    anchor: Anchor,
    rank: u8,
}

/// How a label sits by its point.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Anchor {
    /// Centered over it.
    Above,
    /// To its right, a little above.
    Beside,
}

/// What a label says, and in which tone.
#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct LabelWords(String, Token);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct LabelModel {
    words: String,
    size: Size,
    tone: Token,
    at: LabelAt,
}

/// How far above a summit's flag its project's name sits.
const OVER_FLAG: f32 = 0.5;
/// How far above a milestone the stage it marks is named.
const OVER_MILESTONE: f32 = 1.0;
/// How high over the lodge the resort is named.
const OVER_RESORT: f32 = 3.0;
/// How high over the middle of a camp its target is named.
const OVER_CAMP: f32 = 2.4;

/// What a hiker's label says: its task and spend; one waiting, on what, a person in the tone of what they owe it;
/// and under the pointer, its phase, steps and last tool too.
pub fn hiker_words(key: &str, run: Option<&RunStatus>, waits: Waits, pointed: bool) -> (String, Token) {
    match waits {
        Waits::No => {}
        Waits::Answer => return (format!("{key} · waiting on an answer"), token::STATUS_WARN),
        Waits::Person => return (format!("{key} · waiting on your review"), status_tone(Status::InReview)),
        Waits::Review => return (format!("{key} · in review"), token::TEXT_DIM),
        Waits::Merge => return (format!("{key} · approved, merging"), token::TEXT_DIM),
        Waits::Queued(0) => return (format!("{key} · next up"), token::TEXT_DIM),
        Waits::Queued(ahead) => return (format!("{key} · {} in line", ahead + 1), token::TEXT_DIM),
    }
    let Some(run) = run else { return (key.to_string(), token::TEXT) };
    let spend = format!("${:.2}", run.spend.as_dollars());
    if !pointed {
        return (format!("{key} · {spend}"), token::TEXT);
    }
    let steps = format!("{} step{}", run.steps, if run.steps == 1 { "" } else { "s" });
    let mut words = format!("{key} · {} · {steps} · {spend}", run.phase.label());
    if let Some(tool) = &run.last_tool {
        words += &format!(" · {tool}");
    }
    (words, token::TEXT)
}

/// The hikers' labels read from.
type Hikers<'w, 's> = Query<'w, 's, (&'static HikerOf, &'static Transform, &'static ClimbTo)>;

/// The labels wanted now: the stage under the pointer first, then the peaks' names, then the hikers.
fn wanted(
    shown: &Shown,
    (pointed, hiker): (&PointedAt, &HikerHover),
    camps: &Camps,
    hikers: &Hikers,
    runs: &Query<&Run>,
) -> Vec<(String, LabelModel)> {
    let mut out = Vec::new();
    if let Some((words, at)) = &pointed.0 {
        let at = LabelAt { at: *at + Vec3::Y * OVER_MILESTONE, anchor: Anchor::Above, rank: 0 };
        out.push(("pointed".into(), LabelModel { words: words.clone(), size: size::SMALL, tone: token::TEXT, at }));
    }
    for camp in &camps.0 {
        let at = LabelAt { at: Vec3::new(camp.at.x, OVER_CAMP, camp.at.y), anchor: Anchor::Above, rank: 1 };
        let model = LabelModel { words: camp.words(), size: size::SMALL, tone: token::TEXT_DIM, at };
        out.push((format!("camp/{}", camp.target), model));
    }
    if !shown.range.peaks.is_empty() {
        let at = super::resort::resort_at(&shown.range);
        let at = LabelAt { at: Vec3::new(at.x, OVER_RESORT, at.y), anchor: Anchor::Above, rank: 1 };
        let model =
            LabelModel { words: "the resort · lately merged".into(), size: size::SMALL, tone: token::TEXT_DIM, at };
        out.push(("resort".into(), model));
    }
    for peak in &shown.range.peaks {
        let key = &peak.spot.key;
        let words = shown.name(key).map_or_else(|| key.clone(), String::from);
        let at = LabelAt { at: peak.summit() + Vec3::Y * (FLAG_TOP + OVER_FLAG), anchor: Anchor::Above, rank: 1 };
        out.push((format!("peak/{key}"), LabelModel { words, size: size::BODY, tone: token::TEXT, at }));
    }
    let mut on_trail: Vec<(&HikerOf, &Transform, &ClimbTo)> = hikers.iter().collect();
    on_trail.sort_by(|a, b| a.0.0.cmp(&b.0.0));
    for (HikerOf(key), at, to) in on_trail {
        let run = runs.iter().find(|r| r.status.task.0 == *key).map(|r| &r.status);
        let pointed = hiker.0.as_ref() == Some(key);
        // Only the next in a queue is named until the pointer is on one, so a line doesn't stack a tower of labels.
        if matches!(to.waits, Waits::Queued(ahead) if ahead > 0) && !pointed {
            continue;
        }
        let (words, tone) = hiker_words(key, run, to.waits, pointed);
        let rank = if pointed { 0 } else { 2 };
        let at = LabelAt { at: at.translation + Vec3::Y * HIKER_HEIGHT, anchor: Anchor::Beside, rank };
        out.push((format!("hiker/{key}"), LabelModel { words, size: size::SMALL, tone, at }));
    }
    out
}

/// Keeps a label for each peak, hiker and the milestone under the pointer, in a layer over the map's panel;
/// [`place_labels`] puts them where they point.
#[expect(clippy::too_many_arguments)]
pub(super) fn sync_labels(
    mut commands: Commands,
    panel: Query<Entity, With<MapPanel>>,
    layer: Query<Entity, With<LabelLayer>>,
    shown: Res<Shown>,
    hover: (Res<PointedAt>, Res<HikerHover>, Res<Camps>),
    hikers: Hikers,
    runs: Query<&Run>,
    mut drawn: Local<(Option<Entity>, Keyed<LabelModel>)>,
) {
    let Ok(panel) = panel.single() else { return };
    let Ok(layer) = layer.single() else {
        let fill =
            Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() };
        commands.spawn((LabelLayer, PeakPart, fill, Pickable::IGNORE, ChildOf(panel)));
        return;
    };
    if drawn.0 != Some(layer) {
        drawn.1.forget();
        drawn.0 = Some(layer);
    }
    let labels = wanted(&shown, (&hover.0, &hover.1), &hover.2, &hikers, &runs);
    drawn.1.sync(
        &mut commands,
        &[(layer, labels)],
        |c, _, model| {
            let words = text_toned(model.words.clone(), model.size, model.tone.clone());
            let label = c.spawn_scene(words).insert(Pickable::IGNORE).id();
            let node = Node {
                position_type: PositionType::Absolute,
                padding: UiRect::axes(px(space::CONTROL_INSET), px(space::LABEL_INSET)),
                ..default()
            };
            let chip = (node, Surface::Floating, Pickable::IGNORE, Visibility::Hidden);
            let chip = c.spawn((chip, model.at, LabelWords(model.words.clone(), model.tone.clone()))).id();
            c.entity(label).insert(ChildOf(chip));
            chip
        },
        |c, e, model| {
            c.entity(e).insert((model.at, LabelWords(model.words.clone(), model.tone.clone())));
        },
    );
}

/// Writes a label's words into its text when they change.
pub(super) fn write_words(
    labels: Query<(&LabelWords, &Children), Changed<LabelWords>>,
    mut texts: Query<(&mut Text, &TextTone)>,
    mut commands: Commands,
) {
    for (LabelWords(words, tone), children) in &labels {
        for child in children {
            if let Ok((text, had)) = texts.get_mut(*child) {
                set_text(text, words);
                if had.0 != *tone {
                    commands.entity(*child).insert(TextTone(tone.clone()));
                }
            }
        }
    }
}

/// How far apart two labels are kept.
const LABEL_GAP: f32 = space::STACKED;

/// Moves each label, in order, up clear of the ones placed before it, so none covers another.
pub fn spread(wanted: &[Rect]) -> Vec<Rect> {
    let mut placed: Vec<Rect> = Vec::with_capacity(wanted.len());
    for want in wanted {
        let mut r = *want;
        for _ in 0..=placed.len() {
            let hit = placed.iter().find(|p| {
                r.min.x < p.max.x + LABEL_GAP
                    && p.min.x < r.max.x + LABEL_GAP
                    && r.min.y < p.max.y + LABEL_GAP
                    && p.min.y < r.max.y + LABEL_GAP
            });
            let Some(p) = hit else { break };
            let lift = r.max.y - p.min.y + LABEL_GAP;
            r.min.y -= lift;
            r.max.y -= lift;
        }
        placed.push(r);
    }
    placed
}

/// Puts each label by what it points at, in UI pixels over the map's panel, hidden while that is off screen or behind
/// a peak, and moved up clear of any label placed before it: by rank, and within a rank the lowest on screen first.
pub(super) fn place_labels(
    shown: Res<Shown>,
    orbit: Res<Orbit>,
    framing: Res<Framing>,
    panel: Query<(&ComputedNode, &UiGlobalTransform), With<MapPanel>>,
    camera: Query<&Camera, With<PeakCamera>>,
    mut labels: Query<(Entity, &LabelAt, &ComputedNode, &mut Node, &mut Visibility)>,
) {
    let (Ok((node, at)), Ok(camera)) = (panel.single(), camera.single()) else { return };
    let eye = GlobalTransform::from(orbit.transform(framing.0.look_at));
    let to_ui = node.inverse_scale_factor();
    let scale = camera.target_scaling_factor().unwrap_or(1.0);
    let corner = at.translation - node.size / 2.0;
    let room = node.size * to_ui;
    let mut seen: Vec<(Entity, u8, Rect)> = Vec::new();
    for (entity, label, chip, _, _) in &labels {
        let on_screen = camera.world_to_viewport(&eye, label.at).ok().map(|p| (p * scale - corner) * to_ui);
        let Some(p) = on_screen.filter(|p| p.x >= 0.0 && p.y >= 0.0 && p.x < room.x && p.y < room.y) else {
            continue;
        };
        if shown.range.hides(eye.translation(), label.at) {
            continue;
        }
        let size = chip.size * chip.inverse_scale_factor();
        let min = match label.anchor {
            Anchor::Above => Vec2::new(p.x - size.x / 2.0, p.y - size.y),
            Anchor::Beside => Vec2::new(p.x + space::ROWS, p.y - size.y),
        };
        seen.push((entity, label.rank, Rect::from_corners(min, min + size)));
    }
    seen.sort_by(|a, b| a.1.cmp(&b.1).then(b.2.min.y.total_cmp(&a.2.min.y)).then(a.2.min.x.total_cmp(&b.2.min.x)));
    let placed = spread(&seen.iter().map(|s| s.2).collect::<Vec<_>>());
    let placed: std::collections::HashMap<Entity, Rect> = seen.iter().map(|s| s.0).zip(placed).collect();
    for (entity, _, _, mut node, mut visibility) in &mut labels {
        let Some(r) = placed.get(&entity) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        let min = r.min.clamp(Vec2::ZERO, (room - r.size()).max(Vec2::ZERO));
        let (left, top) = (px(min.x), px(min.y));
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32) -> Rect {
        Rect::from_corners(Vec2::new(x, y), Vec2::new(x + 60.0, y + 20.0))
    }

    #[test]
    fn a_hiker_says_its_spend_more_under_the_pointer_and_that_it_waits_when_parked() {
        let run = RunStatus {
            task: trailhead_factory::TaskKey("T-1".into()),
            phase: trailhead_factory::RunPhase::Checks,
            sandbox: None,
            steps: 42,
            tool_calls: 57,
            spend: trailhead_factory::Usd(1_870_000),
            last_tool: Some("Bash".into()),
            started: 0,
            phase_started: 0,
        };
        assert_eq!(hiker_words("T-1", Some(&run), Waits::No, false), ("T-1 · $1.87".into(), token::TEXT));
        assert_eq!(hiker_words("T-1", Some(&run), Waits::No, true).0, "T-1 · checks · 42 steps · $1.87 · Bash");
        let parked = hiker_words("T-1", None, Waits::Answer, false);
        assert_eq!(parked, ("T-1 · waiting on an answer".into(), token::STATUS_WARN));
        assert_eq!(hiker_words("T-1", None, Waits::Person, false).0, "T-1 · waiting on your review");
        assert_eq!(hiker_words("T-1", None, Waits::Queued(0), false).0, "T-1 · next up");
        assert_eq!(hiker_words("T-1", None, Waits::Queued(2), true).0, "T-1 · 3 in line");
    }

    #[test]
    fn labels_apart_stay_where_they_are() {
        let wanted = [rect(0.0, 0.0), rect(100.0, 0.0), rect(0.0, 40.0)];
        assert_eq!(spread(&wanted), wanted);
    }

    #[test]
    fn a_label_on_another_moves_up_clear_of_it_and_of_any_it_meets_on_the_way() {
        let wanted = [rect(0.0, 100.0), rect(10.0, 70.0), rect(20.0, 105.0)];
        let placed = spread(&wanted);
        assert_eq!(placed[0], wanted[0], "the first placed keeps its place");
        assert_eq!(placed[1], wanted[1], "clear of it already");
        for (i, a) in placed.iter().enumerate() {
            for b in &placed[i + 1..] {
                assert!(a.intersect(*b).is_empty(), "{a:?} and {b:?} overlap");
            }
        }
        assert!(placed[2].max.y <= placed[1].min.y, "the third went up past both");
    }
}
