// The standalone Rosetta test includes this file by path. Resolve the
// child relative to this file for both rustc and the regular crate.
#[cfg(any(windows, test))]
#[path = "virtual_cpu/process.rs"]
mod process;
#[cfg(windows)]
pub use process::{Process, process};

/// Rosetta advertises this CPU brand on Apple Silicon. Read the three
/// extended CPUID leaves locally. Never persist the CPU brand string.
#[cfg(target_arch = "x86_64")]
pub fn virtual_apple() -> bool {
    use std::arch::x86_64::__cpuid;
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return false;
    }
    let mut brand = [0u8; 48];
    for (i, chunk) in brand.chunks_exact_mut(16).enumerate() {
        let r = __cpuid(0x8000_0002 + i as u32);
        for (dst, value) in chunk.chunks_exact_mut(4).zip([r.eax, r.ebx, r.ecx, r.edx]) {
            dst.copy_from_slice(&value.to_le_bytes());
        }
    }
    brand
        .windows(b"VirtualApple".len())
        .any(|w| w == b"VirtualApple")
}

#[cfg(not(target_arch = "x86_64"))]
pub fn virtual_apple() -> bool {
    false
}
