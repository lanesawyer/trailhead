//! Which projects have a peak on the range, and the filter over the map that shows or hides them.
//!
//! Every active project can have a peak. One the factory works (its metadata names a repo) or has a run, a sandbox or
//! a parked task on is shown until a person hides it; any other is hidden until a person shows it. A person's choices are kept in
//! Lookout's part of the shell's [`LocalStore`], so the range comes back as it was left.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use bevy::ui::Checked;
use bevy::ui_widgets::ValueChange;
use trailhead_model::{Project, ProjectStatus, Task};
use trailhead_shell::LocalStore;
use trailhead_shell::mirror::Mirrored;

use super::PeakPart;
use super::range::Range;
use crate::LOOKOUT;
use crate::factory::{Campsite, Run, project_of};
use crate::map::MapTools;
use crate::widgets::{Icon, Keyed, size, spawn_icon_menu, text_dim, toggle_switch};

/// Where the choices are kept in Lookout's part of the [`LocalStore`].
pub const KEPT: &str = "map.projects";

/// What a person chose to show (`true`) or hide, by project key. A project with no choice is shown by default when
/// the factory has something to do with it.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct ProjectChoices(pub BTreeMap<String, bool>);

/// One project in the filter, and whether its peak is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRow {
    pub key: String,
    pub name: String,
    pub shown: bool,
}

/// The active projects in order of their keys, each shown as `choices` say, else if it is in `busy` or names a repo.
pub fn rows(projects: &[&Project], choices: &ProjectChoices, busy: &BTreeSet<String>) -> Vec<ProjectRow> {
    let mut rows: Vec<ProjectRow> = projects
        .iter()
        .filter(|p| p.status == ProjectStatus::Active && p.deleted_at.is_none())
        .map(|p| {
            let worked = p.repo().is_some() || busy.contains(&p.key);
            let shown = choices.0.get(&p.key).copied().unwrap_or(worked);
            ProjectRow { key: p.key.clone(), name: p.name.clone(), shown }
        })
        .collect();
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    rows
}

/// The projects as the filter lists them, and the range of the ones shown.
#[derive(Resource, Debug, Default)]
pub struct Shown {
    pub rows: Vec<ProjectRow>,
    pub range: Range,
}

impl Shown {
    pub fn keys(&self) -> Vec<String> {
        self.rows.iter().filter(|r| r.shown).map(|r| r.key.clone()).collect()
    }

    pub fn name(&self, key: &str) -> Option<&str> {
        self.rows.iter().find(|r| r.key == key).map(|r| r.name.as_str())
    }
}

/// Reads the choices kept last time, once, as Lookout starts.
pub(super) fn load_choices(store: Option<Res<LocalStore>>, mut choices: ResMut<ProjectChoices>) {
    if let Some(kept) = store.and_then(|s| s.get::<BTreeMap<String, bool>>(LOOKOUT, KEPT)) {
        choices.0 = kept;
    }
}

/// Keeps [`Shown`] from the mirrors and the choices, building the range again only when the peaks shown change.
pub(super) fn pick(
    projects: Query<&Mirrored<Project>>,
    tasks: Query<&Mirrored<Task>>,
    runs: Query<&Run>,
    campsites: Query<&Campsite>,
    choices: Res<ProjectChoices>,
    mut shown: ResMut<Shown>,
) {
    let held = campsites.iter().filter_map(|c| c.status.task.as_ref().map(|t| t.0.as_str()));
    let running: Vec<&str> = runs.iter().map(|r| r.status.task.0.as_str()).collect();
    let waiting = super::hikers::waiting(tasks.iter().map(|t| &t.0), &running, |_| false);
    let waiting = waiting.into_iter().map(|(k, _)| k);
    let busy: BTreeSet<String> =
        running.iter().copied().chain(held).chain(waiting).filter_map(project_of).map(String::from).collect();
    let projects: Vec<&Project> = projects.iter().map(|p| &p.0).collect();
    let rows = rows(&projects, &choices, &busy);
    if rows == shown.rows {
        return;
    }
    let keys: Vec<String> = rows.iter().filter(|r| r.shown).map(|r| r.key.clone()).collect();
    let regrow = keys != shown.keys();
    shown.rows = rows;
    if regrow {
        shown.range = Range::new(&keys);
    }
}

/// The filter's menu over the map.
#[derive(Component)]
pub struct FilterMenu;

/// The column in the filter's popup holding a switch per project.
#[derive(Component)]
pub(super) struct FilterRows;

