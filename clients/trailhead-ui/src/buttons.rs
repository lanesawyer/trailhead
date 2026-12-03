//! Buttons, built on feathers' `FeathersButton` and `FeathersToolButton`.
//!
//! - [`button`]: a caption, optionally after an icon, in a [`ButtonKind`]. One `Primary` per surface (New,
//!   Save); `Danger` for something destructive (cancel, revert); the rest `Normal`.
//! - [`tool_button`]: an icon alone, with a [`Hint`] saying what it does. `Plain` on cards and lists, where a row
//!   of backgrounds would be noise; `Normal` in a toolbar; `Danger`, its icon in the danger color, for something
//!   that failed or destroys.
//!
//! A button that opens a menu is [`super::spawn_icon_menu`], with its chevron. One that acts never has a chevron.
//!
//! What a press does is the caller's: put a component on the button and an observer of `Activate` for it, or `on(..)`
//! after the scene. A caption that changes (a toggle that says what it will do) is set in place with [`ButtonEdit`].

use bevy::ecs::system::SystemParam;
use bevy::feathers::controls::{ButtonVariant, FeathersButton, FeathersToolButton};
use bevy::feathers::display::label;
use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;

use super::{Hint, Icon, TextTone, Token, icon_text, set_text, space, token};

/// A button's caption: feathers' own, pale over a button's gray and on the accent alike.
pub(crate) const BUTTON_TEXT: Token = Token(tokens::BUTTON_TEXT);
/// A disabled button's caption, dimmed.
const BUTTON_TEXT_DISABLED: Token = Token(tokens::BUTTON_TEXT_DISABLED);
/// A disabled primary button's caption, dimmed on the dimmed accent.
const BUTTON_PRIMARY_TEXT_DISABLED: Token = Token(tokens::BUTTON_PRIMARY_TEXT_DISABLED);

/// How much a button stands out.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ButtonKind {
    /// A button's own background.
    #[default]
    Normal,
    /// The accent: the one call to action on a surface.
    Primary,
    /// No background until hovered or pressed: on cards, lists and links.
    Plain,
    /// A normal button with its caption in the danger color: something destructive (cancel, revert).
    Danger,
}

impl ButtonKind {
    /// The caption's color.
    pub(crate) fn caption(self) -> Token {
        match self {
            ButtonKind::Danger => token::STATUS_DANGER,
            _ => BUTTON_TEXT,
        }
    }
}

impl From<ButtonKind> for ButtonVariant {
    fn from(kind: ButtonKind) -> Self {
        match kind {
            ButtonKind::Normal | ButtonKind::Danger => ButtonVariant::Normal,
            ButtonKind::Primary => ButtonVariant::Primary,
            ButtonKind::Plain => ButtonVariant::Plain,
        }
    }
}

/// A button's caption, in the button's own text color.
///
/// Feathers' `label` names `TEXT_MAIN` on the text itself, which beats the color a button gives its children, so a
/// caption made with `label` stays the window's text color on a primary or disabled button.
pub fn button_text(text: impl Into<String>) -> impl Scene {
    toned_text(text, BUTTON_TEXT)
}

/// A caption in `tone`, which a button's own color would otherwise replace.
pub(crate) fn toned_text(text: impl Into<String>, tone: Token) -> impl Scene {
    let text = text.into();
    bsn! {
        @label(text)
        TextTone({ tone.clone() })
        CaptionTone({ tone })
        ButtonCaption
    }
}

/// A button's words (a [`button`]'s, a [`super::menu_item`]'s, a [`button_text`]), which [`ButtonEdit`] rewrites. An
/// icon beside them is not one.
#[derive(Component, Clone, Default)]
pub struct ButtonCaption;

/// Changes a spawned button's caption in place, writing only when it differs: for a [`button`], a
/// [`super::menu_item`], a [`super::link_button`] or a hand-built button whose words are a [`button_text`]. Its icon,
/// kind and entity stay as they are.
#[derive(SystemParam)]
pub struct ButtonEdit<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    captions: Query<'w, 's, &'static mut Text, With<ButtonCaption>>,
}

impl ButtonEdit<'_, '_> {
    /// Writes `caption` into the words under `button` (any [`ButtonCaption`] below it), touching only those that
    /// differ; an icon beside them is left alone.
    pub fn set_caption(&mut self, button: Entity, caption: &str) {
        for e in self.children.iter_descendants(button) {
            if let Ok(text) = self.captions.get_mut(e) {
                set_text(text, caption);
            }
        }
    }
}

