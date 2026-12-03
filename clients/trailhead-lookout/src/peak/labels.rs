//! The words over the range: each peak's project over its summit, each hiker's task and spend beside it, and the
//! stage a milestone marks while the pointer is on it. Kit text in chips, in a layer over the map's panel, placed each
//! frame from the camera; a chip that would land on one already placed moves up clear of it, so labels never pile on
//! each other.

use bevy::prelude::*;
use trailhead_ui::set_text;

use super::climb::{HikerOf, MilestoneHover};
use super::mesh::{FLAG_TOP, HIKER_HEIGHT};
use super::orbit::Orbit;
use super::projects::Shown;
use super::{Framing, PeakCamera, PeakPart};
use crate::factory::Run;
use crate::map::MapPanel;
use crate::widgets::{Keyed, Size, Surface, Token, size, space, text_toned, token};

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

/// What a label says.
#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct LabelWords(String);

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

/// The labels wanted now: the stage under the pointer first, then the peaks' names, then the hikers.
fn wanted(
    shown: &Shown,
    hover: &MilestoneHover,
    hikers: &Query<(&HikerOf, &GlobalTransform)>,
    runs: &Query<&Run>,
) -> Vec<(String, LabelModel)> {
    let mut out = Vec::new();
    if let Some((stage, at)) = hover.0 {
        let at = LabelAt { at: at + Vec3::Y * OVER_MILESTONE, anchor: Anchor::Above, rank: 0 };
        out.push(("hover".into(), LabelModel { words: stage.into(), size: size::SMALL, tone: token::TEXT, at }));
    }
    for peak in &shown.range.peaks {
        let key = &peak.spot.key;
        let words = shown.name(key).map_or_else(|| key.clone(), String::from);
        let at = LabelAt { at: peak.summit() + Vec3::Y * (FLAG_TOP + OVER_FLAG), anchor: Anchor::Above, rank: 1 };
        out.push((format!("peak/{key}"), LabelModel { words, size: size::BODY, tone: token::TEXT, at }));
    }
    let mut on_trail: Vec<(&HikerOf, &GlobalTransform)> = hikers.iter().collect();
    on_trail.sort_by(|a, b| a.0.0.cmp(&b.0.0));
    for (HikerOf(key), at) in on_trail {
        let spend = runs.iter().find(|r| r.status.task.0 == *key).map(|r| r.status.spend.as_dollars());
        let words = spend.map_or_else(|| key.clone(), |d| format!("{key} · ${d:.2}"));
        let at = LabelAt { at: at.translation() + Vec3::Y * HIKER_HEIGHT, anchor: Anchor::Beside, rank: 2 };
        out.push((format!("hiker/{key}"), LabelModel { words, size: size::SMALL, tone: token::TEXT, at }));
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
    hover: Res<MilestoneHover>,
    hikers: Query<(&HikerOf, &GlobalTransform)>,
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
    let labels = wanted(&shown, &hover, &hikers, &runs);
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
            let chip = c.spawn((chip, model.at, LabelWords(model.words.clone()))).id();
            c.entity(label).insert(ChildOf(chip));
            chip
        },
        |c, e, model| {
            c.entity(e).insert((model.at, LabelWords(model.words.clone())));
        },
    );
}

/// Writes a label's words into its text when they change.
pub(super) fn write_words(labels: Query<(&LabelWords, &Children), Changed<LabelWords>>, mut texts: Query<&mut Text>) {
    for (LabelWords(words), children) in &labels {
        for child in children {
            if let Ok(text) = texts.get_mut(*child) {
                set_text(text, words);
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
