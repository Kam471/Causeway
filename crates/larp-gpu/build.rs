//! Compiles D3D12 Memory Allocator and the layer's two C functions over it (`d3d12ma/`), for
//! `src/texheap.rs`. Optionally compile the layer's shader helpers. Only Windows targets have D3D12.

#[path = "src/indirect/container.rs"]
mod container;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(larp_helper_dxc)");
    println!("cargo:rerun-if-changed=d3d12ma");
    // `--cfg larp_title_data` when the real title data is built in (`larp-title`): the tests
    // that read it.
    println!("cargo::rerun-if-env-changed=LARP_TITLE_DATA");
    if std::env::var("DEP_LARP_TITLE_DATA").as_deref() == Ok("1") {
        println!("cargo::rustc-cfg=larp_title_data");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    compile_helpers();
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp")
        .warnings(false)
        .compile("larp_d3d12ma");
}

// Build only the layer's own shader helpers with an explicitly supplied,
// trusted host compiler. No network access, runtime DLL or repository blob.
fn compile_helpers() {
    use std::{env, fs, path::PathBuf, process::Command};

    const SOURCE: &str = include_str!("src/indirect/parallel.hlsl");
    const VAR: &str = "CAUSEWAY_HELPER_DXC";
    println!("cargo::rerun-if-changed=src/indirect/parallel.hlsl");
    println!("cargo::rerun-if-changed=src/indirect/container.rs");
    println!("cargo::rerun-if-env-changed={VAR}");
    println!("cargo::rerun-if-env-changed=CAUSEWAY_DXC_LIBRARY");
    let Some(name) = env::var_os(VAR).filter(|s| !s.is_empty()) else {
        return;
    };
    let compiler = PathBuf::from(name);
    let library = env::var_os("CAUSEWAY_DXC_LIBRARY")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    for path in std::iter::once(&compiler).chain(library.iter()) {
        assert!(
            path.is_absolute() && path.is_file(),
            "DXC requires an absolute path to an existing file"
        );
        let name = path.to_str().expect("DXC path must be UTF-8");
        assert!(!name.contains(['\n', '\r']), "invalid DXC path");
        println!("cargo::rerun-if-changed={name}");
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut compiled = std::collections::BTreeSet::new();
    let mut compile = |name: &str, source: &str| {
        let src = dir.join(format!("{name}.hlsl"));
        let out = dir.join(format!("{name}.dxil"));
        fs::write(&src, source).expect("write the layer's compute helper");
        // A wrapper that exits successfully without writing must not pick
        // up stale bytecode from a previous build.
        fs::write(&out, []).expect("prepare the staging file");
        let status = Command::new(&compiler)
            .args(["-T", "cs_6_0", "-E", "main", "-O3", "-Fo"])
            .arg(&out)
            .arg(&src)
            .status()
            .expect("run CAUSEWAY_HELPER_DXC");
        assert!(status.success(), "DXC could not compile the {name} helper");
        let bytes = fs::read(out).expect("read the compiled helper");
        container::check(&bytes).unwrap_or_else(|why| {
            panic!("DXC produced unusable output ({why}). Keep the compiler and validator together or unset {VAR}.");
        });
        assert!(
            compiled.insert(bytes),
            "DXC repeated an earlier program for {name}"
        );
    };
    for parts in [2, 4] {
        let declaration = "static const uint SPLIT = 2;";
        assert_eq!(SOURCE.matches(declaration).count(), 1);
        let source = SOURCE.replace(declaration, &format!("static const uint SPLIT = {parts};"));
        compile(&format!("clamp-{parts}"), &source);
    }
    for name in [
        "decode",
        "positions",
        "instances",
        "instances_sanitized",
        "triangles",
        "copy",
    ] {
        let path = format!("src/rt/{name}.hlsl");
        println!("cargo::rerun-if-changed={path}");
        let source = fs::read_to_string(path).expect("read ray tracing helper");
        compile(&format!("rt-{name}"), &source);
        if name == "triangles" {
            compile("rt-paired", &format!("#define BATCH_COPIES 1\n{source}"));
        }
    }
    println!("cargo::rustc-cfg=larp_helper_dxc");
}
