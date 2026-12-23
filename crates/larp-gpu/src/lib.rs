//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

/// Low RAM guard (`larp_hle` dstorage `lowram`): takes the NVIDIA driver's
/// shader cache out of the process's working set now, on an idle thread of
/// its own.
pub fn trim_driver_cache_for_low_ram(free_mb: u64) {
    drivercache::trim_now(free_mb);
}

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

mod bgidle;
mod submitzones;
pub mod framewaits;
pub mod monitor;
#[cfg(feature = "aftermath")]
mod aftermath;
mod allocators;
mod askwhy;
mod texheap;
mod barriers;
mod byteviews;
pub mod nvprofile;
mod pix;
mod posfetch;
mod made;
mod heaps;
mod heapahead;
mod submitahead;
mod sparse;
pub mod cardmem;
mod card_pool;
mod directslab;
mod hdrauto;
mod ramtrim;
mod hostmem;
mod drivercache;
mod gpucounters;
mod poolheap;
mod placedrt;
pub mod heapfeed;
/// What ends the host's render passes, counted.
#[cfg(feature = "diagnostics")]
mod passes;
pub mod pager;
pub mod pieces;
/// Streamed mip levels on the card, under handles (in the title's memory's place).
pub mod mips;
mod bufobj;
/// The title's freed view slots, held back from its pool while lists in flight can name them.
pub mod slotfree;
/// Diagnostics: what each host descriptor shows, and those that show a destroyed object.
mod shows;
/// Diagnostics: the slots a material's texture-index table names, by what each names.
#[cfg(feature = "diagnostics")]
pub mod tableslots;
pub mod bvh;
pub mod dlss;
pub mod dlssfg;
pub mod framewarp;
pub mod mfg;
mod fgresume;
mod gbuffer;
mod rrdecode;
pub mod rrhit;
pub mod rrraw;
pub mod ffx;
pub mod fsr;
mod fsrfg;
mod mvfg;
mod ngx_present;
pub mod capture;
pub mod console;
pub mod cpus;
pub mod copyback;
#[cfg(feature = "diagnostics")]
mod constcheck;
#[cfg(feature = "diagnostics")]
pub mod passrec;
#[cfg(feature = "diagnostics")]
mod copystat;
mod cpusample;
pub mod descriptor;
pub mod device;
mod draw;
mod perf_flags;
pub mod dxgi;
pub mod fence;
pub mod frame;
mod finals;
pub mod cardzones;
mod fillclose;
mod formatviews;
mod hairtables;
mod halves;
pub mod hdr;
mod detile_gpu;
mod hitch;
mod host;
mod hostcaps;
mod threads;
mod bufahead;
mod copyslab;
mod indirect;
pub mod list;
#[cfg(feature = "diagnostics")]
mod loopreport;
mod lookedmemo;
pub mod object;
mod outputrate;
pub mod overlay;
pub mod pipeline;
mod primitive;
pub mod query;
pub mod queue;
mod queues;
pub mod reflex;
pub mod streamline;
pub mod vendor;
pub mod regions;
mod paging;
mod residency;
mod residprio;
pub mod resource;
pub mod root;
pub mod rootsize;
mod rt;
mod sampler;
/// Static samplers made in one order for the driver's cache (`LARP_SAMPLER_ORDER`).
pub mod shader_cache;
pub mod shader_replace;
pub mod sharpen;
mod postfx;
mod memory;
mod shadow;
mod portswitch;
mod safecopy;
mod staging;
#[cfg(feature = "diagnostics")]
mod nullviews;
#[cfg(feature = "diagnostics")]
mod skinstat;
pub mod signature;
pub mod texevents;
/// The title's culling chain waits for its pipelines (`LARP_CULL_FIRST`, DILIH's port).
mod cullfirst;
#[cfg(feature = "diagnostics")]
mod pickwatch;
#[cfg(feature = "diagnostics")]
mod texlevels;
pub mod nvheap;
mod tdr;
mod texture;
mod titleviews;
pub mod planes;
mod stall;
pub mod streamed;
pub mod tablefill;
mod vmcalls;
mod watch;
mod watch_reset;
mod watchbuckets;
pub mod wcheap;
pub mod wcdemand;
#[cfg(feature = "diagnostics")]
mod writers;

