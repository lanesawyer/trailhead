//! Menus: a button showing an icon and a chevron, and a popup under it for the caller to fill (ported from
//! bevy-data-explorer's `widgets/menu.rs`).
//!
//! The chevron isn't optional: any icon but the ellipsis reads as a button that acts when pressed, so the chevron
//! says this one opens something. Feathers' menu places the popup (below its button, or above when there's no room,
//! ending at the button's right edge when there's no room to the right) and closes it on Escape or a click outside.

use bevy::feathers::controls::{FeathersMenu, FeathersMenuItem, FeathersMenuPopup, FeathersMenuToolButton};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::ui_widgets::popover::{Popover, PopoverAlign, PopoverPlacement, PopoverSide};
use bevy::ui_widgets::{MenuAction, MenuEvent};

use super::buttons::{toned_icon, toned_text};
use super::{ButtonKind, Hint, Icon, button_icon, extent, layer, space};

/// What [`spawn_icon_menu`] built.
pub struct Menu {
    /// Holds the button and the popup.
    pub root: Entity,
    /// The button that opens and closes the popup.
    pub button: Entity,
    /// Fill this with the menu's items.
    pub popup: Entity,
}

/// A menu behind a button showing `icon` and a chevron, with `hint` over it. Put its `root` where it goes.
pub fn spawn_icon_menu(commands: &mut Commands, icon: Icon, hint: impl Into<String>) -> Menu {
    let hint = hint.into();
    let popup = spawn_popup(commands);
    let button = commands
        .spawn_scene(bsn! {
            @FeathersMenuToolButton { @caption: { bsn_list! { @button_icon(icon) } } }
            Hint({ hint })
        })
        .id();
    let root = commands.spawn_scene(bsn! { @FeathersMenu }).add_children(&[button, popup]).id();
    Menu { root, button, popup }
}

/// A row of a menu's popup: `caption` after `icon`, in the danger color for a [`ButtonKind::Danger`] (cancel, revert);
/// a row has no background of its own, so the other kinds look alike. Pressing it sends `Activate` from it and closes
/// the menu.
pub fn menu_item(caption: impl Into<String>, icon: Option<Icon>, kind: ButtonKind) -> impl Scene {
    let caption = caption.into();
    let tone = kind.caption();
    let inside: Box<dyn SceneList> = match icon {
        Some(icon) => Box::new(bsn_list! {
            @toned_icon(icon, tone.clone()) -- @toned_text(caption, tone)
        }),
        None => Box::new(bsn_list! { @toned_text(caption, tone) }),
    };
    bsn! {
        @FeathersMenuItem { @caption: { inside } }
        Node { column_gap: { px(space::ICON_LABEL) } }
    }
}

/// Close the menu holding `inside`, once what was pressed in it is done.
pub fn close_menu_holding(commands: &mut Commands, inside: Entity) {
    for action in [MenuAction::FocusRoot, MenuAction::CloseAll] {
        commands.trigger(MenuEvent { source: inside, action });
    }
}

/// Where a popup may open, best first: below its button, starting or ending at its edge, then above.
fn placements() -> Vec<PopoverPlacement> {
    [PopoverSide::Bottom, PopoverSide::Top]
        .into_iter()
        .flat_map(|side| {
            [PopoverAlign::Start, PopoverAlign::End].map(|align| PopoverPlacement {
                side,
                align,
                gap: space::POPUP_GAP,
            })
        })
        .collect()
}

fn spawn_popup(commands: &mut Commands) -> Entity {
    commands
        .spawn_scene(bsn! {
            @FeathersMenuPopup
            Popover { positions: { placements() } }
            Node {
                width: { px(extent::MENU_WIDTH) },
                flex_direction: { FlexDirection::Column },
                row_gap: { px(space::ROWS) },
                padding: { UiRect::all(px(space::PANEL_INSET)) },
            }
            GlobalZIndex({ layer::MENU })
            // Takes the keyboard itself, so a click on something in it that can't doesn't close it under the pointer.
            TabIndex(-1)
        })
        .id()
}
