//! A panel whose body scrolls down, with the kit's scrollbar beside it: the frame takes the height the panel has left,
//! the body scrolls inside it, and the bar runs along the body in the panel's right padding.
//!
//! `cargo run -p trailhead-ui --example scroll`

use bevy::prelude::*;
use bevy::ui_widgets::ControlOrientation;
use trailhead_ui::{scroll_body, scroll_frame, scrollbar};

use trailhead_ui::{Surface, Theme, ThemePlugin, UiPlugin, extent, size, space, text};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, ScrollExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .run();
}

/// The example's panel.
struct ScrollExample;

impl Plugin for ScrollExample {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_panel);
    }
}

/// The body that scrolls: the places listed.
#[derive(Component)]
struct Places;

/// A panel down the left of the window, as tall as the window, whose places scroll.
fn panel_node() -> Node {
    Node {
        width: px(extent::SIDE_PANEL_WIDTH),
        height: percent(100),
        flex_direction: FlexDirection::Column,
        row_gap: px(space::ROWS),
        padding: UiRect::all(px(space::PANEL_INSET)),
        ..default()
    }
}

fn spawn_panel(mut commands: Commands) {
    let root = commands.spawn((Surface::Panel, panel_node())).id();
    commands.spawn_scene(text("Places", size::HEADING)).insert(ChildOf(root));
    // region: pattern
    let frame = commands.spawn(scroll_frame()).insert(ChildOf(root)).id();
    let places = commands.spawn((scroll_body(), Places)).insert(ChildOf(frame)).id();
    commands.queue_spawn_scene(scrollbar(places, ControlOrientation::Vertical)).insert(ChildOf(frame));
    // endregion: pattern
    for n in 1..=60 {
        commands.spawn_scene(text(format!("Place {n}"), size::BODY)).insert(ChildOf(places));
    }
}

#[cfg(test)]
mod tests {
    use trailhead_ui::{ScrollDown, has_scrollbar_room};

    use super::*;

    /// The example under `MinimalPlugins`, with what the kit's scenes need and no window.
    fn headless() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_message::<bevy::window::RequestRedraw>()
            .add_plugins((UiPlugin, ScrollExample));
        for _ in 0..3 {
            app.update();
        }
        app
    }

    #[test]
    fn the_places_scroll_in_a_frame_with_a_bar_beside_them_in_the_panels_padding() {
        let mut app = headless();
        let world = app.world_mut();
        let places = world.query_filtered::<Entity, (With<Places>, With<ScrollDown>)>().single(world).unwrap();
        let frame = world.get::<ChildOf>(places).unwrap().parent();
        let in_frame = world.get::<Children>(frame).unwrap().to_vec();
        assert_eq!(in_frame.len(), 2, "the body and its bar");
        assert_eq!(in_frame[0], places);
        assert_eq!(world.get::<Children>(places).unwrap().len(), 60);
        assert!(has_scrollbar_room(&panel_node()), "the panel has the padding the bar lies in");
    }
}
