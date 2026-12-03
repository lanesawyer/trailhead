//! An app that raises a notification of its own, and resolves it once the person has dealt with it.

use bevy::prelude::*;
use trailhead_shell::commands::Method;
use trailhead_shell::connection::Connection;
use trailhead_shell::testing::{headless, sent, set_connection};
use trailhead_shell::{AppObservers, Manifest, ShellApp, ShellPlugin};
use trailhead_ui::Icon;

use crate::MY_APP;

struct Due;

impl ShellApp for Due {
    fn manifest(&self) -> Manifest {
        Manifest { id: MY_APP, name: "Due", icon: Icon::Calendar }
    }

    fn build(&self, app: &mut App) {
        app.add_background_observer(tell_due).add_background_observer(dealt_with);
    }
}

/// Three things fell due today.
#[derive(Event)]
struct DueToday;

/// The person dealt with what was due.
#[derive(Event)]
struct AllDone;

// region: notify
use trailhead_shell::notifications::{Notify, ResolveNotifications};

fn tell_due(_: On<DueToday>, mut commands: Commands) {
    commands.trigger(
        Notify::new(MY_APP, "ticklist.due", "Three are due today")
            .body("Pay the rent, call the vet, water the plants.")
            .subject("due-today")
            .link("Open the list", "https://example.com/list"),
    );
}

/// Later, when the thing no longer needs the person, wherever they dealt with it.
fn dealt_with(_: On<AllDone>, mut commands: Commands) {
    commands.trigger(ResolveNotifications { source: MY_APP, subject: "due-today".into() });
}
// endregion: notify

#[test]
fn a_notification_is_raised_and_resolved_as_commands() {
    let mut app = headless(ShellPlugin::new().with(Due));
    set_connection(&mut app, Connection::Live);
    app.world_mut().trigger(DueToday);
    app.update();
    let out = sent(&mut app);
    assert_eq!(
        out.iter().map(|s| (s.request.method(), s.request.call.path())).collect::<Vec<_>>(),
        [(Method::Post, "/v1/notifications".to_string())]
    );
    let body = out[0].request.call.body().unwrap();
    assert_eq!((body["source"].as_str(), body["subject"].as_str()), (Some("my_app"), Some("due-today")));

    app.world_mut().trigger(AllDone);
    app.update();
    let out = sent(&mut app);
    assert_eq!(out.iter().map(|s| s.request.call.path()).collect::<Vec<_>>(), ["/v1/notifications/resolve"]);
}
