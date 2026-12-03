//! A list a person can reorder: the order is the app's data, the list is marked once with each item keyed by its id,
//! a `Reordered` changes the data, and the rows follow it in place. Drag a row, or focus one and press Alt and Up or
//! Down.
//!
//! `cargo run -p trailhead-ui --example reorder`

// region: recipe
use bevy::prelude::*;
use trailhead_ui::{ReorderItem, ReorderList, Reordered};
// endregion: recipe

use trailhead_ui::{ButtonKind, Hint, Theme, ThemePlugin, UiPlace, UiPlugin, button, space};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, ReorderExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .run();
}

/// The example's order and its list.
struct ReorderExample;

impl Plugin for ReorderExample {
    fn build(&self, app: &mut App) {
        app.insert_resource(Order(["Apples", "Pears", "Plums", "Quinces"].map(String::from).to_vec()))
            .add_observer(on_reordered)
            .add_systems(Startup, spawn_list)
            .add_systems(Update, order_rows.before(UiPlace));
    }
}

/// A row's scene: a button, so it is drawn lifted as a button on a surface of its own while it is dragged.
fn row_scene(id: &str) -> impl Scene {
    let hint = format!("{id} ({} moves it)", ReorderList::vertical().keys());
    bsn! { @button(id.to_string(), None, ButtonKind::Normal) Hint({ hint }) }
}

fn spawn_list(mut commands: Commands, order: Res<Order>) {
    let column = Node {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        margin: UiRect::all(px(space::PANEL_INSET)),
        row_gap: px(space::LIST_ITEMS),
        ..default()
    };
    // region: spawn
    let list = commands.spawn((Things, ReorderList::vertical(), column)).id();
    for id in &order.0 {
        commands.spawn_scene(row_scene(id)).insert((ThingRow(id.clone()), ReorderItem(id.clone()), ChildOf(list)));
    }
    // endregion: spawn
}

// region: recipe
/// The person's order of the things listed, by id. The app keeps it (in the shell, in its `LocalStore`).
#[derive(Resource, Default)]
pub struct Order(pub Vec<String>);

/// The list's node.
#[derive(Component)]
struct Things;

/// Each row, with the id it shows.
#[derive(Component)]
struct ThingRow(String);

/// A move changes the order, and only the order. Logic: a test triggers `Reordered` with no page.
fn on_reordered(moved: On<Reordered>, lists: Query<(), With<Things>>, mut order: ResMut<Order>) {
    if !lists.contains(moved.list) {
        return;
    }
    if let Some(at) = order.0.iter().position(|id| *id == moved.key) {
        let id = order.0.remove(at);
        let to = moved.to.min(order.0.len());
        order.0.insert(to, id);
    }
}

/// Puts the rows in the order, in place, when it changes.
fn order_rows(
    order: Res<Order>,
    lists: Query<(Entity, &Children), With<Things>>,
    rows: Query<&ThingRow>,
    mut commands: Commands,
) {
    if !order.is_changed() {
        return;
    }
    for (list, children) in &lists {
        let mut kept: Vec<Entity> = children.iter().collect();
        let place = |e: &Entity| rows.get(*e).ok().and_then(|r| order.0.iter().position(|id| *id == r.0));
        kept.sort_by_key(|e| place(e).unwrap_or(usize::MAX));
        commands.entity(list).replace_children(&kept);
    }
}
// endregion: recipe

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
            .add_plugins((UiPlugin, ReorderExample));
        app.update();
        app
    }

    /// The list, and the ids of its rows in the order they are drawn.
    fn rows(app: &mut App) -> (Entity, Vec<String>) {
        let world = app.world_mut();
        let (list, children) = world.query_filtered::<(Entity, &Children), With<Things>>().single(world).unwrap();
        let children = children.to_vec();
        let ids = children.iter().map(|e| world.get::<ThingRow>(*e).unwrap().0.clone()).collect();
        (list, ids)
    }

    #[test]
    fn a_move_changes_the_order_and_the_rows_follow_it() {
        let mut app = headless();
        let (list, before) = rows(&mut app);
        assert_eq!(before, ["Apples", "Pears", "Plums", "Quinces"]);

        app.world_mut().trigger(Reordered { list, key: "Apples".into(), from: 0, to: 2 });
        app.update();
        assert_eq!(app.world().resource::<Order>().0, ["Pears", "Plums", "Apples", "Quinces"]);
        assert_eq!(rows(&mut app).1, ["Pears", "Plums", "Apples", "Quinces"]);
    }
}
