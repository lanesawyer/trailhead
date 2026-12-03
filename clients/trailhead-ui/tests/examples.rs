//! The examples are written as an app on the kit is: only from the kit, to the design system, and updated in place.

use trailhead_ui::lint::{self, APP, Allowed, AllowedRedraw};

/// Where an example steps off the design system, and why. An entry that finds nothing fails.
const ALLOWED: &[Allowed] = &[];

#[test]
fn the_examples_keep_to_the_design_system() {
    let found = lint::check(env!("CARGO_MANIFEST_DIR"), &["examples", "tests"], APP, ALLOWED);
    assert!(found.is_empty(), "\n{}", found.join("\n"));
}

// region: redraws
const REDRAWS: &[AllowedRedraw] = &[];

#[test]
fn the_examples_update_in_place() {
    let found = lint::redraws(env!("CARGO_MANIFEST_DIR"), &["examples"], REDRAWS);
    assert!(found.is_empty(), "\n{}", found.join("\n"));
}
// endregion: redraws
