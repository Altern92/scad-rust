use std::{path::PathBuf, process::Command};

#[test]
fn check_fea_real_beam_when_gmsh_is_available() {
    if !Command::new("gmsh")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("SKIP check-fea real beam: gmsh is not on PATH");
        return;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/fea_real");
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-fea", "--project-dir"])
        .arg(&root)
        .output()
        .expect("run scad-check check-fea");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("FEA: 1 case(s), 0 failure(s), 0 not checked")
    );
}
