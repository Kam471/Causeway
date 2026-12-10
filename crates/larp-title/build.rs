//! Picks the title data the build takes: the files in the folder that
//! `LARP_TITLE_DATA` names when it is set (every file of `stub/` must be
//! there, or the build fails), else the stubs in `stub/`, which hold the
//! same items with neutral values (no address, no signature, no hash) so
//! that every feature that needs them stays off.
//!
//! Each file is copied into `OUT_DIR`, and `macros.rs` there defines
//! `items!`, `expr!` and `text!`, which include a file (or its text) by its name. With the real
//! data the crate is built with `--cfg larp_title_data`, and the crates
//! that use it read `DEP_LARP_TITLE_DATA` (`1` or `0`) in their own build
//! scripts.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rerun-if-env-changed=LARP_TITLE_DATA");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let stub = manifest.join("stub");
    println!("cargo::rerun-if-changed={}", stub.display());
    let real = env::var_os("LARP_TITLE_DATA").filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = &real {
        assert!(dir.is_dir(), "LARP_TITLE_DATA={}: not a folder", dir.display());
        println!("cargo::rerun-if-changed={}", dir.display());
    }
    let names = rust_files(&stub);
    assert!(!names.is_empty(), "{}: no stubs", stub.display());
    let from = real.as_deref().unwrap_or(&stub);
    let missing: Vec<&String> = names.iter().filter(|n| !from.join(n).is_file()).collect();
    assert!(
        missing.is_empty(),
        "LARP_TITLE_DATA={}: missing {}",
        from.display(),
        missing.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")
    );
    if let Some(dir) = &real {
        for extra in rust_files(dir).iter().filter(|n| !names.contains(n)) {
            println!("cargo::warning=LARP_TITLE_DATA: {extra} has no stub and is not used");
        }
    }
    let (mut items, mut expr, mut text_arms) = (String::new(), String::new(), String::new());
    for name in &names {
        let path = from.join(name);
        println!("cargo::rerun-if-changed={}", path.display());
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let to = out.join(name);
        write_if_changed(&to, &text);
        let stem = name.strip_suffix(".rs").expect(".rs");
        let to = to.to_str().expect("OUT_DIR is UTF-8");
        writeln!(items, "    ({stem:?}) => {{ include!({to:?}); }};").unwrap();
        writeln!(expr, "    ({stem:?}) => {{ include!({to:?}) }};").unwrap();
        writeln!(text_arms, "    ({stem:?}) => {{ include_str!({to:?}) }};").unwrap();
    }
    let macros = format!(
        "/// The items of a title data file, in place (item or statement position).\n\
         #[macro_export]\nmacro_rules! items {{\n{items}}}\n\n\
         /// The expression of a title data file, in place.\n\
         #[macro_export]\nmacro_rules! expr {{\n{expr}}}\n\n\
         /// The text of a title data file (`&'static str`).\n\
         #[macro_export]\nmacro_rules! text {{\n{text_arms}}}\n"
    );
    write_if_changed(&out.join("macros.rs"), &macros);
    println!("cargo::rustc-check-cfg=cfg(larp_title_data)");
    if real.is_some() {
        println!("cargo::rustc-cfg=larp_title_data");
    }
    println!("cargo::metadata=data={}", u8::from(real.is_some()));
}

fn rust_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".rs"))
        .collect();
    names.sort();
    names
}

fn write_if_changed(path: &Path, text: &str) {
    if fs::read_to_string(path).is_ok_and(|old| old == text) {
        return;
    }
    fs::write(path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}
