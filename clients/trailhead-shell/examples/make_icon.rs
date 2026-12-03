//! Writes `assets/icon/{32,64,128,256}.png` and the CLI's `crates/trailhead/assets/trailhead.icns` (the macOS app
//! bundle's icon) from `trailhead_shell::icon`, and copies the PNGs, the SVG and the desktop entry to
//! `crates/trailhead/assets/linux` (what `trailhead app install` writes on Linux): `cargo run -p trailhead-shell
//! --example make_icon`. Edit `icon.rs` and the SVG together.

use trailhead_shell::icon::{SIZES, icns, render_png};

fn main() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = here.join("assets/icon");
    std::fs::create_dir_all(&dir).expect("create assets/icon");
    for size in SIZES {
        std::fs::write(dir.join(format!("{size}.png")), render_png(size)).expect("write icon");
    }
    let cli = here.join("../../crates/trailhead/assets");
    std::fs::create_dir_all(&cli).expect("create the CLI's assets");
    std::fs::write(cli.join("trailhead.icns"), icns()).expect("write icns");
    let linux = cli.join("linux");
    std::fs::create_dir_all(&linux).expect("create the CLI's Linux assets");
    for size in SIZES {
        std::fs::copy(dir.join(format!("{size}.png")), linux.join(format!("{size}.png"))).expect("copy icon");
    }
    std::fs::copy(dir.join("trailhead.svg"), linux.join("trailhead.svg")).expect("copy svg");
    std::fs::copy(here.join("assets/trailhead.desktop"), linux.join("trailhead.desktop")).expect("copy entry");
}