/// An icon in a caption, in `tone` like [`toned_text`].
pub(crate) fn toned_icon(icon: Icon, tone: Token) -> impl Scene {
    bsn! {
        @icon_text(icon)
        TextTone({ tone.clone() })
        CaptionTone({ tone })
    }
}

/// A caption's tone while its button is enabled. A caption carries its own [`TextTone`], which beats the dimmed color
/// feathers gives a disabled button's children, so [`dim_disabled_captions`] swaps it for the disabled one.
#[derive(Component, Clone, Default, PartialEq, Debug)]
pub(crate) struct CaptionTone(pub(crate) Token);

/// Dims the captions of disabled buttons and gives them back their tone once enabled.
pub(crate) fn dim_disabled_captions(
    captions: Query<(Entity, &CaptionTone, &TextTone)>,
    buttons: Query<(&ButtonVariant, Has<InteractionDisabled>)>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    for (caption, CaptionTone(tone), TextTone(shown)) in &captions {
        let Some((variant, disabled)) = parents.iter_ancestors(caption).find_map(|e| buttons.get(e).ok()) else {
            continue;
        };
        let wanted = match (disabled, variant) {
            (false, _) => tone,
            (true, ButtonVariant::Primary) => &BUTTON_PRIMARY_TEXT_DISABLED,
            (true, _) => &BUTTON_TEXT_DISABLED,
        };
        if shown != wanted {
            commands.entity(caption).insert(TextTone(wanted.clone()));
        }
    }
}

/// A button with `caption`, after `icon` when there is one.
pub fn button(caption: impl Into<String>, icon: Option<Icon>, kind: ButtonKind) -> impl Scene {
    let caption = caption.into();
    let tone = kind.caption();
    let inside: Box<dyn SceneList> = match icon {
        Some(icon) => Box::new(bsn_list! {
            @toned_icon(icon, tone.clone()) -- @toned_text(caption, tone)
        }),
        None => Box::new(bsn_list! { @toned_text(caption, tone) }),
    };
    bsn! {
        @FeathersButton {
            @caption: { inside },
            @variant: { ButtonVariant::from(kind) },
        }
        Node { column_gap: { px(space::ICON_LABEL) } }
    }
}

