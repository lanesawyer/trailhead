//! Which surface is over which, for both drawing and clicks.
//!
//! An app's page fills the window and is spawned after the overlays, so an overlay without a `GlobalZIndex` loses every
//! click to it even though it draws on top (TRAIL-776). Every overlay takes its layer from here.

/// An app's page, the surface that fills the window, and its header.
pub const PAGE: i32 = 0;
/// A bar along an edge of the window, over the page: what a window says about itself while it can't do its work (not
/// connected, say).
pub const BAR: i32 = 1;
/// The sidebar's drag edge, half of it over the page beside the sidebar, which would otherwise take its pointer.
pub const SIDEBAR_EDGE: i32 = 1;
/// A panel down the right of the window, over the page.
pub const SIDE_PANEL: i32 = 2;
/// What a window that holds several apps draws over the app shown while it switches to another: over an app's own
/// panels, under modals, menus and hints.
pub const SWITCH: i32 = 5;
/// Modals: every form and dialog, over a backdrop covering the window.
pub const MODAL: i32 = 10;
/// Menu and dropdown popups, over whatever opened them.
pub const MENU: i32 = 20;
/// The hint over a hovered control, over everything.
pub const HINT: i32 = 30;
