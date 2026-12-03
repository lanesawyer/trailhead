//! An app that renames a task where its title is shown: an inline text's edit sent as a command, and the answer shown
//! beside it.

use bevy::prelude::*;
use trailhead_shell::{AppObservers, Manifest, ShellApp};
use trailhead_ui::Icon;

struct Titles;

impl ShellApp for Titles {
    fn manifest(&self) -> Manifest {
        Manifest { id: crate::MY_APP, name: "Titles", icon: Icon::Pencil }
    }

    fn build(&self, app: &mut App) {
        app.add_systems(Update, finish);
    }

    fn build_ui(&self, app: &mut App) {
        app.add_app_observer(crate::MY_APP, on_inline_edited);
    }
}

// region: submit
use trailhead_shell::client::http::{Call, TaskUpdate};
use trailhead_shell::commands::{CommandDone, Outcome, Request, Submit};
use trailhead_shell::model::TaskKey;
use trailhead_ui::{InlineEdited, InlineText};

/// On an `inline_text` showing a task's title: the task, the version shown, and the title before the edit in flight.
#[derive(Component)]
struct TitleOf {
    key: String,
    version: i64,
    old: String,
}

fn on_inline_edited(edited: On<InlineEdited>, mut mine: Query<&mut TitleOf>, mut submit: MessageWriter<Submit>) {
    let Ok(mut title) = mine.get_mut(edited.entity) else { return };
    title.old = edited.old.clone();
    let update = TaskUpdate { title: Some(edited.new.trim().to_string()), ..Default::default() };
    let request = Request::new(Call::UpdateTask { key: TaskKey(title.key.clone()), update }, Some(title.version));
    submit.write(Submit { source: edited.entity, request });
}

fn finish(mut done: MessageReader<CommandDone>, mut texts: Query<(&mut InlineText, &TitleOf)>) {
    for d in done.read() {
        let Ok((mut text, title)) = texts.get_mut(d.source) else { continue };
        match &d.outcome {
            Outcome::Ok { .. } => text.confirm(),
            other => text.fail(title.old.clone(), describe(other)),
        }
    }
}

/// An outcome in words a person can act on.
fn describe(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Ok { .. } => String::new(),
        Outcome::Conflict { message, .. } => format!("It changed since you opened it ({message})."),
        Outcome::Forbidden(message) => format!("Not allowed: {message}"),
        Outcome::RateLimited { message, .. } => format!("Slow down ({message})."),
        Outcome::Failed(message) => message.clone(),
    }
}
// endregion: submit

mod tests {
    use bevy::prelude::*;
    use serde_json::json;
    use trailhead_shell::ShellPlugin;
    use trailhead_ui::{InlineEdited, InlineText, inline_text};

    use super::{TitleOf, Titles};

    // region: test
    use trailhead_shell::commands::{Method, Outcome};
    use trailhead_shell::connection::Connection;
    use trailhead_shell::fixture::{project_json, task_json};
    use trailhead_shell::sync::Snapshot;
    use trailhead_shell::testing::{Other, answer, fill, sent, set_connection, windowed};
    // endregion: test

    /// Spawns an inline text showing task `HOME-1`'s title.
    fn spawn_title(app: &mut App) -> Entity {
        let title = TitleOf { key: "HOME-1".into(), version: 3, old: String::new() };
        let entity =
            app.world_mut().commands().spawn_scene(inline_text("Water plants", "Title", 1.0)).insert(title).id();
        app.update();
        entity
    }

    #[test]
    fn a_renamed_title_is_sent_as_a_patch_and_a_refusal_puts_it_back_with_why() {
        // region: test
        let mut app = windowed(ShellPlugin::new().with(Titles).with(Other));
        set_connection(&mut app, Connection::Live);
        let projects = vec![project_json(json!({"id": "p1", "key": "HOME"}))];
        let tasks = vec![task_json(json!({"id": "t1", "key": "HOME-1", "title": "Water plants"}))];
        fill(&mut app, Snapshot { at: 1, projects, tasks, ..default() });
        // A person renames the task where its title is shown.
        let title = spawn_title(&mut app);
        let (old, new) = ("Water plants".to_string(), "Water the plants".to_string());
        app.world_mut().trigger(InlineEdited { entity: title, old, new });
        let out = sent(&mut app);
        assert_eq!((out[0].request.method(), out[0].request.call.path().as_str()), (Method::Patch, "/v1/tasks/HOME-1"));
        answer(&mut app, out[0].source, Outcome::Failed("try later".into()));
        // endregion: test
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].request.if_match, Some(3));
        assert_eq!(out[0].request.call.body().unwrap()["title"], "Water the plants");
        let text = app.world().get::<InlineText>(title).unwrap();
        assert_eq!((text.value(), text.error()), ("Water plants", "try later"));
    }
}
