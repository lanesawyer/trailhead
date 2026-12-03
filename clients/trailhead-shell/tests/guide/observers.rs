//! An app whose button and key are heard only while it is shown, and whose logic whichever app is.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use trailhead_shell::testing::{OTHER, Other, settle, show, windowed};
use trailhead_shell::{ActiveApp, Manifest, ShellApp, ShellPlugin};
use trailhead_ui::Icon;

use bevy::prelude::*;

use crate::MY_APP;

struct Tally;

/// How many have been added, whatever app was shown.
#[derive(Resource, Default)]
struct Count(u32);

/// Add one. The page's button and its key trigger it; any caller can.
#[derive(Event)]
struct Add;

/// The page's button.
#[derive(Component)]
struct AddButton;

fn spawn_page(mut commands: Commands) {
    commands.spawn((AddButton, Node::default()));
}

fn despawn_page(mut commands: Commands, buttons: Query<Entity, With<AddButton>>) {
    for button in &buttons {
        commands.entity(button).despawn();
    }
}

fn add(_: On<Add>, mut count: ResMut<Count>) {
    count.0 += 1;
}

// region: observers
use trailhead_shell::AppObservers;

impl ShellApp for Tally {
    fn manifest(&self) -> Manifest {
        Manifest { id: MY_APP, name: "Tally", icon: Icon::Flag }
    }

    /// The logic hears its own event whichever app is shown.
    fn build(&self, app: &mut App) {
        app.init_resource::<Count>().add_background_observer(add);
    }

    /// The page's button and the app's key are heard only while the app is shown.
    fn build_ui(&self, app: &mut App) {
        app.add_app_observer(MY_APP, on_button)
            .add_app_observer(MY_APP, on_key)
            .add_systems(OnEnter(ActiveApp(MY_APP)), spawn_page)
            .add_systems(OnExit(ActiveApp(MY_APP)), despawn_page);
    }
}

/// Still checks the button is its own: the rail and the shell's panels are pressed while the app is shown too.
fn on_button(activate: On<Activate>, buttons: Query<(), With<AddButton>>, mut commands: Commands) {
    if buttons.contains(activate.entity) {
        commands.trigger(Add);
    }
}

/// N adds one from anywhere in the app, but not while typing.
fn on_key(key: On<FocusedInput<KeyboardInput>>, fields: Query<(), With<EditableText>>, mut commands: Commands) {
    let (pressed, from) = (&key.input, key.original_event_target());
    // The press bubbles up from what has the keyboard: act once, where it starts.
    if key.event_target() != from || fields.contains(from) || !pressed.state.is_pressed() || pressed.repeat {
        return;
    }
    if pressed.key_code == KeyCode::KeyN {
        commands.trigger(Add);
    }
}
// endregion: observers

fn count(app: &App) -> u32 {
    app.world().resource::<Count>().0
}

/// Presses N with nothing focused, as the window hands it out.
fn press_n(app: &mut App) {
    let window = app.world_mut().spawn(Window::default()).id();
    let input = KeyboardInput {
        key_code: KeyCode::KeyN,
        logical_key: Key::Character("n".into()),
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window,
    };
    app.world_mut().trigger(FocusedInput::new(window, input, window));
    settle(app);
}

fn press(app: &mut App, button: Entity) {
    app.world_mut().trigger(Activate { entity: button });
    settle(app);
}

#[test]
fn an_app_observer_is_heard_only_while_its_app_is_shown_and_switching_flips_it() {
    let mut app = windowed(ShellPlugin::new().with(Tally).with(Other));
    press_n(&mut app);
    assert_eq!(count(&app), 1, "shown, the key is heard");

    show(&mut app, OTHER);
    // The page is gone with the app; a stray button of its own stands in for one left over.
    let stray = app.world_mut().spawn(AddButton).id();
    press_n(&mut app);
    press(&mut app, stray);
    assert_eq!(count(&app), 1, "nothing is heard while another app is shown");

    show(&mut app, MY_APP);
    press_n(&mut app);
    press(&mut app, stray);
    assert_eq!(count(&app), 3, "shown again, both are");
}

#[test]
fn a_background_observer_is_heard_whichever_app_is_shown() {
    let mut app = windowed(ShellPlugin::new().with(Tally).with(Other));
    show(&mut app, OTHER);
    app.world_mut().trigger(Add);
    settle(&mut app);
    assert_eq!(count(&app), 1);
}
