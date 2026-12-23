use std::path::Path;

use anyhow::{Context, Result};

use crate::{Console, Unimplemented};

pub fn run(
    exe: &Path,
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Console,
    stream_budget: Option<u64>,
    card_budget: Option<u64>,
    title_args: &[String],
) -> Result<()> {
    use std::sync::Arc;
    use larp_hle::{HleResolver, HostPolicy};
    use larp_loader::{BindReport, UnimplementedPolicy, WithTitleDlls};

    // A title that relaunched itself: the old process must be gone first.
    larp_hle::modules::lifecycle::wait_for_previous();
    // Release DualSense triggers and pad rumble on every way out of the run:
    // an error before the title starts, a panic, or its normal end (larpcity
    // bb3ce1d). The end of the title also releases them (below); the first
    // call does the work.
    struct PadReleaseGuard;
    impl Drop for PadReleaseGuard {
        fn drop(&mut self) {
            // LARP_SAVE_WRITER (soggybiscot 14dec): drain queued saves on every
            // way out of the run; nothing when off.
            larp_hle::modules::xgamesave::at_exit();
            larp_hle::modules::gameinput::end();
        }
    }
    let _pad_release = PadReleaseGuard;
    let cfg = larp_core::Config::load()?;
    // LARP_STARTUP_EXEC_IN_PLACE (on unless 0/off; larpcity PR #6868): patch the
    // startup executable in its own allocation instead of holding the original
    // alongside the patched copy (two ~115 MB blocks at startup). Off keeps the
    // old two-copy path exactly; original then holds the unpatched bytes until
    // the load below, and is dropped with prepared.
    let mut original: Option<Vec<u8>> = None;
    let prepared = if larp_core::switch_on("LARP_STARTUP_EXEC_IN_PLACE") {
        larp_loader::prepare_owned(
            std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?,
        )?
    } else {
        let bytes =
            std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
        let prepared = larp_loader::prepare(&bytes)?;
        original = Some(bytes);
        prepared
    };
    // Retained (32 bytes) for read_hud_original callers after prepared drops.
    let _original_hash = prepared.original_hash;
    let hash = prepared.original_hash.to_hex();
    let build = larp_game::identify(&hash);
    match build {
        Some(build) => println!("build          {} ({hash})", build.label),
        None => println!("build          unknown ({hash})"),
    }

    // Pipelines kept resident across runs (`LARP_KEEP_GRAPHICS_PIPELINES`),
    // before the title starts creating any.
    larp_hle::modules::d3d12x::configure_graphics_pipeline_residency(keep_graphics_pipelines(
        std::env::var_os("LARP_KEEP_GRAPHICS_PIPELINES").as_deref(),
    ));

    let images = cfg.cache_subdir("images")?;
    larp_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?);
    // Our replacement shaders, before the title starts.
    larp_hle::modules::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    // DirectStorage's decoded results, beside the translations.
    larp_hle::modules::dstorage::use_cache(cfg.cache_subdir("dstorage")?);
    let image = larp_loader::load(&prepared, &images)?;
    // The title's watchdog is fed while a draw or dispatch waits for its
    // pipeline (`larp_gpu::pipeline`, "wait for every pipeline").
    if let Some(heartbeat) = larp_loader::watchdog_heartbeat(image.base(), &prepared.original_hash) {
        larp_hle::modules::d3d12x::feed_watchdog_at(heartbeat);
    }
    quiet_title_watchdog(image.base(), &prepared.original_hash);
    // The program is mapped from the copy load wrote. prepared drops
    // here, and with LARP_STARTUP_EXEC_IN_PLACE off so does the retained
    // original; on, there is no second copy to hold (the unpatched bytes are
    // re-read and hash-verified on demand by read_hud_original).
    drop(prepared);
    drop(original);
    larp_hle::runtime::set_main_image(image.base());
    larp_hle::runtime::set_image_path(image.base(), exe);
    larp_hle::modules::kernel::set_title_args(exe, title_args);
    println!(
        "mapped at      {:#x} (preferred {:#x})",
        image.base(),
        image.info().image_base
    );
    let resolver = HleResolver::new(if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    });
    let wanted = |dll: &str| title_dll(&resolver.host, dll);
    let title_dir = exe.parent().unwrap_or(Path::new("."));
    let title = larp_hle::runtime::Title::beside(title_dir);
    let storage = cfg.data_subdir(&format!("{:08X}/storage", title.id))?;
    println!(
        "title          {:08X}, storage {} ({} MB)",
        title.id,
        storage.display(),
        title.storage_bytes >> 20
    );
    // The console's fixed drives: the package as `G:`, temporary files `T:`.
    larp_hle::modules::files::mount_at('G', title_dir);
    let temp = cfg.data_subdir(&format!("{:08X}/temp", title.id))?;
    larp_hle::modules::files::mount_at('T', &temp);
    larp_hle::runtime::set_title(larp_hle::runtime::Title { storage, ..title });
    larp_hle::console::set(match console {
        Console::SeriesX => larp_hle::console::Console::SeriesX,
        Console::SeriesS => larp_hle::console::Console::SeriesS,
    });
    println!("console        {}", larp_hle::console::current().name());
    larp_hle::cardmem::ask(card_budget.map(|mb| mb << 20));
    larp_hle::modules::gameinput::monitor_apple_memory();
    let dlls = larp_loader::load_title_dlls(image.info(), title_dir, &images, &wanted)?;
    for (name, dll) in &dlls {
        println!("title dll      {name} at {:#x}", dll.base());
        larp_hle::runtime::set_image_path(dll.base(), &title_dir.join(name));
    }

    let policy = match unimplemented {
        Unimplemented::Trap => UnimplementedPolicy::Trap,
        Unimplemented::Zero => UnimplementedPolicy::ReturnZero,
    };
    let with_dlls = WithTitleDlls {
        inner: &resolver,
        dlls: &dlls,
    };
    let show = |name: &str, report: BindReport| {
        println!(
            "bound          {name}: {} hle, {} host, {} title, {} missing",
            report.hle,
            report.host,
            report.title,
            report.missing.len()
        );
        for m in &report.missing {
            println!("  missing      {}!{}", m.dll, m.symbol);
        }
    };
    for (name, dll) in &dlls {
        show(name, dll.bind_imports(&with_dlls, policy)?);
    }
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
    show(&exe_name, image.bind_imports(&with_dlls, policy)?);
    if !execute {
        println!("not executing (pass --execute to start the title)");
        return Ok(());
    }
    // The settings file before the hooks that read it: the DualSense's
    // haptics hook the mixer this run only when the pad haptics row says so.
    larp_hle::settings::load(larp_hle::runtime::title().settings_file());
    // Experimental Reflex 2 Frame Warp: read its tuning/LARP_FRAME_WARP controls
    // (off by default; no filesystem scan or DLL load while off).
    larp_hle::framewarp::init_from_env();
    // LARP_PROMPTS=live (or follow): one hook draws every look and answers
    // the title's icon lookups as they happen, so the prompts on screen
    // follow the device used last (see below, after the settings file).
    let prompts_live = std::env::var("LARP_PROMPTS")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "live" | "follow"));
    // Native PlayStation button prompts (Cross / Circle / Square / Triangle / L1-R2 / Touchpad):
    // enabled automatically when a PlayStation pad is connected or LARP_PROMPTS=playstation
    // (set LARP_PROMPTS=xbox to keep Xbox prompts).
    {
        let prompts_env = std::env::var("LARP_PROMPTS").ok();
        let env_lc = prompts_env.as_deref().map(|s| s.trim().to_ascii_lowercase());
        let want_ps = match env_lc.as_deref() {
            Some("xbox" | "live" | "follow") => false,
            // `LARP_PROMPTS_PAD` (on unless `0`/`off`): `pad` is another name for xbox
            // (larpcity 482e8b0c, BeegSchmooze).
            Some("pad") if larp_core::switch_on("LARP_PROMPTS_PAD") => false,
            Some("playstation" | "ps" | "dualsense") => true,
            _ => larp_hle::modules::gameinput::playstation_pad_present(),
        };
        if want_ps && let Some(b) = build {
            match unsafe {
                larp_game::prompts::hook::install(
                    &image,
                    b.key_prompts,
                    vec![larp_game::prompts::Style::PlayStation],
                    Box::new(|| Some(larp_game::prompts::Style::PlayStation)),
                    false,
                )
            } {
                Ok(()) => println!("prompts        PlayStation symbols: hook placed"),
                Err(refused) => println!("prompts        PlayStation symbols: {refused}"),
            }
        }
        larp_hle::modules::gameinput::install_dualsense_triggers();
    }
    // Which processors title threads run on, before anything starts one.
    larp_hle::modules::placement::start();
    // LARP_PROMPTS=live: the prompts follow the last input (VODKA's live
    // Scaleform prompts). Each look is drawn once and the served movie holds
    // all of them; nothing touched yet shows what a start picks today.
    if prompts_live {
        let (gas, brake) = larp_hle::modules::gameinput::driving_key_caps();
        let _ = larp_game::prompts::use_driving_key_caps(larp_game::prompts::DrivingKeyCaps { gas, brake });
        use larp_game::prompts::{Style, hook::Pick};
        use larp_hle::modules::gameinput::{LastInput, last_input, playstation_pad_present};
        if let Some(b) = build {
            let at_start = if playstation_pad_present() {
                Some(Style::PlayStation)
            } else if larp_hle::settings::key_prompts() {
                Some(Style::KeyCaps)
            } else {
                None
            };
            let pick: Pick = Box::new(move || match last_input() {
                None => at_start,
                Some(LastInput::KeyboardMouse) => Some(Style::KeyCaps),
                Some(LastInput::PlayStationPad) => Some(Style::PlayStation),
                Some(LastInput::Pad) => None,
            });
            // SAFETY: the mapped image, before any title thread runs.
            match unsafe {
                larp_game::prompts::hook::install(
                    &image,
                    b.key_prompts,
                    vec![Style::KeyCaps, Style::PlayStation],
                    pick,
                    true,
                )
            } {
                Ok(()) => println!("prompts        live: keyboard, PlayStation or Xbox by the input used last"),
                Err(refused) => println!("prompts        live: {refused}"),
            }
        }
    }
    // Keyboard key caps in place of the Xbox prompts: GIMZZY, off unless the F10 menu or LARP_KEY_PROMPTS asks.
    if !prompts_live
        && larp_hle::settings::key_prompts()
        && std::env::var("LARP_PROMPTS").ok().is_none_or(|v| !v.trim().eq_ignore_ascii_case("playstation"))
        && let Some(b) = build
    {
        let (gas, brake) = larp_hle::modules::gameinput::driving_key_caps();
        let _ = larp_game::prompts::use_driving_key_caps(larp_game::prompts::DrivingKeyCaps { gas, brake });
        // SAFETY: the mapped image, before any title thread runs.
        match unsafe {
            larp_game::prompts::hook::install(
                &image,
                b.key_prompts,
                vec![larp_game::prompts::Style::KeyCaps],
                Box::new(|| Some(larp_game::prompts::Style::KeyCaps)),
                false,
            )
        } {
            Ok(()) => println!("prompts        keyboard key caps: hook placed"),
            Err(refused) => println!("prompts        keyboard key caps: {refused}"),
        }
    }
    larp_loader::report_crashes();
    larp_loader::log_crashes_to(temp.with_file_name("crashes.log"));
    larp_hle::modules::kernel::report_host_aborts();
    larp_hle::runtime::use_console_timers();
    // Every thread's stack when the title stops for good (the stall observer;
    // skips the wine audio_client_timer flood and caps the walk).
    larp_hle::modules::d3d12x::stacks_at_stall(larp_loader::dump_stacks_for_stall);
    #[cfg(feature = "diagnostics")]
    diagnostics();
    // Before any hook: it aims the title's instructions at moved arrays, and a detour's copy of some would not follow.
    crate::subrender::recording_threads(&hash, image.base()).map_err(anyhow::Error::msg)?;
    bvh_builder(&image, &hash)?;
    crate::hooks::constant_uploads(&hash, image.base());
    crate::hooks::audio_mix_unlock(&hash, image.base());
    crate::hooks::capacities(&hash, image.base());
    crate::pieces::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::stream_pager(&hash, image.base(), stream_budget.map(|mb| mb << 20)).map_err(anyhow::Error::msg)?;
    crate::mips::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::streamed_final(&hash, image.base());
    larp_hle::mouselook::install_for(&hash, image.base());
    // Order matters: join wake (when ported) byte-verifies the wake-workers function first; the futex detour goes in after.
    crate::hooks::sysdep_futex(&hash, image.base());
    // SAFETY: the mapped image, before any title thread runs.
    unsafe { larp_hle::vehicle::install(&hash, image.base()) };
    larp_hle::native_actions::install_for(&hash, image.base());
    // Task-graph join wake (`LARP_JOIN_WAKE=1|report|all`; unset or `0`: nothing placed).
    // From GimzzyLarp V4 via rickestrickster's larp-rr v1.0.4; byte-verifies its 8 sites first.
    // SAFETY: mapped title image; no title thread runs yet.
    unsafe { larp_hle::joinwake::install(&hash, image.base()) };
    crate::hooks::render_phases(&hash, image.base());
    crate::hooks::render_phases_create(&hash, image.base());
    crate::hooks::reflex(&hash, image.base());
    crate::hooks::global_tables(&hash, image.base());
    crate::hooks::descriptor_tables(&hash, image.base());
    crate::hooks::wcheap_final(&hash, image.base());
    // The host card and what the layer does on it (`larp_gpu::vendor`); the upscaler's checks make the device anyway.
    if let Some(line) = larp_hle::vendor::line() {
        println!("gpu            {line}");
    }
    dlss(&hash, &image)?;
    crate::hooks::view_pool_free(&hash, image.base());
    crate::hooks::stream_band_choice(&hash, image.base());
    crate::hooks::settings(&hash, image.base());
    // RT Ultra guards and the opt-in raw-reflection title mode (`LARP_RR_RAW` / `LARP_RR_RAW_TITLE`).
    crate::hooks::rt_ultra(&hash, image.base())?;
    // The title's 16-bit range allocator: its slot ensure under the allocator's lock (DelusionFix, from upstream PR #466).
    crate::hooks::range_allocator(&hash, image.base());
    if matches!(console, Console::SeriesX) {
        crate::display_mode::install(&hash, image.base(), larp_hle::settings::output_size());
    }
    // The title's limit on the camera's turn between frames (fast-turn motion
    // vectors, `LARP_FAST_TURN_MV`), before the title runs.
    crate::hooks::turn_limit(&hash, image.base());
    crate::hooks::rain_height_range(&hash, image.base());
    // Dynamic weather and season fixes (from bandaid 1.0.4 / larp-dilih, by sov87): off unless
    // `LARP_WEATHER_FIX=1`, and only for a build with a weather hook table.
    crate::weather::install(&hash, image.base());
    crate::copyback::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    #[cfg(feature = "diagnostics")]
    crate::hooks::mip_counts(&hash, image.base());
    #[cfg(not(feature = "diagnostics"))]
    crate::hooks::drop_hold(&hash, image.base());
    #[cfg(feature = "diagnostics")]
    crate::hooks::speech(&hash, image.base());
    crate::hooks::video_planes(&hash, image.base());
    crate::heap_events::heap_events(&hash, image.base());
    // The title's 16-bit record-set overflow guard (`LARP_RECSET_GUARD=1|report`;
    // unset or `0`: nothing placed). Last of the hooks in the title's code, so its
    // byte checks see what every other hook left; only for the build the hook
    // tables know. From LarpCeption v1.2.0-rea-super2 (GPL-3.0), from GimzzyLarp.
    {
        let known = larp_game::hooks::hooks(&hash).is_some();
        let size = image.info().size_of_image as usize;
        // SAFETY: the mapped title image of `size` bytes; no title thread runs yet.
        unsafe { larp_hle::recguard::install(image.base(), size, known) };
        // SAFETY: the mapped title image of `size` bytes; no title thread runs yet. The live
        // clock rows (the F10 menu's) verify the build and the clock's instruction themselves.
        unsafe { larp_hle::gameclock::install(&hash, image.base(), size) };
    }
    // Native mods folder (`LARP_NATIVE_MODS=1`; unset: nothing loaded): after every hook,
    // before the title's first thread, so a self-hosting mod sees the finished image.
    crate::mods::load();
    // Co-op notices from the hosted server's log (`LARP_COOP_SERVER_LOG`, set by multiplayer.ps1).
    larp_hle::coop::start();
    let late = LateDlls {
        host: resolver.host.clone(),
        title_dir: title_dir.to_owned(),
        cache_dir: images,
        policy,
        mapped: std::sync::Mutex::new(dlls.clone()),
        lock: LoaderLock::default(),
    };
    larp_hle::runtime::set_title_dll_loader(Box::new(move |file| {
        late.load(file, show).map_err(|e| format!("{e:#}"))
    }));
    // VISE (`LARP_VISE`: only when its files are there; `0` never): after every
    // hook of the layer, so its plugins (native-settings) patch a title the
    // layer is done with; before the title runs, as VISE's proxy would be.
    larp_hle::vise::start(&larp_hle::runtime::title().settings_file());
    // Host DLLs (`LARP_LOAD_DLLS` / `VICTORY_LOAD_DLLS`, e.g. VIrage's ScriptHook VI): told about the
    // mapped title before any title code runs. Unset: nothing.
    crate::host_dlls::load(image.base(), u64::from(image.info().size_of_image), exe);
    // SAFETY: imports are bound; from here on we run title code.
    let main = unsafe { Arc::new(image).spawn_main(dlls, larp_hle::modules::placement::title_thread)? };
    let code = main
        .join()
        .map_err(|_| anyhow::anyhow!("title main thread panicked"))??;
    // The title is done: release any adaptive-trigger effect it left on.
    larp_hle::modules::gameinput::end();
    println!("title exited with {code}");
    Ok(())
}

