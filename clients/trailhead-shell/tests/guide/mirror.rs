//! An app that reads the mirrored tasks and projects.

use bevy::prelude::*;
use serde_json::json;
use trailhead_shell::connection::Connection;
use trailhead_shell::fixture::{project_json, task_json};
use trailhead_shell::sync::Snapshot;
use trailhead_shell::testing::{fill, headless, set_connection};
use trailhead_shell::{Manifest, ShellApp, ShellPlugin};
use trailhead_ui::Icon;

use crate::MY_APP;

struct Reader;

impl ShellApp for Reader {
    fn manifest(&self) -> Manifest {
        Manifest { id: MY_APP, name: "Reader", icon: Icon::Eye }
    }

    fn build(&self, app: &mut App) {
        app.init_resource::<Seen>().add_systems(Update, rebuild);
    }
}

// region: rows
use trailhead_shell::mirror::{Mirrored, rows};
use trailhead_shell::model::{Project, Task};

/// What the app last read from the mirror.
#[derive(Resource, Default)]
struct Seen {
    titles: Vec<String>,
    projects: Vec<String>,
}

fn rebuild(tasks: Query<&Mirrored<Task>>, projects: Query<&Mirrored<Project>>, mut seen: ResMut<Seen>) {
    let tasks: Vec<Task> = rows(&tasks); // a clone of every task in the mirror
    seen.titles = tasks.into_iter().map(|task| task.title).collect();
    seen.projects = projects.iter().map(|project| project.0.name.clone()).collect();
}
// endregion: rows

#[test]
fn the_app_reads_what_the_sync_put_in_the_mirror() {
    let mut app = headless(ShellPlugin::new().with(Reader));
    set_connection(&mut app, Connection::Live);
    let projects = vec![project_json(json!({"id": "p1", "key": "HOME", "name": "Home"}))];
    let tasks = vec![task_json(json!({"id": "t1", "key": "HOME-1", "title": "Water the plants"}))];
    fill(&mut app, Snapshot { at: 1, projects, tasks, ..default() });
    let seen = app.world().resource::<Seen>();
    assert_eq!(
        (seen.titles.as_slice(), seen.projects.as_slice()),
        (["Water the plants".to_string()].as_slice(), ["Home".to_string()].as_slice())
    );
}
