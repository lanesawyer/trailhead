//! A graph whose nodes are the app's own cards, kept in step with its data: the app sets the graph's `Graph`, the kit
//! lays it out and keeps a box per key, and the app draws a card in each new box. Drag to pan, wheel to zoom.
//!
//! `cargo run -p trailhead-ui --example graph`

// region: recipe
use bevy::prelude::*;
use trailhead_ui::{Graph, GraphEdge, GraphNode, GraphNodeBox, spawn_graph};
// endregion: recipe

use trailhead_ui::{Surface, Theme, ThemePlugin, UiPlace, UiPlugin, list_card, set_text, size, text, text_dim};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, GraphExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .run();
}

/// The example's data and its page.
struct GraphExample;

impl Plugin for GraphExample {
    fn build(&self, app: &mut App) {
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        app.insert_resource(Wanted {
            nodes: vec![
                pair("plan", "Plan it"),
                pair("build", "Build it"),
                pair("test", "Test it"),
                pair("ship", "Ship"),
            ],
            edges: vec![pair("plan", "build"), pair("plan", "test"), pair("build", "ship"), pair("test", "ship")],
        })
        .add_systems(Startup, spawn_page)
        .add_systems(Update, (set_graph.before(UiPlace), fill_boxes.after(UiPlace), retitle_cards));
    }
}

fn spawn_page(mut commands: Commands) {
    let page = commands.spawn((Surface::Window, Node { width: percent(100), height: percent(100), ..default() })).id();
    // region: spawn
    let parts = spawn_graph(&mut commands);
    commands.entity(parts.root).insert((PlanGraph, ChildOf(page)));
    // endregion: spawn
}

/// A node's card: its title and its key.
fn card(key: &str, title: &str) -> impl Scene {
    let (key, title) = (key.to_string(), title.to_string());
    bsn! {
        @list_card()
        Children [ @text(title, size::ITEM_TITLE) CardTitle -- @text_dim(key, size::SMALL) ]
    }
}

/// A node's card, by the key of the node it is drawn in.
#[derive(Component)]
struct MyCard(String);

/// A card's title, set in place when its node's title changes.
#[derive(Component, Clone, Default)]
struct CardTitle;

/// The card's own system: a card already drawn has its title set in place.
fn retitle_cards(
    wanted: Res<Wanted>,
    cards: Query<(&MyCard, &Children)>,
    mut titles: Query<&mut Text, With<CardTitle>>,
) {
    if !wanted.is_changed() {
        return;
    }
    for (MyCard(key), children) in &cards {
        let Some((_, title)) = wanted.nodes.iter().find(|(k, _)| k == key) else { continue };
        for child in children {
            if let Ok(text) = titles.get_mut(*child) {
                set_text(text, title);
            }
        }
    }
}

// region: recipe
/// The graph's root, kept to set its `Graph` and fit it.
#[derive(Component)]
struct PlanGraph;

/// What a node shows, kept by the app's logic by key.
#[derive(Resource, Default)]
struct Wanted {
    nodes: Vec<(String, String)>,
    edges: Vec<(String, String)>,
}

fn set_graph(wanted: Res<Wanted>, mut graphs: Query<&mut Graph, With<PlanGraph>>) {
    let Ok(mut graph) = graphs.single_mut() else { return };
    let size = Vec2::new(240.0, 96.0);
    graph.set_if_neq(Graph {
        nodes: wanted.nodes.iter().map(|(key, _)| GraphNode::new(key.clone(), size)).collect(),
        edges: wanted.edges.iter().map(|(from, to)| GraphEdge::new(from.clone(), to.clone())).collect(),
    });
}

/// Draws a node's card in a new box; a card already drawn is updated in place by the card's own system.
fn fill_boxes(boxes: Query<(Entity, &GraphNodeBox), Added<GraphNodeBox>>, wanted: Res<Wanted>, mut commands: Commands) {
    for (entity, node) in &boxes {
        let title = wanted.nodes.iter().find(|(key, _)| *key == node.key).map_or("", |(_, title)| title.as_str());
        commands.spawn_scene(card(&node.key, title)).insert((MyCard(node.key.clone()), ChildOf(entity)));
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
            .add_plugins((UiPlugin, GraphExample));
        settle(&mut app);
        app
    }

    fn settle(app: &mut App) {
        for _ in 0..3 {
            app.update();
        }
    }

    /// Each card's key and the entity of the box it is drawn in.
    fn cards(app: &mut App) -> Vec<(String, Entity)> {
        let world = app.world_mut();
        let mut cards: Vec<_> =
            world.query::<(&MyCard, &ChildOf)>().iter(world).map(|(c, p)| (c.0.clone(), p.parent())).collect();
        cards.sort();
        cards
    }

    #[test]
    fn a_card_is_drawn_in_each_node_and_kept_when_the_graph_grows() {
        let mut app = headless();
        let before = cards(&mut app);
        assert_eq!(before.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["build", "plan", "ship", "test"]);

        let mut wanted = app.world_mut().resource_mut::<Wanted>();
        wanted.nodes[0].1 = "Plan it all".into();
        wanted.nodes.push(("docs".into(), "Write it up".into()));
        wanted.edges.push(("ship".into(), "docs".into()));
        settle(&mut app);
        let after = cards(&mut app);
        assert_eq!(after.len(), 5);
        assert!(before.iter().all(|card| after.contains(card)), "the boxes and cards there are kept");
        let world = app.world_mut();
        let mut titles: Vec<String> =
            world.query_filtered::<&Text, With<CardTitle>>().iter(world).map(|t| t.0.clone()).collect();
        titles.sort();
        assert_eq!(titles, ["Build it", "Plan it all", "Ship", "Test it", "Write it up"]);
    }
}