/// The title's calls into the console's ray-tracing structure builder
/// (`XboxBvhBuilder.dll`) go to `larp_gpu::bvh`, which answers the prebuild with the host's
/// sizes and the build, rehydrate and copy calls with host structures alone (the prebuild with
/// the DLL's own when the host has no ray tracing), and the title's structure memory is the
/// layer's buffers (`crate::hooks::bvh_memory`). Only if all four imports are there and both
/// memory functions are detoured; else no import is touched (a detour placed runs the function
/// as it was), and nothing builds the title's structures.
fn bvh_builder(image: &larp_loader::LoadedImage, hash: &str) -> Result<()> {
    use larp_hle::bvh;
    if bvh::original_builder() {
        tracing::info!("D3DMetal software ray walks: keeping the original builder and its allocator");
        return Ok(());
    }
    const DLL: &str = "xboxbvhbuilder";
    const PREBUILD: &str = "?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@";
    let imports = [
        (PREBUILD, bvh::prebuild as *const () as usize),
        ("?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::build as *const () as usize),
        ("?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::rehydrate as *const () as usize),
        ("?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@", bvh::copy as *const () as usize),
    ];
    // All four first: one missing, or bound to nothing (the prebuild's is called without host
    // ray tracing), leaves every slot as it was.
    let bound = |symbol: &str| image.bound_import(DLL, symbol).is_some_and(|(_, at)| at != 0);
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| !bound(symbol)) {
        tracing::warn!("hook: none for the ray-tracing structure builder: no bound import {missing}");
        return Ok(());
    }
    if !crate::hooks::bvh_memory(hash, image.base()) {
        tracing::warn!("hook: none for the ray-tracing structure builder: its structure memory's functions are not detoured");
        return Ok(());
    }
    let mut console_prebuild = 0;
    for (symbol, entry) in imports {
        let original = image.hook_import(DLL, symbol, entry)?;
        if symbol == PREBUILD {
            console_prebuild = original.unwrap_or(0);
        }
        tracing::debug!("hook: {symbol} (host ray tracing)");
    }
    bvh::now_hooked(console_prebuild);
    Ok(())
}

/// Unless `LARP_UPSCALER=off`: the title's FidelityFX upscaler is answered
/// by DLSS or FSR (`larp_gpu::dlss`, `larp_gpu::fsr`): the four
/// FidelityFX imports go to the layer and the title's upscaler pick is
/// detoured to the FidelityFX path. Everything is checked first (the build's
/// hooks, the imports, NGX and AMD's runtime on the host device); each of
/// the two missing is said, and with neither the title is left as it is.
fn dlss(hash: &str, image: &larp_loader::LoadedImage) -> Result<()> {
    use larp_hle::dlss;
    if !dlss::wanted() {
        return Ok(());
    }
    let not_used = |why: &str| {
        println!("dlss           not used: {why}");
        dlss::not_used(why);
    };
    const DLL: &str = "amd_fidelityfx_loader_xbox";
    let Some(mode) = larp_game::hooks::hooks(hash).and_then(|h| h.upscaler_mode) else {
        not_used("no hooks for this build (the upscaler's pick)");
        return Ok(());
    };
    let imports = [
        ("ffxCreateContext", dlss::create_context as *const () as usize),
        ("ffxDestroyContext", dlss::destroy_context as *const () as usize),
        ("ffxDispatch", dlss::dispatch as *const () as usize),
        ("ffxQuery", dlss::query as *const () as usize),
    ];
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| image.bound_import(DLL, symbol).is_none()) {
        not_used(&format!("no import {missing}"));
        return Ok(());
    }
    // Each upscaler readied by itself: one missing leaves the other.
    let mut ready = false;
    for (upscaler, name, prepared) in [(dlss::DLSS, "DLSS", dlss::prepare()), (dlss::FSR, "FSR", larp_hle::fsr::prepare())] {
        match prepared {
            Ok(line) => {
                println!("dlss           {name}: {line}");
                ready = true;
            }
            Err(why) => {
                println!("dlss           {name} not there: {why}");
                dlss::missing(upscaler, &why);
            }
        }
    }
    if !ready {
        not_used("neither DLSS nor FSR is there");
        return Ok(());
    }
    // The imports first: only the FidelityFX path calls them, and it is not
    // taken until the pick is detoured. The console's FidelityFX code is
    // never called.
    for (symbol, entry) in imports {
        image.hook_import(DLL, symbol, entry)?;
        tracing::debug!("hook: {symbol} (LARP_UPSCALER)");
    }
    if crate::hooks::upscaler_mode(image.base(), &mode) {
        // Frame generation goes by the upscaler dispatch's inputs.
        crate::hooks::camera_source(hash, image.base());
        // Each generator's answer: DLSS's where Streamline is set up,
        // AMD's where its runtime loads (`larp_hle::ffx::prepare`).
        for line in larp_hle::dlssfg::prepare() {
            println!("dlss           {line}");
        }
    }
    Ok(())
}