/// A project's switch in the filter.
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub(super) struct ProjectToggle(pub String);

/// Spawns the filter at the start of the map's tools once they are there, and keeps a switch per project in it,
/// each on as its peak is shown.
pub(super) fn sync_filter(
    mut commands: Commands,
    tools: Query<Entity, With<MapTools>>,
    menu: Query<(), With<FilterMenu>>,
    column: Query<Entity, With<FilterRows>>,
    shown: Res<Shown>,
    mut toggles: Query<(Entity, &ProjectToggle, Has<Checked>)>,
    mut drawn: Local<(Option<Entity>, Keyed<String>)>,
) {
    let Ok(tools) = tools.single() else { return };
    if menu.is_empty() {
        let menu = spawn_icon_menu(&mut commands, Icon::Filter, "Show or hide projects' peaks");
        commands.entity(menu.root).insert((FilterMenu, PeakPart));
        commands.entity(tools).insert_children(0, &[menu.root]);
        commands.spawn_scene(text_dim("Projects on the range", size::SECONDARY)).insert(ChildOf(menu.popup));
        let rows =
            Node { flex_direction: FlexDirection::Column, row_gap: px(crate::widgets::space::ROWS), ..default() };
        commands.spawn((rows, FilterRows, ChildOf(menu.popup)));
        return;
    }
    let Ok(column) = column.single() else { return };
    if drawn.0 != Some(column) {
        drawn.1.forget();
        drawn.0 = Some(column);
    }
    let wanted: Vec<(String, String)> = shown.rows.iter().map(|r| (r.key.clone(), r.name.clone())).collect();
    let on: BTreeMap<&str, bool> = shown.rows.iter().map(|r| (r.key.as_str(), r.shown)).collect();
    drawn.1.sync(
        &mut commands,
        &[(column, wanted)],
        |c, key, name| {
            let key = key.to_string();
            let checked = on.get(key.as_str()).copied().unwrap_or(false);
            c.spawn_scene(toggle_switch(format!("{name} {key}"), checked, bsn! { ProjectToggle({ key }) })).id()
        },
        |_, _, _| {},
    );
    for (switch, ProjectToggle(key), checked) in &mut toggles {
        match on.get(key.as_str()) {
            Some(true) if !checked => {
                commands.entity(switch).insert(Checked);
            }
            Some(false) if checked => {
                commands.entity(switch).remove::<Checked>();
            }
            _ => {}
        }
    }
}

/// A switch flipped: the person's choice for its project, kept for next time.
pub(super) fn on_toggle(
    change: On<ValueChange<bool>>,
    toggles: Query<&ProjectToggle>,
    mut choices: ResMut<ProjectChoices>,
    store: Option<ResMut<LocalStore>>,
) {
    let Ok(ProjectToggle(key)) = toggles.get(change.source) else { return };
    if choices.0.get(key) == Some(&change.value) {
        return;
    }
    choices.0.insert(key.clone(), change.value);
    if let Some(mut store) = store {
        store.set(LOOKOUT, KEPT, &choices.0);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use trailhead_shell::fixture;

    use super::*;

    fn project(key: &str, repo: Option<&str>, status: &str) -> Project {
        let metadata = repo.map_or(json!({}), |r| json!({"factory": {"repo": r}}));
        fixture::project(json!({"key": key, "name": format!("{key} name"), "metadata": metadata, "status": status}))
    }

    #[test]
    fn the_factorys_projects_are_shown_and_the_rest_hidden_until_a_person_says_otherwise() {
        let all = [
            project("TRAIL", Some("o/trailhead"), "active"),
            project("SHOP", None, "active"),
            project("OPS", None, "active"),
            project("OLD", Some("o/old"), "archived"),
        ];
        let refs: Vec<&Project> = all.iter().collect();
        let busy: BTreeSet<String> = ["OPS".to_string()].into();
        let got = rows(&refs, &ProjectChoices::default(), &busy);
        let shown: Vec<(&str, bool)> = got.iter().map(|r| (r.key.as_str(), r.shown)).collect();
        assert_eq!(shown, [("OPS", true), ("SHOP", false), ("TRAIL", true)], "archived ones are not listed");

        let choices = ProjectChoices([("TRAIL".to_string(), false), ("SHOP".to_string(), true)].into());
        let got = rows(&refs, &choices, &busy);
        let shown: Vec<(&str, bool)> = got.iter().map(|r| (r.key.as_str(), r.shown)).collect();
        assert_eq!(shown, [("OPS", true), ("SHOP", true), ("TRAIL", false)]);
    }
}