pub use host::{
    adapter_info, alt_enter, ask_fullscreen, cursor_free, on_alt_enter, on_background_thread, on_every_report,
    on_failure, on_frame_thread, on_report, on_window_input, set_borderless, shown_borderless, window_input,
};
pub use hostmem::title_wc_heap;
pub use titleviews::title_memory_view;
/// For the runtime's changes of mapping (`larp-hle` xmem): `f`, a call
/// that maps (`unmap` false) or takes away (true) a view of title memory,
/// timed with our own memory-map calls in diagnostics builds.
pub fn mapping_call<T>(unmap: bool, f: impl FnOnce() -> T) -> T {
    let _zone = if unmap {
        larp_tracy::zone!("title memory: unmap a view")
    } else {
        larp_tracy::zone!("title memory: map a view")
    };
    vmcalls::timed(f, |_| if unmap { vmcalls::Vm::Unmap } else { vmcalls::Vm::Map })
}
/// The runtime's memory-map calls other than mapping a view into a
/// placeholder and taking one away ([`mapping_call`]).
#[derive(Clone, Copy)]
pub enum MappingCall {
    /// Splitting a placeholder around a range before mapping a view there,
    /// or joining the placeholders a range lies over.
    Split,
}
/// For the runtime's other memory-map calls: `f`, a call of kind `kind`,
/// timed with our own memory-map calls in diagnostics builds; `ok` says
/// whether it did what it was asked (a split that failed is counted apart).
pub fn mapping_call_of<T>(kind: MappingCall, f: impl FnOnce() -> T, ok: impl FnOnce(&T) -> bool) -> T {
    let _zone = match kind {
        MappingCall::Split => larp_tracy::zone!("title memory: split a placeholder"),
    };
    vmcalls::timed(f, |r| match kind {
        MappingCall::Split if ok(r) => vmcalls::Vm::Split,
        MappingCall::Split => vmcalls::Vm::SplitFailed,
    })
}
/// Diagnostics, for the runtime's changes of mapping: counts `n` under
/// `what` (0 scattered mappings, 1 their pages, 2 their runs of addresses
/// that follow one another, 3 pages mapped where they are shown already,
/// 4 placeholder splits not made as the range was known to be one
/// placeholder, 5 of those mappings failing all the same).
pub fn mapping_note(what: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_note(what, n);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (what, n);
}
/// Where a change of title memory's mapping comes from ([`mapping_change`]).
#[derive(Clone, Copy)]
pub enum MappingOrigin {
    /// `XMemMapPhysicalPages` called by `XMemMapPhysicalPagesScatter`, page
    /// by page.
    Scatter,
    /// `XMemMapPhysicalPages` called by the title, returning to `at`; the
    /// title's image is at `image` (0 unknown).
    Title { at: usize, image: usize },
}
/// Diagnostics: one change of title memory's mapping from `origin`, mapping
/// (`map`) or clearing `pages` pages.
pub fn mapping_change(origin: MappingOrigin, map: bool, pages: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_change(origin, map, pages);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (origin, map, pages);
}
pub use watch::{
    ViewShort, kernel_write_begins, kernel_wrote, title_memory_reading, title_memory_remapped,
    title_memory_remapping,
    title_memory_view_again, title_memory_view_call, title_memory_view_cut, title_memory_view_short,
};

/// A switch that is on unless its variable is `0` or `off` (the DILIH ports' `LARP_*`
/// switches, on by default).
pub(crate) fn switch_on(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| {
        let v = v.trim();
        v != "0" && !v.eq_ignore_ascii_case("off")
    })
}

/// A port's switch, read once by its caller: says whether it is on.
pub(crate) fn said_switch(name: &str, on: bool, what: &str) -> bool {
    if on {
        tracing::info!("{what}: on by default ({name}=0 turns it off)");
    } else {
        tracing::info!("{what}: off ({name}=0)");
    }
    on
}
