//! The example app: the reference a new app is copied from, and the second app that proves the shell's contract.
//!
//! It is one page with a button that counts its presses. The count is the app's logic ([`Presses`], changed by the
//! [`Press`] event, which runs headless); the page ([`Example::build_ui`]) is spawned on entering the app, despawned
//! on leaving it, and its count line is updated in place. The count is kept in the [`LocalStore`], so it outlives a
//! switch to another app and a restart of the shell. Its page in the shell's settings ([`COUNT_SETTINGS`]) resets it.
//! Every [`MILESTONE`]th press raises a notification ([`Notify`]) about the count, and resetting it resolves what was
//! raised ([`ResolveNotifications`]): how an app tells a person something.
//!
//! Under the count it keeps a short list of notes in the app data store ([`notes`]): declared in `collections.toml`,
//! mirrored by the shell, added to and removed from through the shell's commands. How an app keeps data of its own.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use trailhead_shell::notifications::{Notify, ResolveNotifications};
use trailhead_shell::records::Collections;
use trailhead_shell::settings::{PageId, SettingsPage};
use trailhead_shell::{ActiveApp, AppId, AppObservers, LocalStore, Manifest, ShellApp};

use crate::notes::{COLLECTIONS, NOTES, Note, NotesPlugin, NotesUiPlugin, spawn_notes};

pub mod notes;
use trailhead_ui::{
    BesideRail, ButtonKind, Icon, Surface, beside_rail, button, set_text, setting, size, space, text, text_dim,
};

/// The example app's id.
pub const EXAMPLE: AppId = AppId("example");

/// Where the count is kept in the [`LocalStore`].
const PRESSES: &str = "presses";

/// Every this many presses, the app raises a notification.
pub const MILESTONE: u32 = 10;

/// What the app's notifications are about, to resolve them by.
const COUNT_SUBJECT: &str = "count";

// region: settings
/// The app's page in the shell's settings: `OpenSettings { page: Some(COUNT_SETTINGS) }` opens it.
pub const COUNT_SETTINGS: PageId = PageId::new(EXAMPLE, "count");
// endregion: settings

/// The example app, to give to `ShellPlugin::with`.
pub struct Example;

/// How many times a person has pressed the page's button, across restarts.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Presses(pub u32);

/// A person pressed the button. The page triggers it; a test can trigger it with no page.
#[derive(Event, Debug, Clone, Copy)]
pub struct Press;

/// Sets the count back to nothing. The settings page triggers it; a test can trigger it with no page.
#[derive(Event, Debug, Clone, Copy)]
pub struct ResetCount;

/// The page's root, present only while the app is shown.
#[derive(Component)]
pub struct ExamplePage;

/// The line that says how many times the button was pressed.
#[derive(Component)]
struct CountLine;

/// The page's button.
#[derive(Component)]
struct PressButton;

// region: settings
/// The settings page's button.
#[derive(Component, Clone, Default)]
struct ResetButton;
// endregion: settings

impl ShellApp for Example {
    fn manifest(&self) -> Manifest {
        Manifest { id: EXAMPLE, name: "Example", icon: Icon::Flag }
    }

    /// The logic hears its own events whichever app is shown, so a press counts while another app is.
    fn build(&self, app: &mut App) {
        let kept = app.world().resource::<LocalStore>().get(EXAMPLE, PRESSES).unwrap_or_default();
        app.insert_resource(Presses(kept))
            .add_background_observer(count_press)
            .add_background_observer(reset_count)
            .add_plugins(NotesPlugin);
    }

    /// The page's button is heard only while the app is shown; the settings page's whichever app is, since the
    /// settings open over any app.
    fn build_ui(&self, app: &mut App) {
        app.add_app_observer(EXAMPLE, on_button)
            .add_background_observer(on_reset_button)
            .add_systems(OnEnter(ActiveApp(EXAMPLE)), spawn_page)
            .add_systems(OnExit(ActiveApp(EXAMPLE)), despawn_page)
            .add_systems(Update, show_count.run_if(in_state(ActiveApp(EXAMPLE))))
            .add_plugins(NotesUiPlugin);
    }

    // region: settings-pages
    fn settings_pages(&self) -> Vec<SettingsPage> {
        vec![SettingsPage::new(COUNT_SETTINGS.key, "Count", count_settings)]
    }
    // endregion: settings-pages

    fn collections(&self) -> Collections {
        Collections::declared(COLLECTIONS).keep::<Note>(NOTES)
    }
}

