#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{env, fs, process::Command};

#[test]
fn cswa_reference_masses_and_wrong_hole() {
    let Some(openscad) = env::var_os("OPENSCAD") else {
        return;
    };
    let root = env::temp_dir().join(format!("scad-cswa-mass-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let cases = [
        (81, 57, 43, 1, 939.54, false),
        (84, 59, 45, 2, 1032.32, false),
        (86, 58, 44, 3, 628.18, false),
        (86, 58, 44, 4, 432.58, false),
        (81, 57, 43, 1, 939.54, true),
    ];
    for (a, b, c, step, mass, wrong_hole) in cases {
        let part = root.join(format!("step-{step}-{wrong_hole}.scad"));
        let stl = part.with_extension("stl");
        let mut source = include_str!("fixtures/cswa_tool_block.scad").replace(
            "A = 81; B = 57; C = 43; STEP = 1;",
            &format!("A = {a}; B = {b}; C = {c}; STEP = {step};"),
        );
        if wrong_hole {
            source = source.replace("cylinder(d = 14,", "cylinder(d = 16,");
        }
        source.push_str(&format!(
            "\n// EXPECTED_MASS: {mass} @ 7.9\n// EXPECTED_MASS_TOL: 1%\n"
        ));
        fs::write(&part, source).unwrap();
        let render = Command::new(&openscad)
            .args(["--backend=Manifold", "--hardwarnings", "-o"])
            .arg(&stl)
            .arg(&part)
            .output()
            .unwrap();
        assert!(
            render.status.success(),
            "{}",
            String::from_utf8_lossy(&render.stderr)
        );
        let checked = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["check-dimensions", "--stl"])
            .arg(stl)
            .arg("--scad")
            .arg(part)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&checked.stdout);
        assert_eq!(
            checked.status.code(),
            Some(if wrong_hole { 3 } else { 0 }),
            "{stdout}\n{}",
            String::from_utf8_lossy(&checked.stderr)
        );
        assert!(
            stdout.contains(if wrong_hole { "FAIL: mass" } else { "OK: mass" }),
            "{stdout}"
        );
    }
    let _ = fs::remove_dir_all(root);
}
