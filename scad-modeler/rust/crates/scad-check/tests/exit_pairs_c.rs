//! AC-R27.1 executed evidence, group C: each test runs the built binary on a tiny fixture and checks
//! that the run's exit code is its command's exit-map entry in `cli-surface.json` for the verdict the
//! `--result-json` envelope names. Under Full CI the same runs fill `SCAD_CHECK_EXIT_LOG`.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const SNAPSHOT: &str = include_str!("../../../../schema/cli-surface.json");

fn scratch(label: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "exit-pairs-c-{label}-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `scad-check <args> --result-json <dir>/result.json` and asserts exit code and verdict.
fn assert_pair(dir: &Path, command: &str, class: &str, args: &[&str], envs: &[(&str, &Path)]) {
    let result = dir.join("result.json");
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .arg("--result-json")
        .arg(&result)
        .envs(envs.iter().copied())
        .env_remove("BUILD_DIR")
        .env_remove("SCAD_GEOMETRY_STATS")
        .env_remove("BACKEND")
        .output()
        .expect("run scad-check");
    let snapshot: Value = serde_json::from_str(SNAPSHOT).unwrap();
    let expected = snapshot["commands"][command]["exit_map"][class]
        .as_i64()
        .expect("the pair is in the exit map");
    let envelope: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        envelope["verdict"],
        class.to_uppercase(),
        "{command}: {text}"
    );
    assert_eq!(
        i64::from(output.status.code().unwrap_or(-1)),
        expected,
        "{command}: {text}"
    );
    assert_eq!(envelope["command"], command);
    let _ = fs::remove_dir_all(dir);
}

