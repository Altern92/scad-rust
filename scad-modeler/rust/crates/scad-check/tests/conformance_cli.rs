#![allow(clippy::expect_used)]

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .expect("run scad-check")
}

#[test]
fn conformance_cli_reports_pass_fail_and_usage() {
    let pass = run(&[
        "conformance",
        "--value",
        "0",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "--u",
        "scanner=0.02",
        "--json",
    ]);
    assert_eq!(pass.status.code(), Some(0));
    let data: serde_json::Value = serde_json::from_slice(&pass.stdout).expect("JSON output");
    assert_eq!(data["verdict"], "PASS");
    assert_eq!(data["distribution"], "normal");

    let fail = run(&[
        "conformance",
        "--value",
        "0.15",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "--u",
        "scanner=0.02",
    ]);
    assert_eq!(fail.status.code(), Some(1));
    let usage = run(&[
        "conformance",
        "--value",
        "0",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "--u",
        "scanner=0.02",
        "--p-accept",
        "1.0",
    ]);
    assert_eq!(usage.status.code(), Some(4));
}
