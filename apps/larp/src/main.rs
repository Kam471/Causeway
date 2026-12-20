//! `larp`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

/// `println!` and `eprintln!` for this crate, over `larp_core::out`: the
/// standard ones panic when the write fails (a closed pipe, a full disk),
/// which from a hook the title calls ends the game. Defined before the
/// modules, so every one of them says its lines through these. `LARP_CONSOLE_SAFE=0`
/// gives back the standard panic. (Tests keep the standard ones.)
#[cfg(not(test))]
macro_rules! println {
    () => {
        ::larp_core::out::stdout(format_args!(""))
    };
    ($($line:tt)*) => {
        ::larp_core::out::stdout(format_args!($($line)*))
    };
}
// (In some builds only the tests say a line to the standard error.)
#[cfg(not(test))]
#[allow(unused_macros)]
macro_rules! eprintln {
    () => {
        ::larp_core::out::stderr(format_args!(""))
    };
    ($($line:tt)*) => {
        ::larp_core::out::stderr(format_args!($($line)*))
    };
}

#[cfg(windows)]
mod advisor;
#[cfg(windows)]
mod agility;
#[cfg(windows)]
mod census;
#[cfg(windows)]
mod copyback;
#[cfg(windows)]
mod cpu_guard;
#[cfg(windows)]
mod guest;
#[cfg(windows)]
mod display_mode;
#[cfg(windows)]
mod heap_events;
#[cfg(windows)]
mod host_dlls;
#[cfg(windows)]
mod hooks;
mod inspect;
#[cfg(windows)]
mod mips;
#[cfg(windows)]
mod mods;
#[cfg(windows)]
mod pieces;
#[cfg(windows)]
mod precompile;
#[cfg(windows)]
mod run;
mod shader;
#[cfg(unix)]
mod shader_check;
#[cfg(windows)]
mod subrender;
mod translate;
#[cfg(windows)]
mod weather;
#[cfg(windows)]
mod ziplogs;

// `LARP_HEAP=system` goes back to the OS heap (larp-core `allocator`). Source funk-larp e22591a.
#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static HEAP: larp_core::allocator::LarpAlloc = larp_core::allocator::LarpAlloc;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
#[cfg(windows)]
use clap::ValueEnum;

