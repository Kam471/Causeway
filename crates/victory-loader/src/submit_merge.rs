//! The title's submission thread puts its cache-flush list in the same call
//! as the lists around it (`VICTORY_TITLE_SUBMIT_MERGE=1`; off without it).
//!
//! From ReVIctory 59143e23 (`submit_merge.rs`, by zeex64; GPL-3.0, as this),
//! which found the place and measured it: 27.8 to 29.0 fps and 3 ms less of
//! the submitting thread a frame, one AMD PC. Changed here: the title's bytes
//! are not kept (their lengths and BLAKE3 hashes are), the branches out of
//! our code reach any distance, and the lists put together are counted.
//!
//! What the title does (game_scarlett_master.exe 1.0.2.1, image offsets): its
//! submission thread (+0x2481e90) takes records from a ring. A record names a
//! queue and a run of entries: type 0 a command list, type 1 a call, 2 a
//! present, 3 the frame token. Lists in a row go to the queue in one
//! ExecuteCommandListsX of up to 256 lists. An entry whose byte +0x28 is set
//! wants the queue's cache-flush list first: one of five lists the title
//! records once at start, kept at +0x75e7300 by queue. For such an entry the
//! thread submits what it gathered (one call), then the flush list alone
//! (+0x2482660, one call), then goes on gathering from that entry: three
//! calls. On the console one would do: lists of one call begin in order, and
//! the flush list holds the wait that orders their work.
//!
//! In this layer one call is not enough by itself. The title never resets a
//! flush list, and our queue takes a list's host list away when it is
//! submitted, so from its second submission on a flush list runs empty; what
//! orders the lists around it is that they are in calls of their own (the
//! card waits between calls, and a list that reads on the CPU what shaders
//! of an earlier call write waits for that call). So whoever applies this
//! patch also has the layer put a full wait for shader writes in place of the
//! empty list, and cut the call there where a later list reads on the CPU
//! what an earlier one writes (`victory-gpu`'s `host/resubmit.rs`); where the
//! layer's switches do not let it, the patch is refused ([`apply_asked`]).
//! ReVIctory's number was probably taken without that wait (a flush list is
//! left out there from its second submission on, as far as its code says),
//! and without the cut: part of it may be the wait that went missing, and it
//! may not hold here.
//!
//! The patch: the flag test (`jnz` to the flush of what was gathered, a test
//! of the entry's type, `jz` to the gathering of a list: 7 bytes at
//! +0x248211b) becomes a jump to code of ours. For a flagged list entry (type
//! 0) whose queue has a flush list, with room for two more lists and the
//! flush list not gathered already (the same list twice in one call is left
//! to the title's way), it adds the flush list to what is gathered (the
//! object told after the submission: one of ours that does nothing), clears
//! the flag and goes on to gather the entry's list as for any list.
//! Everything else goes where the title's bytes sent it. The registers it
//! uses (r9, r10) hold nothing there, and the flags are set again before any
//! use at all three places it goes to.
//!
//! The window from the test of the type to the call of the flush list, and
//! the first bytes of that call's function, are compared before anything is
//! written; another build of the title is left alone, and the log says which
//! of the two differed. Where the branches in them go is read from them too
//! ([`consistent`]), so an offset mistyped here is refused as well.

use std::sync::atomic::{AtomicU64, Ordering};

/// A stretch of the title's code, named by its offset in the image, its
/// length and its BLAKE3 hash (hex).
#[derive(Clone, Copy)]
pub struct Piece {
    pub at: usize,
    pub len: usize,
    pub hash: &'static str,
}

/// Where the pieces are (image offsets).
#[derive(Clone, Copy)]
pub struct Layout {
    /// From the test of the entry's type to the end of the call of the flush
    /// list.
    pub window: Piece,
    /// The [`SITE`] bytes replaced, as an offset in the window.
    pub site: usize,
    /// Where the title's branches go: the flush of what is gathered, the
    /// gathering of a list, the rest of the type 1 path.
    pub flush: usize,
    pub add: usize,
    pub rest: usize,
    /// The first bytes of the function that submits the flush list alone.
    pub solo: Piece,
    /// The flush lists, by queue, and how many there are.
    pub lists: usize,
    pub queues: u8,
}

