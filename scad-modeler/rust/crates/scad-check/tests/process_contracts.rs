use std::{path::Path, process::Command};

#[test]
fn ab_compare_covers_equal_different_unrunnable_and_bad_arguments() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let script = root.join("scad-modeler/tests/fixtures/ab_compare/run_test.sh");
    let output = Command::new("bash")
        .arg(script)
        .env("SCAD_CHECK_BIN", env!("CARGO_BIN_EXE_scad-check"))
        .output()
        .expect("run A/B comparison acceptance script");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
