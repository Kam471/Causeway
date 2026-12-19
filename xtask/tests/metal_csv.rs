//! Check the validation command on complete and malformed synthetic traces.
use std::{fs, process::Command};

#[test]
fn metal_csv_checks_the_baseline_before_any_output() {
    let dir = std::env::temp_dir().join(format!("metal csv {}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let header = "phase,transfer,pattern,wall_ns\nfirst,1,0,101\n";
    let body = "sample,2,1,15\nsample,3,0,17\n";
    let trace = format!("{header}{body}");
    let input = dir.join("input.csv");
    let baseline = dir.join("baseline.csv");
    fs::write(&input, &trace).unwrap();
    fs::write(&baseline, &trace).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xtask"));
    cmd.arg("metal-csv")
        .arg(input)
        .args(["--samples", "2", "--baseline"])
        .arg(&baseline);
    let output = cmd.output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("0 warmups, 2 samples"));
    assert!(output.stderr.is_empty());

    for (contents, message) in [
        (
            format!("{header}warmup,2,1,100\nsample,3,0,40\nsample,4,1,30\n"),
            "baseline warmup count differs",
        ),
        (trace.replace(",17", ",0"), "expected positive nanoseconds"),
        (
            trace.replace("sample,3,0,17\n", ""),
            "expected 2 timed transfers",
        ),
    ] {
        fs::write(&baseline, contents).unwrap();
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(message));
    }
    fs::remove_dir_all(dir).unwrap();
}
