//! An app with two views, a sub-state of `ActiveApp` the shell remembers.

use bevy::prelude::*;
use trailhead_shell::testing::{OTHER, Other, show, windowed};
use trailhead_shell::{ActiveApp, Manifest, ShellApp, ShellPlugin};
use trailhead_ui::Icon;

use crate::MY_APP;

/// An app whose list and detail are views.
struct Views;

/// The list view's page.
#[derive(Component)]
struct ListPage;

fn spawn_list(mut commands: Commands) {
    commands.spawn((ListPage, Node::default()));
}

fn despawn_list(mut commands: Commands, pages: Query<Entity, With<ListPage>>) {
    for page in &pages {
        commands.entity(page).despawn();
    }
}

// region: view
use serde::{Deserialize, Serialize};
use trailhead_shell::RememberView;

#[derive(SubStates, Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[source(ActiveApp = ActiveApp(MY_APP))]
pub enum View {
    #[default]
    List,
    Detail,
}

impl ShellApp for Views {
    fn manifest(&self) -> Manifest {
        Manifest { id: MY_APP, name: "Views", icon: Icon::Kanban }
    }

    /// In `build`, so it holds headless too.
    fn build(&self, app: &mut App) {
        app.add_remembered_view::<View>(MY_APP);
    }

    fn build_ui(&self, app: &mut App) {
        app.add_systems(OnEnter(View::List), spawn_list).add_systems(OnExit(View::List), despawn_list);
    }
}
// endregion: view

fn view(app: &App) -> Option<View> {
    app.world().get_resource::<State<View>>().map(|s| *s.get())
}

fn lists(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query::<&ListPage>().iter(world).count()
}

#[test]
fn the_view_comes_back_after_a_switch_and_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let shell = || ShellPlugin::new().with(Views).with(Other).store_in(dir.path().to_path_buf());
    let mut app = windowed(shell());
    assert_eq!((view(&app), lists(&mut app)), (Some(View::List), 1));

    app.world_mut().resource_mut::<NextState<View>>().set(View::Detail);
    show(&mut app, MY_APP);
    assert_eq!((view(&app), lists(&mut app)), (Some(View::Detail), 0));
    show(&mut app, OTHER);
    assert_eq!(view(&app), None, "leaving the app leaves its view");
    show(&mut app, MY_APP);
    assert_eq!(view(&app), Some(View::Detail));
    drop(app);

    let mut again = windowed(shell());
    show(&mut again, MY_APP);
    assert_eq!((view(&again), lists(&mut again)), (Some(View::Detail), 0));
}