/// ASCII STL of the box `min..max`.
fn box_stl(min: [f64; 3], max: [f64; 3]) -> String {
    let corner = |i: usize| {
        [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ]
    };
    // Corners by bit: x=1, y=2, z=4; outward winding.
    let faces = [
        [0, 3, 1],
        [0, 2, 3],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [1, 3, 7],
        [1, 7, 5],
        [3, 2, 6],
        [3, 6, 7],
        [2, 0, 4],
        [2, 4, 6],
    ];
    let mut stl = String::from("solid box\n");
    for face in faces {
        stl.push_str("facet normal 0 0 0\nouter loop\n");
        for index in face {
            let [x, y, z] = corner(index);
            stl.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        stl.push_str("endloop\nendfacet\n");
    }
    stl + "endsolid box\n"
}

#[test]
fn acceptance_check_of_an_unapproved_spec_is_fail() {
    let dir = scratch("acceptance");
    fs::write(
        dir.join("acceptance.json"),
        r#"{"parts":{"plate":{"bbox":[20,10,5],"through_holes":0}}}"#,
    )
    .unwrap();
    let project = dir.to_string_lossy().into_owned();
    assert_pair(
        &dir,
        "acceptance",
        "fail",
        &["acceptance", "check", "--project-dir", &project],
        &[],
    );
}

#[test]
fn acceptance_check_with_no_expected_values_is_not_checked() {
    let dir = scratch("acceptance-empty");
    fs::create_dir_all(dir.join("parts")).unwrap();
    fs::write(dir.join("acceptance.json"), r#"{"parts":{"plate":{}}}"#).unwrap();
    fs::write(dir.join("parts/plate.scad"), "cube([1, 1, 1]);\n").unwrap();
    let project = dir.to_string_lossy().into_owned();
    let approved = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args([
            "acceptance",
            "approve",
            "--quote",
            "approved by user",
            "--project-dir",
            &project,
        ])
        .output()
        .unwrap();
    assert_eq!(approved.status.code(), Some(0));
    let result = dir.join("result.json");
    let checked = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args([
            "acceptance",
            "check",
            "--project-dir",
            &project,
            "--result-json",
        ])
        .arg(&result)
        .output()
        .unwrap();
    assert_eq!(checked.status.code(), Some(2));
    let envelope: Value = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
    assert_eq!(envelope["verdict"], "NOT_APPLICABLE");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn approval_of_a_provisional_variant_is_inconclusive() {
    let dir = scratch("approval");
    fs::create_dir_all(dir.join("build/variants")).unwrap();
    fs::write(
        dir.join("build/variants/report.json"),
        r#"{"variants":[{"id":"001","overrides":{"x":3.0},"bucket":"PROVISIONAL","reason":"inconclusive rerun"}]}"#,
    )
    .unwrap();
    let project = dir.to_string_lossy().into_owned();
    assert_pair(
        &dir,
        "approval",
        "inconclusive",
        &[
            "approval",
            "approve",
            "--variant",
            "001",
            "--quote",
            "reviewed variant carefully",
            "--project-dir",
            &project,
        ],
        &[],
    );
    assert!(!Path::new(&project).join("approved.json").exists());
}

#[test]
fn motion_sweep_with_a_sampled_clearance_bound_across_the_limit_is_inconclusive() {
    let dir = scratch("motion");
    fs::write(
        dir.join("moving.stl"),
        box_stl([-95.0, -1.0, 0.0], [95.0, 1.0, 1.0]),
    )
    .unwrap();
    fs::write(
        dir.join("fixed.stl"),
        box_stl([-99.0, -99.0, -1.0], [99.0, 99.0, 0.0]),
    )
    .unwrap();
    fs::write(
        dir.join("joints.json"),
        r#"{"static":["fixed"],"contacts":[{"pair":["fixed","moving"],"joint_type":"sliding"}],"motion":[{"id":"sampled","range_deg":[0,20],"step_deg":2,"drivers":[{"part":"moving","type":"revolute","axis":[0,0,1]}]}]}"#,
    )
    .unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let (joints, moving, fixed) = (path("joints.json"), path("moving.stl"), path("fixed.stl"));
    assert_pair(
        &dir,
        "motion-sweep",
        "inconclusive",
        &["motion-sweep", "--joints", &joints, &moving, &fixed],
        &[],
    );
}

/// A one-part project rendered by a stub OpenSCAD that copies a unit cube; fasteners.json `[]` with a
/// column load and no assembly leaves fasteners INCONCLUSIVE and declarations FAIL.
#[cfg(unix)]
fn test_project(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let project = dir.join("project");
    fs::create_dir_all(project.join("parts")).unwrap();
    fs::write(project.join("parts/a.scad"), "cube(1);\n").unwrap();
    fs::write(project.join("fasteners.json"), "[]").unwrap();
    fs::write(
        project.join("loads.json"),
        r#"{"cases":[{"type":"column","part":"a"}]}"#,
    )
    .unwrap();
    fs::write(dir.join("mesh.stl"), box_stl([0.0; 3], [1.0; 3])).unwrap();
    let stub = dir.join("openscad-stub");
    fs::write(&stub, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version exit-pairs-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncp \"$FAKE_MESH\" \"$out\"\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    project
}

#[cfg(unix)]
fn assert_test_pair(label: &str, check: &str, class: &str) {
    let dir = scratch(label);
    let project = test_project(&dir);
    let tests = dir.join("tests.json");
    fs::write(
        &tests,
        format!(
            r#"{{"schema":1,"requirements":[{{"id":"REQ-001","require":"{check} holds","select":{{"check":"{check}"}}}}]}}"#
        ),
    )
    .unwrap();
    let (tests, project_dir) = (
        tests.to_string_lossy().into_owned(),
        project.to_string_lossy().into_owned(),
    );
    let (key, log, python, stub, mesh) = (
        dir.join("receipt.key"),
        dir.join("log"),
        dir.join("missing-python"),
        dir.join("openscad-stub"),
        dir.join("mesh.stl"),
    );
    assert_pair(
        &dir,
        "test",
        class,
        &["test", &tests, "--project-dir", &project_dir],
        &[
            ("SCAD_RECEIPT_KEY", &key),
            ("SCAD_MODELER_LOG_DIR", &log),
            ("SCAD_PYTHON", &python),
            ("OPENSCAD", &stub),
            ("FAKE_MESH", &mesh),
            ("SCAD_NO_CACHE", Path::new("1")),
        ],
    );
}

#[cfg(unix)]
#[test]
fn test_command_with_a_failing_requirement_is_fail() {
    assert_test_pair("test-fail", "declarations", "fail");
}

#[cfg(unix)]
#[test]
fn test_command_with_an_inconclusive_requirement_is_inconclusive() {
    assert_test_pair("test-inconclusive", "fasteners", "inconclusive");
}