/// The debugging aids (README): scheduled stack dumps.
#[cfg(feature = "diagnostics")]
fn diagnostics() {
    larp_loader::dump_stacks_on_schedule();
    larp_hle::modules::audio::timing_probe();
}

/// DLLs the host or our runtime provide are never taken from the title.
fn title_dll(host: &larp_hle::HostPolicy, dll: &str) -> bool {
    !host.allows(dll) && !larp_hle::registry().iter().any(|m| m.serves(dll))
}

/// Title DLLs the title loads itself (`LoadLibrary`) that nothing imports,
/// e.g. The title's upscaler behind its FidelityFX loader.
struct LateDlls {
    host: larp_hle::HostPolicy,
    title_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
    policy: larp_loader::UnimplementedPolicy,
    /// Every title DLL mapped so far, to bind new ones against.
    mapped: std::sync::Mutex<Vec<(String, larp_loader::LoadedImage)>>,
    lock: LoaderLock,
}

impl LateDlls {
    /// Every `LoadLibrary` of the title comes here first. Returns a title
    /// image called `file`, mapping it and the title DLLs it needs first,
    /// binding them and running their `DllMain` on the calling thread, as
    /// the Windows loader would; `None` if `file` is no title image.
    fn load(
        &self,
        file: &str,
        show: impl Fn(&str, larp_loader::BindReport),
    ) -> Result<Option<usize>> {
        use larp_hle::runtime::{forget_image, image_named, set_image_path};
        // Waits while another thread initialises a DLL; a `DllMain` that
        // loads another DLL re-enters.
        self.lock.hold(|| {
            if let Some(base) = image_named(file) {
                return Ok(Some(base));
            }
            let new = {
                let mut mapped = self.mapped.lock().unwrap_or_else(|e| e.into_inner());
                let wanted = |dll: &str| title_dll(&self.host, dll) && image_named(dll).is_none();
                let new = larp_loader::load_title_dll(
                    file,
                    &self.title_dir,
                    &self.cache_dir,
                    &wanted,
                )?;
                let hle = larp_hle::HleResolver::new(self.host.clone());
                let old = larp_loader::WithTitleDlls {
                    inner: &hle,
                    dlls: &mapped,
                };
                let resolver = larp_loader::WithTitleDlls {
                    inner: &old,
                    dlls: &new,
                };
                for (name, dll) in &new {
                    println!(
                        "title dll      {name} at {:#x} (loaded by the title)",
                        dll.base()
                    );
                    show(name, dll.bind_imports(&resolver, self.policy)?);
                    set_image_path(dll.base(), &self.title_dir.join(name));
                }
                // Visible before their `DllMain`s run, which may load more.
                mapped.extend(new.iter().cloned());
                new
            };
            let failed = new.iter().enumerate().find_map(|(i, (name, dll))| {
                // SAFETY: bound above, dependencies attached first.
                let attached = unsafe { dll.attach() };
                attached
                    .err()
                    .map(|e| (i, e.context(format!("attaching {name}"))))
            });
            let Some((i, error)) = failed else {
                return Ok(new.last().map(|(_, dll)| dll.base()));
            };
            // As `LoadLibrary` does when a `DllMain` fails: detach what this
            // load attached (the failed one too) and unmap all of it.
            let bases: Vec<_> = new.iter().map(|(_, d)| d.base()).collect();
            self.mapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, d)| !bases.contains(&d.base()));
            for (_, done) in new[..=i].iter().rev() {
                // SAFETY: attached (or failing to) on this thread just now.
                unsafe { done.detach() };
            }
            for (_, dll) in new {
                forget_image(dll.base());
                // SAFETY: detached, and no title code holds it yet.
                unsafe { dll.unload() };
            }
            Err(error)
        })
    }
}

