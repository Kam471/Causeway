// The shared catalog references larp_core::display. Expose the same
// dependency-free output table to this build script on every build host.
extern crate self as larp_core;
#[path = "../../crates/larp-core/src/display.rs"]
mod display;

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
    println!("cargo:rerun-if-changed=../../crates/larp-core/src/display.rs");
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
    // Linux hosts run the portable Mac profile and process tests without
    // a webview. Still generate native assets when cross-checking an app.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        return;
    }
    // VODKA 0.8.1. Imports resolve before Rust enters main. Scope this
    // to the launcher binary, never the game, tests or build tools.
    if cfg!(feature = "system-dlls")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=causeway=/DEPENDENTLOADFLAG:0x800");
    }
    println!("cargo:rerun-if-changed=icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-env-changed=CAUSEWAY_MAC_REVISION");
        println!("cargo:rerun-if-env-changed=CAUSEWAY_MAC_MODIFIED");
        mac_icons();
    }
    tauri_build::build();
}

// The checked-in Causeway ICO already holds PNGs. Repackage those same
// images for the Dock and Tauri without another asset or an external tool.
fn mac_icons() {
    let ico = std::fs::read("icons/icon.ico").expect("read Causeway icon");
    let word = |i| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap()) as usize;
    let mut icns = b"icns\0\0\0\0".to_vec();
    let mut png = None;
    for i in 0..u16::from_le_bytes([ico[4], ico[5]]) as usize {
        let entry = 6 + i * 16;
        let kind = match ico[entry] {
            16 => b"icp4",
            32 => b"icp5",
            64 => b"icp6",
            128 => b"ic07",
            0 => b"ic08", // 256 px
            _ => continue,
        };
        let start = word(entry + 12);
        let data = &ico[start..start + word(entry + 8)];
        assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
        if kind == b"ic08" {
            png = Some(data);
        }
        icns.extend_from_slice(kind);
        icns.extend_from_slice(&((8 + data.len()) as u32).to_be_bytes());
        icns.extend_from_slice(data);
    }
    let size = icns.len() as u32;
    icns[4..8].copy_from_slice(&size.to_be_bytes());
    std::fs::create_dir_all("gen/icons").expect("create icon directory");
    for (name, bytes) in [
        ("icon.png", png.expect("256px PNG")),
        ("icon.icns", &icns[..]),
    ] {
        let path = std::path::Path::new("gen/icons").join(name);
        if std::fs::read(&path).as_deref().ok() != Some(bytes) {
            std::fs::write(path, bytes).expect("write Mac icon");
        }
    }
}
