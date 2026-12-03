//! A button that does something, and a text updated in place: the press is an event of the app's own, which any
//! caller (a test, a key binding) can trigger and the button is one such caller, and the line that counts the presses
//! is spawned once and has its text set when the count changes.
//!
//! `cargo run -p trailhead-ui --example button`

// region: recipe
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use trailhead_ui::{ButtonKind, button};
// endregion: recipe

// region: count
use trailhead_ui::{set_text, size, text};
// endregion: count

use trailhead_ui::{Theme, ThemePlugin, UiPlugin, space};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, ButtonExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .run();
}

/// The example's logic and its page. In a real app these are two plugins: the logic runs headless in tests, and the
/// page is added only where there is a window.
struct ButtonExample;

impl Plugin for ButtonExample {
    fn build(&self, app: &mut App) {
        app.init_resource::<Presses>()
            .add_observer(count_press)
            .add_observer(on_button)
            .add_systems(Startup, spawn_page)
            .add_systems(Update, show_count);
    }
}

/// How many times the button was pressed: the app's state.
#[derive(Resource, Default)]
struct Presses(u32);

fn count_press(_: On<Press>, mut presses: ResMut<Presses>) {
    presses.0 += 1;
}

/// What the count line says.
fn count_words(presses: u32) -> String {
    match presses {
        1 => "Pressed 1 time".to_string(),
        n => format!("Pressed {n} times"),
    }
}

fn spawn_page(mut commands: Commands, presses: Res<Presses>) {
    let page = commands
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexStart,
            padding: UiRect::all(px(space::PANEL_INSET)),
            row_gap: px(space::ROWS),
            ..default()
        })
        .id();
    // region: spawn-count
    commands.queue_spawn_scene(text(count_words(presses.0), size::BODY)).insert((CountLine, ChildOf(page)));
    // endregion: spawn-count
    // region: spawn-button
    commands.queue_spawn_scene(button("Press", None, ButtonKind::Normal)).insert((PressButton, ChildOf(page)));
    // endregion: spawn-button
}

// region: recipe
/// A person pressed the button. The page triggers it; a test can trigger it with no page.
#[derive(Event, Debug, Clone, Copy)]
pub struct Press;

/// The page's button.
#[derive(Component)]
struct PressButton;

fn on_button(activate: On<Activate>, buttons: Query<(), With<PressButton>>, mut commands: Commands) {
    if buttons.contains(activate.entity) {
        commands.trigger(Press);
    }
}
// endregion: recipe

// region: count
/// The line that says how many times the button was pressed.
#[derive(Component)]
struct CountLine;

/// Keeps the count line in step with the count, in place.
fn show_count(presses: Res<Presses>, mut lines: Query<&mut Text, With<CountLine>>) {
    if presses.is_changed() {
        for line in &mut lines {
            set_text(line, &count_words(presses.0));
        }
    }
}
// endregion: count

#[cfg(test)]
mod tests {
    use super::*;

    /// The example under `MinimalPlugins`, with what the kit's scenes need and no window.
    fn headless() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_message::<bevy::window::RequestRedraw>()
            .add_plugins((UiPlugin, ButtonExample));
        for _ in 0..3 {
            app.update();
        }
        app
    }

    fn count_line(app: &mut App) -> (Entity, String) {
        let world = app.world_mut();
        let (line, text) = world.query_filtered::<(Entity, &Text), With<CountLine>>().single(world).unwrap();
        (line, text.0.clone())
    }

    #[test]
    fn a_press_counts_and_the_count_line_changes_in_place() {
        let mut app = headless();
        let (line, words) = count_line(&mut app);
        assert_eq!(words, "Pressed 0 times");

        let world = app.world_mut();
        let pressed = world.query_filtered::<Entity, With<PressButton>>().single(world).unwrap();
        world.trigger(Activate { entity: pressed });
        app.update();
        assert_eq!(app.world().resource::<Presses>().0, 1);
        assert_eq!(count_line(&mut app), (line, "Pressed 1 time".to_string()));
    }

    #[test]
    fn a_press_triggered_with_no_page_counts_too() {
        let mut app = headless();
        app.world_mut().trigger(Press);
        assert_eq!(app.world().resource::<Presses>().0, 1);
    }
}
