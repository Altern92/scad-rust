use std::{path::Path, process::Command};

#[test]
fn ab_compare_covers_equal_different_unrunnable_and_bad_arguments() {
    // Without OpenSCAD no check PASSes, so the CHECK_RESULT-rewriting mutant has nothing to change.
    let openscad = std::env::var_os("OPENSCAD").is_some_and(|exe| !exe.is_empty())
        || std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join("openscad").is_file())
        });
    if !openscad {
        assert_ne!(
            std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
            Ok("1"),
            "OpenSCAD required"
        );
        return;
    }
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
