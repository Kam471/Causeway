fn main() {
    // VODKA 0.8.1. Imports resolve before Rust enters main. Scope this
    // to the launcher binary, never the game, tests or build tools.
    if cfg!(feature = "system-dlls") && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=causeway=/DEPENDENTLOADFLAG:0x800");
    }
    println!("cargo:rerun-if-changed=icons/icon.ico");
    tauri_build::build();
}
