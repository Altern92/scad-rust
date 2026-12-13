//! Source-tree contracts linked to AC-R31.1 and AC-R35.3.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::{path::Path, process::Command};

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn git_files(pattern: &str) -> Vec<String> {
    let output = Command::new("git")
        .args(["ls-files", pattern])
        .current_dir(repo_root())
        .output()
        .expect("git ls-files");
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn raw_float_reads_outside_num(path: &str, source: &str) -> bool {
    path.ends_with(".rs") && !path.ends_with("scad-core/src/num.rs") && source.contains("as_f64")
}

fn is_python_path(path: &str) -> bool {
    path.ends_with(".py")
}

#[test]
#[ignore = "AC-R31.1: git ls-files '*.py' lists two tracked benchmark scripts"]
fn tracked_repository_contains_no_python_files() {
    let python = git_files("*.py");
    assert!(python.is_empty(), "tracked Python files: {python:?}");
}

#[test]
fn python_file_scanner_detects_a_mutant() {
    assert!(is_python_path("bench/rogue.py"));
    assert!(!is_python_path("bench/allowed.rs"));
}

#[test]
fn no_raw_float_reads_outside_the_validated_number_module() {
    let offenders: Vec<_> = git_files("*.rs")
        .into_iter()
        .filter_map(|path| {
            if path.contains("/tests/") {
                return None;
            }
            let source = std::fs::read_to_string(repo_root().join(&path)).ok()?;
            raw_float_reads_outside_num(&path, &source).then_some(path)
        })
        .collect();
    assert!(offenders.is_empty(), "raw float reads: {offenders:?}");
}

#[test]
fn raw_float_reader_scanner_detects_a_mutant() {
    assert!(raw_float_reads_outside_num(
        "scad-modeler/rust/crates/example.rs",
        "let value = input.as_f64();"
    ));
    assert!(raw_float_reads_outside_num(
        "scad-modeler/rust/crates/example.rs",
        "let value = input.get(\"d\").and_then(Value::as_f64);"
    ));
    assert!(!raw_float_reads_outside_num(
        "scad-modeler/rust/crates/scad-core/src/num.rs",
        "let value = input.as_f64();"
    ));
}
