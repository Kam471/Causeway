//! One bounded subset of the INFO memory accounts written since layer v50.
//! The monitor's per-frame high-load budget and the system's periodic
//! snapshots cover different windows. Never pool or pair their minima.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Account {
    used: u32,
    budget: u32,
    tracked: u32,
    free: u32,
    kept: u32,
    shared: u32,
    shared_budget: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MemoryTrail {
    reports: u32,
    first_used: u32,
    last_used: u32,
    tightest: Account,
}

fn number(input: &str) -> Option<u32> {
    if input.len() > 7 || !input.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    input.parse::<u32>().ok().filter(|&n| n <= 4_194_304)
}

fn read<'a>(s: &'a str, separator: &str) -> Option<(u32, &'a str)> {
    let (n, rest) = s.split_once(separator)?;
    Some((number(n)?, rest))
}

impl Account {
    fn margin(self) -> i64 {
        i64::from(self.budget) - i64::from(self.used)
    }

    fn parse(line: &str) -> Option<Self> {
        let s = line.strip_prefix("card memory account")?;
        let s = s
            .strip_prefix(" (the card's use passes its budget)")
            .unwrap_or(s);
        let (tracked, s) = read(s.strip_prefix(": on the card ")?, " MB (kept mip textures ")?;
        let (kept, s) = read(s, " MB, free in the layer's heaps there ")?;
        let (free, s) = read(s, " MB), in the PC's memory ")?;
        let (_, s) = read(s, " MB (free in its heaps ")?;
        let (_, s) = read(s, " MB); the system's count: the card's own memory in use ")?;
        let (used, s) = read(s, " of a budget of ")?;
        let (budget, s) = read(s, ", the PC's shared with the card in use ")?;
        let (shared, s) = read(s, " of ")?;
        let (shared_budget, _) = read(s, ";")?;
        // The tracked total includes free heap space. Kept mips are a
        // subset of textures, not a second allocation.
        if budget == 0 || free > tracked {
            return None;
        }
        Some(Self {
            used,
            budget,
            tracked,
            free,
            kept,
            shared,
            shared_budget,
        })
    }
}

pub(crate) fn include(out: &mut Option<MemoryTrail>, line: &str) {
    let Some(account) = Account::parse(line) else {
        return;
    };
    let trail = out.get_or_insert(MemoryTrail {
        reports: 0,
        first_used: account.used,
        last_used: account.used,
        tightest: account,
    });
    trail.last_used = account.used;
    trail.reports = trail.reports.saturating_add(1);
    if account.margin() < trail.tightest.margin() {
        trail.tightest = account;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "card memory account: on the card 7500 MB (kept mip textures 1500 MB, free in the layer's heaps there 170 MB), in the PC's memory 500 MB (free in its heaps 40 MB); the system's count: the card's own memory in use 8731 of a budget of 12288, the PC's shared with the card in use 1270 of 31744;; the card's budget: target 11830 of a budget of 11999";

    #[test]
    fn most_constrained_raw_budget_wins_across_a_changing_budget() {
        let mut found = None;
        include(&mut found, SAMPLE);
        let spike = SAMPLE
            .replace("account:", "account (the card's use passes its budget):")
            .replace("8731 of a budget of 12288", "8600 of a budget of 8192");
        include(&mut found, &spike);
        include(&mut found, &SAMPLE.replace("8731", "9001"));
        let result = found.unwrap();
        assert_eq!(
            (result.reports, result.first_used, result.last_used),
            (3, 8731, 9001)
        );
        assert_eq!(result.tightest.margin(), -408);
        assert_eq!(result.tightest.shared, 1270);
        assert_eq!(result.tightest.tracked, 7500);
    }

    #[test]
    fn partial_or_missing_and_unreasonable_accounts_are_skipped() {
        let mut out = None;
        for s in [
            &SAMPLE[..87],
            &SAMPLE.replace("12288", "0"),
            &SAMPLE.replace("31744", "invalid"),
            &SAMPLE.replace("8731", "+14"),
            &SAMPLE.replace("8731", "2147483647"),
            &SAMPLE.replace("7500", "160"),
        ] {
            include(&mut out, s);
        }
        assert_eq!(out, None);
    }
}