/// game_scarlett_master.exe 1.0.2.1.
pub const TITLE: Layout = Layout {
    window: Piece {
        at: 0x248_2101,
        len: 184,
        hash: "afb529fc02eb8dc897c291fb0a20c355ea14e011444dba3b3500f1d7c26f52e9",
    },
    site: 0x1a,
    flush: 0x248_213d,
    add: 0x248_215e,
    rest: 0x248_2122,
    solo: Piece {
        at: 0x248_2660,
        len: 25,
        hash: "e4323554b66230efab6a4cc37b3185661ec26f6cc88a52519c9ec8042b5917bb",
    },
    lists: 0x75e_7300,
    queues: 5,
};

/// How many bytes are replaced: a branch (2), a test (3), a branch (2).
const SITE: usize = 7;

/// Flush lists put in the call of the lists around them.
static MERGED: AtomicU64 = AtomicU64::new(0);

/// How many flush lists went into the call of the lists around them.
pub fn merged() -> u64 {
    MERGED.load(Ordering::Relaxed)
}

/// Whether the pieces' bytes say what the layout says of them: where the
/// site's two branches go, that the window ends with the call of the solo
/// submission, that this reads the flush lists.
fn consistent(l: &Layout, window: &[u8], solo: &[u8]) -> bool {
    let site_at = l.window.at + l.site;
    let Some(&[jnz, flush, _, _, _, jz, add]) = window.get(l.site..l.site + SITE) else {
        return false;
    };
    // jnz rel8 and jz rel8, both forward; what follows the site is the rest.
    if (jnz, jz) != (0x75, 0x74) || flush > 0x7f || add > 0x7f {
        return false;
    }
    if site_at + 2 + usize::from(flush) != l.flush || site_at + SITE + usize::from(add) != l.add || site_at + SITE != l.rest {
        return false;
    }
    // The end of the window: call rel32.
    let Some(&[0xe8, a, b, c, d]) = window.last_chunk::<5>() else {
        return false;
    };
    let to = (l.window.at + window.len()) as i64 + i64::from(i32::from_le_bytes([a, b, c, d]));
    if to != l.solo.at as i64 {
        return false;
    }
    // Seven bytes into the function: lea rdx, [rip + d].
    let Some(&[0x48, 0x8d, 0x15, a, b, c, d]) = solo.get(7..14) else {
        return false;
    };
    (l.solo.at + 14) as i64 + i64::from(i32::from_le_bytes([a, b, c, d])) == l.lists as i64
}

/// `rel32` from the end of an instruction at `end` to `to`.
fn rel(end: usize, to: usize) -> Option<[u8; 4]> {
    Some(i32::try_from(to as i64 - end as i64).ok()?.to_le_bytes())
}

/// Where our code goes (absolute addresses): `flush`, `add` and `rest` in the
/// title, the flush lists, the count of those put together.
struct Targets {
    flush: usize,
    add: usize,
    rest: usize,
    lists: usize,
    queues: u8,
    count: usize,
}

