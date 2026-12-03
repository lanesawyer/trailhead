//! An app that keeps a count and a draft in the `LocalStore`.

use bevy::prelude::*;
use trailhead_shell::testing::headless;
use trailhead_shell::{AppObservers, LocalStore, Manifest, ShellApp, ShellPlugin};
use trailhead_ui::Icon;

use crate::MY_APP;

struct Counter;

#[derive(Resource)]
struct Presses(u32);

#[derive(Event)]
struct Press;

#[derive(Event)]
struct SendDraft;

impl ShellApp for Counter {
    fn manifest(&self) -> Manifest {
        Manifest { id: MY_APP, name: "Counter", icon: Icon::Flag }
    }

    // region: store
    fn build(&self, app: &mut App) {
        let kept: u32 = app.world().resource::<LocalStore>().get(MY_APP, "presses").unwrap_or_default();
        app.insert_resource(Presses(kept)).add_background_observer(count_press).add_background_observer(send_draft);
    }
    // endregion: store
}

// region: store
/// Keeps the count, when it changes.
fn count_press(_: On<Press>, mut presses: ResMut<Presses>, mut store: ResMut<LocalStore>) {
    presses.0 += 1;
    store.set(MY_APP, "presses", presses.0);
}

/// A draft sent is no longer kept.
fn send_draft(_: On<SendDraft>, mut store: ResMut<LocalStore>) {
    store.remove(MY_APP, "draft");
}
// endregion: store

#[test]
fn the_count_is_kept_for_the_next_shell_and_a_sent_draft_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let shell = || ShellPlugin::new().with(Counter).store_in(dir.path().to_path_buf());
    let mut first = headless(shell());
    first.world_mut().resource_mut::<LocalStore>().set(MY_APP, "draft", "Dear vet,");
    first.world_mut().trigger(Press);
    first.world_mut().trigger(Press);
    first.update();
    drop(first);

    let mut second = headless(shell());
    assert_eq!(second.world().resource::<Presses>().0, 2);
    assert_eq!(second.world().resource::<LocalStore>().get::<String>(MY_APP, "draft").as_deref(), Some("Dear vet,"));
    second.world_mut().trigger(SendDraft);
    assert_eq!(second.world().resource::<LocalStore>().get::<String>(MY_APP, "draft"), None);
}
