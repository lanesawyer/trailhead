//! Placeholder rows, shown where content is on its way.
//!
//! Something like the shape of what is coming, pulsing, so a section being filled in says so rather than showing a
//! stand-in that is swapped out a moment later.
//!
//! Ported from bevy-data-explorer's `widgets/skeleton.rs`, with its palette swapped for the kit's tokens.

use std::f32::consts::TAU;

use bevy::feathers::theme::UiTheme;
use bevy::prelude::*;

use crate::spacing::{radius, space};
use crate::theme::token;

/// Seconds for one pulse.
const PULSE_SECS: f32 = 1.2;
/// The faintest the pulse gets, as a fraction of the bar's color.
const PULSE_LOW: f32 = 0.35;

/// One placeholder bar. Painted by the kit rather than a theme token, since the pulse is a color that changes every
/// frame.
#[derive(Component, Clone, Default)]
pub struct SkeletonBar;

/// A column of `rows` bars, each `row_height` tall.
pub fn skeleton(rows: usize, row_height: f32) -> impl Scene {
    let bars: Vec<_> = (0..rows)
        .map(|_| {
            bsn! {
                SkeletonBar
                Node {
                    width: { percent(100) },
                    height: { px(row_height) },
                    border_radius: { BorderRadius::all(px(radius::CONTROL)) },
                }
                BackgroundColor
                Pickable::IGNORE
            }
        })
        .collect();
    bsn! {
        Node {
            flex_direction: { FlexDirection::Column },
            width: { percent(100) },
            row_gap: { px(space::LIST_ITEMS) },
        }
        Pickable::IGNORE
        Children [ { bars } ]
    }
}

/// How bright a bar is `secs` into the pulse, from [`PULSE_LOW`] to 1.
fn pulse(secs: f32) -> f32 {
    let wave = 0.5 + 0.5 * (secs * TAU / PULSE_SECS).sin();
    PULSE_LOW + (1.0 - PULSE_LOW) * wave
}

pub(crate) fn pulse_skeletons(
    time: Res<Time>,
    theme: Res<UiTheme>,
    mut bars: Query<&mut BackgroundColor, With<SkeletonBar>>,
) {
    let color = theme.color(&token::FILL_SOLID.0).with_alpha(pulse(time.elapsed_secs()));
    for mut background in &mut bars {
        background.set_if_neq(BackgroundColor(color));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::test_support::settle;

    #[test]
    fn a_skeleton_is_its_rows_of_bars_pulsing_in_place() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins((AssetPlugin::default(), bevy::scene::ScenePlugin))
            .insert_resource(crate::theme::Theme::new().resource())
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(PULSE_SECS / 4.0)))
            .add_systems(Update, pulse_skeletons);
        let root = app.world_mut().commands().spawn_scene(skeleton(3, 12.0)).id();
        settle(&mut app);
        let bars: Vec<Entity> = app.world().get::<Children>(root).unwrap().iter().collect();
        assert_eq!(bars.len(), 3);
        for &bar in &bars {
            assert!(app.world().get::<SkeletonBar>(bar).is_some());
            assert_eq!(app.world().get::<Node>(bar).unwrap().height, px(12));
        }
        let solid = app.world().resource::<UiTheme>().color(&token::FILL_SOLID.0);
        let colors = |app: &App| -> Vec<Color> {
            bars.iter().map(|bar| app.world().get::<BackgroundColor>(*bar).unwrap().0).collect()
        };
        let first = colors(&app);
        assert!(first.iter().all(|c| c.with_alpha(1.0) == solid.with_alpha(1.0)), "the bars wear fill.solid");
        assert!(first.windows(2).all(|pair| pair[0] == pair[1]), "the bars pulse together");
        app.update();
        let next = colors(&app);
        assert_ne!(first[0].alpha(), next[0].alpha(), "the pulse moves from frame to frame");
        assert_eq!(app.world().get::<Children>(root).unwrap().iter().collect::<Vec<_>>(), bars, "the same bars");
    }

    #[test]
    fn the_pulse_stays_between_its_faintest_and_full() {
        for step in 0..100 {
            let alpha = pulse(step as f32 * PULSE_SECS / 100.0);
            assert!((PULSE_LOW - f32::EPSILON..=1.0 + f32::EPSILON).contains(&alpha), "{alpha}");
        }
    }
}
