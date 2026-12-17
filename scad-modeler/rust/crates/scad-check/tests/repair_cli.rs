//! `scad-check repair` end to end with OpenSCAD: a failing fit gets a proposal that a fresh validate
//! of the changed copy confirms, and the project itself is never written.
#![allow(clippy::unwrap_used)]

use std::{env, fs, path::Path, process::Command};

fn openscad_available(openscad: &std::ffi::OsStr) -> bool {
    let banner = Command::new(openscad)
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
            .contains("OpenSCAD")
        });
    assert!(
        banner || env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
    );
    banner
}

fn write_project(root: &Path, gap: &str) {
    fs::create_dir_all(root.join("parts")).unwrap();
    fs::write(root.join("params.scad"), format!("gap = {gap};\n")).unwrap();
    fs::write(
        root.join("parts/hole.scad"),
        "include <../params.scad>\nmodule part_hole() { difference() { cylinder(d=12,h=10,$fn=128); translate([0,0,-1]) cylinder(d=10+gap,h=12,$fn=128); } }\n",
    )
    .unwrap();
    fs::write(
        root.join("parts/peg.scad"),
        "module part_peg() { cylinder(d=10,h=10,$fn=128); }\n",
    )
    .unwrap();
    fs::write(
        root.join("assembly.scad"),
        "include <parts/hole.scad>\ninclude <parts/peg.scad>\nMODE = is_undef(MODE) ? \"assembly\" : MODE;\nPART = is_undef(PART) ? \"\" : PART;\nif (MODE == \"part\") { if (PART == \"hole\") part_hole(); else if (PART == \"peg\") part_peg(); } else { part_hole(); part_peg(); }\n",
    )
    .unwrap();
    fs::write(
        root.join("joints.json"),
        r#"{"contacts":[{"pair":["peg","hole"],"fit":{"peg":"peg","hole":"hole","clearance_mm":0.5,"param":"gap","axis":[0,0,1],"at":[0,0,5]}}]}"#,
    )
    .unwrap();
}

fn fits_verdict(root: &Path, openscad: &std::ffi::OsStr) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .env("OPENSCAD", openscad)
        .env("SCAD_NO_CACHE", "1")
        .args(["validate", "--all"])
        .current_dir(root)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("CHECK_RESULT fits="))
        .unwrap_or("missing")
        .to_owned()
}

#[test]
fn repair_proposes_a_gap_that_a_fresh_validate_accepts_and_leaves_the_project_alone() {
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    if !openscad_available(&openscad) {
        eprintln!("SKIP repair end-to-end test: OpenSCAD unavailable");
        return;
    }
    let base = env::temp_dir().join(format!("scad-repair-cli-{}", scad_core::unique_suffix()));
    let project = base.join("p");
    write_project(&project, "0.4");
    let params_before = fs::read(project.join("params.scad")).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .env("OPENSCAD", &openscad)
        .env("SCAD_NO_CACHE", "1")
        .arg("repair")
        .arg(&project)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    let proposed = stdout
        .lines()
        .find_map(|line| line.strip_prefix("+gap = "))
        .and_then(|rest| rest.strip_suffix(';'))
        .unwrap_or_else(|| panic!("no proposal: {stdout}"))
        .to_owned();
    assert_eq!(
        fs::read(project.join("params.scad")).unwrap(),
        params_before
    );

    // Independent check: apply the proposal to a fresh copy and validate it from scratch.
    assert_eq!(fits_verdict(&project, &openscad), "FAIL");
    let applied = base.join("q");
    write_project(&applied, &proposed);
    assert_eq!(
        fits_verdict(&applied, &openscad),
        "PASS",
        "proposed gap {proposed}"
    );
    let _ = fs::remove_dir_all(&base);
}