/// Our code at `stub`. It ends with 17 bytes of data: the told-after object
/// that does nothing (its vtable's first slot a `ret`).
fn stub_code(stub: usize, t: &Targets) -> Option<Vec<u8>> {
    let mut c: Vec<u8> = Vec::new();
    // Branches forward to the title's own ways (rel32), filled in once their
    // target is known.
    let mut to_orig: Vec<usize> = Vec::new();
    let branch = |c: &mut Vec<u8>, condition: u8, list: &mut Vec<usize>| {
        c.extend([0x0f, condition, 0, 0, 0, 0]);
        list.push(c.len());
    };
    c.extend([0x84, 0xc0]); // test al, al
    branch(&mut c, 0x84, &mut to_orig); // jz orig: not flagged
    c.extend([0x40, 0x84, 0xff]); // test dil, dil
    branch(&mut c, 0x85, &mut to_orig); // jnz orig: a call entry
    c.extend([0x41, 0x81, 0xfd, 0xfe, 0x00, 0x00, 0x00]); // cmp r13d, 254
    branch(&mut c, 0x87, &mut to_orig); // ja orig: no room for two
    c.extend([0x44, 0x0f, 0xb6, 0x4c, 0x24, 0x37]); // movzx r9d, byte [rsp+37h]: the queue
    c.extend([0x41, 0x83, 0xf9, t.queues.checked_sub(1)?]); // cmp r9d, queues - 1
    branch(&mut c, 0x87, &mut to_orig); // ja orig
    c.extend([0x49, 0xba]); // mov r10, lists
    c.extend((t.lists as u64).to_le_bytes());
    c.extend([0x4f, 0x8b, 0x14, 0xca]); // mov r10, [r10 + r9*8]
    c.extend([0x4d, 0x85, 0xd2]); // test r10, r10
    branch(&mut c, 0x84, &mut to_orig); // jz orig: no flush list
    c.extend([0x45, 0x31, 0xc9]); // xor r9d, r9d
    let scan = c.len();
    c.extend([0x45, 0x39, 0xe9]); // cmp r9d, r13d
    c.extend([0x73, 0]); // jae add_it
    let to_add_it = c.len();
    c.extend([0x4e, 0x39, 0x94, 0xcc, 0x90, 0x01, 0x00, 0x00]); // cmp [rsp + r9*8 + 190h], r10
    branch(&mut c, 0x84, &mut to_orig); // je orig: gathered already
    c.extend([0x41, 0xff, 0xc1]); // inc r9d
    let back = scan as i64 - (c.len() as i64 + 2);
    c.extend([0xeb, i8::try_from(back).ok()? as u8]); // jmp scan
    c[to_add_it - 1] = i8::try_from(c.len() - to_add_it).ok()? as u8;
    // add_it:
    c.extend([0x45, 0x89, 0xe9]); // mov r9d, r13d
    c.extend([0x4e, 0x89, 0x94, 0xcc, 0x90, 0x01, 0x00, 0x00]); // mov [rsp + r9*8 + 190h], r10: the list
    let obj_imm = c.len() + 2;
    c.extend([0x49, 0xba]); // mov r10, object (filled in below)
    c.extend([0u8; 8]);
    c.extend([0x4e, 0x89, 0x94, 0xcc, 0x90, 0x09, 0x00, 0x00]); // mov [rsp + r9*8 + 990h], r10: told after
    c.extend([0x45, 0x31, 0xd2]); // xor r10d, r10d
    c.extend([0x4e, 0x89, 0x94, 0xcc, 0x90, 0x11, 0x00, 0x00]); // mov [rsp + r9*8 + 1190h], r10
    c.extend([0x49, 0xba]); // mov r10, count
    c.extend((t.count as u64).to_le_bytes());
    c.extend([0xf0, 0x49, 0xff, 0x02]); // lock inc qword [r10]
    c.extend([0x41, 0xff, 0xc5]); // inc r13d
    c.extend([0x31, 0xc0]); // xor eax, eax: the flag is done with
    c.push(0xe9); // jmp add
    c.extend(rel(stub + c.len() + 4, t.add)?);
    // orig: the title's own branches.
    for end in to_orig {
        let d = i32::try_from(c.len() - end).ok()?;
        c[end - 4..end].copy_from_slice(&d.to_le_bytes());
    }
    c.extend([0x44, 0x84, 0xc0]); // test al, r8b
    c.extend([0x0f, 0x85]); // jnz flush
    c.extend(rel(stub + c.len() + 4, t.flush)?);
    c.extend([0x40, 0x84, 0xff]); // test dil, dil
    c.extend([0x0f, 0x84]); // jz add
    c.extend(rel(stub + c.len() + 4, t.add)?);
    c.push(0xe9); // jmp rest
    c.extend(rel(stub + c.len() + 4, t.rest)?);
    // Data: the object (its vtable is the next word), the vtable (its first
    // slot the `ret` after it), the `ret`.
    while !c.len().is_multiple_of(8) {
        c.push(0xcc);
    }
    let obj = stub + c.len();
    c.extend(((obj + 8) as u64).to_le_bytes());
    c.extend(((obj + 16) as u64).to_le_bytes());
    c.push(0xc3);
    c[obj_imm..obj_imm + 8].copy_from_slice(&(obj as u64).to_le_bytes());
    Some(c)
}