#[derive(Parser)]
#[command(
    name = "larp",
    version,
    about = if cfg!(windows) { "Run an Xbox Series title natively on Windows" }
            else { "Causeway offline tools. Title execution requires the Windows layer." }
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[cfg(windows)]
    /// Bundle play.log, the other logs and the settings files into a .zip (Windows user name removed) for a bug report.
    #[command(name = "ziplogs", alias = "zip-logs")]
    ZipLogs,
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    #[cfg(windows)]
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`LARP_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Check synthetic guest shaders without Wine, a game or a GPU.
    #[cfg(unix)]
    ShaderCheck {
        /// Also validate DXIL with a trusted native dxv at CAUSEWAY_DXV.
        #[arg(long)]
        validate: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with the Windows SDK validator (`LARP_DXIL`)
        /// or a native dxv executable on macOS or Linux (`CAUSEWAY_DXV`).
        #[arg(long, hide = !cfg!(any(windows, unix)))]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long, hide = !cfg!(windows))]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core).
        #[arg(long)]
        jobs: Option<usize>,
        /// Translate as the layer's retry after a host refusal does
        /// (`larp_shader::emit::translate_conservative`; with
        /// `LARP_HOST_MIN_WAVE` and `LARP_HOST_MAX_WAVE` for the host's waves).
        #[arg(long)]
        conservative: bool,
    },
    #[cfg(windows)]
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory).
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// The title's budget for streamed memory (texture levels and
        /// geometry) in MB, in place of the one it sets for the console it
        /// sees: for a card with less memory than that console. Lower
        /// only; the title drops levels to fit.
        #[arg(long, value_name = "MB")]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card.
        #[arg(long, value_name = "MB")]
        card_budget: Option<u64>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Show the paths the environment gives (`LARP_GAME_DIR`,
    /// `LARP_CACHE_DIR`, `LARP_DATA_DIR`) and check them.
    Config,
    #[cfg(windows)]
    /// Test the x64 guest runtime and optional devices without opening a title.
    GuestCheck(guest::Checks),
    #[cfg(target_os = "macos")]
    /// Report Mac memory and native Metal capabilities without running a workload.
    MetalInfo,
    #[cfg(target_os = "macos")]
    /// Verify mip chains, array sampling, volumes and BC transfers in Metal.
    MetalTextures {
        /// Check R32_UINT writes and RGB9E5 reads instead of the transfer suite.
        #[arg(long)]
        lighting: bool,
        /// Compare offset sampling, gradients, bias and depth with the guest reference.
        #[arg(long, conflicts_with = "lighting")]
        sampling: bool,
    },
    #[cfg(target_os = "macos")]
    /// Verify a synthetic rectangle across two offscreen Metal render passes.
    MetalDraw,
    #[cfg(target_os = "macos")]
    /// Verify indirect draws, depth, blending and MSAA or check Metal composition.
    MetalRender {
        /// Produce and validate the count and commands in GPU memory before drawing.
        #[arg(long)]
        gpu: bool,
        /// Composite SDR and HDR10 images with centred and scaled interface layers.
        #[arg(long, conflicts_with = "gpu")]
        planes: bool,
    },
    #[cfg(target_os = "macos")]
    /// Check Metal compute and texture readback using a synthetic tiled image.
    MetalCheck {
        /// Transfers to discard after the first one.
        #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u32).range(0..=10_000))]
        warmup: u32,
        /// Timed, verified transfers.
        #[arg(long, default_value_t = 120, value_parser = clap::value_parser!(u32).range(1..=100_000))]
        samples: u32,
        /// Write ordered timings to stdout and the summary to stderr.
        #[arg(long)]
        csv: bool,
    },
    #[cfg(windows)]
    /// Put NVIDIA's shader heap setting into this program's driver profile
    /// (`larp-gpu` `nvprofile.rs`). Exit code 0 set, 1 failed, 2 needs
    /// administrator rights, 3 nothing to do here.
    Nvprofile,
    #[cfg(windows)]
    /// Make the game's pipelines before play, outside the game: translate
    /// the shaders in the given files (the game's shaders.rpf, its exe and
    /// DLLs) and create every pipeline earlier runs listed, on every
    /// processor, into the caches the game loads (`LARP_CACHE_DIR`). Run it
    /// with the game's `LARP_*` switches; resumable.
    Precompile {
        /// Files or folders to translate the shaders of (none: only the listed pipelines).
        paths: Vec<PathBuf>,
        /// Only the pipelines runs drew with, and the compute pipelines.
        #[arg(long)]
        used_only: bool,
        /// Translate the shaders only; make no pipelines and leave the pipeline stamp as it is.
        #[arg(long)]
        translate_only: bool,
        /// Return at once when nothing changed since the last precompile.
        #[arg(long)]
        if_needed: bool,
        /// Threads (default: every logical processor, held to the memory's cap unless `LARP_PRECOMPILE_MEMORY_CAP=0`).
        #[arg(long)]
        jobs: Option<usize>,
        /// Progress as lines on stdout (`progress <done>/<total> <phase> <seconds left>`), for the launcher.
        #[arg(long)]
        progress: bool,
    },
    #[cfg(windows)]
    /// Hidden: started by a crashing larp to write its memory dump from
    /// outside it (`larp_loader::crash_dump_helper`, which reads the words).
    #[command(hide = true)]
    CrashDump {
        #[arg(num_args = 0.., allow_hyphen_values = true)]
        words: Vec<std::ffi::OsString>,
    },
}

#[cfg(windows)]
#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[cfg(windows)]
#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

fn main() -> Result<()> {
    // The crash dump's helper loads nothing else: no CPU guard, no log, no
    // Direct3D 12 choice, no profiler wait. The crashed process waits for
    // its exit code. Parsed first, before anything else here runs.
    #[cfg(all(windows, target_arch = "x86_64"))]
    if cpu_guard::vectors::requested() {
        std::process::exit(cpu_guard::vectors::run());
    }
    let cli = Cli::parse();
    #[cfg(windows)]
    if let Command::CrashDump { words } = &cli.command {
        std::process::exit(larp_loader::crash_dump_helper(words));
    }
    // Fail fast before any x86-64-v3 code can run (from larp-more-better v0.4.1).
    #[cfg(windows)]
    {
        cpu_guard::check_host_cpu_or_exit();
        agility::choose();
    }
    larp_core::logging::init();
    if let Some(ms) = larp_core::allocator::tune_purge() {
        tracing::info!(purge_delay_ms = ms, "allocator: mimalloc gives freed pages back after this delay (LARP_MIMALLOC_PURGE=0 keeps its own 10 ms)");
    }
    // The menu's display language: English unless LARP_LANGUAGE names one of
    // the bundled catalogues (the community menu's localisation).
    let language = std::env::var("LARP_LANGUAGE").ok();
    larp_core::i18n::initialize(Some(language.as_deref().unwrap_or("en")));
    // GIMZZY: author notice (GPL-3.0 section 7(b), COPYRIGHT-GIMZZY.txt).
    tracing::info!("start: GIMZZY build");
    larp_tracy::thread_name("larp-main");
    larp_tracy::wait_for_profiler();
    match cli.command {
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        #[cfg(windows)]
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        #[cfg(unix)]
        Command::ShaderCheck { validate } => shader_check::run(validate),
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            jobs,
            conservative,
        } => {
            // `LARP_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            // there, with the end of the title's slots that follows from it.
            if let Some(n) = view_limit_from_env(std::env::var("LARP_VIEW_LIMIT").ok().as_deref()) {
                #[cfg(windows)]
                larp_hle::translate_as_host(n);
                #[cfg(not(windows))]
                anyhow::bail!("LARP_VIEW_LIMIT={n} requires the Windows descriptor heap");
            }
            translate::run(paths, validate, pipelines, list, jobs, conservative)
        }
        #[cfg(windows)]
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            stream_budget,
            card_budget,
            title_args,
        } => {
            // Choose the XInput module before its first call (delay-loaded XInput, from
            // larp-more-better v0.4.1): a proxy beside larp.exe must not run its DllMain at start.
            if execute {
                mods::load_xinput()?;
            }
            advisor::check();
            run::run(&exe, unimplemented, strict, execute, console, stream_budget, card_budget, &title_args)
        }
        #[cfg(windows)]
        Command::ZipLogs => ziplogs::run(),
        #[cfg(windows)]
        Command::GuestCheck(checks) => guest::run(checks),
        Command::Config => show_config(),
        #[cfg(target_os = "macos")]
        Command::MetalInfo => {
            println!("{}", larp_gpu::metal::system_info());
            Ok(())
        }
        #[cfg(target_os = "macos")]
        Command::MetalTextures { lighting, sampling } => {
            let result = if lighting {
                larp_gpu::metal::check_lighting()?
            } else if sampling {
                larp_gpu::metal::check_sampling()?
            } else {
                larp_gpu::metal::check_textures()?
            };
            println!("{result}");
            Ok(())
        }
        #[cfg(target_os = "macos")]
        Command::MetalDraw => {
            let device = larp_gpu::metal::check_draw()?;
            println!("Synthetic rectangle on {device}. Both render passes matched the CPU reference.");
            Ok(())
        }
        #[cfg(target_os = "macos")]
        Command::MetalRender { gpu, planes } => {
            let result = if planes {
                larp_gpu::metal::check_planes()?
            } else if gpu {
                larp_gpu::metal::check_generated_render()?
            } else {
                larp_gpu::metal::check_render()?
            };
            println!("{result}");
            Ok(())
        }
        #[cfg(target_os = "macos")]
        Command::MetalCheck { warmup, samples, csv } => {
            let report = larp_gpu::metal::check(warmup as usize, samples as usize)?;
            if csv {
                eprintln!("{report}");
                report.timings.write_csv(std::io::BufWriter::new(std::io::stdout().lock()))?;
            } else {
                println!("{report}");
            }
            Ok(())
        }
        #[cfg(windows)]
        Command::Nvprofile => std::process::exit(larp_hle::nvprofile::command()),
        #[cfg(windows)]
        Command::Precompile { paths, used_only, if_needed, jobs, progress, translate_only } => precompile::run(paths, used_only, if_needed, jobs, progress, translate_only),
        // Ended above, before the log is set up.
        #[cfg(windows)]
        Command::CrashDump { .. } => Ok(()),
    }
}

