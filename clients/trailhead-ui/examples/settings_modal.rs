//! A settings modal: a gear opens it, and its body is filled once, when `ModalSlots` arrives, with a section per group
//! of settings. Settings fixed at spawn are spawned into the section's `rows`; a list that follows data (one toggle
//! per project) is kept there by `Keyed`, so the modal is never redrawn.
//!
//! `cargo run -p trailhead-ui --example settings_modal`

// region: recipe
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use trailhead_ui::{Keyed, Modal, ModalSlots, open_modal, select, setting, setting_toggle, spawn_settings_section};
// endregion: recipe

use trailhead_ui::{ButtonKind, Icon, ModalClosed, Picked, Theme, ThemePlugin, UiPlugin, space, tool_button};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, SettingsExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .run();
}

/// The example's state, its gear and its modal.
struct SettingsExample;

impl Plugin for SettingsExample {
    fn build(&self, app: &mut App) {
        let project = |key: &str, label: &str| Shown { key: key.into(), label: label.into(), shown: true };
        app.insert_resource(ProjectsShown(vec![project("home", "Home"), project("work", "Work")]))
            .init_resource::<Toggles>()
            .init_resource::<SortedBy>()
            .add_observer(on_gear)
            .add_observer(on_toggle)
            .add_observer(on_sort)
            .add_observer(set_shown)
            .add_observer(forget_toggles)
            .add_systems(Startup, spawn_gear)
            .add_systems(Update, (fill, sync_toggles).chain().before(trailhead_ui::UiPlace));
    }
}

fn spawn_gear(mut commands: Commands) {
    let bar = commands.spawn(Node { padding: UiRect::all(px(space::PANEL_INSET)), ..default() }).id();
    commands
        .spawn_scene(tool_button(Icon::Settings, "Settings", ButtonKind::Normal))
        .insert((SettingsButton, ChildOf(bar)));
}

/// The projects and whether each is shown: the app's own data, which the toggles follow.
#[derive(Resource, Default)]
struct ProjectsShown(Vec<Shown>);

/// Show or hide a project. The toggles trigger it; a test can trigger it with no modal.
#[derive(Event, Debug, Clone)]
struct SetShown {
    key: String,
    shown: bool,
}

fn set_shown(set: On<SetShown>, mut projects: ResMut<ProjectsShown>) {
    if let Some(project) = projects.0.iter_mut().find(|p| p.key == set.key) {
        project.shown = set.shown;
    }
}

/// Which sort was picked, by its place in the select.
#[derive(Resource, Default)]
struct SortedBy(usize);

fn on_sort(pick: On<Picked>, selects: Query<(), With<SortSelect>>, mut sorted: ResMut<SortedBy>) {
    if selects.contains(pick.entity) {
        sorted.0 = pick.index;
    }
}

/// The modal's toggles went with it: the next one starts with none.
fn forget_toggles(_: On<ModalClosed>, mut kept: ResMut<Toggles>) {
    kept.0.forget();
}

// region: recipe
/// The settings modal.
#[derive(Component)]
pub struct SettingsModal;

impl Modal for SettingsModal {
    fn title(&self) -> String {
        "My app settings".into()
    }
}

/// The gear that opens it (a `tool_button(Icon::Settings, "Settings", ButtonKind::Plain)` in the sidebar's footer).
#[derive(Component)]
pub struct SettingsButton;

/// The dropdown for how the list is sorted.
#[derive(Component, Clone, Default)]
struct SortSelect;

/// The box the project toggles are kept in.
#[derive(Component)]
struct ProjectToggles;

/// On a toggle: the key of the project it shows or hides.
#[derive(Component, Clone, Default)]
struct ProjectToggle(String);

/// One project's toggle, by key: its label and whether it is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub key: String,
    pub label: String,
    pub shown: bool,
}

#[derive(Resource, Default)]
struct Toggles(Keyed<Shown>);

fn on_gear(
    activate: On<Activate>,
    gear: Query<(), With<SettingsButton>>,
    open: Query<(), With<SettingsModal>>,
    mut commands: Commands,
) {
    if gear.contains(activate.entity) && open.is_empty() {
        open_modal(&mut commands, SettingsModal);
    }
}

/// Fills a new modal: a section of fixed settings, and one whose toggles follow the projects.
fn fill(new: Query<&ModalSlots, (With<SettingsModal>, Added<ModalSlots>)>, mut commands: Commands) {
    for slots in &new {
        let list = spawn_settings_section(&mut commands, "List");
        commands.entity(list.section).insert(ChildOf(slots.body));
        let sorts = vec!["Due date".to_string(), "Priority".to_string()];
        let control = bsn_list! { @select(sorts, Some(0), 8) SortSelect };
        let sort = setting("Sort by", "How the list orders what is due.", control);
        commands.spawn_scene(sort).insert(ChildOf(list.rows));

        let projects = spawn_settings_section(&mut commands, "Projects shown");
        commands.entity(projects.section).insert(ChildOf(slots.body));
        commands.entity(projects.rows).insert(ProjectToggles);
    }
}

