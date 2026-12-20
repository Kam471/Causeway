//! Compile with the baseline x86_64 Apple target. Running this tool is
//! optional. The arm64 launcher and Metal checks never start it implicitly.
#[allow(dead_code)]
#[path = "../../apps/larp/src/cpu_guard.rs"]
mod cpu_guard;
#[path = "../../apps/larp/src/guest/isa.rs"]
mod isa;
use cpu_guard::vectors;
#[path = "../../crates/larp-loader/src/apple/virtual_cpu.rs"]
mod virtual_cpu;

#[cfg(target_os = "macos")]
fn translated() -> bool {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            value: *mut c_void,
            length: *mut usize,
            new_value: *mut c_void,
            new_length: usize,
        ) -> c_int;
    }
    let mut value: c_int = 0;
    let mut length = size_of_val(&value);
    // SAFETY: macOS reads the current process's translation status as an
    // int. The output is writable and null new_value requests a read only.
    let status = unsafe {
        sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&raw mut value).cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    status == 0 && length == size_of_val(&value) && value == 1
}

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "macos")]
    if !translated() {
        eprintln!("Expected an x86_64 process running under Rosetta on Apple Silicon.");
        return std::process::ExitCode::FAILURE;
    }
    #[cfg(target_os = "macos")]
    println!("Rosetta: translated x86_64 process confirmed.");
    println!(
        "Rosetta: virtual Apple CPU reported {}.",
        virtual_cpu::virtual_apple()
    );
    if vectors::requested() {
        return std::process::ExitCode::from(vectors::run() as u8);
    }
    // Distinguish an older runtime missing a required feature from an
    // incorrect calculation on a CPU that reports support.
    let missing = cpu_guard::missing_features(
        cpu_guard::RequiredIsa::X86_64V3,
        cpu_guard::detect_host_features(),
    );
    if !missing.is_empty() {
        // Separate the translator's advertised capabilities from the
        // extended register state the operating system makes available.
        let features = core::arch::x86_64::__cpuid(1).ecx;
        let osxsave = features & (1 << 27) != 0;
        let avx = features & (1 << 28) != 0;
        // SAFETY: only use XGETBV when CPUID reports OSXSAVE.
        let state = if osxsave {
            unsafe { core::arch::x86_64::_xgetbv(0) }
        } else {
            0
        };
        println!(
            "AVX state: advertised {avx}, OSXSAVE {osxsave}, XMM {}, YMM {}.",
            state & 2 != 0,
            state & 4 != 0
        );
        eprintln!("CPU: x86-64-v3 features missing: {}", missing.join(", "));
        return std::process::ExitCode::from(2);
    }
    match isa::check() {
        Ok(()) => {
            println!("CPU: x86-64-v3 arithmetic matched.");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("CPU: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