fn show_config() -> Result<()> {
    let cfg = larp_core::Config::load()?;
    let game = match &cfg.game_dir {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = larp_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

/// Paths given on the command line, or the game directory (`LARP_GAME_DIR`).
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let game = larp_core::Config::load()?.game_dir;
    anyhow::ensure!(game.is_some(), "no paths given and LARP_GAME_DIR is not set");
    Ok(game.into_iter().collect())
}

/// Parses the diagnostic null-slot override. Trim shell-added whitespace,
/// as other LARP switches do.
fn view_limit_from_env(value: Option<&str>) -> Option<u32> {
    value.and_then(|value| value.trim().parse().ok())
}

#[cfg(test)]
mod view_limit_tests {
    use super::view_limit_from_env;

    #[test]
    fn view_limit_accepts_shell_whitespace() {
        assert_eq!(view_limit_from_env(Some(" 1024 ")), Some(1024));
        assert_eq!(view_limit_from_env(Some("1024 ")), Some(1024));
        assert_eq!(view_limit_from_env(Some("\t1024\n")), Some(1024));
    }

    #[test]
    fn view_limit_ignores_missing_or_invalid_values() {
        for value in [None, Some(""), Some("   "), Some("abc"), Some("4294967296")] {
            assert_eq!(view_limit_from_env(value), None, "{value:?}");
        }
    }
}
#[cfg(all(test, target_os = "macos"))]
mod macos_cli_tests {
    use super::{Cli, Command};
    use clap::Parser;

    #[test]
    fn offers_metal_without_advertising_windows_execution() {
        assert!(matches!(Cli::try_parse_from(["larp", "metal-check"]).unwrap().command, Command::MetalCheck { .. }));
        assert!(matches!(Cli::try_parse_from(["larp", "metal-draw"]).unwrap().command, Command::MetalDraw));
        assert!(matches!(Cli::try_parse_from(["larp", "metal-info"]).unwrap().command, Command::MetalInfo));
        assert!(matches!(Cli::try_parse_from(["larp", "metal-textures"]).unwrap().command, Command::MetalTextures { lighting: false, sampling: false }));
        assert!(matches!(Cli::try_parse_from(["larp", "metal-textures", "--lighting"]).unwrap().command, Command::MetalTextures { lighting: true, sampling: false }));
        assert!(matches!(Cli::try_parse_from(["larp", "metal-textures", "--sampling"]).unwrap().command, Command::MetalTextures { lighting: false, sampling: true }));
        assert!(Cli::try_parse_from(["larp", "metal-textures", "--lighting", "--sampling"]).is_err());
        assert!(Cli::try_parse_from(["larp", "metal-textures", "example.exe"]).is_err());
        assert!(Cli::try_parse_from(["larp", "metal-draw", "--csv"]).is_err());
        assert!(matches!(Cli::try_parse_from(["larp", "metal-render"]).unwrap().command, Command::MetalRender { gpu: false, planes: false }));
        assert!(matches!(Cli::try_parse_from(["larp", "metal-render", "--gpu"]).unwrap().command, Command::MetalRender { gpu: true, planes: false }));
        assert!(matches!(Cli::try_parse_from(["larp", "metal-render", "--planes"]).unwrap().command, Command::MetalRender { gpu: false, planes: true }));
        assert!(Cli::try_parse_from(["larp", "metal-render", "--planes", "--gpu"]).is_err());
        assert!(Cli::try_parse_from(["larp", "metal-render", "--samples", "1"]).is_err());
        for (flag, count) in [("--samples", "0"), ("--samples", "100001"), ("--warmup", "10001")] {
            assert!(Cli::try_parse_from(["larp", "metal-check", flag, count]).is_err());
        }
        for name in ["run", "precompile", "nvprofile", "crash-dump"] {
            assert!(Cli::try_parse_from(["larp", name, "example.exe"]).is_err());
        }
        let help = <Cli as clap::CommandFactory>::command().render_help().to_string();
        assert!(help.contains("metal-check") && !help.contains("nvprofile"), "{help}");
    }
}

#[cfg(all(test, windows))]
mod crash_dump_cli_tests {
    use super::{Cli, Command};
    use clap::Parser;

    /// The crash dump's helper takes the words a crashing larp gives it,
    /// and is not listed in the help. (This tree's NVIDIA command is
    /// `nvprofile`, upstream's `nv-profile` being absent here.)
    #[test]
    fn crash_dump_is_hidden_and_takes_its_words() {
        let argv = ["larp", "crash-dump", "kind=small", "pid=4892", "thread=7", "pointers=0x1f0", r"out=F:\a b\c.dmp.part"];
        let Command::CrashDump { words } = Cli::try_parse_from(argv).unwrap().command else {
            panic!("not crash-dump");
        };
        assert_eq!(words, argv[2..].iter().map(std::ffi::OsString::from).collect::<Vec<_>>());
        let help = <Cli as clap::CommandFactory>::command().render_help().to_string();
        assert!(help.contains("nvprofile") && !help.contains("crash-dump"), "{help}");
    }
}
