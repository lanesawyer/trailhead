//! A todo list whose rows have a round check: a row is spawned with its check and kept in step with the data in place.
//! The press is the caller's, as for a button; the check shows what the data says, not what was pressed.
//!
//! `cargo run -p trailhead-ui --example todo`

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use trailhead_ui::{CheckCircle, Keyed, Theme, ThemePlugin, UiPlace, UiPlugin, check_circle, set_text, size};
use trailhead_ui::{space, text};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, TodoExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .run();
}

/// The example's data and its list.
struct TodoExample;

impl Plugin for TodoExample {
    fn build(&self, app: &mut App) {
        let todo = |key: &str, title: &str| Todo { key: key.into(), title: title.into(), done: false };
        app.insert_resource(Todos(vec![todo("milk", "Buy milk"), todo("vet", "Call the vet")]))
            .init_resource::<Rows>()
            .add_observer(on_check)
            .add_systems(Startup, spawn_list)
            .add_systems(Update, sync_rows.before(UiPlace));
    }
}

/// One todo: the data, and the view model `Keyed` compares.
#[derive(Debug, Clone, PartialEq)]
struct Todo {
    key: String,
    title: String,
    done: bool,
}

#[derive(Resource, Default)]
struct Todos(Vec<Todo>);

/// The rows' entities, by key.
#[derive(Resource, Default)]
struct Rows(Keyed<Todo>);

/// The node the rows are kept under.
#[derive(Component)]
struct TodoList;

/// On a row: its check and its title, to update in place.
#[derive(Component)]
struct RowParts {
    check: Entity,
    title: Entity,
}

/// On a row's check: the key of the todo it completes.
#[derive(Component)]
struct CompleteCheck(String);

fn spawn_list(mut commands: Commands) {
    let column = Node {
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(px(space::PANEL_INSET)),
        row_gap: px(space::LIST_ITEMS),
        ..default()
    };
    commands.spawn((TodoList, column));
}

/// A press marks the todo done, or not done: the data changes, and the row follows it.
fn on_check(activate: On<Activate>, checks: Query<&CompleteCheck>, mut todos: ResMut<Todos>) {
    if let Ok(CompleteCheck(key)) = checks.get(activate.entity)
        && let Some(todo) = todos.0.iter_mut().find(|t| t.key == *key)
    {
        todo.done = !todo.done;
    }
}

/// One row per todo, spawned with its check, and updated in place when its todo changes.
fn sync_rows(
    todos: Res<Todos>,
    list: Query<Entity, With<TodoList>>,
    parts: Query<&RowParts>,
    mut checks: Query<&mut CheckCircle>,
    mut texts: Query<&mut Text>,
    mut rows: ResMut<Rows>,
    mut commands: Commands,
) {
    let Ok(list) = list.single() else { return };
    let wanted = [(list, todos.0.iter().map(|t| (t.key.clone(), t.clone())).collect::<Vec<_>>())];
    rows.0.sync(
        &mut commands,
        &wanted,
        |commands, _, row| {
            let line = commands.spawn_scene(trailhead_ui::row()).id();
            // region: spawn
            let check = commands
                .spawn_scene(check_circle(row.done, "Complete"))
                .insert((CompleteCheck(row.key.clone()), ChildOf(line)))
                .id();
            // endregion: spawn
            let title = commands.spawn_scene(text(row.title.clone(), size::BODY)).insert(ChildOf(line)).id();
            commands.entity(line).insert(RowParts { check, title });
            line
        },
        |_, line, row| {
            let Ok(&RowParts { check: check_entity, title }) = parts.get(line) else { return };
            // region: update
            if let Ok(mut check) = checks.get_mut(check_entity) {
                check.set_if_neq(CheckCircle { checked: row.done });
            }
            // endregion: update
            if let Ok(text) = texts.get_mut(title) {
                set_text(text, &row.title);
            }
        },
    );
}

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
            .add_plugins((UiPlugin, TodoExample));
        settle(&mut app);
        app
    }

    fn settle(app: &mut App) {
        for _ in 0..3 {
            app.update();
        }
    }

    /// Each check's key, entity and whether it is checked, by key.
    fn checks(app: &mut App) -> Vec<(String, Entity, bool)> {
        let world = app.world_mut();
        let mut checks: Vec<_> = world
            .query::<(Entity, &CompleteCheck, &CheckCircle)>()
            .iter(world)
            .map(|(e, key, check)| (key.0.clone(), e, check.checked))
            .collect();
        checks.sort();
        checks
    }

    #[test]
    fn a_press_completes_the_todo_and_its_check_follows_in_place() {
        let mut app = headless();
        let before = checks(&mut app);
        assert_eq!(
            before.iter().map(|(k, _, c)| (k.as_str(), *c)).collect::<Vec<_>>(),
            [("milk", false), ("vet", false)]
        );

        app.world_mut().trigger(Activate { entity: before[0].1 });
        settle(&mut app);
        assert!(app.world().resource::<Todos>().0[0].done);
        assert_eq!(checks(&mut app), [("milk".into(), before[0].1, true), before[1].clone()]);
    }
}
