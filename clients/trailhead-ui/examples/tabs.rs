//! A strip of tabs that switches pages: a click or an arrow key raises `ValueChange<Option<Entity>>` on the strip,
//! naming the tab; the app keeps which page is shown, and the strip's `SelectedTab` and the pages follow it in place.
//!
//! `cargo run -p trailhead-ui --example tabs`

// region: recipe
use bevy::prelude::*;
use bevy::ui_widgets::{ControlOrientation, SelectedTab, ValueChange};
use trailhead_ui::{set_display, tab, tab_strip};
// endregion: recipe

use trailhead_ui::{Theme, ThemePlugin, UiPlace, UiPlugin, size, space, text};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, TabsExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .run();
}

/// The example's state and its page.
struct TabsExample;

impl Plugin for TabsExample {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShownPage>()
            .add_observer(on_tab)
            .add_systems(Startup, spawn_page)
            .add_systems(Update, show_page.before(UiPlace));
    }
}

const CAPTIONS: [&str; 3] = ["Fruit", "Vegetables", "Grains"];

fn spawn_page(mut commands: Commands) {
    let column = Node {
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(px(space::PANEL_INSET)),
        row_gap: px(space::GROUPS),
        ..default()
    };
    let root = commands.spawn(column).id();
    // region: spawn
    let strip = commands.spawn_scene(tab_strip(ControlOrientation::Horizontal)).insert((PageTabs, ChildOf(root))).id();
    for (at, caption) in CAPTIONS.into_iter().enumerate() {
        commands.spawn_scene(tab(caption, ControlOrientation::Horizontal)).insert((PageTab(at), ChildOf(strip)));
        commands.spawn_scene(text(format!("The {caption} page"), size::BODY)).insert((Page(at), ChildOf(root)));
    }
    // endregion: spawn
}

// region: recipe
/// The strip of tabs.
#[derive(Component)]
struct PageTabs;

/// On each tab: the page it shows.
#[derive(Component)]
struct PageTab(usize);

/// On each page: which it is.
#[derive(Component)]
struct Page(usize);

/// Which page is shown: the app's own state, which the strip and the pages follow.
#[derive(Resource, Default)]
struct ShownPage(usize);

/// A tab picked by a click or an arrow key turns to its page.
fn on_tab(
    change: On<ValueChange<Option<Entity>>>,
    strips: Query<(), With<PageTabs>>,
    tabs: Query<&PageTab>,
    mut shown: ResMut<ShownPage>,
) {
    if !strips.contains(change.source) {
        return;
    }
    if let Some(PageTab(page)) = change.value.and_then(|tab| tabs.get(tab).ok()) {
        shown.0 = *page;
    }
}

/// Marks the tab of the page shown and shows only that page, in place.
fn show_page(
    shown: Res<ShownPage>,
    strips: Query<Entity, With<PageTabs>>,
    tabs: Query<(Entity, &PageTab)>,
    pages: Query<(Entity, &Page)>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    if !shown.is_changed() {
        return;
    }
    let picked = tabs.iter().find(|(_, tab)| tab.0 == shown.0).map(|(entity, _)| entity);
    for strip in &strips {
        commands.entity(strip).insert(SelectedTab(picked));
    }
    for (page, Page(at)) in &pages {
        set_display(&mut nodes, page, *at == shown.0);
    }
}
// endregion: recipe

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input_focus::FocusedInput;

    use super::*;

    /// The example under `MinimalPlugins`, with what the kit's scenes need and no window, and Bevy's tab list.
    fn headless() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_message::<bevy::window::RequestRedraw>()
            .init_resource::<bevy::input_focus::InputFocus>()
            .init_resource::<bevy::input_focus::InputFocusVisible>()
            .add_plugins((bevy::ui_widgets::TabPlugin, UiPlugin, TabsExample));
        settle(&mut app);
        app
    }

    fn settle(app: &mut App) {
        for _ in 0..3 {
            app.update();
        }
    }

    /// The tab picked on the strip, and which pages are displayed.
    fn showing(app: &mut App) -> (Option<usize>, Vec<usize>) {
        let world = app.world_mut();
        let picked = world.query::<&SelectedTab>().single(world).unwrap().0;
        let picked = picked.map(|tab| world.get::<PageTab>(tab).unwrap().0);
        let mut shown: Vec<usize> = world
            .query::<(&Page, &Node)>()
            .iter(world)
            .filter(|(_, node)| node.display != Display::None)
            .map(|(page, _)| page.0)
            .collect();
        shown.sort_unstable();
        (picked, shown)
    }

    /// Presses `key` with the tab of page `at` focused.
    fn press_on_tab(app: &mut App, at: usize, key_code: KeyCode, logical_key: Key) {
        let world = app.world_mut();
        let tab = world.query::<(Entity, &PageTab)>().iter(world).find(|(_, t)| t.0 == at).unwrap().0;
        let window = world.spawn(Window::default()).id();
        let input =
            KeyboardInput { key_code, logical_key, state: ButtonState::Pressed, text: None, repeat: false, window };
        world.trigger(FocusedInput::new(tab, input, window));
        settle(app);
    }

    #[test]
    fn an_arrow_key_turns_to_the_next_tab_and_its_page_alone_shows() {
        let mut app = headless();
        assert_eq!(showing(&mut app), (Some(0), vec![0]));
        press_on_tab(&mut app, 0, KeyCode::ArrowRight, Key::ArrowRight);
        assert_eq!(app.world().resource::<ShownPage>().0, 1);
        assert_eq!(showing(&mut app), (Some(1), vec![1]));
        press_on_tab(&mut app, 1, KeyCode::End, Key::End);
        assert_eq!(showing(&mut app), (Some(2), vec![2]));
    }
}
