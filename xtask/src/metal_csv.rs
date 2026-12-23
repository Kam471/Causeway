//! Offline companion to `larp metal-check --csv`. Keep synthetic transfer
//! timings out of the title's perf-report and perf-diff paths.
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

#[derive(clap::Args)]
pub struct Options {
    /// A complete CSV from metal-check (including first and warmup rows).
    input: PathBuf,
    /// Compare only captures with identical phase counts and input patterns.
    #[arg(long)]
    baseline: Option<PathBuf>,
    /// Expected timed rows from metal-check --samples. Detects truncated captures.
    #[arg(long, default_value_t = 120, value_parser = clap::value_parser!(u32).range(1..=100_000))]
    samples: u32,
}

/// The producer emits a fixed ASCII header and four unquoted fields.
/// Validate every row, including discarded transfers, before printing anything.
fn warmups(csv: &str, samples: u32) -> Result<usize> {
    let mut lines = csv.lines();
    ensure!(
        lines.next() == Some("phase,transfer,pattern,wall_ns"),
        "expected a metal-check CSV with wall_ns timings"
    );
    let (mut warmup, mut timed) = (0, 0);
    for (i, row) in lines.enumerate() {
        let line = i + 2;
        let mut fields = row.split(',');
        match (i, fields.next()) {
            (0, Some("first")) => {}
            (0, _) => bail!("line {line}: missing first transfer"),
            (_, Some("warmup")) if timed == 0 && warmup < 10_000 => warmup += 1,
            (_, Some("sample")) => timed += 1,
            _ => bail!("line {line}: unexpected phase"),
        }
        let mut number = || {
            fields
                .next()
                .filter(|v| v.bytes().all(|c| c.is_ascii_digit()))
                .and_then(|v| v.parse::<u64>().ok())
        };
        ensure!(
            number() == Some(i as u64 + 1),
            "line {line}: incorrect transfer number"
        );
        ensure!(
            number() == Some((i % 2) as u64),
            "line {line}: unexpected input pattern"
        );
        ensure!(
            number().is_some_and(|n| n > 0),
            "line {line}: expected positive nanoseconds"
        );
        ensure!(
            fields.next().is_none(),
            "line {line}: unexpected extra field"
        );
    }
    ensure!(
        timed == samples,
        "expected {samples} timed transfers, found {timed}"
    );
    Ok(warmup)
}

fn check(path: &Path, samples: u32) -> Result<usize> {
    let meta = fs::metadata(path).with_context(|| format!("checking {}", path.display()))?;
    // A maximal trace has 110001 rows of at most 40 bytes (including CRLF).
    ensure!(
        meta.is_file() && meta.len() <= 5 * 1024 * 1024,
        "expected a regular metal-check CSV of at most 5 MiB: {}",
        path.display()
    );
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    warmups(&text, samples).with_context(|| path.display().to_string())
}

pub fn run(options: Options) -> Result<()> {
    let warmup = check(&options.input, options.samples)?;
    if let Some(path) = &options.baseline {
        ensure!(
            check(path, options.samples)? == warmup,
            "baseline warmup count differs"
        );
    }
    println!(
        "Synthetic Metal CSV checked. One first transfer, {warmup} warmups, {} samples.",
        options.samples
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "phase,transfer,pattern,wall_ns\nfirst,1,0,400\nwarmup,2,1,200\nsample,3,0,90\nsample,4,1,80\n";

    #[test]
    fn distinguishes_first_transfer_from_optional_warmup() {
        assert_eq!(warmups(CSV, 2).unwrap(), 1);
        assert_eq!(warmups(&CSV.replace("warmup", "sample"), 3).unwrap(), 0);
        assert_eq!(warmups(&CSV.replace('\n', "\r\n"), 2).unwrap(), 1);
    }

    #[test]
    fn validates_phases_and_the_whole_input_before_analysis() {
        for (from, to) in [
            ("wall_ns", "wall_ms"),
            ("first", "sample"),
            ("warmup", "first"),
            ("sample,4", "warmup,4"),
            ("400", "NaN"),
            ("200", "0"),
            ("90", "-10"),
            ("80", "80.5"),
            ("80", "80,1"),
            ("3,0", "3,1"),
            ("4,1", "5,1"),
            ("sample,4,1,80\n", ""),
        ] {
            assert!(
                warmups(&CSV.replace(from, to), 2).is_err(),
                "{from} -> {to}"
            );
        }
        assert!(warmups(CSV, 1).is_err());
        assert!(warmups(CSV, 3).is_err());
    }
}
