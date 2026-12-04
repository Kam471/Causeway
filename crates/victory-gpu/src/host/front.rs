//! A list's side of the checks of arguments in front of it
//! (`crate::indirect::front`, `VICTORY_INDIRECT_BATCH_FRONT`).

use super::*;
use crate::indirect::batch::{self, Refused, SLOT};
use crate::indirect::front::{self, No, Open, Pass, Said, Told};
use crate::inplace::bytes_shown_elsewhere;

/// The jobs of a table in front of a list: as many as the smallest scratch
/// buffer of its records holds, or with `VICTORY_INDIRECT_BATCH_WIDE=2` as
/// many as the widest table has.
fn jobs() -> u32 {
    (batch_args_bytes() / u64::from(SLOT)) as u32
}

impl HostList {
    /// Something was recorded that may write buffers where the list was not
    /// told of: no record recorded after it is read in front of the list.
    pub(crate) fn front_unknown(&self) {
        if front::tracks() {
            self.deferred().front.unknown();
        }
    }

    /// Where the record of `kind` in the `len` bytes at title `address` (at
    /// `offset` of the host copy `id`, in `source`) is clamped in front of the
    /// list: the scratch buffer and the place in it, readable as arguments
    /// from the list's beginning to its end. `None` if it cannot be read there.
    /// `in_place`: shaders write that memory at any address it is shown at.
    pub(crate) fn front_place(
        &self,
        (id, source): (u64, &ID3D12Resource),
        (address, len): (u64, u64),
        (offset, kind): (u64, u32),
        in_place: bool,
    ) -> Option<(ID3D12Resource, u64)> {
        let mut deferred = self.deferred();
        let mut no = deferred.front.refuses(address, len);
        // (The other addresses are looked up only if they can decide it.)
        if no.is_none() && in_place && !deferred.front.written.is_empty() {
            drop(deferred);
            let (shown, many) = bytes_shown_elsewhere(address, len);
            deferred = self.deferred();
            no = deferred.front.refuses_shown(&shown, many);
        }
        if let Some(why) = no {
            front::refused(why);
            return None;
        }
        if deferred.front.open.is_none() {
            // (Once a recording: each try takes upload memory of the list's.)
            let tried = std::mem::replace(&mut deferred.front.tried, true);
            drop(deferred);
            let Some(open) = (if tried { None } else { self.front_open() }) else {
                front::refused(No::Unmade);
                return None;
            };
            deferred = self.deferred();
            deferred.front.open = Some(open);
        }
        let open = deferred.front.open.as_mut()?;
        match open.place((id, source), offset, kind) {
            Ok((at, new)) => {
                let scratch = open.scratch.clone();
                if new && let Ok(source) = source.cast::<windows::core::IUnknown>() {
                    deferred.kept.push(source);
                }
                deferred.front.read(address, len);
                front::read_from_one();
                Some((scratch, at))
            }
            Err(Refused::Buffer | Refused::Full) => {
                front::refused(No::Full);
                None
            }
            Err(Refused::Record) => None,
        }
    }

    /// An empty table in front of the list.
    fn front_open(&self) -> Option<Open> {
        let pass = front::pass()?;
        let (_, budget) = self.budget()?;
        if self.deferred().front.zeroed_in_list {
            return None;
        }
        let jobs = jobs();
        let table = self.scratch(batch::table_bytes(jobs))?;
        // (Last: a buffer taken here is left readable as arguments by the
        // pass, and goes back to the common state at the list's close with
        // those of the passes among its draws.)
        let scratch = self.batch_whole()?;
        // SAFETY: the list's own upload memory of that many bytes, 256-byte
        // aligned, until it is reset.
        Some(unsafe { front::open(pass, table, jobs, (scratch, budget), front::puts_back()) })
    }
}

/// What the preludes of a submission's lists `runs` hold of the checks in
/// front of them, by list (empty if none has any). `parts`: the lists at which
/// another part begins. `twice`: a list is named more than once.
pub(super) fn assign(runs: &[&HostList], parts: &[usize], twice: bool) -> Vec<Vec<Pass>> {
    if !front::tracks() {
        return Vec::new();
    }
    // (The lists are closed: nothing is noted on them any more. What they have
    // stays with them until they are reset: a list that runs again, in this
    // call or a later one, is checked again.)
    let mut said: Vec<Said> =
        runs.iter().map(|list| list.deferred().front.said(list.hang.as_ref().map(|book| book.id()))).collect();
    if said.iter().all(|s| s.pass.is_none()) {
        return Vec::new();
    }
    if twice && front::level() > 1 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::info!("a submission names a list twice: its lists' argument checks do not share a place (VICTORY_INDIRECT_BATCH_FRONT=2)")
        });
    }
    let together = front::level() > 1 && !twice;
    if together {
        // (As the memory is shown now: earlier lists may write it at any of
        // its addresses.)
        for s in &mut said {
            s.show(bytes_shown_elsewhere);
        }
    }
    let told: Vec<Told> = said
        .iter()
        .enumerate()
        .map(|(k, s)| Told {
            part: parts.partition_point(|&p| p <= k),
            wants: s.pass.is_some(),
            reads: &s.reads,
            written: &s.written,
            unknown: s.unknown,
        })
        .collect();
    let carriers = front::carriers(&told, together);
    let mut out: Vec<Vec<Pass>> = runs.iter().map(|_| Vec::new()).collect();
    for (carrier, s) in carriers.into_iter().zip(said) {
        if let Some((carrier, pass)) = carrier.zip(s.pass) {
            out[carrier].push(pass);
        }
    }
    front::recorded(&out);
    out
}
