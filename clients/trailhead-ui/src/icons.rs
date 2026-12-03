//! Icons, drawn as glyphs from the Lucide icon font (ported from bevy-data-explorer).
//!
//! A font rather than images: glyphs are rasterised at the physical size, so they stay sharp at any scale, and they
//! take the text color a button gives its caption, so hover and disabled repaint them for free. Feathers' own icons
//! are Lucide drawings, so the two sets match.
//!
//! The whole font is embedded (`assets/lucide.ttf`, licensed in `assets/LUCIDE-LICENSE`), so adding an icon is one
//! variant here. The codepoints come from the font's own glyph names (the `cmap` and `post` tables); they aren't
//! stable across Lucide releases, so take a new one from this same font file.

use bevy::app::PropagateOver;
use bevy::prelude::*;
use bevy::text::{FontSourceTemplate, FontWeight};

use crate::text::size;

const FONT: &str = "embedded://trailhead_ui/assets/lucide.ttf";

/// Embeds the icon font, at the path [`icon_text`] loads it from.
pub(crate) struct IconsPlugin;

impl Plugin for IconsPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "assets/lucide.ttf");
    }
}

/// An icon from the embedded Lucide font, named as Lucide names it; draw one with [`icon_text`] or [`button_icon`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icon {
    /// A box with a lid: putting something away that can come back.
    Archive,
    /// A box with an arrow rising out of it: bringing something back from the archive.
    ArchiveRestore,
    /// A circle with a slash: stopping or refusing something.
    Ban,
    /// A bell: something wants the person.
    Bell,
    /// A robot's head: something done by a program rather than a person.
    Bot,
    /// A calendar page: a day, when something is due or planned.
    Calendar,
    /// A check mark: done, confirmed or chosen.
    Check,
    /// Two checks: everything marked done or seen at once.
    CheckCheck,
    /// A chevron pointing down: something opens below, as a menu or a section does.
    ChevronDown,
    /// A chevron pointing right: something closed that opens, or a step onward.
    ChevronRight,
    /// A chevron pointing up: something open that closes upward.
    ChevronUp,
    /// An empty circle: not started, or not chosen.
    Circle,
    /// An exclamation mark in a circle: something needs attention.
    CircleAlert,
    /// A check in a circle: finished, or it went well.
    CircleCheck,
    /// A question mark in a circle: help, or a question.
    CircleHelp,
    /// A cross in a circle: failed, or removed.
    CircleX,
    /// Two overlapping sheets: copy to the clipboard.
    Copy,
    /// Three dots in a row: more actions in a menu.
    Ellipsis,
    /// A box with an arrow leaving its corner: opens outside the app, as a link in the browser does.
    ExternalLink,
    /// An open eye: show, or what is shown.
    Eye,
    /// A factory with chimneys: something made by a process rather than a person.
    Factory,
    /// A funnel: narrow a list down.
    Filter,
    /// A flag on a pole: something marked to come back to, or a milestone.
    Flag,
    /// Two footprints: a trail, or where someone has been.
    Footprints,
    /// Two branches joined by an arrow: a pull request.
    GitPullRequest,
    /// Two hands shaking: an agreement, or something handed over.
    Handshake,
    /// A clock face with an arrow running back round it: what happened before.
    History,
    /// An i in a circle: information about something.
    Info,
    /// Three columns of bars of different lengths: a board of columns.
    Kanban,
    /// An open padlock: letting go of something held.
    LockOpen,
    /// An arrow entering a doorway: sign in.
    LogIn,
    /// A folded map: a place, or a view of everything laid out.
    Map,
    /// A square speech bubble: a comment or a message.
    MessageSquare,
    /// A screen on a stand: the desktop, or a computer.
    Monitor,
    /// A crescent moon: the dark theme.
    Moon,
    /// Boxes joined by lines: a graph of what depends on what.
    Network,
    /// A window with a panel along its right edge: open a side panel.
    PanelRightOpen,
    /// A pencil: edit.
    Pencil,
    /// A plus sign: add something new.
    Plus,
    /// Two arrows chasing round a circle: refresh.
    RefreshCw,
    /// Four corners of a frame: fit everything into view.
    Scan,
    /// A magnifying glass: search.
    Search,
    /// A paper plane: send.
    Send,
    /// A cog: settings.
    Settings,
    /// A shield: security, or something protected.
    Shield,
    /// A signpost: a way to go, or a choice of directions.
    Signpost,
    /// A sun: the light theme.
    Sun,
    /// An exclamation mark in a triangle: a warning.
    TriangleAlert,
    /// An arrow curving back: undo.
    Undo2,
    /// A head and shoulders: a person, or an account.
    User,
    /// Radio waves fanning out: connected.
    Wifi,
    /// Radio waves struck through: not connected.
    WifiOff,
    /// A cross: close, or remove.
    X,
}

