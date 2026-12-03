//! The guide's code is the code of the files it names (`examples/`, `tests/`), which cargo builds and tests: a block
//! that drifts from its file fails here.

#[path = "support/shown.rs"]
mod shown;

#[test]
fn the_guide_shows_the_code_it_names() {
    let found = shown::check(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("GUIDE.md"));
    assert!(found.is_empty(), "\n{}", found.join("\n\n"));
}