/// What became of the patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patched {
    Done,
    /// The bytes of this piece are not the ones expected: left alone.
    Differs(&'static str),
    Failed(&'static str),
}

/// The bytes of `piece` in the image of `size` bytes at `base`, if they are
/// the ones expected.
///
/// # Safety
/// The image stays mapped and readable, and nothing writes to it meanwhile.
unsafe fn expected<'a>(base: usize, size: usize, piece: &Piece, name: &'static str) -> Result<&'a [u8], Patched> {
    if piece.at.checked_add(piece.len).is_none_or(|end| end > size) {
        return Err(Patched::Failed("outside the image"));
    }
    // SAFETY: inside the mapped image (checked above).
    let bytes = unsafe { std::slice::from_raw_parts((base + piece.at) as *const u8, piece.len) };
    if blake3::hash(bytes).to_hex().as_str() == piece.hash {
        Ok(bytes)
    } else {
        Err(Patched::Differs(name))
    }
}

/// Applies the patch to the image of `size` bytes at `base`.
///
/// # Safety
/// The image stays mapped and no thread runs its code yet.
pub unsafe fn apply(base: usize, size: usize, layout: &Layout) -> Patched {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    {
        // SAFETY: by the caller; nothing is written while these are held.
        let pieces = unsafe {
            (
                expected(base, size, &layout.window, "the submission loop"),
                expected(base, size, &layout.solo, "the flush list's submission"),
            )
        };
        let (window, solo) = match pieces {
            (Ok(window), Ok(solo)) => (window, solo),
            (Err(why), _) | (_, Err(why)) => return why,
        };
        if !consistent(layout, window, solo) {
            return Patched::Failed("the layout is not what the code there says");
        }
    }
    let at = base + layout.window.at + layout.site;
    let Some(stub) = crate::console_insn::near(at) else {
        return Patched::Failed("no room for code near the title's");
    };
    let targets = Targets {
        flush: base + layout.flush,
        add: base + layout.add,
        rest: base + layout.rest,
        lists: base + layout.lists,
        queues: layout.queues,
        count: &raw const MERGED as usize,
    };
    let (Some(code), Some(jump)) = (stub_code(stub, &targets), crate::console_insn::jump(at, stub)) else {
        return Patched::Failed("out of reach");
    };
    if code.len() > crate::console_insn::STUBS_LEN {
        return Patched::Failed("no room for code near the title's");
    }
    // The jump, and a 2-byte nop in what is left of the three instructions.
    let [a, b, c, d, e] = jump;
    let site: [u8; SITE] = [a, b, c, d, e, 0x66, 0x90];
    let mut old = 0;
    // SAFETY: our own fresh code memory, which nothing runs yet; then the
    // site's 7 bytes (three whole instructions, compared above; none of the
    // title's branches lands inside them), whose page is made writable for it
    // and put back, and which nothing runs either.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len());
        FlushInstructionCache(GetCurrentProcess(), stub as *const _, code.len());
        if VirtualProtect(at as *const _, SITE, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Patched::Failed("Windows would not make it writable");
        }
        std::ptr::copy_nonoverlapping(site.as_ptr(), at as *mut u8, SITE);
        VirtualProtect(at as *const _, SITE, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, SITE);
    }
    Patched::Done
}