impl Icon {
    /// Every icon, in the order of their names: for an app that lists them (a picker), and for a test.
    pub const ALL: [Icon; 53] = [
        Icon::Archive,
        Icon::ArchiveRestore,
        Icon::Ban,
        Icon::Bell,
        Icon::Bot,
        Icon::Calendar,
        Icon::Check,
        Icon::CheckCheck,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::ChevronUp,
        Icon::Circle,
        Icon::CircleAlert,
        Icon::CircleCheck,
        Icon::CircleHelp,
        Icon::CircleX,
        Icon::Copy,
        Icon::Ellipsis,
        Icon::ExternalLink,
        Icon::Eye,
        Icon::Factory,
        Icon::Filter,
        Icon::Flag,
        Icon::Footprints,
        Icon::GitPullRequest,
        Icon::Handshake,
        Icon::History,
        Icon::Info,
        Icon::Kanban,
        Icon::LockOpen,
        Icon::LogIn,
        Icon::Map,
        Icon::MessageSquare,
        Icon::Monitor,
        Icon::Moon,
        Icon::Network,
        Icon::PanelRightOpen,
        Icon::Pencil,
        Icon::Plus,
        Icon::RefreshCw,
        Icon::Scan,
        Icon::Search,
        Icon::Send,
        Icon::Settings,
        Icon::Shield,
        Icon::Signpost,
        Icon::Sun,
        Icon::TriangleAlert,
        Icon::Undo2,
        Icon::User,
        Icon::Wifi,
        Icon::WifiOff,
        Icon::X,
    ];

    /// The icon's character in the Lucide font.
    pub fn glyph(self) -> &'static str {
        match self {
            Icon::Archive => "\u{e041}",        // archive
            Icon::ArchiveRestore => "\u{e2cd}", // archive-restore
            Icon::Ban => "\u{e051}",            // ban
            Icon::Bell => "\u{e059}",           // bell
            Icon::Bot => "\u{e1bb}",            // bot
            Icon::Calendar => "\u{e063}",       // calendar
            Icon::Check => "\u{e06c}",          // check
            Icon::CheckCheck => "\u{e38e}",     // check-check
            Icon::ChevronDown => "\u{e06d}",    // chevron-down
            Icon::ChevronRight => "\u{e06f}",   // chevron-right
            Icon::ChevronUp => "\u{e070}",      // chevron-up
            Icon::Circle => "\u{e076}",         // circle
            Icon::CircleAlert => "\u{e077}",    // circle-alert
            Icon::CircleCheck => "\u{e226}",    // circle-check
            Icon::CircleHelp => "\u{e082}",     // circle-help
            Icon::CircleX => "\u{e084}",        // circle-x
            Icon::Copy => "\u{e09e}",           // copy
            Icon::Ellipsis => "\u{e0b6}",       // ellipsis
            Icon::ExternalLink => "\u{e0b9}",   // external-link
            Icon::Eye => "\u{e0ba}",            // eye
            Icon::Factory => "\u{e29f}",        // factory
            Icon::Filter => "\u{e0dc}",         // filter
            Icon::Flag => "\u{e0d1}",           // flag
            Icon::Footprints => "\u{e3b9}",     // footprints
            Icon::GitPullRequest => "\u{e0e5}", // git-pull-request
            Icon::Handshake => "\u{e5c0}",      // handshake
            Icon::History => "\u{e1f5}",        // history
            Icon::Info => "\u{e0f9}",           // info
            Icon::Kanban => "\u{e4dc}",         // kanban
            Icon::LockOpen => "\u{e10c}",       // lock-open
            Icon::LogIn => "\u{e10d}",          // log-in
            Icon::Map => "\u{e110}",            // map
            Icon::MessageSquare => "\u{e117}",  // message-square
            Icon::Monitor => "\u{e11d}",        // monitor
            Icon::Moon => "\u{e11e}",           // moon
            Icon::Network => "\u{e125}",        // network
            Icon::PanelRightOpen => "\u{e434}", // panel-right-open
            Icon::Pencil => "\u{e1f9}",         // pencil
            Icon::Plus => "\u{e13d}",           // plus
            Icon::RefreshCw => "\u{e145}",      // refresh-cw
            Icon::Scan => "\u{e257}",           // scan
            Icon::Search => "\u{e151}",         // search
            Icon::Send => "\u{e152}",           // send
            Icon::Settings => "\u{e154}",       // settings
            Icon::Shield => "\u{e158}",         // shield
            Icon::Signpost => "\u{e540}",       // signpost
            Icon::Sun => "\u{e178}",            // sun
            Icon::TriangleAlert => "\u{e193}",  // triangle-alert
            Icon::Undo2 => "\u{e2a1}",          // undo-2
            Icon::User => "\u{e19f}",           // user
            Icon::Wifi => "\u{e1ae}",           // wifi
            Icon::WifiOff => "\u{e1af}",        // wifi-off
            Icon::X => "\u{e1b2}",              // x
        }
    }
}

