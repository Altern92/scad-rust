#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

#[test]
fn doctor_json_and_selftest_use_native_exit_contracts() {
    let doctor = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(matches!(doctor.status.code(), Some(0 | 2 | 3)));
    let report: serde_json::Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert!(report.get("scad_check_version").is_some());
    assert!(report.get("calibration_status").is_some());

    let selftest = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("selftest")
        .env("OPENSCAD", "/definitely/not/an/openscad/binary")
        .output()
        .unwrap();
    assert_eq!(selftest.status.code(), Some(5));
    assert!(String::from_utf8_lossy(&selftest.stdout).contains("INCONCLUSIVE"));
}