/// `VICTORY_TITLE_SUBMIT_MERGE`'s meaning: on if `1`.
fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Reads the switch and applies the patch if asked and not `refused` (why
/// what the lists put together need cannot be given to them), saying what was
/// done: whether it is in.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
pub unsafe fn apply_asked(base: usize, size: usize, refused: impl FnOnce() -> Option<&'static str>) -> bool {
    if !asked(std::env::var("VICTORY_TITLE_SUBMIT_MERGE").ok().as_deref()) {
        return false;
    }
    let site = TITLE.window.at + TITLE.site;
    let done = match refused() {
        Some(why) => Patched::Failed(why),
        // SAFETY: as the caller says.
        None => unsafe { apply(base, size, &TITLE) },
    };
    match done {
        Patched::Done => {
            println!("submissions    patched: the title's cache-flush lists go in the same call as the lists around them");
            tracing::info!(site = format_args!("{site:#x}"), "submissions: the title's submission thread patched to put its cache-flush list in the call of the lists around it (VICTORY_TITLE_SUBMIT_MERGE)");
            true
        }
        Patched::Differs(piece) => {
            println!("submissions    not patched: another build of the title? ({piece} differs)");
            tracing::warn!(site = format_args!("{site:#x}"), piece, "submissions: the title's submission thread not patched, the bytes of this piece are not the ones expected (another build?)");
            false
        }
        Patched::Failed(why) => {
            println!("submissions    not patched: {why}");
            tracing::warn!(site = format_args!("{site:#x}"), why, "submissions: the title's submission thread not patched");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_asks_for_it() {
        assert!(asked(Some("1")) && asked(Some(" 1 ")));
        assert!(!asked(None) && !asked(Some("")) && !asked(Some("0")) && !asked(Some("yes")));
    }

    #[test]
    // The checks are on constants on purpose: they hold the table to its own window.
    #[allow(clippy::assertions_on_constants)]
    fn the_title_pieces_are_hashes() {
        for piece in [&TITLE.window, &TITLE.solo] {
            assert!(piece.hash.len() == 64 && piece.hash.bytes().all(|b| b.is_ascii_hexdigit()));
        }
        let site = TITLE.window.at + TITLE.site;
        assert_eq!(TITLE.rest, site + SITE);
        assert!(TITLE.site + SITE <= TITLE.window.len);
        // Both branches are forward and short, to places the window covers.
        for to in [TITLE.flush, TITLE.add] {
            assert!(to > TITLE.rest && to < TITLE.window.at + TITLE.window.len);
        }
        assert!(TITLE.solo.at >= TITLE.window.at + TITLE.window.len);
    }

    /// Made-up pieces, nothing of the title's: a window of nops with the two
    /// branches, jumps to `targets` (0x100 apart) where they go, and the call
    /// at its end; a function's head that names the lists.
    fn made_up(base: usize, targets: usize) -> (Layout, Vec<u8>, Vec<u8>) {
        let (window_at, solo_at, lists) = (0x1000usize, 0x1100usize, 0x3000usize);
        let site = 0x10usize;
        let mut l = Layout {
            window: Piece { at: window_at, len: 0x60, hash: "" },
            site,
            flush: window_at + 0x30,
            add: window_at + 0x40,
            rest: window_at + site + SITE,
            solo: Piece { at: solo_at, len: 20, hash: "" },
            lists,
            queues: 5,
        };
        let mut w = vec![0x90u8; l.window.len];
        w[site] = 0x75;
        w[site + 1] = (l.flush - (window_at + site + 2)) as u8;
        w[site + 5] = 0x74;
        w[site + 6] = (l.add - (window_at + site + SITE)) as u8;
        for (k, to) in [l.flush, l.add, l.rest].into_iter().enumerate() {
            let at = to - window_at;
            w[at] = 0xe9;
            w[at + 1..at + 5].copy_from_slice(&rel(base + to + 5, targets + k * 0x100).unwrap());
        }
        let n = w.len();
        w[n - 5] = 0xe8;
        w[n - 4..].copy_from_slice(&rel(window_at + n, solo_at).unwrap());
        let mut s = vec![0x90u8; l.solo.len];
        s[7..10].copy_from_slice(&[0x48, 0x8d, 0x15]);
        s[10..14].copy_from_slice(&rel(solo_at + 14, lists).unwrap());
        let hash = |bytes: &[u8]| -> &'static str { Box::leak(blake3::hash(bytes).to_hex().to_string().into_boxed_str()) };
        l.window.hash = hash(&w);
        l.solo.hash = hash(&s);
        (l, w, s)
    }

    #[test]
    fn a_layout_is_checked_against_the_code() {
        let (l, w, s) = made_up(0, 0x2000);
        assert!(consistent(&l, &w, &s));
        assert!(!consistent(&Layout { flush: l.flush + 1, ..l }, &w, &s));
        assert!(!consistent(&Layout { add: l.add + 1, ..l }, &w, &s));
        assert!(!consistent(&Layout { rest: l.rest + 1, ..l }, &w, &s));
        assert!(!consistent(&Layout { site: l.site + 1, ..l }, &w, &s));
        assert!(!consistent(&Layout { site: w.len(), ..l }, &w, &s));
        assert!(!consistent(&Layout { lists: l.lists + 8, ..l }, &w, &s));
        assert!(!consistent(&Layout { solo: Piece { at: l.solo.at + 1, ..l.solo }, ..l }, &w, &s));
        // A branch back (its displacement negative) is not taken for one far forward.
        let mut back = w.clone();
        back[l.site + 1] = 0xf0;
        assert!(!consistent(&Layout { flush: l.window.at + l.site + 2 + 0xf0, ..l }, &back, &s));
        assert!(!consistent(&l, &w[..4], &s));
        assert!(!consistent(&l, &w, &s[..10]));
    }

    fn targets(flush: usize, add: usize, rest: usize, queues: u8) -> Targets {
        Targets { flush, add, rest, lists: 0x30_0000, queues, count: 0x40_0000 }
    }

    #[test]
    fn the_stub_reaches_the_title() {
        let (stub, flush, add, rest) = (0x10_0000usize, 0x20_0000usize, 0x20_0100usize, 0x20_0200usize);
        let code = stub_code(stub, &targets(flush, add, rest, 5)).unwrap();
        // The title's own ways: test al, r8b ; jnz flush ; test dil, dil ; jz add ; jmp rest.
        let orig = code.windows(3).position(|w| w == [0x44, 0x84, 0xc0]).unwrap();
        let target = |end: usize| (stub + end) as i64 + i64::from(i32::from_le_bytes(code[end - 4..end].try_into().unwrap()));
        assert_eq!(&code[orig + 3..orig + 5], &[0x0f, 0x85]);
        assert_eq!(target(orig + 9), flush as i64);
        assert_eq!(&code[orig + 12..orig + 14], &[0x0f, 0x84]);
        assert_eq!(target(orig + 18), add as i64);
        assert_eq!(code[orig + 18], 0xe9);
        assert_eq!(target(orig + 23), rest as i64);
        // Before it, the way with the flush list in: jmp add.
        assert_eq!(code[orig - 5], 0xe9);
        assert_eq!(target(orig), add as i64);
        // The first branch out (not flagged) goes to the title's own ways.
        assert_eq!(&code[2..4], &[0x0f, 0x84]);
        assert_eq!(target(8), (stub + orig) as i64);
        // Too far for a jump; a title without queues.
        assert!(stub_code(stub, &targets(1 << 40, add, rest, 5)).is_none());
        assert!(stub_code(stub, &targets(flush, 1 << 40, rest, 5)).is_none());
        assert!(stub_code(stub, &targets(flush, add, 1 << 40, 5)).is_none());
        assert!(stub_code(stub, &targets(flush, add, rest, 0)).is_none());
    }

    /// What the harness hands the patched site and gets back.
    #[repr(C)]
    struct State {
        al: u8,
        r8b: u8,
        dil: u8,
        queue: u8,
        r13: u32,
        lists: [u64; 256],
        told: [u64; 256],
        with: [u64; 256],
    }

    /// The harness at `at`: `fn(&mut State) -> u32`, the target reached (1
    /// flush, 2 add, 3 rest); it sets the registers and the stack as the
    /// title's loop has them, jumps to `site`, and the targets at `targets`
    /// (0x100 apart) write them back.
    fn harness(at: usize, site: usize, targets: usize) -> (Vec<u8>, Vec<u8>) {
        let mut h = vec![0x53, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57]; // push rbx .. r15
        h.extend([0x48, 0x81, 0xec, 0x08, 0x1a, 0x00, 0x00]); // sub rsp, 1a08h
        h.extend([0x48, 0x89, 0xcb]); // mov rbx, rcx
        h.extend([0x48, 0x8d, 0x73, 0x08]); // lea rsi, [rbx+8]
        h.extend([0x48, 0x8d, 0xbc, 0x24, 0x90, 0x01, 0x00, 0x00]); // lea rdi, [rsp+190h]
        h.extend([0xb9, 0x00, 0x18, 0x00, 0x00, 0xf3, 0xa4]); // mov ecx, 1800h ; rep movsb
        h.extend([0x0f, 0xb6, 0x43, 0x03, 0x88, 0x44, 0x24, 0x37]); // movzx eax, byte [rbx+3] ; mov [rsp+37h], al
        h.extend([0x44, 0x8b, 0x6b, 0x04]); // mov r13d, [rbx+4]
        h.extend([0x8a, 0x03, 0x44, 0x8a, 0x43, 0x01, 0x40, 0x8a, 0x7b, 0x02]); // mov al, [rbx] ; mov r8b, [rbx+1] ; mov dil, [rbx+2]
        h.extend([0x44, 0x84, 0xc0]); // test al, r8b
        h.push(0xe9);
        h.extend(rel(at + h.len() + 4, site).unwrap());
        // Targets: mov r11d, k ; jmp common (at targets + 0x300).
        let mut t = vec![0xccu8; 0x400];
        for k in 0..3usize {
            let o = k * 0x100;
            t[o..o + 6].copy_from_slice(&[0x41, 0xbb, k as u8 + 1, 0, 0, 0]);
            t[o + 6] = 0xe9;
            t[o + 7..o + 11].copy_from_slice(&rel(targets + o + 11, targets + 0x300).unwrap());
        }
        let common: &[u8] = &[
            0x44, 0x89, 0x6b, 0x04, // mov [rbx+4], r13d
            0x88, 0x03, // mov [rbx], al
            0x48, 0x8d, 0xb4, 0x24, 0x90, 0x01, 0x00, 0x00, // lea rsi, [rsp+190h]
            0x48, 0x8d, 0x7b, 0x08, // lea rdi, [rbx+8]
            0xb9, 0x00, 0x18, 0x00, 0x00, 0xf3, 0xa4, // mov ecx, 1800h ; rep movsb
            0x44, 0x89, 0xd8, // mov eax, r11d
            0x48, 0x81, 0xc4, 0x08, 0x1a, 0x00, 0x00, // add rsp, 1a08h
            0x41, 0x5f, 0x41, 0x5e, 0x41, 0x5d, 0x41, 0x5c, 0x5f, 0x5e, 0x5d, 0x5b, 0xc3,
        ];
        t[0x300..0x300 + common.len()].copy_from_slice(common);
        (h, t)
    }

    #[test]
    #[allow(clippy::missing_transmute_annotations)] // the function types are named on the bindings
    fn flagged_lists_gather_the_flush_list() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree, VirtualProtect,
        };
        const SIZE: usize = 0x10000;
        // SAFETY: fresh memory of our own, written and run inside it.
        unsafe {
            let image = VirtualAlloc(std::ptr::null(), SIZE, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            assert!(!image.is_null());
            let base = image as usize;
            let (layout, w, s) = made_up(base, base + 0x2000);
            std::ptr::copy_nonoverlapping(w.as_ptr(), image.add(layout.window.at), w.len());
            std::ptr::copy_nonoverlapping(s.as_ptr(), image.add(layout.solo.at), s.len());
            let (h, t) = harness(base + 0x400, base + layout.window.at + layout.site, base + 0x2000);
            std::ptr::copy_nonoverlapping(h.as_ptr(), image.add(0x400), h.len());
            std::ptr::copy_nonoverlapping(t.as_ptr(), image.add(0x2000), t.len());
            let code = || std::slice::from_raw_parts(image.add(0x1000), 0x200).to_vec();
            let before = code();

            // One byte not the one expected, in either piece, a layout that
            // does not fit the code, a piece past the image's end: nothing is
            // written, and the piece is named.
            let (in_window, in_solo) = (image.add(layout.window.at + 2), image.add(layout.solo.at + 3));
            in_window.write(0x91);
            assert_eq!(apply(base, SIZE, &layout), Patched::Differs("the submission loop"));
            in_window.write(0x90);
            in_solo.write(0x91);
            assert_eq!(apply(base, SIZE, &layout), Patched::Differs("the flush list's submission"));
            in_solo.write(0x90);
            assert!(matches!(apply(base, SIZE, &Layout { add: layout.add + 1, ..layout }), Patched::Failed(_)));
            assert!(matches!(apply(base, 0x1104, &layout), Patched::Failed(_)));
            assert_eq!(code(), before);

            let flush_lists = image.add(layout.lists).cast::<u64>();
            for q in 0..5 {
                flush_lists.add(q).write(0xf100 + q as u64);
            }
            flush_lists.add(2).write(0); // queue 2 has none
            let run: extern "system" fn(*mut State) -> u32 = std::mem::transmute(image.add(0x400));
            let fresh = |al: u8, dil: u8, queue: u8, r13: u32| {
                let mut s = Box::new(State { al, r8b: u8::from(r13 != 0), dil, queue, r13, lists: [0; 256], told: [0; 256], with: [0; 256] });
                for k in 0..r13 as usize {
                    s.lists[k] = 0x1000 + k as u64;
                    s.told[k] = 0x2000 + k as u64;
                    s.with[k] = 0x3000 + k as u64;
                }
                s
            };
            let mut old = 0;
            assert_ne!(VirtualProtect(image.add(0x1000).cast(), 0x1000, PAGE_EXECUTE_READ, &mut old), 0);
            assert_eq!(apply(base, SIZE, &layout), Patched::Done);
            // Only the site's bytes changed, and the page is as it was.
            let after = code();
            let site = layout.window.at - 0x1000 + layout.site;
            assert_eq!((after[site], &after[site + 5..site + SITE]), (0xe9, &[0x66, 0x90][..]));
            assert_eq!((&after[..site], &after[site + SITE..]), (&before[..site], &before[site + SITE..]));
            assert_ne!(VirtualProtect(image.add(0x1000).cast(), 0x1000, PAGE_EXECUTE_READWRITE, &mut old), 0);
            assert_eq!(old, PAGE_EXECUTE_READ);

            let counted = merged();
            // Not flagged: as before (a list is gathered, a call goes on).
            let mut s = fresh(0, 0, 1, 3);
            assert_eq!(run(&mut *s), 2);
            assert_eq!((s.r13, s.lists[3]), (3, 0));
            let mut s = fresh(0, 1, 1, 3);
            assert_eq!(run(&mut *s), 3);
            assert_eq!(merged(), counted);
            // A flagged list: the queue's flush list joins what is gathered,
            // the flag is done with, the entry's list is gathered after it.
            let mut s = fresh(1, 0, 1, 3);
            assert_eq!(run(&mut *s), 2);
            assert_eq!((s.r13, s.al, s.lists[3], s.with[3]), (4, 0, 0xf101, 0));
            assert_eq!(&s.lists[..3], &[0x1000, 0x1001, 0x1002]);
            // The told-after object does nothing when told: `call [[obj]]`.
            let obj = s.told[3] as *const *const usize;
            let told: extern "system" fn(*const *const usize, u64) = std::mem::transmute(**obj);
            told(obj, 0);
            // Nothing gathered yet: the same.
            let mut s = fresh(1, 0, 4, 0);
            assert_eq!(run(&mut *s), 2);
            assert_eq!((s.r13, s.lists[0]), (1, 0xf104));
            assert_eq!(merged(), counted + 2);
            // The flush list gathered already: flushed first, as before.
            let mut s = fresh(1, 0, 1, 3);
            s.lists[1] = 0xf101;
            assert_eq!(run(&mut *s), 1);
            assert_eq!(s.r13, 3);
            // A flagged call, a queue without a flush list, a queue past the
            // lists, no room: as before.
            for (al, dil, queue, r13, to) in [(1, 1, 1, 2, 1), (1, 1, 1, 0, 3), (1, 0, 2, 3, 1), (1, 0, 7, 3, 1), (1, 0, 7, 0, 2), (1, 0, 1, 255, 1)] {
                let mut s = fresh(al, dil, queue, r13);
                assert_eq!(run(&mut *s), to, "al {al} dil {dil} queue {queue} r13 {r13}");
                assert_eq!((s.r13, s.al), (r13, al));
            }
            assert_eq!(merged(), counted + 2);
            // 254 gathered: room for both.
            let mut s = fresh(1, 0, 0, 254);
            assert_eq!(run(&mut *s), 2);
            assert_eq!((s.r13, s.lists[254]), (255, 0xf100));
            assert_eq!(merged(), counted + 3);
            // Patched already: the bytes are no longer the expected ones.
            assert_eq!(apply(base, SIZE, &layout), Patched::Differs("the submission loop"));
            VirtualFree(image.cast(), 0, MEM_RELEASE);
        }
    }
}
