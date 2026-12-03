//! Writing to UI components only when the value differs.
//!
//! Chrome that follows the window or a frame is synced every frame, and a plain write through `Mut` marks the
//! component changed even when it lands the same value. A changed `Node` sends its whole tree back through layout and
//! a changed `Text` back through shaping, so a sync that always writes keeps the UI laying itself out when nothing on
//! screen has moved.
//!
//! Ported from bevy-data-explorer's `widgets/patch.rs`.

use bevy::prelude::*;

/// Apply `edit` to a copy of the node and store it only if it came out different.
pub fn patch_node(mut node: Mut<Node>, edit: impl FnOnce(&mut Node)) {
    let mut next = node.clone();
    edit(&mut next);
    node.set_if_neq(next);
}

/// Show or hide one entity's node, if it has one.
pub fn set_display(nodes: &mut Query<&mut Node>, entity: Entity, shown: bool) {
    if let Ok(node) = nodes.get_mut(entity) {
        patch_node(node, |node| node.display = display(shown));
    }
}

/// The display of a node that is `shown` or not.
pub fn display(shown: bool) -> Display {
    if shown { Display::Flex } else { Display::None }
}

/// Set a text's string, leaving it untouched if it already reads that.
pub fn set_text(mut text: Mut<Text>, wanted: &str) {
    if text.0 != wanted {
        text.0 = wanted.to_string();
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    /// Whether `entity`'s `T` was written after `tick`.
    fn written_since<T: Component>(world: &mut World, entity: Entity, tick: bevy::ecs::change_detection::Tick) -> bool {
        let now = world.change_tick();
        world.entity(entity).get_ref::<T>().unwrap().last_changed().is_newer_than(tick, now)
    }

    #[test]
    fn a_node_or_text_is_written_only_when_it_comes_out_different() {
        let mut world = World::new();
        let entity = world.spawn((Node { width: px(10), ..default() }, Text::new("same"))).id();
        let tick = world.change_tick();
        world.increment_change_tick();

        world
            .run_system_once(move |mut nodes: Query<&mut Node>, mut texts: Query<&mut Text>| {
                patch_node(nodes.get_mut(entity).unwrap(), |node| node.width = px(10));
                set_text(texts.get_mut(entity).unwrap(), "same");
                set_display(&mut nodes, entity, true);
            })
            .unwrap();
        assert!(!written_since::<Node>(&mut world, entity, tick), "the same node isn't written");
        assert!(!written_since::<Text>(&mut world, entity, tick), "the same words aren't written");

        world
            .run_system_once(move |mut nodes: Query<&mut Node>, mut texts: Query<&mut Text>| {
                patch_node(nodes.get_mut(entity).unwrap(), |node| node.width = px(20));
                set_text(texts.get_mut(entity).unwrap(), "new");
            })
            .unwrap();
        assert!(written_since::<Node>(&mut world, entity, tick));
        assert!(written_since::<Text>(&mut world, entity, tick));
        assert_eq!(world.get::<Node>(entity).unwrap().width, px(20));
        assert_eq!(world.get::<Text>(entity).unwrap().0, "new");
    }

    #[test]
    fn set_display_hides_and_shows_one_node_and_leaves_an_entity_without_one_alone() {
        let mut world = World::new();
        let entity = world.spawn(Node::default()).id();
        let bare = world.spawn_empty().id();
        let shown = |world: &mut World, shown: bool| {
            world.run_system_once(move |mut nodes: Query<&mut Node>| set_display(&mut nodes, entity, shown)).unwrap();
            world.get::<Node>(entity).unwrap().display
        };
        assert_eq!(shown(&mut world, false), Display::None);
        assert_eq!(shown(&mut world, true), Display::Flex);
        world.run_system_once(move |mut nodes: Query<&mut Node>| set_display(&mut nodes, bare, false)).unwrap();
        assert!(world.get::<Node>(bare).is_none());
    }
}
