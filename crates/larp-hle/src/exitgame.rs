//! The pause menu's "Exit Game" (build 1.0.2.1; larpcity/larp #613 by
//! muhammed-aksoy, GPL-3.0-or-later). Off by default: `LARP_EXIT_GAME=1`
//! (read at the start).
//!
//! The title's interface has a whole quit path: the Game page's Exit item, a
//! "Quit Game" warning, then a `StateDispatchScriptEvent` that sends the
//! scripts `EXIT_GAME`. A console has nowhere to quit to, so there the scripts
//! load the last save again. Here the event ends the title the way the
//! window's close button does (`lifecycle::end_title`: suspended, the pipeline
//! cache saved, then the process ends), and the scripts never get it.
//!
//! How: that state's enter function (slot 8 of its vtable) builds the event
//! from the state and hands the state's hash (`+0x20`) to the script event
//! manager. The slot gets ours, which ends the title for `EXIT_GAME` and calls
//! the title's function for every other event (Store, Photo Mode, New Game).
//!
//! The item itself shows only while `pause_menu.DataProvider.ExitGameVisible`
//! is true, which a console build never sets. That binding is text in the
//! pause menu's interface file (`pause_menu/screens/root/pause_menu_main`),
//! which the title reads through DirectStorage: when an inflated read holds
//! the Exit item's binding exactly as the file has it (the length-prefixed
//! path, then `PREFAB_List_Item_Exit`), [patch_inflated] makes it bind to
//! `SavingAvailable` (as long a name), so the item shows whenever the game can
//! be saved, as Save does. Those 15 bytes in memory are all that changes, and
//! only once the slot is ours.
//!
//! From larp-dilih (93f525c).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const PREFERRED: usize = 0x1_4000_0000;
// The state's vtable slot, the function it holds and its first bytes: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-exitgame");
/// Where the state keeps the event's hash.
const HASH_AT: usize = 0x20;
/// joaat("EXIT_GAME").
const EXIT_GAME: u32 = 0xF352_993A;
// The Exit item's binding as the interface file holds it: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-exitgame--2");
/// Where `ExitGameVisible` starts in it, and what it becomes.
const NAME_AT: usize = 6 + "pause_menu.DataProvider.".len();
const BOUND_TO: &[u8; 15] = b"SavingAvailable";
/// The largest inflated read looked at: the title reads its archives' files
/// in chunks of 64 KiB.
const LOOKED_AT: usize = 0x1_0000;

/// The slot is ours: the item may be shown.
static ON: AtomicBool = AtomicBool::new(false);
/// The title's enter function.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

type Enter = unsafe extern "system" fn(*mut u8);

/// `LARP_EXIT_GAME` (`1`/`on`, `0`/`off`) when set, else the F10 row's
/// value (`exit_game`, next start); off by default.
fn wanted() -> bool {
    match std::env::var("LARP_EXIT_GAME").ok() {
        Some(text) => matches!(text.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"),
        None => crate::settings::launch_switch("exit_game"),
    }
}

unsafe extern "system" fn entered(state: *mut u8) {
    // SAFETY: the title calls slot 8 with its state object, which holds the hash at +0x20.
    let hash = unsafe { state.add(HASH_AT).cast::<u32>().read_unaligned() };
    if hash == EXIT_GAME {
        tracing::info!("pause menu: Exit Game chosen; ending the title as its window's close button does");
        crate::modules::lifecycle::end_title("Exit Game in the pause menu", Box::new(|| {}));
        return;
    }
    // SAFETY: the function the slot held, called as the title would have.
    unsafe { std::mem::transmute::<usize, Enter>(ORIGINAL.load(Ordering::Acquire))(state) }
}

/// Puts [entered] in the slot when asked for and the image is build 1.0.2.1
/// (`blake3_hex`, and the slot holds the expected function with its prologue).
///
/// # Safety
/// `base` is the mapped, relocated title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !wanted() {
        return;
    }
    if blake3_hex != crate::mouselook::BUILD {
        tracing::warn!("pause menu: Exit Game is for game build 1.0.2.1 only; left to the title");
        return;
    }
    let slot = (base + SLOT) as *mut usize;
    // SAFETY: the caller's promise; both RVAs lie inside the image of this build.
    let (held, prologue) =
        unsafe { (slot.read_unaligned(), std::slice::from_raw_parts((base + ENTER) as *const u8, ENTER_PROLOGUE.len())) };
    if held != base + ENTER || prologue != ENTER_PROLOGUE {
        tracing::warn!(
            held = format_args!("{:#x}", held.wrapping_sub(base) + PREFERRED),
            "pause menu: the script event state differs; Exit Game is left to the title"
        );
        return;
    }
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let mut old = 0u32;
    // SAFETY: one pointer-sized slot of the image's read-only data.
    if unsafe { VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) } == 0 {
        tracing::warn!("pause menu: the script event state's slot could not be made writable; Exit Game is left to the title");
        return;
    }
    ORIGINAL.store(held, Ordering::Release);
    // SAFETY: the slot is writable now; no title thread runs yet.
    unsafe {
        slot.write_unaligned(entered as Enter as usize);
        VirtualProtect(slot.cast(), 8, old, &mut old);
    }
    ON.store(true, Ordering::Release);
    tracing::info!(slot = format_args!("{:#x}", PREFERRED + SLOT), "pause menu: Exit Game ends the title (LARP_EXIT_GAME)");
}

/// Makes the Exit item bind to `SavingAvailable` when `out`, an inflated
/// DirectStorage read, holds its binding exactly as the interface file does.
pub fn patch_inflated(out: &mut [u8]) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    if bind_exit(out) {
        tracing::info!("pause menu: the Game page shows its Exit item (ExitGameVisible bound to SavingAvailable)");
    }
}

/// The rewrite of [patch_inflated]; whether the binding was found.
fn bind_exit(out: &mut [u8]) -> bool {
    if out.len() < EXIT_BINDING.len() || out.len() > LOOKED_AT {
        return false;
    }
    let Some(at) = out.windows(EXIT_BINDING.len()).position(|w| w == EXIT_BINDING) else {
        return false;
    };
    out[at + NAME_AT..][..BOUND_TO.len()].copy_from_slice(BOUND_TO);
    true
}

// The tests read the real binding: only with the title data.
#[cfg(all(test, larp_title_data))]
mod tests {
    use super::*;

    #[test]
    fn the_exit_binding_is_rewritten_in_place_and_nothing_else() {
        let mut read = b"head".to_vec();
        read.extend_from_slice(EXIT_BINDING);
        read.extend_from_slice(b"tail");
        let before = read.clone();
        assert!(bind_exit(&mut read));
        assert_eq!(read.len(), before.len());
        let name = 4 + NAME_AT;
        assert_eq!(&read[name..name + 15], BOUND_TO);
        assert_eq!(read[..name], before[..name]);
        assert_eq!(read[name + 15..], before[name + 15..]);
        // Already rewritten, or another file: left alone.
        assert!(!bind_exit(&mut read));
        assert!(!bind_exit(&mut b"nothing to see".to_vec()));
    }

    #[test]
    fn the_name_it_becomes_is_as_long() {
        assert_eq!(BOUND_TO.len(), "ExitGameVisible".len());
        assert_eq!(&EXIT_BINDING[NAME_AT..NAME_AT + 15], b"ExitGameVisible");
    }
}
