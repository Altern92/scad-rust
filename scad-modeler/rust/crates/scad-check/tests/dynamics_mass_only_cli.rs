#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{fs, process::Command};

#[test]
fn informational_mass_properties_without_a_limit_are_not_checked() {
    let dir = std::env::temp_dir().join(format!(
        "scad-dynamics-mass-only-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Lid.stl"), tetrahedron()).unwrap();
    fs::write(
        dir.join("dynamics.json"),
        r#"{"bodies":[{"part":"Lid.stl","density_kg_m3":1240}]}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-dynamics", "--project-dir"])
        .arg(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(2),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("0 axes, 0 modal case(s)"), "{stdout}");
    let _ = fs::remove_dir_all(dir);
}

fn tetrahedron() -> &'static str {
    "solid t\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 0 1 0\nvertex 1 0 0\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 0 1\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 0 0 1\nvertex 0 1 0\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 1 0 0\nvertex 0 1 0\nvertex 0 0 1\nendloop\nendfacet\nendsolid t\n"
}