/// The Windows loader lock's shape: one thread at a time, re-entered by
/// the thread that holds it.
#[derive(Default)]
struct LoaderLock {
    owner: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    free: std::sync::Condvar,
}

impl LoaderLock {
    fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let me = std::thread::current().id();
        let lock = || self.owner.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut owner = lock();
            while owner.0.is_some_and(|o| o != me) {
                owner = self.free.wait(owner).unwrap_or_else(|e| e.into_inner());
            }
            *owner = (Some(me), owner.1 + 1);
        }
        let result = f();
        let mut owner = lock();
        owner.1 -= 1;
        if owner.1 == 0 {
            owner.0 = None;
            self.free.notify_one();
        }
        result
    }
}

/// Re-reads the startup executable for a caller that needs the unpatched bytes
/// and refuses bytes whose BLAKE3 differs from the hash taken at preparation,
/// so a file changed on disk during startup is never handed over as the
/// original. Upstream (larpcity PR #6868) calls this only inside its opt-in
/// virtual HUD branch, before hud_virtual::install; Causeway has no
/// virtual-HUD branch yet, so this is the verified seam it must use when one
/// lands (with original_hash retained above) rather than a retained copy.
#[allow(dead_code)]
fn read_hud_original(exe: &Path, original_hash: &blake3::Hash) -> Result<Vec<u8>> {
    let original = std::fs::read(exe)
        .with_context(|| format!("re-reading {} for virtual HUD", exe.display()))?;
    anyhow::ensure!(
        blake3::hash(&original) == *original_hash,
        "virtual HUD: executable changed on disk during startup, restart the title"
    );
    Ok(original)
}