/// One toggle per project, kept by key while the modal is open (forget `Toggles` on `ModalClosed`).
fn sync_toggles(
    wanted: Res<ProjectsShown>,
    rows: Query<Entity, With<ProjectToggles>>,
    mut kept: ResMut<Toggles>,
    mut commands: Commands,
) {
    let Ok(rows) = rows.single() else { return };
    let wanted = [(rows, wanted.0.iter().map(|p| (p.key.clone(), p.clone())).collect::<Vec<_>>())];
    kept.0.sync(
        &mut commands,
        &wanted,
        |commands, _, p| {
            let own = bsn! { ProjectToggle({ p.key.clone() }) };
            commands.spawn_scene(setting_toggle(p.label.clone(), "", p.shown, own)).id()
        },
        // A switch keeps its own state, which is the one that was just written.
        |_, _, _| {},
    );
}

fn on_toggle(change: On<ValueChange<bool>>, toggles: Query<&ProjectToggle>, mut commands: Commands) {
    if let Ok(ProjectToggle(key)) = toggles.get(change.source) {
        commands.trigger(SetShown { key: key.clone(), shown: change.value });
    }
}
// endregion: recipe

#[cfg(test)]
mod tests {
    use trailhead_ui::{ModalRoot, SettingWords};

    use super::*;

    /// The example under `MinimalPlugins`, with what the kit's scenes need and no window.
    fn headless() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_message::<bevy::window::RequestRedraw>()
            .add_plugins((UiPlugin, SettingsExample));
        settle(&mut app);
        app
    }

    fn settle(app: &mut App) {
        for _ in 0..4 {
            app.update();
        }
    }

    fn press<M: Component>(app: &mut App) {
        let world = app.world_mut();
        let entity = world.query_filtered::<Entity, With<M>>().iter(world).next().expect("something to press");
        world.trigger(Activate { entity });
        settle(app);
    }

    /// The labels of the settings shown, in no particular order, and the toggles' entities by key.
    fn shown(app: &mut App) -> (Vec<String>, Vec<(String, Entity)>) {
        let world = app.world_mut();
        let mut labels: Vec<String> = world.query::<&SettingWords>().iter(world).map(|w| w.label.clone()).collect();
        labels.sort();
        let mut toggles: Vec<(String, Entity)> =
            world.query::<(Entity, &ProjectToggle)>().iter(world).map(|(e, t)| (t.0.clone(), e)).collect();
        toggles.sort();
        (labels, toggles)
    }

    #[test]
    fn the_gear_opens_the_settings_and_the_toggles_follow_the_projects() {
        let mut app = headless();
        press::<SettingsButton>(&mut app);
        let (labels, toggles) = shown(&mut app);
        assert_eq!(labels, ["Home", "Sort by", "Work"]);
        assert_eq!(toggles.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["home", "work"]);

        let work = toggles[1].1;
        app.world_mut().trigger(ValueChange { source: work, value: false, is_final: true });
        app.world_mut().flush();
        assert!(!app.world().resource::<ProjectsShown>().0[1].shown);

        let sort = {
            let world = app.world_mut();
            world.query_filtered::<Entity, With<SortSelect>>().single(world).unwrap()
        };
        app.world_mut().trigger(Picked { entity: sort, index: 1 });
        assert_eq!(app.world().resource::<SortedBy>().0, 1);

        let added = Shown { key: "garden".into(), label: "Garden".into(), shown: true };
        app.world_mut().resource_mut::<ProjectsShown>().0.push(added);
        settle(&mut app);
        let (labels, after) = shown(&mut app);
        assert_eq!(labels, ["Garden", "Home", "Sort by", "Work"]);
        assert!(after.contains(&toggles[0]) && after.contains(&toggles[1]), "the toggles there are kept");
    }

    #[test]
    fn the_gear_opens_one_modal_and_a_reopened_one_is_filled_again() {
        let mut app = headless();
        press::<SettingsButton>(&mut app);
        press::<SettingsButton>(&mut app);
        let world = app.world_mut();
        let modal = world.query_filtered::<Entity, With<ModalRoot>>().single(world).unwrap();
        world.trigger(bevy::ui_widgets::RequestClose { source: modal });
        settle(&mut app);
        assert_eq!(shown(&mut app).1.len(), 0, "the modal is closed");
        press::<SettingsButton>(&mut app);
        assert_eq!(shown(&mut app).1.len(), 2);
    }
}
