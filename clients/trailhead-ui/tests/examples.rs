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

/// Cargo runs an example's tests only when its `[[example]]` says `test = true`, so one left out would build and never
/// run.
#[test]
fn every_example_runs_its_tests() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let tested: Vec<&str> = manifest
        .split("[[example]]")
        .skip(1)
        .filter(|entry| entry.lines().any(|l| l.trim() == "test = true"))
        .filter_map(|entry| entry.lines().find_map(|l| l.trim().strip_prefix("name = ")))
        .map(|name| name.trim_matches('"'))
        .collect();
    let mut untested: Vec<String> = std::fs::read_dir(root.join("examples"))
        .unwrap()
        .filter_map(|e| e.ok()?.path().file_stem()?.to_str().map(String::from))
        .filter(|name| !tested.contains(&name.as_str()))
        .collect();
    untested.sort();
    assert!(untested.is_empty(), "examples with no `[[example]]` entry saying `test = true`: {untested:?}");
}
