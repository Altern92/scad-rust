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
    assert_eq!(fail.status.code(), Some(3));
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
    assert!(
        String::from_utf8_lossy(&usage.stderr).contains("probability limits"),
        "{}",
        String::from_utf8_lossy(&usage.stderr)
    );

    let malformed_component = run(&[
        "conformance",
        "--value",
        "0",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "--u",
        "scanner",
    ]);
    assert_eq!(malformed_component.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&malformed_component.stderr).contains("NAME=VALUE"));
}

#[test]
fn conformance_cli_rejects_p_reject_at_exactly_one_half() {
    let output = run(&[
        "conformance",
        "--value",
        "0",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "--u",
        "scanner=0.02",
        "--p-reject",
        "0.5",
    ]);
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr).contains("probability limits"));
}

#[test]
fn conformance_cli_accepts_expanded_uncertainty_and_rejects_model_input() {
    let standard = run(&[
        "conformance",
        "--value",
        "0",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "-U",
        "scanner=0.04",
        "--k",
        "2",
        "--json",
    ]);
    assert_eq!(standard.status.code(), Some(0));
    let data: serde_json::Value = serde_json::from_slice(&standard.stdout).expect("JSON output");
    assert_eq!(data["u_c"], 0.02);
    assert_eq!(data["components"][0][1], 0.02);

    let model = run(&[
        "conformance",
        "--value",
        "0",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "--u",
        "scanner=0.02",
        "--model",
        "some-model.scad",
    ]);
    assert_eq!(model.status.code(), Some(4));
    let stderr = String::from_utf8_lossy(&model.stderr);
    assert!(stderr.contains("--model"), "{stderr}");
}
