//! Our implementation of the Xbox system API surface.
//!
//! A title imports from three kinds of DLLs, and each gets its own policy:
//!
//! | kind | examples | handled by |
//! |------|----------|------------|
//! | Windows API sets the console shares with PC | `api-ms-win-core-synch-*`, `ws2_32.dll` | host pass-through, overridden here where console behaviour differs (paths, memory) |
//! | console-only system APIs | `xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll` | implemented here, in [`modules`] |
//! | anything else | | an unimplemented-import stub from the loader |
//!
//! Resolution order for every import: an implementation in [`modules`],
//! then the host if [`HostPolicy`] allows that DLL, then `Missing`.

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

/// Asserts a struct's size and field offsets against the Xbox console ABI.
#[cfg(test)]
macro_rules! assert_layout {
    ($t:ty, $size:expr, { $($field:ident: $offset:expr),* $(,)? }) => {{
        assert_eq!(::core::mem::size_of::<$t>(), $size, "size of {}", stringify!($t));
        $(
            assert_eq!(
                ::core::mem::offset_of!($t, $field),
                $offset,
                "{}.{}",
                stringify!($t),
                stringify!($field)
            );
        )*
    }};
}

mod achievements;
mod presence;
pub mod coop;
pub mod rrtitle;
pub mod rtultra;
mod host;
pub mod firstperson;
/// `LARP_JOIN_WAKE=1|report|all` (unset or `0`: nothing placed): wake sleeping job workers
/// when the main thread joins a task graph with queued work. From GimzzyLarp V4 via larp-rr.
pub mod joinwake;
pub mod modules;
pub mod mouselook;
/// `LARP_NATIVE_ACTIONS`: the title's own controls for what a pad cannot
/// express (wheel weapon switch, headlights, quick throw, shoulder, dive,
/// aim from a vehicle), and the right-stick minigame context (VODKA, GPL-3.0).
pub mod native_actions;
pub mod vehicle;
mod registry;
pub mod rainrange;
pub(crate) mod rawmotion;
/// `LARP_RECSET_GUARD=1|report` (unset or `0`: nothing placed): the title's
/// 16-bit record-set overflow guard (LarpCeption v1.2.0-rea-super2, GPL-3.0).
pub mod recguard;
pub mod runtime;
pub mod settings;

/// `LARP_EXIT_GAME=1`: the pause menu's Exit Game closes the title
/// (larpcity/larp #613, by way of larp-dilih).
pub mod exitgame;

/// Live time of day and weather set/cycle steps from the settings menu's
/// clock rows (SomeRandomGame 993f131): nothing is written unless the
/// player uses a row.
pub mod gameclock;

/// `LARP_VISE` (VISE's files present = started, `0` = never): VISE, the
/// script extender, started in this process the way its proxy does, for
/// native-settings in the game's own Settings screen (`LARP_NS_XML`).
pub mod vise;

pub use host::HostPolicy;
pub use registry::{HleExport, HleModule, registry};
pub use larp_gpu::bvh;
pub use larp_gpu::rrraw;
pub use larp_gpu::rrhit;
pub use larp_gpu::cardmem;
pub use larp_gpu::cardzones;
pub use larp_gpu::dlss;
pub use larp_gpu::dlssfg;
pub use larp_gpu::framewarp;
pub use larp_gpu::ffx;
pub use larp_gpu::fsr;
pub use larp_gpu::sharpen;
pub use larp_gpu::console;
pub use larp_gpu::cpus;
pub use larp_gpu::copyback;
pub use larp_gpu::descriptor::translate_as_host;
pub use larp_gpu::reflex;
pub use larp_gpu::nvprofile;
pub use larp_gpu::vendor;
pub use modules::xmem::alias_pool_pages;
pub use larp_gpu::title_wc_heap;
pub use larp_gpu::wcdemand;
pub use larp_gpu::descriptor::view_slot_freed;
pub use larp_gpu::descriptor::view_slot_freeing;
pub use larp_gpu::heapfeed;
pub use larp_gpu::mips;
pub use larp_gpu::slotfree;
#[cfg(feature = "diagnostics")]
pub use larp_gpu::tableslots;
pub use larp_gpu::rootsize;
pub use larp_gpu::pager;
pub use larp_gpu::pieces;
pub use larp_gpu::streamed;
pub use larp_gpu::tablefill;
pub use larp_gpu::texevents;
pub use larp_gpu::wcheap;

use larp_loader::{ImportResolver, Provenance, Resolution};
use larp_pe::ImportSymbol;

/// Resolves a title's imports against our runtime and the host.
#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    /// Where an import would come from, without binding anything.
    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        // Ordinal imports look up `#n`.
        if let Some(address) = registry::lookup(dll, &symbol.to_string()) {
            return Resolution::Found {
                address,
                provenance: Provenance::Hle,
            };
        }
        match self.host.resolve(dll, symbol) {
            // The floor only swaps the address of an import the host policy
            // already allows, so a denied DLL stays denied and the import
            // keeps host provenance.
            Some(address) => Resolution::Found {
                address: modules::waits::spin_floor::enter_override(dll, symbol).unwrap_or(address),
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}
