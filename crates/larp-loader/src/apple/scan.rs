//! Only walk code reachable from a declared entry, export or unwind
//! function. No scanning arbitrary data for byte strings. Leave indirect
//! targets without a known entry and ambiguous instruction starts alone.
use super::{cache_line::CacheLoop, store, wide};
use crate::PreparedImage;
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction};
use larp_pe::layout::{self, dir};

const EXECUTE_READ: u32 = 0x6000_0000;
const DISCARDABLE: u32 = 0x0200_0000;

pub(super) struct Site<'a> {
    pub op: Instruction,
    pub cache_loop: Option<CacheLoop>,
    pub original: &'a [u8],
}

// One bit per byte of the current code section. No per-instruction map
// needs to survive the walk.
struct Starts(Vec<u64>);

impl Starts {
    fn contains(&self, offset: usize) -> bool {
        self.0
            .get(offset / 64)
            .is_some_and(|word| word & (1 << (offset % 64)) != 0)
    }

    fn mark(&mut self, offset: usize) {
        self.0[offset / 64] |= 1 << (offset % 64);
    }
}

fn offset(ip: u64, start: u64, len: usize) -> Option<usize> {
    usize::try_from(ip.checked_sub(start)?)
        .ok()
        .filter(|&i| i < len)
}

pub(super) fn section<'a>(
    bytes: &'a [u8],
    start: u64,
    work: Vec<usize>,
    sites: &mut Vec<Site<'a>>,
) {
    walk(bytes, start, work, sites, true)
}

fn walk<'a>(
    bytes: &'a [u8],
    start: u64,
    mut work: Vec<usize>,
    sites: &mut Vec<Site<'a>>,
    include_wide: bool,
) {
    if work.is_empty() || bytes.is_empty() || start.checked_add(bytes.len() as u64).is_none() {
        return;
    }
    let mut seen = Starts(vec![0; bytes.len().div_ceil(64)]);
    // A loop may contain several instruction starts, but it must not
    // have any additional entry points after the first instruction.
    let mut targets = Starts(vec![0; bytes.len().div_ceil(64)]);
    for &entry in &work {
        if entry < bytes.len() {
            targets.mark(entry);
        }
    }
    let mut decoder = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
    let mut possible = Vec::new();
    while let Some(at) = work.pop() {
        if at >= bytes.len() || seen.contains(at) {
            continue;
        }
        decoder.set_position(at).unwrap();
        decoder.set_ip(start + at as u64);
        while decoder.can_decode() {
            let pos = decoder.position();
            if seen.contains(pos) {
                break;
            }
            seen.mark(pos);
            let op = decoder.decode();
            if op.is_invalid() {
                break;
            }
            if store::supported(&op) || (include_wide && wide::supported(&op)) {
                possible.push((pos, op, None));
            } else if let Some(cache_loop) = CacheLoop::decode(&op, &bytes[decoder.position()..]) {
                possible.push((pos, op, Some(cache_loop)));
            }
            match op.flow_control() {
                FlowControl::Next | FlowControl::IndirectCall => {}
                FlowControl::Call
                | FlowControl::ConditionalBranch
                | FlowControl::UnconditionalBranch => {
                    let direct = op.is_call_near()
                        || op.is_jmp_short_or_near()
                        || op.flow_control() == FlowControl::ConditionalBranch;
                    if direct
                        && let Some(branch) = offset(op.near_branch_target(), start, bytes.len())
                    {
                        if !seen.contains(branch) && !targets.contains(branch) {
                            work.push(branch);
                        }
                        targets.mark(branch);
                    }
                    if op.flow_control() == FlowControl::UnconditionalBranch {
                        break;
                    }
                }
                _ => break,
            }
        }
    }

    for (pos, op, cache_loop) in possible {
        let next = pos + op.len();
        let end = if let Some(loop_) = cache_loop {
            pos + loop_.len(op.ip())
        } else if let Some(extra) = wide::tail(&op, &bytes[next..]) {
            next + extra
        } else {
            continue;
        };
        // A second path must not begin in this instruction or reach it
        // halfway through a different instruction. x86 lengths are <= 15.
        if (pos + 1..end).any(|i| {
            targets.contains(i)
                || (seen.contains(i)
                    && !(cache_loop.is_some_and(|c| c.starts_at(start + i as u64))
                        || (i == next && cache_loop.is_none())))
        }) {
            continue;
        }
        if (pos.saturating_sub(14)..pos).any(|i| {
            seen.contains(i) && {
                decoder.set_position(i).unwrap();
                decoder.set_ip(start + i as u64);
                let prior = decoder.decode();
                !prior.is_invalid() && decoder.position() > pos
            }
        }) {
            continue;
        }
        sites.push(Site {
            op,
            cache_loop,
            original: &bytes[pos..end],
        });
    }
}

fn functions(image: &PreparedImage) -> Option<&[u8]> {
    let file = &image.bytes;
    let info = &image.info;
    let at = layout::data_directory_offset(file, dir::EXCEPTION)?;
    let begin = layout::read_u32(file, at)?;
    let len = layout::read_u32(file, at.checked_add(4)?)?;
    if begin == 0 || len == 0 || len % 12 != 0 {
        return None;
    }
    let last = begin.checked_add(len - 1)?;
    let first = info.rva_to_file_offset(begin)?;
    if info.rva_to_file_offset(last)? != first.checked_add(len - 1)? {
        return None;
    }
    file.get(first as usize..first.checked_add(len)? as usize)
}

pub(super) fn image(image: &PreparedImage, base: u64, include_wide: bool) -> Vec<Site<'_>> {
    let mut result = Vec::new();
    let info = &image.info;
    let mut entries = vec![info.entry_rva];
    entries.extend(info.exports.iter().filter_map(|e| e.rva));
    if let Some(table) = functions(image) {
        for row in table.chunks_exact(12) {
            let begin = layout::read_u32(row, 0).unwrap();
            let end = layout::read_u32(row, 4).unwrap();
            let unwind = layout::read_u32(row, 8).unwrap();
            if begin < end
                && end <= info.size_of_image
                && unwind != 0
                && unwind < info.size_of_image
            {
                entries.push(begin);
            }
        }
    }
    entries.sort_unstable();
    entries.dedup();
    for code in &info.sections {
        if code.characteristics & (EXECUTE_READ | DISCARDABLE) != EXECUTE_READ {
            continue;
        }
        let len = code.virtual_size.min(code.file_size);
        let Some(end) = code
            .rva
            .checked_add(len)
            .filter(|&end| end <= info.size_of_image)
        else {
            continue;
        };
        let Some(file_end) = code.file_offset.checked_add(len) else {
            continue;
        };
        let Some(bytes) = image
            .bytes
            .get(code.file_offset as usize..file_end as usize)
        else {
            continue;
        };
        let Some(start) = base.checked_add(u64::from(code.rva)) else {
            continue;
        };
        let first = entries.partition_point(|&ip| ip < code.rva);
        let after = entries.partition_point(|&ip| ip < end);
        let work = entries[first..after]
            .iter()
            .rev()
            .map(|&ip| (ip - code.rva) as usize)
            .collect();
        walk(bytes, start, work, &mut result, include_wide);
    }
    result
}
