//! Helpers for tests of anything built on the kit, here and in apps that depend on it (turn on the `test-support`
//! feature in `[dev-dependencies]`): [`headless`], an app to test views in with no window, [`settle`] to run it until
//! what was spawned has landed, and [`press_key`] to press a key on a focused entity.

use bevy::input::ButtonState;
use bevy::input::InputPlugin;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::{FocusedInput, InputFocusPlugin};
use bevy::prelude::*;
use bevy::scene::ScenePlugin;
use bevy::state::app::StatesPlugin;
use bevy::ui_widgets::{TextInputPlugin, UiWidgetsPlugins};

use crate::{Theme, ThemeChoice, ThemePlugin, UiPlugin};

/// An app standing in for one with `DefaultPlugins`, [`ThemePlugin`] and [`UiPlugin`], with no window or GPU.
///
/// It has the parts of `DefaultPlugins` the kit's widgets lean on: time, states, input and focus, assets, scenes,
/// fonts and images, and Bevy's UI widgets but its text input, which needs a window (a test sets a field's
/// `EditableText` itself). `theme` is worn dark, as `ThemePlugin` would wear it, but without feathers' plugins, which
/// need a renderer; set the [`Appearance`](crate::Appearance) resource's choice to wear it light. Then the kit's
/// `UiPlugin`. Add the app's own plugins to it, and [`settle`] it.
pub fn headless(theme: Theme) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        StatesPlugin,
        InputPlugin,
        InputFocusPlugin,
        AssetPlugin::default(),
        ScenePlugin,
        UiWidgetsPlugins.build().disable::<TextInputPlugin>(),
    ))
    .init_asset::<Font>()
    .init_asset::<Image>();
    ThemePlugin::fixed(theme, ThemeChoice::Dark).wear_on(&mut app);
    app.add_plugins(UiPlugin);
    app
}

/// Applies what was queued and runs enough frames for a scene spawned through commands to land and the systems that
/// answer it to have run.
pub fn settle(app: &mut App) {
    app.world_mut().flush();
    for _ in 0..3 {
        app.update();
    }
}

/// Triggers a key press on `target` as if it had focus, without running a frame.
///
/// The press goes to a real [`Window`] it spawns: it climbs to the window last and stops there, where an entity
/// without `Window` would be handed the press again forever. To press with nothing focused, make `target` the
/// window.
pub fn press_key(world: &mut World, target: Entity, key_code: KeyCode, logical_key: Key) {
    let window = world.spawn(Window::default()).id();
    let input = KeyboardInput { key_code, logical_key, state: ButtonState::Pressed, text: None, repeat: false, window };
    world.trigger(FocusedInput::new(target, input, window));
}

/// Presses Escape on `target`; see [`press_key`].
pub fn press_escape(world: &mut World, target: Entity) {
    press_key(world, target, KeyCode::Escape, Key::Escape);
}

#[cfg(test)]
mod tests {
    use bevy::feathers::theme::UiTheme;

    use super::*;
    use crate::{Appearance, button, token};

    #[derive(Resource, Default)]
    struct Seen(Vec<(Entity, KeyCode)>);

    #[test]
    fn a_press_reaches_the_target_once_as_a_pressed_key() {
        let mut app = App::new();
        app.init_resource::<Seen>().add_observer(|key: On<FocusedInput<KeyboardInput>>, mut seen: ResMut<Seen>| {
            assert!(key.input.state.is_pressed() && !key.input.repeat);
            seen.0.push((key.focused_entity, key.input.key_code));
        });
        let target = app.world_mut().spawn_empty().id();
        press_escape(app.world_mut(), target);
        assert_eq!(app.world().resource::<Seen>().0, [(target, KeyCode::Escape)]);
    }

    #[test]
    fn a_headless_app_wears_the_theme_and_spawns_the_kits_scenes() {
        let mut theme = Theme::new();
        let mine = crate::Token::new("test.mine");
        theme.paint(&mine, Color::WHITE);
        let mut app = headless(theme);
        let pressed = app.world_mut().commands().spawn_scene(button("Go", None, crate::ButtonKind::Normal)).id();
        settle(&mut app);
        assert!(app.world().get::<Node>(pressed).is_some(), "the button's scene landed");
        let worn = |app: &App, token: &crate::Token| app.world().resource::<UiTheme>().color(&token.0);
        assert_eq!(worn(&app, &mine), Color::WHITE);
        let dark = worn(&app, &token::SURFACE_PANEL);
        app.world_mut().resource_mut::<Appearance>().choice = ThemeChoice::Light;
        app.update();
        assert_ne!(worn(&app, &token::SURFACE_PANEL), dark, "a new choice repaints it");
    }
}
