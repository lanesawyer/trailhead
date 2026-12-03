//! A binary's apps kept in one list, given to the shell it runs and to the test that builds that shell.

use bevy::prelude::*;
use trailhead_shell::testing::headless;
use trailhead_shell::{AppId, Apps, Manifest, ShellApp, ShellPlugin};
use trailhead_ui::Icon;

/// An app that does nothing, named `id`.
struct Named(AppId);

impl ShellApp for Named {
    fn manifest(&self) -> Manifest {
        Manifest { id: self.0, name: self.0.0, icon: Icon::Flag }
    }

    fn build(&self, _: &mut App) {}
}

// region: list
/// Every app this binary holds, in the order the rail shows them.
pub fn apps() -> Vec<Box<dyn ShellApp>> {
    vec![Box::new(Named(AppId("notes"))), Box::new(Named(AppId("maps")))]
}
// endregion: list

#[test]
fn every_listed_app_is_in_the_shell_once_in_the_lists_order() {
    // region: test
    let shell = headless(apps().into_iter().fold(ShellPlugin::new(), ShellPlugin::with));
    let held: Vec<AppId> = shell.world().resource::<Apps>().iter().map(|m| m.id).collect();
    assert_eq!(held, apps().iter().map(|a| a.manifest().id).collect::<Vec<_>>());
    // endregion: test
}