// region: settings
/// Fills the settings page, given its box when it is shown: one setting, a button that resets the count.
fn count_settings(In(page): In<Entity>, mut commands: Commands) {
    let control = bsn_list! {
        @button("Reset the count", None, ButtonKind::Normal)
        ResetButton
        Node { align_self: AlignSelf::FlexStart }
    };
    let note = "Sets the count of presses back to nothing, here and in what the shell keeps.";
    commands.spawn_scene(setting("Count", note, control)).insert(ChildOf(page));
}
// endregion: settings

fn on_reset_button(activate: On<Activate>, buttons: Query<(), With<ResetButton>>, mut commands: Commands) {
    if buttons.contains(activate.entity) {
        commands.trigger(ResetCount);
    }
}

fn count_press(_: On<Press>, mut presses: ResMut<Presses>, mut store: ResMut<LocalStore>, mut commands: Commands) {
    presses.0 += 1;
    store.set(EXAMPLE, PRESSES, presses.0);
    if presses.0.is_multiple_of(MILESTONE) {
        let notify = Notify::new(EXAMPLE, "example.milestone", count_words(presses.0))
            .body("The example app's button. Resetting the count in its settings resolves this.")
            .subject(COUNT_SUBJECT);
        commands.trigger(notify);
    }
}

fn reset_count(_: On<ResetCount>, mut presses: ResMut<Presses>, mut store: ResMut<LocalStore>, mut commands: Commands) {
    presses.set_if_neq(Presses(0));
    store.set(EXAMPLE, PRESSES, 0);
    commands.trigger(ResolveNotifications { source: EXAMPLE, subject: COUNT_SUBJECT.into() });
}

/// What the count line says.
fn count_words(presses: u32) -> String {
    match presses {
        1 => "Pressed 1 time".to_string(),
        n => format!("Pressed {n} times"),
    }
}

// region: on-button
fn on_button(activate: On<Activate>, buttons: Query<(), With<PressButton>>, mut commands: Commands) {
    if buttons.contains(activate.entity) {
        commands.trigger(Press);
    }
}
// endregion: on-button

fn spawn_page(mut commands: Commands, presses: Res<Presses>) {
    let page = commands
        .spawn((
            Name::new("example"),
            ExamplePage,
            BesideRail,
            Surface::Window,
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                min_width: px(0),
                min_height: px(0),
                padding: UiRect::all(px(space::PANEL_INSET)),
                row_gap: px(space::GROUPS),
                ..beside_rail()
            },
        ))
        .id();
    commands.queue_spawn_scene(text("Example", size::TITLE)).insert(ChildOf(page));
    commands
        .queue_spawn_scene(text_dim("The example app: what a new app is copied from", size::BODY))
        .insert(ChildOf(page));
    commands.queue_spawn_scene(text(count_words(presses.0), size::BODY)).insert((CountLine, ChildOf(page)));
    commands.queue_spawn_scene(button("Press", None, ButtonKind::Normal)).insert((PressButton, ChildOf(page)));
    spawn_notes(&mut commands, page);
}

fn despawn_page(mut commands: Commands, pages: Query<Entity, With<ExamplePage>>) {
    for page in &pages {
        commands.entity(page).despawn();
    }
}

