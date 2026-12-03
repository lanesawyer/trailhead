//! An app that keeps snoozes of its own in the app data store, and reads a connector's pull requests.

use bevy::prelude::*;
use serde_json::json;
use trailhead_shell::fixture::record_json;
use trailhead_shell::testing::{fill_records, headless};
use trailhead_shell::{Manifest, ShellApp, ShellPlugin};
use trailhead_ui::Icon;

use crate::MY_APP;

// region: collections
use serde::{Deserialize, Serialize};
use trailhead_shell::records::Collections;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Snooze {
    pub item: String,
    pub until: Option<jiff::Timestamp>,
}
// endregion: collections

struct Snoozer;

impl ShellApp for Snoozer {
    fn manifest(&self) -> Manifest {
        Manifest { id: MY_APP, name: "Snoozer", icon: Icon::Bell }
    }

    fn build(&self, app: &mut App) {
        app.init_resource::<Snoozed>().add_systems(Update, rows);
    }

    // region: collections-fn
    fn collections(&self) -> Collections {
        Collections::declared(include_str!("../collections.toml")).keep::<Snooze>("snoozes")
    }
    // endregion: collections-fn
}

// region: rows
use trailhead_shell::records::{Record, RecordMirror};

/// What the app last read: whether the snoozes have loaded, and each one's id, key, version and item.
#[derive(Resource, Default)]
struct Snoozed {
    loaded: bool,
    rows: Vec<(uuid::Uuid, Option<String>, i64, String)>,
}

fn rows(snoozes: Query<&Record<Snooze>>, mirror: Option<Res<RecordMirror>>, mut snoozed: ResMut<Snoozed>) {
    snoozed.loaded = mirror.is_some_and(|m| m.loaded(MY_APP, "snoozes"));
    snoozed.rows = snoozes.iter().map(|s| (s.id, s.key.clone(), s.version, s.data.item.clone())).collect();
}
// endregion: rows

#[test]
fn the_snoozes_are_read_from_the_mirror_once_loaded() {
    let mut app = headless(ShellPlugin::new().with(Snoozer));
    assert!(!app.world().resource::<Snoozed>().loaded, "not loaded yet");
    let snooze =
        record_json(json!({"id": "n1", "key": "HOME-1", "data": {"item": "HOME-1", "until": null}, "version": 2}));
    fill_records(&mut app, MY_APP, vec![("snoozes", vec![snooze])]);
    let snoozed = app.world().resource::<Snoozed>();
    assert!(snoozed.loaded);
    let rows: Vec<_> =
        snoozed.rows.iter().map(|(_, key, version, item)| (key.as_deref(), *version, item.as_str())).collect();
    assert_eq!(rows, [(Some("HOME-1"), 2, "HOME-1")]);
}
