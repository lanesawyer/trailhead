//! A dropdown whose choice changes state: the select is tagged with a marker, a pick sets the state, and a change to
//! the state from anywhere else is shown in place with `SelectEdit`.
//!
//! `cargo run -p trailhead-ui --example dropdown`

// region: recipe
use bevy::prelude::*;
use trailhead_ui::{Picked, SelectEdit, field, select};
// endregion: recipe

use trailhead_ui::{Theme, ThemePlugin, UiPlugin, space};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, DropdownExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .add_systems(Update, cycle_on_space)
        .run();
}

/// The example's state and its page.
struct DropdownExample;

impl Plugin for DropdownExample {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shown>()
            .add_observer(on_pick)
            .add_systems(Startup, spawn_page)
            .add_systems(Update, show_shown.before(trailhead_ui::UiPlace));
    }
}

fn spawn_page(mut commands: Commands, shown: Res<Shown>) {
    let page = commands
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexStart,
            padding: UiRect::all(px(space::PANEL_INSET)),
            ..default()
        })
        .id();
    spawn_shown_select(&mut commands, page, *shown);
}

/// Stands in for a change made elsewhere: Space moves the state on, and the dropdown follows it.
fn cycle_on_space(keys: Res<ButtonInput<KeyCode>>, mut shown: ResMut<Shown>) {
    if keys.just_pressed(KeyCode::Space) {
        let at = Shown::ALL.iter().position(|s| *s == *shown).unwrap_or(0);
        *shown = Shown::ALL[(at + 1) % Shown::ALL.len()];
    }
}

// region: recipe
/// Which items the page shows.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    #[default]
    Open,
    Done,
    All,
}

impl Shown {
    const ALL: [Shown; 3] = [Shown::Open, Shown::Done, Shown::All];

    fn label(self) -> &'static str {
        match self {
            Shown::Open => "Open",
            Shown::Done => "Done",
            Shown::All => "All",
        }
    }
}

/// Tags the dropdown that sets [`Shown`].
#[derive(Component, Debug, Clone, Copy, Default)]
struct ShownSelect;

fn options() -> Vec<String> {
    Shown::ALL.iter().map(|s| s.label().to_string()).collect()
}

/// Spawns the dropdown once, in a labelled field, under `parent` (call it from the page's spawn system).
fn spawn_shown_select(commands: &mut Commands, parent: Entity, shown: Shown) {
    let (names, at) = (options(), Shown::ALL.iter().position(|s| *s == shown));
    let control = bsn_list! { @select(names, at, 8) ShownSelect };
    commands.queue_spawn_scene(field("Show", control)).insert(ChildOf(parent));
}

/// A pick sets the state. Logic: it goes in the plugin that runs headless.
fn on_pick(pick: On<Picked>, selects: Query<(), With<ShownSelect>>, mut shown: ResMut<Shown>) {
    if !selects.contains(pick.entity) {
        return;
    }
    if let Some(&choice) = Shown::ALL.get(pick.index) {
        shown.set_if_neq(choice);
    }
}

/// Shows a change made elsewhere, in place. A select whose popup is open is left alone and tried again next frame.
fn show_shown(
    shown: Res<Shown>,
    selects: Query<Entity, With<ShownSelect>>,
    mut edit: SelectEdit,
    mut pending: Local<bool>,
) {
    if !shown.is_changed() && !*pending {
        return;
    }
    let (names, at) = (options(), Shown::ALL.iter().position(|s| *s == *shown));
    *pending = false;
    for select in &selects {
        if !edit.set(select, &names, at) {
            *pending = true;
        }
    }
}
// endregion: recipe

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    /// The example under `MinimalPlugins`, with what the kit's scenes need and no window.
    fn headless() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_message::<bevy::window::RequestRedraw>()
            .add_plugins((UiPlugin, DropdownExample));
        settle(&mut app);
        app
    }

    fn settle(app: &mut App) {
        for _ in 0..3 {
            app.update();
        }
    }

    fn the_select(app: &mut App) -> Entity {
        let world = app.world_mut();
        world.query_filtered::<Entity, With<ShownSelect>>().single(world).unwrap()
    }

    fn chosen(app: &mut App) -> Vec<usize> {
        let select = the_select(app);
        app.world_mut().run_system_once(move |edit: SelectEdit| edit.selected_rows(select)).unwrap()
    }

    #[test]
    fn a_pick_sets_the_state_and_a_change_elsewhere_is_shown() {
        let mut app = headless();
        assert_eq!(chosen(&mut app), [0]);

        let select = the_select(&mut app);
        app.world_mut().trigger(Picked { entity: select, index: 2 });
        assert_eq!(*app.world().resource::<Shown>(), Shown::All);

        *app.world_mut().resource_mut::<Shown>() = Shown::Done;
        settle(&mut app);
        assert_eq!(chosen(&mut app), [1]);
        assert_eq!(the_select(&mut app), select, "the select is changed in place");
    }
}