/// Keeps the count line in step with the count, in place.
fn show_count(presses: Res<Presses>, mut lines: Query<&mut Text, With<CountLine>>) {
    if presses.is_changed() {
        for line in &mut lines {
            set_text(line, &count_words(presses.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use trailhead_shell::ShellPlugin;
    use trailhead_shell::testing::{OTHER, Other, all_with, entities, headless, one, settle, show, windowed};

    use super::*;

    fn count(app: &App) -> u32 {
        app.world().resource::<Presses>().0
    }

    fn pages(app: &mut App) -> usize {
        all_with::<ExamplePage>(app).len()
    }

    fn count_line(app: &mut App) -> (Entity, String) {
        let line = one::<CountLine>(app);
        (line, app.world().get::<Text>(line).unwrap().0.clone())
    }

    #[test]
    fn pressing_adds_to_the_count_and_it_is_kept_for_the_next_shell() {
        let dir = tempfile::tempdir().unwrap();
        let shell = || ShellPlugin::new().with(Example).store_in(dir.path().to_path_buf());
        let mut first = headless(shell());
        assert_eq!(count(&first), 0);
        first.world_mut().trigger(Press);
        first.world_mut().trigger(Press);
        first.update();
        assert_eq!(count(&first), 2);
        assert_eq!(first.world().resource::<LocalStore>().get::<u32>(EXAMPLE, PRESSES), Some(2));
        drop(first);
        assert_eq!(count(&headless(shell())), 2);
    }

    #[test]
    fn every_tenth_press_raises_a_notification_and_a_reset_resolves_it() {
        use trailhead_shell::commands::Method;
        use trailhead_shell::connection::Connection;
        use trailhead_shell::testing::{sent, set_connection};

        let mut app = headless(ShellPlugin::new().with(Example));
        set_connection(&mut app, Connection::Live);
        for _ in 0..MILESTONE - 1 {
            app.world_mut().trigger(Press);
        }
        app.update();
        assert!(sent(&mut app).is_empty(), "nothing until the tenth");
        app.world_mut().trigger(Press);
        app.update();
        let out = sent(&mut app);
        let raised: Vec<_> = out.iter().map(|s| (s.request.method(), s.request.call.path())).collect();
        assert_eq!(raised, [(Method::Post, "/v1/notifications".to_string())]);
        let body = out[0].request.call.body().unwrap();
        assert_eq!((body["source"].as_str(), body["subject"].as_str()), (Some("example"), Some("count")));
        assert_eq!(body["title"], "Pressed 10 times");

        app.world_mut().trigger(ResetCount);
        app.update();
        let out = sent(&mut app);
        assert_eq!(out.iter().map(|s| s.request.call.path()).collect::<Vec<_>>(), ["/v1/notifications/resolve"]);
        assert_eq!(out[0].request.call.body().unwrap()["subject"], "count");
    }

    #[test]
    fn the_settings_page_is_listed_under_the_app_and_its_button_resets_the_count() {
        use trailhead_shell::settings::{OpenSettings, SettingsPages, ShownPage};

        let dir = tempfile::tempdir().unwrap();
        let shell = || ShellPlugin::new().with(Example).with(Other).store_in(dir.path().to_path_buf());
        let mut app = windowed(shell());
        app.add_plugins(trailhead_ui::ModalPlugin);
        let pages = app.world().resource::<SettingsPages>();
        let ours: Vec<_> = pages.iter().filter(|p| p.id.app == EXAMPLE).map(|p| (p.group, p.title)).collect();
        assert_eq!(ours, [("Example", "Count")]);

        app.world_mut().trigger(Press);
        app.world_mut().trigger(OpenSettings { page: Some(COUNT_SETTINGS) });
        settle(&mut app);
        let world = app.world_mut();
        let shown: Vec<_> = world.query::<&ShownPage>().iter(world).map(|p| p.0).collect();
        assert_eq!(shown, [COUNT_SETTINGS]);
        let button = one::<ResetButton>(&mut app);
        app.world_mut().trigger(Activate { entity: button });
        settle(&mut app);
        assert_eq!(count(&app), 0);
        assert_eq!(count_line(&mut app).1, "Pressed 0 times");
        drop(app);
        assert_eq!(count(&headless(shell())), 0, "and what is kept");
    }

    #[test]
    fn switching_away_despawns_the_page_and_switching_back_shows_the_kept_count() {
        let mut app = windowed(ShellPlugin::new().with(Example).with(Other));
        assert_eq!(pages(&mut app), 1);
        app.world_mut().trigger(Press);
        app.world_mut().trigger(Press);
        show(&mut app, OTHER);
        assert_eq!(pages(&mut app), 0);
        app.world_mut().trigger(Press);
        show(&mut app, EXAMPLE);
        assert_eq!(pages(&mut app), 1);
        assert_eq!(count_line(&mut app).1, "Pressed 3 times");
    }

    #[test]
    fn the_pages_button_is_heard_only_while_the_app_is_shown() {
        let mut app = windowed(ShellPlugin::new().with(Example).with(Other));
        show(&mut app, OTHER);
        let button = app.world_mut().spawn(PressButton).id();
        app.world_mut().trigger(Activate { entity: button });
        settle(&mut app);
        assert_eq!(count(&app), 0, "not while another app is shown");
        show(&mut app, EXAMPLE);
        app.world_mut().trigger(Activate { entity: button });
        settle(&mut app);
        assert_eq!(count(&app), 1);
    }

    #[test]
    fn pressing_the_button_changes_the_count_line_and_nothing_else_is_respawned() {
        let mut app = windowed(ShellPlugin::new().with(Example).with(Other));
        let (line, words) = count_line(&mut app);
        assert_eq!(words, "Pressed 0 times");
        let (page, before) = (one::<ExamplePage>(&mut app), entities(&mut app));
        let button = one::<PressButton>(&mut app);
        app.world_mut().trigger(Activate { entity: button });
        settle(&mut app);
        assert_eq!(count(&app), 1);
        assert_eq!(count_line(&mut app), (line, "Pressed 1 time".to_string()));
        assert_eq!(one::<ExamplePage>(&mut app), page);
        assert_eq!(entities(&mut app), before);
    }
}
