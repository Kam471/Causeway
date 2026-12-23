//! Only the dedicated guest-test builds embed the tiny C++ program. No
//! additional toolchain is required by a normal Windows or native build.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo::rustc-check-cfg=cfg(causeway_loader_probe)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=CAUSEWAY_LOADER_PROBE");
    if env::var("CAUSEWAY_LOADER_PROBE").as_deref() != Ok("1")
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("x86_64")
    {
        return;
    }
    println!("cargo::rerun-if-changed=probe/threads.cpp");
    println!("cargo::rerun-if-env-changed=ZIG");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("probe/threads.cpp");
    let tool = |name: &str| {
        let mut cmd = if let Some(zig) = env::var_os("ZIG") {
            let mut cmd = Command::new(zig);
            cmd.arg(if name == "clang" { "cc" } else { name });
            cmd
        } else {
            Command::new(name)
        };
        cmd.current_dir(&out);
        cmd
    };
    let run = |cmd: &mut Command| {
        let result = cmd
            .status()
            .expect("run Clang or LLD for the guest loader test");
        assert!(result.success(), "building the guest loader test: {result}");
    };
    // One import supplied by the Rust host. No runtime or Windows SDK.
    std::fs::write(
        out.join("probe.def"),
        "LIBRARY causeway-probe.dll\nEXPORTS\nprobe_sum\n",
    )
    .expect("write guest test import definition");
    run(tool("clang")
        .args([
            "-target",
            "x86_64-windows-msvc",
            "-c",
            "-O2",
            "-std=c++17",
            "-fno-exceptions",
            "-fno-rtti",
            "-ffreestanding",
            "-fno-stack-protector",
            "-Wall",
            "-Wextra",
            "-Werror",
            // Zig 0.15.2 injects -nostdinc++ even with no include paths.
            "-Wno-unused-command-line-argument",
            "-o",
            "threads.obj",
        ])
        .arg(source));
    run(tool("lld-link").args(["/lib", "/machine:x64", "/def:probe.def", "/out:probe.lib"]));
    run(tool("lld-link").args([
        "/machine:x64",
        "/nodefaultlib",
        "/subsystem:console",
        "/entry:entry",
        "/include:_tls_used",
        "/dynamicbase",
        "/timestamp:0",
        "/out:threads.exe",
        "threads.obj",
        "probe.lib",
    ]));
    println!("cargo::rustc-cfg=causeway_loader_probe");
}
