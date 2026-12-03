//! How far apart things are, in one place.
//!
//! [`step`] is the scale: few values, far enough apart to tell neighbors apart. [`space`] names what a space is for,
//! and each name points at a step. UI code uses [`space`], never a step and never a literal, so changing how roomy
//! an app is is an edit here. A space with a new meaning gets a new name here. [`crate::lint`]'s `spacing` rule finds
//! a gap, padding or margin written as a number.
//!
//! Ported from bevy-data-explorer's `widgets/spacing.rs`.

/// The scale every space is drawn from: multiples of four, but the smallest, which lines up with feathers. Larger
/// steps join when a space needs one.
pub(crate) mod step {
    pub(crate) const XXS: f32 = 2.0;
    pub(crate) const XS: f32 = 4.0;
    pub(crate) const S: f32 = 8.0;
    pub(crate) const M: f32 = 12.0;
}

/// What a space is for.
pub mod space {
    use super::step;

    /// The join between controls drawn as one, such as a button group's options. A seam rather than a space, so it
    /// sits off the scale.
    pub const SEAM: f32 = 1.0;
    /// Lines within one item: a card's key over its title, a field's label over its input.
    pub const STACKED: f32 = step::XXS;
    /// An icon and the text beside it, inside one control.
    pub const ICON_LABEL: f32 = step::XS;
    /// Controls side by side in a row: a card's icon buttons, the badges on a card.
    pub const CONTROLS: f32 = step::XS;
    /// Rows of a list that read as one block: placeholder bars.
    pub const LIST_ITEMS: f32 = step::XS;
    /// Cards stacked in one column.
    pub const CARDS: f32 = step::S;
    /// Rows of controls in a section or panel.
    pub const ROWS: f32 = step::S;
    /// Groups of rows within one panel, and columns side by side.
    pub const GROUPS: f32 = step::M;
    /// How far a nested item sits in from its parent: a child's card under its parent's.
    pub const INDENT: f32 = step::M;
    /// Inside an accordion's body, the same on both sides, so what is in it sits centered in the box rather than
    /// against its right edge.
    pub const ACCORDION_INSET: f32 = step::S;
    /// Between a popup and the button that opened it: a menu's, below or above its button.
    pub const POPUP_GAP: f32 = step::XXS;
    /// The least room a hint keeps from the edge of the window, or of the surface it stays inside.
    pub const HINT_MARGIN: f32 = step::XS;

    /// The colored dot of a status chip, across.
    pub const DOT: f32 = step::S;

    /// Inside a badge.
    pub const BADGE_INSET: f32 = step::XXS;
    /// How far a count (`count_badge`) sits out past its button's top right corner, so it reads as on the button
    /// rather than in it.
    pub const COUNT_OFFSET: f32 = step::XS;
    /// Inside a small labelled box, tight against its edge.
    pub const LABEL_INSET: f32 = step::XS;
    /// Inside an inline text's input, before and after the text: the input reaches out by as much, so its text lines
    /// up with the text it stands in for.
    pub const INPUT_INSET: f32 = step::XS;
    /// Inside a card, a field, the hint over a button.
    pub const CONTROL_INSET: f32 = step::S;
    /// Inside a panel, a column, the header bar.
    pub const PANEL_INSET: f32 = step::M;
}

/// Corner radii, in one place for the same reason.
pub mod radius {
    /// A badge or a hint.
    pub const SMALL: f32 = 3.0;
    /// A card, a field, a button (feathers rounds its own at 4).
    pub const CONTROL: f32 = 4.0;
    /// A column or a panel.
    pub const PANEL: f32 = 6.0;
}

/// How big a panel is and where it sits.
pub mod extent {
    use super::space;

