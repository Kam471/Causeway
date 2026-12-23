// The launcher and F10 use one source for the names and allowed values.
// Only the presentation fields below enter the launcher. Build the table
// without linking the layer, its graphics dependencies or its data files.
#[allow(dead_code)]
#[rustfmt::skip]
#[path = "../../crates/larp-game/src/settings.rs"]
mod catalog;

fn menu_choices() {
    use catalog::{Page, SETTINGS, Target};
    use std::fmt::Write;
    println!("cargo:rerun-if-changed=../../crates/larp-game/src/settings.rs");
    let mut out = String::from("const MENU: &[OptionSet] = &[\n");
    for s in SETTINGS.iter().filter(|s| {
        s.page == Page::Picture && s.works() && !s.at_launch() && s.target != Target::FrameWarp
    }) {
        // Frame Warp has a dedicated runtime check and a different parser.
        let default_val = if s.target == Target::Sharpening {
            Some("0.2")
        } else {
            s.target.layer_default()
        };
        write!(
            &mut out,
            "OptionSet {{ key: {:?}, label: {:?}, variable: {:?}, default_val: {:?}, values: &[",
            s.key, s.label, s.env, default_val
        )
        .unwrap();
        for choice in s.choices {
            write!(&mut out, "({:?}, {:?}),", choice.text, choice.value).unwrap();
        }
        out.push_str("] },\n");
    }
    out.push_str("];\n");
    let dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(dir.join("f10_choices.rs"), out).unwrap();
}

fn settings_catalog() {
    use catalog::{Page, SETTINGS, Target};
    use std::fmt::Write;
    println!("cargo:rerun-if-changed=../../crates/larp-game/src/settings.rs");
    let mut out = String::from("const SETTINGS_CATALOG: &[CatalogSetting] = &[\n");
    for s in SETTINGS {
        let page = if s.page == Page::Picture { "picture" } else { "untested" };
        let default_val = if s.target == Target::Sharpening {
            Some("0.2")
        } else {
            s.target.layer_default()
        };
        write!(
            &mut out,
            "CatalogSetting {{ key: {:?}, label: {:?}, page: {:?}, at_launch: {}, works: {}, default_val: {:?}, choices: &[",
            s.key,
            s.label,
            page,
            s.at_launch(),
            s.works(),
            default_val
        )
        .unwrap();
        for choice in s.choices {
            write!(&mut out, "{:?},", choice.text).unwrap();
        }
        out.push_str("] },\n");
    }
    out.push_str("];\n");
    let dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(dir.join("settings_catalog.rs"), out).unwrap();
}

fn main() {
    menu_choices();
    settings_catalog();
    // VODKA 0.8.1. Imports resolve before Rust enters main. Scope this
    // to the launcher binary, never the game, tests or build tools.
    if cfg!(feature = "system-dlls")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=causeway=/DEPENDENTLOADFLAG:0x800");
    }
    println!("cargo:rerun-if-changed=icons/icon.ico");
    tauri_build::build();
}