/// `LARP_KEEP_GRAPHICS_PIPELINES=1` keeps every warmed graphics pipeline
/// resident (default off: only the ones earlier draws used are kept).
fn keep_graphics_pipelines(value: Option<&std::ffi::OsStr>) -> bool {
    value == Some(std::ffi::OsStr::new("1"))
}

#[cfg(test)]
mod pipeline_residency_tests {
    use super::keep_graphics_pipelines;
    use std::ffi::OsStr;

    #[test]
    fn residency_is_opt_in_through_the_environment() {
        assert!(!keep_graphics_pipelines(None));
        for off in ["0", "", "on", "true", "no", " 1", "1 "] {
            assert!(!keep_graphics_pipelines(Some(OsStr::new(off))), "{off:?}");
        }
        assert!(keep_graphics_pipelines(Some(OsStr::new("1"))));
    }
}

/// `LARP_TITLE_WATCHDOG=0`: the title's watchdog is told to quit. It ends
/// the process when its heartbeat has not changed for 30 one-second ticks,
/// by writing to address 0 (which reads as a crash); larp
/// feeds the heartbeat while a draw waits for its pipeline, but a stall
/// elsewhere (stream-in, a long driver call) still trips it. In
/// VIctory-NVIDIA every run on an RTX 5060 Laptop that ended at the
/// watchdog's write had stood 30 s with its frames stopped first. The flag is
/// set again every half second, as the title may clear it while it starts.
/// Off by default: with it a real hang stays a hang instead of ending.
fn quiet_title_watchdog(base: usize, hash: &blake3::Hash) {
    if !std::env::var("LARP_TITLE_WATCHDOG").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    let Some(flag) = larp_loader::watchdog_quit_flag(base, hash) else {
        eprintln!("LARP_TITLE_WATCHDOG=0: the title's watchdog is not where it is in 1.0.2.1; left alone");
        return;
    };
    eprintln!("LARP_TITLE_WATCHDOG=0: the title's 30 s watchdog is told to quit");
    let started = std::thread::Builder::new().name("larp-watchdog-off".to_owned()).spawn(move || loop {
        // SAFETY: a byte of the image's writable data (the flag the
        // watchdog reads), found by `watchdog_quit_flag`.
        let byte = unsafe { &*(flag as *const std::sync::atomic::AtomicU8) };
        byte.fetch_or(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(500));
    });
    if let Err(error) = started {
        eprintln!("LARP_TITLE_WATCHDOG=0: the title's watchdog could not be told to quit: {error}");
    }
}

#[cfg(test)]
mod hud_original_tests {
    use super::read_hud_original;
    use anyhow::Result;

    #[test]
    fn virtual_hud_reread_requires_the_original_bytes() -> Result<()> {
        let original = b"unpatched startup executable bytes".to_vec();
        let exe = std::env::temp_dir().join(format!(
            "larp-hud-original-{}-startup-exec",
            std::process::id()
        ));
        std::fs::write(&exe, &original)?;
        let hash = blake3::hash(&original);

        let matching = read_hud_original(&exe, &hash);
        std::fs::write(&exe, b"changed on disk during startup")?;
        let changed = read_hud_original(&exe, &hash);
        std::fs::remove_file(&exe)?;

        assert_eq!(matching?, original);
        let error = changed.expect_err("changed bytes must not pass as the original");
        assert!(error.to_string().contains("executable changed"), "{error}");
        Ok(())
    }
}