    /// The rail of apps down the left edge of a window that holds several: a tool button and room either side.
    pub const RAIL_WIDTH: f32 = 48.0;
    /// An app's sidebar, down the left of the window, until its edge is dragged.
    pub const SIDEBAR_WIDTH: f32 = 220.0;
    /// The narrowest a sidebar is dragged to: its places' names and its footer still read.
    pub const SIDEBAR_MIN_WIDTH: f32 = 200.0;
    /// The widest a sidebar is dragged to, so it never crowds out the page beside it.
    pub const SIDEBAR_MAX_WIDTH: f32 = 500.0;
    /// How tall a control one line high is: a button, a select, a one-line text input. Feathers' own row height,
    /// which its buttons and selects are drawn at; the kit's text input takes it too, so it lines up beside them.
    pub const CONTROL_HEIGHT: f32 = 24.0;
    /// A round check's ring, across: an icon's size, in a target [`CONTROL_HEIGHT`] across.
    pub const CHECK_SIZE: f32 = 16.0;
    /// A count over a button's corner (`count_badge`), down, and across at least: room for two small figures.
    pub const COUNT_SIZE: f32 = 14.0;
    /// How tall a progress bar is.
    pub const PROGRESS_HEIGHT: f32 = 6.0;
    /// How wide the strip along a sidebar's edge that drags it is, half over the sidebar and half over the page.
    pub const DRAG_EDGE: f32 = 6.0;
    /// A panel down the right of the window, beside the page: an inspector.
    pub const SIDE_PANEL_WIDTH: f32 = 360.0;
    /// A modal's width, unless its kind says otherwise.
    pub const MODAL_WIDTH: f32 = 640.0;
    /// How much of the window's height a modal may take, in percent of it (`vh`), with the backdrop's margin around
    /// it.
    pub const MODAL_MAX_HEIGHT_VH: f32 = 80.0;
    /// How much of the window's width a modal may take, in percent of it (`vw`): all of a wide one, and a cap on the
    /// rest for a window narrower than they are.
    pub const MODAL_MAX_WIDTH_VW: f32 = 85.0;
    /// A menu's popup, across (`spawn_icon_menu`).
    pub const MENU_WIDTH: f32 = 280.0;
    /// How thick a scrollbar is.
    pub const SCROLLBAR_WIDTH: f32 = 6.0;
    /// The gap between a vertical scrollbar and the area it scrolls: the bar sits in the middle of its holder's
    /// [`space::PANEL_INSET`] of padding, the same gap either side of it.
    pub const SCROLLBAR_GAP: f32 = (space::PANEL_INSET - SCROLLBAR_WIDTH) / 2.0;
    /// How far a horizontal scrollbar is inset from the bottom edge of its holder.
    pub const SCROLLBAR_INSET: f32 = SCROLLBAR_GAP;
    /// A search box's width. Its hint is laid over the field rather than in it, so without one the box shrinks to
    /// nearly nothing in a row of controls.
    pub const SEARCH_WIDTH: f32 = 220.0;
    /// The label's column in a sidebar field, so the values line up down the sidebar.
    pub const FIELD_LABEL_WIDTH: f32 = 90.0;
    /// A table's column of counts or short numbers (`ColumnWidth::Fixed`): room for a heading such as "Open".
    pub const TABLE_NUMBER_WIDTH: f32 = 70.0;
    /// A table's column of short codes or keys: room for ten capitals.
    pub const TABLE_CODE_WIDTH: f32 = 90.0;
    /// A table's column holding a progress bar and its percentage.
    pub const TABLE_BAR_WIDTH: f32 = 200.0;
    /// A detail modal's width: room for a main column and its sidebar (`spawn_detail_panes`).
    pub const DETAIL_WIDTH: f32 = 960.0;
    /// The sidebar of facts in a detail modal.
    pub const DETAIL_SIDEBAR_WIDTH: f32 = 280.0;
    /// The tabs down the side of a settings modal with pages (`spawn_settings_tabs`): room for a page's name.
    pub const SETTINGS_TABS_WIDTH: f32 = 180.0;
    /// A choice tile's picture, across (`spawn_choice_tile`): room for a small preview a person can follow.
    pub const TILE_PICTURE_WIDTH: f32 = 104.0;
    /// A choice tile's picture, down.
    pub const TILE_PICTURE_HEIGHT: f32 = 64.0;
    /// How wide a page of settings grows: a line of its notes stays readable, and no control spans a wide modal.
    pub const SETTINGS_MEASURE: f32 = 560.0;
    /// The least an option of a button group is across, so a ladder of short steps comes out even.
    pub const GROUP_OPTION_MIN: f32 = 64.0;
    /// A field for a few characters: a number, a percent, a count.
    pub const FIELD_SHORT: f32 = 96.0;
    /// A field for a word or a name: a profile, a branch.
    pub const FIELD_MEDIUM: f32 = 240.0;
    /// A picture's thumbnail box, across (`spawn_picture`): two side by side fit a side panel.
    pub const PICTURE_WIDTH: f32 = 160.0;
    /// A picture's thumbnail box, down: a screen's shape.
    pub const PICTURE_HEIGHT: f32 = 100.0;
    /// How far apart a graph's layers sit, across (`spawn_graph`): room between them for the turns of its edges.
    pub const GRAPH_LAYERS_APART: f32 = 56.0;
    /// How far apart the nodes of one layer of a graph sit, down: room for an edge to pass between two of them.
    pub const GRAPH_NODES_APART: f32 = 24.0;
    /// The square that marks where a graph's edge meets the node it points to, across.
    pub const GRAPH_EDGE_END: f32 = 6.0;
}

/// How thick a line is: a border, a rule between panes.
pub mod stroke {
    /// The thinnest line: a border, a divider.
    pub const HAIRLINE: f32 = 1.0;
    /// A line that marks something as the one under the pointer, dragged or picked: a drag edge's line, the
    /// underline of the tab picked.
    pub const GRIP: f32 = 2.0;
    /// A round check's ring: a little heavier than a hairline, as an icon's lines are.
    pub const RING: f32 = 1.5;
    /// An edge of a graph: heavier than a hairline, so it still reads with the canvas zoomed out.
    pub const EDGE: f32 = 2.0;
}

#[cfg(test)]
mod tests {
    use super::{extent, step};

    const STEPS: [f32; 4] = [step::XXS, step::XS, step::S, step::M];

    #[test]
    fn every_space_is_a_step() {
        // Read from this file, so a new space is checked without being listed. SEAM is a join, off the scale.
        let source = include_str!("spacing.rs");
        let body = source.split("pub mod space {").nth(1).unwrap().split("\n}").next().unwrap();
        let spaces: Vec<&str> = body.lines().filter_map(|l| l.trim().strip_prefix("pub const ")).collect();
        assert!(spaces.len() >= 10, "found only {spaces:?}");
        for space in spaces {
            let (name, value) = space.split_once(": f32 = ").unwrap();
            assert!(name == "SEAM" || value.starts_with("step::"), "{name} is off the scale: {value}");
        }
    }

    #[test]
    fn a_control_is_as_tall_as_feathers_draws_its_buttons() {
        assert_eq!(bevy::feathers::constants::size::ROW_HEIGHT, bevy::ui::Val::Px(extent::CONTROL_HEIGHT));
    }

    #[test]
    fn neighboring_steps_are_far_enough_apart_to_tell_apart() {
        for pair in STEPS.windows(2) {
            assert!(pair[1] / pair[0] >= 4.0 / 3.0, "{pair:?} are too close");
        }
    }
}
