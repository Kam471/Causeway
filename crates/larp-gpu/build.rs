//! Compiles D3D12 Memory Allocator and the layer's two C functions over it (`d3d12ma/`), for
//! `src/texheap.rs`. Only a Windows target has D3D12.

fn main() {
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
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp")
        .warnings(false)
        .compile("larp_d3d12ma");
}
