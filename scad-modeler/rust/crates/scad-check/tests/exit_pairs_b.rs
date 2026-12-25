//! AC-R27.1 executed evidence, group B: each test runs the built binary on a tiny fixture and asserts the
//! exit code that the command's exit map in `cli-surface.json` gives for the verdict, and the verdict itself
//! from `--result-json`. Run with `SCAD_CHECK_EXIT_LOG` set, these runs fill the Full CI exit log.
//! Not reachable (no code path builds the verdict): discover-features FAIL, voxel-audit FAIL, diff FAIL,
//! emit-part FAIL.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const SNAPSHOT: &str = include_str!("../../../../schema/cli-surface.json");

fn fixture_dir(label: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../target/exit-pairs-b")
        .join(format!("{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// OpenSCAD on PATH or in `$OPENSCAD`; missing is a skip unless `SCAD_TEST_REQUIRE_TOOLS=1`.
fn openscad_available(test: &str) -> bool {
    let found = std::env::var_os("OPENSCAD").is_some()
        || std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join("openscad").is_file())
        });
    if !found {
        assert!(
            std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD is missing ({test})"
        );
        eprintln!("skipping {test}: OpenSCAD is missing");
    }
    found
}

/// Runs `scad-check <args> --result-json <dir>/<label>.json` and asserts exit and verdict.
fn expect(dir: &Path, label: &str, args: &[&str], command: &str, class: &str) {
    let result = dir.join(format!("{label}.json"));
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .arg("--result-json")
        .arg(&result)
        .env("SCAD_NO_CACHE", "1")
        .env("SCAD_RECEIPT_KEY", dir.join("receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", dir.join("log"))
        .output()
        .unwrap();
    let snapshot: Value = serde_json::from_str(SNAPSHOT).unwrap();
    let expected: i32 =
        serde_json::from_value(snapshot["commands"][command]["exit_map"][class].clone())
            .unwrap_or_else(|_| panic!("cli-surface.json has no {command} {class} exit"));
    assert_eq!(
        output.status.code(),
        Some(expected),
        "{command} {class}: stdout {} stderr {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let doc: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
    assert_eq!(doc["command"], command);
    assert_eq!(
        doc["verdict"],
        class.to_ascii_uppercase(),
        "{command} {class}"
    );
    assert_eq!(doc["exit_code"], expected);
}

fn s(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Closed axis-aligned box as ASCII STL (outward winding).
fn box_stl(path: &Path, lo: [f64; 3], hi: [f64; 3]) {
    let v = |i: usize| {
        [
            if i & 1 == 0 { lo[0] } else { hi[0] },
            if i & 2 == 0 { lo[1] } else { hi[1] },
            if i & 4 == 0 { lo[2] } else { hi[2] },
        ]
    };
    let faces = [
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let mut text = String::from("solid box\n");
    for face in faces {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for i in face {
            let [x, y, z] = v(i);
            text.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        text.push_str("endloop\nendfacet\n");
    }
    text.push_str("endsolid box\n");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

#[test]
fn variants_exit_zero_when_a_variant_passes_and_three_when_none_does() {
    if !openscad_available("variants exit pairs") {
        return;
    }
    let dir = fixture_dir("variants");
    let project = dir.join("p");
    fs::create_dir_all(project.join("parts")).unwrap();
    fs::write(
        project.join("parts/a.scad"),
        "// EXPECTED_BBOX: [2, 10, 10]\n// EXPECTED_THROUGH_HOLES: 0\nwall = 2;\ncube([wall, 10, 10]);\n",
    )
    .unwrap();
    for (class, walls) in [("pass", "[2]"), ("fail", "[1, 3]")] {
        let grid = dir.join(format!("grid-{class}.json"));
        fs::write(
            &grid,
            format!(r#"{{"params": {{"wall": {walls}}}, "max_variants": 4}}"#),
        )
        .unwrap();
        expect(
            &dir,
            &format!("variants-{class}"),
            &["variants", "--project", s(&project), "--grid", s(&grid)],
            "variants",
            class,
        );
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn printability_with_no_evaluated_limit_exits_not_checked() {
    let dir = fixture_dir("printability-no-checks");
    let stl = dir.join("cube.stl");
    box_stl(&stl, [0.0; 3], [10.0; 3]);
    let result = dir.join("result.json");
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args([
            "check-printability",
            "--min-wall",
            "0",
            "--overhang-deg",
            "90",
            "--stl",
        ])
        .arg(&stl)
        .arg("--result-json")
        .arg(&result)
        .env("SCAD_NO_CACHE", "1")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let doc: Value = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
    assert_eq!(doc["verdict"], "DEGRADED");
    assert_eq!(doc["exit_code"], 2);
    assert_eq!(doc["records"][0]["verdict"], "SKIPPED");
    assert!(
        doc["records"][0]
            .get("measured")
            .is_none_or(serde_json::Value::is_null)
    );
}

#[test]
fn printability_cube_with_default_overhang_limit_is_judged() {
    let dir = fixture_dir("printability-cube-overhang-judged");
    let stl = dir.join("cube.stl");
    box_stl(&stl, [0.0; 3], [10.0; 3]);
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-printability", "--min-wall", "0", "--stl"])
        .arg(&stl)
        .env("SCAD_NO_CACHE", "1")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let _ = fs::remove_dir_all(dir);
}

fn repair_project(root: &Path, gap: &str) {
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

#[test]
fn repair_exit_zero_for_an_accepted_proposal_and_three_for_a_fit_it_cannot_repair() {
    if !openscad_available("repair exit pairs") {
        return;
    }
    let dir = fixture_dir("repair");
    // A plain literal gap gets an accepted proposal; an expression is not repairable.
    for (class, gap) in [("pass", "0.4"), ("fail", "2 * 0.2")] {
        let project = dir.join(class);
        repair_project(&project, gap);
        expect(
            &dir,
            &format!("repair-{class}"),
            &["repair", s(&project)],
            "repair",
            class,
        );
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn joint_graph_record_downgrade_exits_five() {
    let dir = fixture_dir("joint-graph-record-inconclusive");
    let project = dir.join("project");
    let geometry = dir.join("positioned");
    fs::create_dir_all(project.join("parts")).unwrap();
    fs::write(project.join("parts/a.scad"), "cube(1);\n").unwrap();
    fs::write(project.join("parts/b.scad"), "cube(1);\n").unwrap();
    fs::write(
        project.join("joints.json"),
        r#"{"contacts":[{"pair":["a","b"],"joint_type":"touching"}]}"#,
    )
    .unwrap();
    // The 0.999 mm gap is within the check's 1 mm limit, but its 0.005 mm empirical
    // interval crosses that limit and must reach the CLI verdict as INCONCLUSIVE.
    box_stl(&geometry.join("a.stl"), [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    box_stl(
        &geometry.join("b.stl"),
        [1.999, 0.0, 0.0],
        [2.999, 1.0, 1.0],
    );
    expect(
        &dir,
        "joint-graph-inconclusive",
        &[
            "check-joint-graph",
            "--project-dir",
            s(&project),
            "--geometry",
            s(&geometry),
        ],
        "check-joint-graph",
        "inconclusive",
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn discover_features_exit_zero_for_a_rendered_part() {
    if !openscad_available("discover-features PASS") {
        return;
    }
    let dir = fixture_dir("discover-features");
    fs::create_dir_all(dir.join("p/parts")).unwrap();
    fs::write(dir.join("p/parts/a.scad"), "cube(5);\n").unwrap();
    expect(
        &dir,
        "discover-features-pass",
        &["discover-features", s(&dir.join("p"))],
        "discover-features",
        "pass",
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn bore_candidates_missing_source_is_fail_exit_four() {
    let dir = fixture_dir("bore-candidates");
    expect(
        &dir,
        "bore-candidates-fail",
        &["bore-candidates", "--scad", s(&dir.join("missing.scad"))],
        "bore-candidates",
        "fail",
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn check_intake_confirmed_parameters_pass_and_unknown_ones_fail() {
    let dir = fixture_dir("check-intake");
    for (class, status) in [("pass", "confirmed"), ("fail", "unknown")] {
        let manifest = dir.join(format!("{class}.json"));
        fs::write(
            &manifest,
            format!(
                r#"{{"goal":"test","envelope":{{"max_bounds_xyz_mm":[1,2,3],"is_strict":true}},"interfaces":[],"motion":{{"has_kinematics":false}},"parameters":[{{"name":"r","value":0.4,"unit":"mm","status":"{status}"}}],"dependencies":{{}}}}"#
            ),
        )
        .unwrap();
        expect(
            &dir,
            &format!("check-intake-{class}"),
            &["check-intake", "--manifest", s(&manifest)],
            "check-intake",
            class,
        );
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn check_assumptions_and_service_envelope_complete_tables_pass() {
    let dir = fixture_dir("tables");
    let calc = dir.join("calc.md");
    fs::write(
        &calc,
        "| ID | Criticality | Statement | Status |\n|---|---|---|---|\n| A1 | Critical | Measured | Verified |\n",
    )
    .unwrap();
    expect(
        &dir,
        "check-assumptions-pass",
        &["check-assumptions", "--calc", s(&calc)],
        "check-assumptions",
        "pass",
    );
    let envelope = dir.join("envelope.md");
    fs::write(
        &envelope,
        "| Field | Value |\n|---|---|\n| Load | Mixed |\n",
    )
    .unwrap();
    expect(
        &dir,
        "check-service-envelope-pass",
        &["check-service-envelope", "--envelope", s(&envelope)],
        "check-service-envelope",
        "pass",
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn check_service_access_clear_path_passes_and_blocked_path_fails() {
    let dir = fixture_dir("service-access");
    // Tool x 0..1 with tip 0.75..1; target gear far away in y; rib at x 1.5..2.5 blocks the +x path.
    for (class, direction) in [("pass", "[-1, 0, 0]"), ("fail", "[1, 0, 0]")] {
        let root = dir.join(class);
        box_stl(&root.join("tool.stl"), [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        box_stl(&root.join("tip.stl"), [0.75, 0.0, 0.0], [1.0, 1.0, 1.0]);
        box_stl(
            &root.join("build/positioned/gear.stl"),
            [1.0, 4.0, 0.0],
            [2.0, 5.0, 1.0],
        );
        box_stl(
            &root.join("build/positioned/rib.stl"),
            [1.5, 0.0, 0.0],
            [2.5, 1.0, 1.0],
        );
        fs::write(
            root.join("maintenance.json"),
            format!(
                r#"{{"items":[{{"id":"gear-service","part":"gear","service_state":{{"removed_parts":[]}},"tool":{{"mesh":"tool.stl"}},"allowed_contact":{{"mesh":"tip.stl"}},"paths":[{{"id":"p","approach":{{"direction":{direction},"length_mm":1.0}},"withdrawal":{{"reverse_approach":false}}}}],"min_clearance_mm":0.1}}]}}"#
            ),
        )
        .unwrap();
        expect(
            &dir,
            &format!("check-service-access-{class}"),
            &["check-service-access", "--project-dir", s(&root)],
            "check-service-access",
            class,
        );
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn check_service_access_unresolved_path_exits_five_with_inconclusive_verdict() {
    let dir = fixture_dir("service-access-unresolved");
    let project = dir.join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("maintenance.json"),
        r#"{"items":[{"id":"gear-service","part":"gear","service_state":{"removed_parts":[]},"tool":{"mesh":"tool.stl"},"allowed_contact":{"mesh":"tip.stl"},"paths":[{"id":"p","approach":{"direction":[1,0,0],"length_mm":1.0},"withdrawal":{"reverse_approach":false}}],"min_clearance_mm":0.1}]}"#,
    )
    .unwrap();
    expect(
        &dir,
        "check-service-access-unresolved",
        &["check-service-access", "--project-dir", s(&project)],
        "check-service-access",
        "inconclusive",
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn check_metal_dfm_sheet_bend_radius_passes_at_minimum_and_fails_below() {
    let dir = fixture_dir("metal-dfm");
    for (class, radius) in [("pass", "2"), ("fail", "0.5")] {
        let project = dir.join(class);
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("dfm.json"),
            format!(
                r#"{{"parts":{{"s":{{"process":"sheet","material":"al","thickness_mm":1,"min_bend_radius_mm":1,"width_mm":50,"k_factor":0.4,"flats_mm":[20,20],"bends":[{{"radius_mm":{radius},"angle_deg":90}}]}}}}}}"#
            ),
        )
        .unwrap();
        expect(
            &dir,
            &format!("check-metal-dfm-{class}"),
            &["check-metal-dfm", "--project-dir", s(&project)],
            "check-metal-dfm",
            class,
        );
    }
    let _ = fs::remove_dir_all(dir);
}