/// An icon-only button, with `hint` shown while it's hovered. A `Danger` one's icon is in the danger color, as a
/// [`button`]'s caption is.
pub fn tool_button(icon: Icon, hint: impl Into<String>, kind: ButtonKind) -> impl Scene {
    let hint = hint.into();
    bsn! {
        @FeathersToolButton {
            @caption: { bsn_list! { @toned_icon(icon, kind.caption()) } },
            @variant: { ButtonVariant::from(kind) },
        }
        Hint({ hint })
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::button_icon;

    #[test]
    fn a_buttons_caption_is_set_in_place_and_its_icon_left_alone() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins((AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>();
        let button =
            app.world_mut().commands().spawn_scene(button("Show closed", Some(Icon::Eye), ButtonKind::Normal)).id();
        app.world_mut().flush();
        app.update();
        let texts = |app: &mut App| {
            let world = app.world_mut();
            let mut texts = world.query::<(Entity, &Text, Has<ButtonCaption>)>();
            let found: Vec<(Entity, String, bool)> =
                texts.iter(world).map(|(e, t, caption)| (e, t.0.clone(), caption)).collect();
            found
        };
        let before = texts(&mut app);
        assert_eq!(before.iter().filter(|(_, _, caption)| *caption).count(), 1, "{before:?}");
        app.world_mut().run_system_once(move |mut edit: ButtonEdit| edit.set_caption(button, "Hide closed")).unwrap();
        let after = texts(&mut app);
        let entities = |found: &[(Entity, String, bool)]| found.iter().map(|(e, _, _)| *e).collect::<Vec<_>>();
        assert_eq!(entities(&after), entities(&before), "nothing respawned");
        for ((_, was, caption), (_, now, _)) in before.iter().zip(&after) {
            let wanted = if *caption { "Hide closed" } else { was.as_str() };
            assert_eq!(now, wanted, "only the caption changes");
        }
        app.update();
        let tick = app.world().read_change_tick();
        app.world_mut().run_system_once(move |mut edit: ButtonEdit| edit.set_caption(button, "Hide closed")).unwrap();
        let world = app.world_mut();
        let mut captions = world.query_filtered::<Ref<Text>, With<ButtonCaption>>();
        let caption = captions.single(world).unwrap();
        assert!(!caption.last_changed().is_newer_than(tick, world.read_change_tick()), "the same words aren't written");
    }

    #[test]
    fn a_danger_tool_buttons_icon_is_in_the_danger_color() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins((AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>();
        let failed =
            app.world_mut().commands().spawn_scene(tool_button(Icon::TriangleAlert, "Failed", ButtonKind::Danger)).id();
        let plain = app.world_mut().commands().spawn_scene(tool_button(Icon::Bell, "Bell", ButtonKind::Plain)).id();
        app.world_mut().flush();
        app.update();
        let tone = |app: &mut App, button: Entity| {
            let world = app.world_mut();
            let icon = world.query::<&Children>().get(world, button).unwrap().iter().next().unwrap();
            world.get::<TextTone>(icon).unwrap().0.clone()
        };
        assert_eq!(tone(&mut app, failed), token::STATUS_DANGER);
        assert_eq!(tone(&mut app, plain), BUTTON_TEXT);
    }

    #[test]
    fn a_hand_built_buttons_words_and_icon_follow_the_button() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins((AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_systems(Update, dim_disabled_captions);
        let inside = bsn_list! { @button_icon(Icon::Plus) -- @button_text("Add") };
        let button = app
            .world_mut()
            .commands()
            .spawn_scene(bsn! { @FeathersButton { @caption: { inside }, @variant: ButtonVariant::Primary } })
            .id();
        crate::test_support::settle(&mut app);
        let parts = |app: &mut App| {
            let world = app.world_mut();
            let under = world.run_system_once(move |children: Query<&Children>| {
                children.iter_descendants(button).collect::<Vec<_>>()
            });
            let mut texts = world.query::<(&Text, &TextTone, Has<ButtonCaption>)>();
            let mut found: Vec<(Entity, String, Token, bool)> = Vec::new();
            for e in under.unwrap() {
                if let Ok((text, tone, caption)) = texts.get(world, e) {
                    found.push((e, text.0.clone(), tone.0.clone(), caption));
                }
            }
            found
        };
        let before = parts(&mut app);
        let (icon, words) = (before[0].0, before[1].0);
        assert_eq!(
            before.iter().map(|(_, t, tone, caption)| (t.clone(), tone.clone(), *caption)).collect::<Vec<_>>(),
            [(Icon::Plus.glyph().to_string(), BUTTON_TEXT, false), ("Add".to_string(), BUTTON_TEXT, true)],
            "both in the button's text color; only the words are its caption"
        );

        app.world_mut().run_system_once(move |mut edit: ButtonEdit| edit.set_caption(button, "Add more")).unwrap();
        app.world_mut().entity_mut(button).insert(InteractionDisabled);
        app.update();
        let after = parts(&mut app);
        assert_eq!((after[0].0, after[1].0), (icon, words), "nothing respawned");
        assert_eq!((after[0].1.as_str(), after[1].1.as_str()), (Icon::Plus.glyph(), "Add more"));
        assert_eq!((&after[0].2, &after[1].2), (&BUTTON_PRIMARY_TEXT_DISABLED, &BUTTON_PRIMARY_TEXT_DISABLED));
    }

    #[test]
    fn a_disabled_buttons_caption_dims_and_takes_its_tone_back_once_enabled() {
        let mut app = App::new();
        app.add_systems(Update, dim_disabled_captions);
        let tone = |app: &App, e| app.world().get::<TextTone>(e).unwrap().0.clone();
        let primary = app.world_mut().spawn((ButtonVariant::Primary, InteractionDisabled)).id();
        let caption = app.world_mut().spawn((TextTone(BUTTON_TEXT), CaptionTone(BUTTON_TEXT), ChildOf(primary))).id();
        let danger = app.world_mut().spawn((ButtonVariant::Normal, InteractionDisabled)).id();
        let red = token::STATUS_DANGER;
        let warning = app.world_mut().spawn((TextTone(red.clone()), CaptionTone(red.clone()), ChildOf(danger))).id();
        app.update();
        assert_eq!(tone(&app, caption), BUTTON_PRIMARY_TEXT_DISABLED);
        assert_eq!(tone(&app, warning), BUTTON_TEXT_DISABLED, "a danger caption dims too");
        app.world_mut().entity_mut(primary).remove::<InteractionDisabled>();
        app.world_mut().entity_mut(danger).remove::<InteractionDisabled>();
        app.update();
        assert_eq!(tone(&app, caption), BUTTON_TEXT);
        assert_eq!(tone(&app, warning), red);
    }
}
