//! The guide's code is the code of the files it names: these modules, the example app and the desktop binary, which
//! cargo builds and tests. Each module here is a small app written as an app on the shell would be (the shell's public
//! API only), with tests that run it; a block of `GUIDE.md` that drifts from its file fails
//! `the_guide_shows_the_code_it_names`.

use trailhead_shell::AppId;

mod apps;
mod fetch;
mod mirror;
mod notify;
mod observers;
mod records;
mod store;
mod title;
mod views;

#[path = "../../../trailhead-ui/tests/support/shown.rs"]
mod shown;

/// The id of the guide's apps, each alone in its shell.
pub const MY_APP: AppId = AppId("my_app");

#[test]
fn the_guide_shows_the_code_it_names() {
    let found = shown::check(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("GUIDE.md"));
    assert!(found.is_empty(), "\n{}", found.join("\n\n"));
}
