#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{fs, process::Command};

#[test]
fn no_critical_assumptions_is_not_checked() {
    let path = std::env::temp_dir().join(format!(
        "scad-check-assumptions-empty-{}.md",
        scad_core::unique_suffix()
    ));
    fs::write(
        &path,
        "| Criticality | Status |\n|---|---|\n| Ordinary | Open |\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("check-assumptions")
        .arg("--calc")
        .arg(&path)
        .output()
        .expect("run scad-check");
    let _ = fs::remove_file(path);

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn missing_assumptions_table_and_service_envelope_are_not_checked() {
    let suffix = scad_core::unique_suffix();
    let assumptions =
        std::env::temp_dir().join(format!("scad-check-assumptions-no-table-{suffix}.md"));
    fs::write(
        &assumptions,
        "ordinary project notes without a decision table\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("check-assumptions")
        .arg("--calc")
        .arg(&assumptions)
        .output()
        .expect("run scad-check");
    let _ = fs::remove_file(assumptions);
    assert_eq!(output.status.code(), Some(2));

    let envelope = std::env::temp_dir().join(format!(
        "scad-check-service-envelope-not-opted-in-{suffix}.md"
    ));
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("check-service-envelope")
        .arg("--envelope")
        .arg(envelope)
        .output()
        .expect("run scad-check");
    assert_eq!(output.status.code(), Some(2));
}