/// An icon with no color of its own, for a caller to give one.
///
/// `PropagateOver` for the same reason feathers' `label` carries it: a button propagates its own font to the text
/// under it, which has no glyph at these codepoints.
pub fn icon_text(icon: Icon) -> impl Scene {
    bsn! {
        Text({ icon.glyph().to_string() })
        TextFont {
            font: FontSourceTemplate::Handle(FONT),
            font_size: FontSize::from(size::HEADING),
            weight: FontWeight::NORMAL,
        }
        PropagateOver<TextFont>
    }
}

/// An icon as a button's caption, in the button's text color.
pub fn button_icon(icon: Icon) -> impl Scene {
    crate::buttons::toned_icon(icon, crate::buttons::BUTTON_TEXT)
}

#[cfg(test)]
mod tests {
    use bevy::asset::LoadState;
    use bevy::text::FontSource;

    use super::*;

    #[test]
    fn the_embedded_font_loads_from_the_path_icons_name() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::text::TextPlugin, IconsPlugin));
        let font: Handle<Font> = app.world().resource::<AssetServer>().load(FONT);
        for _ in 0..200 {
            app.update();
            match app.world().resource::<AssetServer>().load_state(&font) {
                LoadState::Loaded => return,
                LoadState::Failed(e) => panic!("{FONT} didn't load: {e}"),
                _ => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
        panic!("{FONT} still loading after 2 s");
    }

    #[test]
    fn an_icon_in_text_is_its_glyph_in_the_icon_font_with_no_color_of_its_own() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<Font>()
            .add_plugins(IconsPlugin);
        let icon = app.world_mut().commands().spawn_scene(icon_text(Icon::Bell)).id();
        app.world_mut().flush();
        app.update();
        let world = app.world();
        assert_eq!(world.get::<Text>(icon).unwrap().0, Icon::Bell.glyph());
        let font = world.get::<TextFont>(icon).unwrap();
        let wanted: Handle<Font> = world.resource::<AssetServer>().load(FONT);
        let FontSource::Handle(handle) = &font.font else { panic!("{:?}", font.font) };
        assert_eq!(handle.id(), wanted.id(), "the icon font, not the text font");
        assert_eq!(font.font_size, FontSize::from(size::HEADING));
        assert!(world.get::<crate::TextTone>(icon).is_none(), "the caller gives it its color");
        assert!(world.get::<PropagateOver<TextFont>>(icon).is_some(), "a button's own font doesn't replace it");
    }

    #[test]
    fn every_icon_is_its_own_glyph_in_the_private_use_area() {
        let glyphs: std::collections::HashSet<&str> = Icon::ALL.iter().map(|icon| icon.glyph()).collect();
        assert_eq!(glyphs.len(), Icon::ALL.len());
        for glyph in glyphs {
            let c = glyph.chars().next().unwrap();
            assert!(('\u{e000}'..='\u{f8ff}').contains(&c));
        }
    }
}
