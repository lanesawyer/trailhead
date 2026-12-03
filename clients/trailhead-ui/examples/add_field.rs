//! A field that adds on Enter, as its button does: a one-line `text_input` triggers `TextEntered` on its text entity
//! when Enter is pressed, and the key and the button end in the same event of the app's own, so neither is special.
//!
//! `cargo run -p trailhead-ui --example add_field`

// region: recipe
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use trailhead_ui::{ButtonKind, Icon, TextEntered, button, text_input};
// endregion: recipe

use trailhead_ui::{Theme, ThemePlugin, UiPlugin, row, size, space, text};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, AddFieldExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .run();
}

/// The example's state and its page.
struct AddFieldExample;

impl Plugin for AddFieldExample {
    fn build(&self, app: &mut App) {
        app.init_resource::<Items>()
            .add_observer(on_enter)
            .add_observer(on_add)
            .add_observer(add_item)
            .add_systems(Startup, spawn_page)
            .add_systems(Update, show_added);
    }
}

/// What was added, one line per item, for the example to show.
#[derive(Component)]
struct Added;

fn spawn_page(mut commands: Commands) {
    let page = commands
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(space::PANEL_INSET)),
            row_gap: px(space::ROWS),
            ..default()
        })
        .id();
    let bar = commands.spawn_scene(row()).insert(ChildOf(page)).id();
    // region: spawn
    let holder = commands.spawn((Node { flex_grow: 1.0, min_width: px(0), ..default() }, ChildOf(bar))).id();
    commands.queue_spawn_scene(text_input(1.0, bsn! { AddField })).insert(ChildOf(holder));
    commands.queue_spawn_scene(button("Add", Some(Icon::Plus), ButtonKind::Primary)).insert((AddButton, ChildOf(bar)));
    // endregion: spawn
    commands.queue_spawn_scene(text("", size::BODY)).insert((Added, ChildOf(page)));
}

/// The app's own answer to [`AddItem`]: here, the item is shown and the field emptied.
fn add_item(add: On<AddItem>, mut fields: Query<&mut EditableText, With<AddField>>, mut items: ResMut<Items>) {
    let title = add.0.trim();
    if title.is_empty() {
        return;
    }
    items.0.push(title.to_string());
    for mut field in &mut fields {
        field.editor_mut().set_text("");
    }
}

/// The items added.
#[derive(Resource, Default)]
struct Items(Vec<String>);

fn show_added(items: Res<Items>, mut lines: Query<&mut Text, With<Added>>) {
    if items.is_changed() {
        for line in &mut lines {
            trailhead_ui::set_text(line, &items.0.join(", "));
        }
    }
}

// region: recipe
/// Add an item with this title. The field and the button trigger it; a test can trigger it with no page.
#[derive(Event, Debug, Clone)]
pub struct AddItem(pub String);

/// The add field's text entity.
#[derive(Component, Clone, Default)]
struct AddField;

#[derive(Component)]
struct AddButton;

fn on_enter(entered: On<TextEntered>, fields: Query<(), With<AddField>>, mut commands: Commands) {
    if fields.contains(entered.entity) {
        commands.trigger(AddItem(entered.value.clone()));
    }
}

fn on_add(
    activate: On<Activate>,
    buttons: Query<(), With<AddButton>>,
    fields: Query<&EditableText, With<AddField>>,
    mut commands: Commands,
) {
    if buttons.contains(activate.entity)
        && let Some(field) = fields.iter().next()
    {
        commands.trigger(AddItem(field.value().to_string()));
    }
}
// endregion: recipe

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input_focus::FocusedInput;

    use super::*;

    /// The example under `MinimalPlugins`, with what the kit's scenes need and no window.
    fn headless() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_message::<bevy::window::RequestRedraw>()
            .add_plugins((UiPlugin, AddFieldExample));
        for _ in 0..3 {
            app.update();
        }
        app
    }

    /// Types `words` into the field, as if a person had.
    fn type_in(app: &mut App, words: &str) -> Entity {
        let world = app.world_mut();
        let field = world.query_filtered::<Entity, With<AddField>>().single(world).unwrap();
        world.entity_mut(field).insert(EditableText::new(words));
        field
    }

    /// Presses Enter with `target` focused.
    fn press_enter(app: &mut App, target: Entity) {
        let world = app.world_mut();
        let window = world.spawn(Window::default()).id();
        let state = ButtonState::Pressed;
        let input = KeyboardInput {
            key_code: KeyCode::Enter,
            logical_key: Key::Enter,
            state,
            text: None,
            repeat: false,
            window,
        };
        world.trigger(FocusedInput::new(target, input, window));
        world.flush();
    }

    #[test]
    fn enter_in_the_field_and_the_button_both_add() {
        let mut app = headless();
        let field = type_in(&mut app, "Milk");
        press_enter(&mut app, field);
        assert_eq!(app.world().resource::<Items>().0, ["Milk"]);

        type_in(&mut app, "Bread");
        let world = app.world_mut();
        let add = world.query_filtered::<Entity, With<AddButton>>().single(world).unwrap();
        world.trigger(Activate { entity: add });
        world.flush();
        assert_eq!(app.world().resource::<Items>().0, ["Milk", "Bread"]);
    }
}
