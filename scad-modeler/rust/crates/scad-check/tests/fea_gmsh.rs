#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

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
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(5), "{stdout}");
    assert!(
        stdout.contains("mesh levels do not refine enough (r21="),
        "{stdout}"
    );
    assert!(
        stdout.contains("FEA: 1 case(s), 0 failure(s), 1 not checked"),
        "{stdout}"
    );

    let temp = std::env::temp_dir().join(format!("scad-fea-convergence-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::copy(root.join("cantilever.stl"), temp.join("cantilever.stl")).unwrap();
    let declaration = std::fs::read_to_string(root.join("fea.json")).unwrap();
    assert!(
        declaration.contains("\"h_mm\": [20, 10, 5]"),
        "{declaration}"
    );
    std::fs::write(
        temp.join("fea.json"),
        declaration.replace("\"h_mm\": [20, 10, 5]", "\"h_mm\": [10, 5, 2.5]"),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-fea", "--project-dir"])
        .arg(&temp)
        .output()
        .expect("run refining check-fea case");
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Changes of ~0.5 % per level are near Gmsh's mesh noise: Gmsh 4.x on Linux CI gives a convergent series (PASS),
    // the macOS build an even one (divergent, INCONCLUSIVE). Either is honest; a FAIL or an unexplained 5 is not.
    match output.status.code() {
        Some(0) => assert!(stdout.contains("OK   fea cantilever: 3 levels"), "{stdout}"),
        Some(5) => assert!(
            stdout.contains("Richardson mesh sequence is oscillatory")
                || stdout.contains("Richardson mesh sequence is divergent")
                || stdout.contains("Richardson mesh convergence unavailable"),
            "{stdout}"
        ),
        other => panic!("refining series: expected exit 0 or 5, got {other:?}: {stdout}"),
    }
    let _ = std::fs::remove_dir_all(temp);
}

/// The number after `key` up to the next space, from the first `OK`/`WARN`/`FAIL` result line.
fn number_after(text: &str, key: &str) -> f64 {
    let start = text
        .find(key)
        .unwrap_or_else(|| panic!("{key:?} in {text}"))
        + key.len();
    text[start..]
        .split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("number after {key:?} in {text}"))
}

/// H5 metamorphic relations of linear FEA on the real Gmsh-meshed cantilever: doubling the
/// load doubles max |u| and peak von Mises (relative 1e-3: four printed decimals of ~1.9 mm and
/// two of ~364 MPa); reversing it keeps both (same tolerance), and F with -F applied together
/// leaves max |u| under 1e-3 of |u(F)| (the field flips sign).
#[test]
fn check_fea_load_scaling_and_reversal_on_the_real_cantilever() {
    let gmsh = std::env::var("GMSH").unwrap_or_else(|_| "gmsh".into());
    if !Command::new(&gmsh)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        assert!(
            std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "gmsh is required"
        );
        eprintln!("SKIP check-fea load relations: gmsh is not on PATH");
        return;
    }
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/fea_real");
    let dir = std::env::temp_dir().join(format!("scad-fea-metamorphic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fixture.join("cantilever.stl"), dir.join("cantilever.stl")).unwrap();
    let template = std::fs::read_to_string(fixture.join("fea.json")).unwrap();
    let one = r#"{"plane": "x", "at": 100, "force_N": [0, 0, -1]}"#;
    assert!(template.contains(one), "{template}");
    let run = |fz: &[f64]| -> (f64, f64) {
        let loads = fz
            .iter()
            .map(|f| format!(r#"{{"plane": "x", "at": 100, "force_N": [0, 0, {f}]}}"#))
            .collect::<Vec<_>>()
            .join(", ");
        std::fs::write(dir.join("fea.json"), template.replace(one, &loads)).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["check-fea", "--project-dir"])
            .arg(&dir)
            .output()
            .expect("run scad-check check-fea");
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (
            number_after(&text, "max |u| "),
            number_after(&text, "peak von Mises "),
        )
    };
    let (u, s) = run(&[-1000.0]);
    assert!(u > 1.0 && s > 100.0, "u {u} s {s}");
    let rel = |a: f64, b: f64| (a - b).abs() / b;
    let (u2, s2) = run(&[-2000.0]);
    assert!(
        rel(u2, 2.0 * u) < 1e-3 && rel(s2, 2.0 * s) < 1e-3,
        "2F: u {u2} s {s2}"
    );
    let (ur, sr) = run(&[1000.0]);
    assert!(rel(ur, u) < 1e-3 && rel(sr, s) < 1e-3, "-F: u {ur} s {sr}");
    let (ub, _) = run(&[-1000.0, 1000.0]);
    assert!(ub < 1e-3 * u, "F and -F: u {ub}");
    let _ = std::fs::remove_dir_all(dir);
}
