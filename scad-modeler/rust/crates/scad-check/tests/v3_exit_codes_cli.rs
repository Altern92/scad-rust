#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Acceptance tests for the 3.0 exit-code change (task 230):
//! 1. `check-fits` / `check-assembly-sequence`: `no-positioned` and `none` exit 2 (not checked), not 0;
//!    the messages, the verdict objects and `validate` stay the same.
//! 2. `conformance`: FAIL exits 3 (was 1), the uncertainty zone exits 5 (was 2); `--p-accept` / `--p-reject`
//!    of exactly 0.5 are usage errors (exit 4).
//! 3. `cli-surface.json` / `list --exit-map` carry the new conformance map; check-fits and
//!    check-assembly-sequence lines do not change.
//!
//! Every run gets its own throwaway SCAD_RECEIPT_KEY and SCAD_MODELER_LOG_DIR.

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const SNAPSHOT: &str = include_str!("../../../../schema/cli-surface.json");

struct Scratch(PathBuf);

impl Scratch {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "v3-exit-{prefix}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn binary(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .current_dir(&self.0)
            .env("SCAD_RECEIPT_KEY", self.0.join("receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.0.join("log"))
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_GEOMETRY_STATS")
            .env_remove("BACKEND");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.binary().args(args).output().expect("run scad-check")
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn box_mesh(min: [f64; 3], max: [f64; 3]) -> scad_mesh::Mesh {
    let v = [
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [max[0], max[1], max[2]],
        [min[0], max[1], max[2]],
    ];
    scad_mesh::Mesh {
        vertices: v.to_vec(),
        faces: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    }
}

/// `$fn`-polygon walls (z 0..10) around the Z axis, vertices on the circle as OpenSCAD places them:
/// one ring of radius `outer`, or a tube with an inner ring of radius `inner`.
fn tube(outer: f64, inner: Option<f64>, n: usize) -> scad_mesh::Mesh {
    let radii: Vec<f64> = inner.map_or_else(|| vec![outer], |r| vec![outer, r]);
    let rings = radii.len();
    let mut vertices = Vec::new();
    for z in [0.0, 10.0] {
        for radius in &radii {
            for i in 0..n {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                vertices.push([radius * a.cos(), radius * a.sin(), z]);
            }
        }
    }
    let mut faces = Vec::new();
    for ring in 0..rings {
        for i in 0..n {
            let j = (i + 1) % n;
            let idx = |level: usize, k: usize| {
                u32::try_from(level * rings * n + ring * n + k).unwrap_or(0)
            };
            faces.extend([
                [idx(0, i), idx(0, j), idx(1, j)],
                [idx(0, i), idx(1, j), idx(1, i)],
            ]);
        }
    }
    scad_mesh::Mesh { vertices, faces }
}

fn write_positioned(project: &Path, parts: &[(&str, scad_mesh::Mesh)]) {
    let positioned = project.join("build/positioned");
    fs::create_dir_all(&positioned).unwrap();
    for (name, mesh) in parts {
        scad_mesh::write_stl(
            &mut fs::File::create(positioned.join(format!("{name}.stl"))).unwrap(),
            mesh,
        )
        .unwrap();
    }
}

fn example_minimal_fit() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit")
}

// ---------------------------------------------------------------- 1. check-fits

#[test]
fn v3_check_fits_without_positioned_stls_exits_two_not_checked() {
    let project = Scratch::new("fits-no-positioned");
    let out_json = project.0.join("result.json");
    let output = project.run(&[
        "check-fits",
        "--project-dir",
        project.path(),
        "--result-json",
        out_json.to_str().unwrap(),
    ]);
    let all = text(&output);
    assert_eq!(output.status.code(), Some(2), "{all}");
    // Message and verdict object unchanged.
    assert!(
        all.contains("SKIP: fits, no positioned STLs in"),
        "message changed: {all}"
    );
    let doc: Value = serde_json::from_str(&fs::read_to_string(&out_json).unwrap()).unwrap();
    assert_eq!(doc["verdict"], "INCONCLUSIVE", "{doc}");
    assert_eq!(doc["exit_code"], 2, "{doc}");
}

#[test]
fn v3_check_fits_with_no_declared_fit_exits_two_not_checked() {
    let project = Scratch::new("fits-none");
    write_positioned(&project.0, &[("peg", box_mesh([0.0; 3], [1.0; 3]))]);
    let output = project.run(&["check-fits", "--project-dir", project.path()]);
    let all = text(&output);
    assert_eq!(output.status.code(), Some(2), "{all}");
    assert!(
        all.contains("SKIP: fits, no fit declared in joints.json"),
        "message changed: {all}"
    );
}

/// Control: a real, measured fit failure still exits 3 (FAIL), not 2.
#[test]
fn v3_check_fits_measured_fail_control_stays_three() {
    let project = Scratch::new("fits-fail-control");
    write_positioned(
        &project.0,
        &[
            ("hole", tube(20.0, Some(11.1), 96)),
            ("peg", tube(12.0, Some(11.0), 96)),
        ],
    );
    fs::write(
        project.0.join("joints.json"),
        r#"{"contacts":[{"pair":["peg","hole"],"fit":{"peg":"peg","hole":"hole","clearance_mm":0.2,"axis":[0,0,1],"at":[0,0,5]}}]}"#,
    )
    .unwrap();
    let output = project.run(&["check-fits", "--project-dir", project.path()]);
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
}

/// Control that stays PASS: the minimal_fit geometry (peg d=10, hole d=10+2*0.25, $fn=128), meshed in
/// the test as OpenSCAD meshes it, with the example's own joints.json, exits 0.
#[test]
fn v3_check_fits_declared_fit_pass_control_stays_zero() {
    let project = Scratch::new("fits-pass-control");
    for file in ["joints.json", "params.scad"] {
        fs::copy(example_minimal_fit().join(file), project.0.join(file)).unwrap();
    }
    write_positioned(
        &project.0,
        &[
            ("peg", tube(5.0, None, 128)),
            ("hole", tube(7.0, Some(5.25), 128)),
        ],
    );
    let output = project.run(&["check-fits", "--project-dir", project.path()]);
    let all = text(&output);
    assert_eq!(output.status.code(), Some(0), "{all}");
    assert!(all.contains("PASS: fits,"), "{all}");
}

// ---------------------------------------------------- 1. check-assembly-sequence

#[test]
fn v3_assembly_sequence_without_positioned_stls_exits_two_not_checked() {
    let project = Scratch::new("seq-no-positioned");
    let out_json = project.0.join("result.json");
    let output = project.run(&[
        "check-assembly-sequence",
        "--project-dir",
        project.path(),
        "--result-json",
        out_json.to_str().unwrap(),
    ]);
    let all = text(&output);
    assert_eq!(output.status.code(), Some(2), "{all}");
    assert!(
        all.contains("SKIP: assembly_sequence, no positioned STLs in"),
        "message changed: {all}"
    );
    let doc: Value = serde_json::from_str(&fs::read_to_string(&out_json).unwrap()).unwrap();
    assert_eq!(doc["verdict"], "INCONCLUSIVE", "{doc}");
    assert_eq!(doc["exit_code"], 2, "{doc}");
}

#[test]
fn v3_assembly_sequence_every_part_excepted_exits_two_not_checked() {
    let project = Scratch::new("seq-none");
    write_positioned(&project.0, &[("block", box_mesh([0.0; 3], [10.0; 3]))]);
    fs::write(
        project.0.join("assembly.json"),
        r#"{"inserted_before":[{"part":"block","reason":"moulded in before assembly"}]}"#,
    )
    .unwrap();
    let output = project.run(&["check-assembly-sequence", "--project-dir", project.path()]);
    let all = text(&output);
    assert_eq!(output.status.code(), Some(2), "{all}");
    assert!(
        all.contains("SKIP: assembly_sequence, every part is excepted in assembly.json"),
        "message changed: {all}"
    );
}

/// Control that stays PASS: the same free block without the exception is checked and exits 0.
#[test]
fn v3_assembly_sequence_free_part_pass_control_stays_zero() {
    let project = Scratch::new("seq-pass-control");
    write_positioned(&project.0, &[("block", box_mesh([0.0; 3], [10.0; 3]))]);
    let output = project.run(&["check-assembly-sequence", "--project-dir", project.path()]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}

// ---------------------------------------------------------- 1. validate control

#[cfg(unix)]
fn openscad_available() -> bool {
    let exe = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let banner = Command::new(exe)
        .arg("--version")
        .output()
        .is_ok_and(|output| text(&output).contains("OpenSCAD"));
    assert!(
        banner || std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
    );
    banner
}

/// `validate --all` on the pegs of minimal_fit placed by `assembly`, with an optional joints.json.
#[cfg(unix)]
fn validate_pegs(name: &str, assembly: &str, joints: Option<&str>) -> Option<Output> {
    if !openscad_available() {
        eprintln!("SKIP: OpenSCAD not found; validate control not run");
        return None;
    }
    let project = Scratch::new(name);
    fs::create_dir_all(project.0.join("parts")).unwrap();
    for file in ["params.scad", "parts/peg.scad"] {
        fs::copy(example_minimal_fit().join(file), project.0.join(file)).unwrap();
    }
    fs::write(project.0.join("assembly.scad"), assembly).unwrap();
    if let Some(joints) = joints {
        let peg = fs::read_to_string(project.0.join("parts/peg.scad")).unwrap();
        for part in ["peg", "post"] {
            fs::write(
                project.0.join(format!("parts/{part}.scad")),
                format!("// NO_JOINT: stands on its own\n{peg}"),
            )
            .unwrap();
        }
        let body =
            |part: &str| serde_json::json!({"render":[{"MODE":"part","PART":part}],"density":1.24});
        fs::write(
            project.0.join("behavior.json"),
            serde_json::json!({"scad":"assembly.scad",
                "bodies":{"peg":body("peg"),"post":body("post")},
                "joints":[{"a":"peg","b":"post","max_gap":0.6,"why":"two pegs side by side, 0.5 mm apart"}]})
            .to_string(),
        )
        .unwrap();
        fs::write(project.0.join("joints.json"), joints).unwrap();
    }
    Some(
        project
            .binary()
            .env("SCAD_NO_CACHE", "1")
            .args(["validate", "--all"])
            .output()
            .unwrap(),
    )
}

/// Control: a one-part project without joints.json (minimal_fit reduced to the peg) validates exactly as in
/// 2.x: exit 0 (validate's map). There is no pair of parts, so the fits check does not run at all.
#[cfg(unix)]
#[test]
fn v3_validate_one_part_project_without_joints_keeps_its_exit_code() {
    let Some(output) = validate_pegs(
        "validate-one-part",
        "use <parts/peg.scad>\n\
         MODE = is_undef(MODE) ? \"assembly\" : MODE;\n\
         PART = is_undef(PART) ? \"\" : PART;\n\
         if (MODE == \"part\") { if (PART == \"peg\") peg(); }\n\
         else { peg(); }\n",
        None,
    ) else {
        return;
    };
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert!(!text(&output).contains("CHECK_RESULT fits="));
}

/// Control: two parts 0.5 mm apart (past the 0.3 mm near-contact limit) with no declared fit. check-fits on
/// its own now exits 2 here; validate does not use that exit map and keeps reporting SKIP with exit 0.
#[cfg(unix)]
#[test]
fn v3_validate_two_parts_without_a_fit_still_skips_fits_with_exit_zero() {
    let Some(output) = validate_pegs(
        "validate-no-fit",
        "use <parts/peg.scad>\n\
         MODE = is_undef(MODE) ? \"assembly\" : MODE;\n\
         PART = is_undef(PART) ? \"\" : PART;\n\
         module post() translate([10.5, 0, 0]) peg();\n\
         if (MODE == \"part\") { if (PART == \"peg\") peg(); else if (PART == \"post\") post(); }\n\
         else { peg(); post(); }\n",
        Some(r#"{"contacts":[]}"#),
    ) else {
        return;
    };
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert!(
        text(&output).contains("CHECK_RESULT fits=SKIP"),
        "{}",
        text(&output)
    );
}

// ---------------------------------------------------------------- 2. conformance

fn conformance(extra: &[&str]) -> Output {
    let scratch = Scratch::new("conformance");
    let mut args = vec!["conformance"];
    args.extend_from_slice(extra);
    scratch.run(&args)
}

/// F-11: `--value 10.5 --lower 9.9 --upper 10.1 --u gauge=0.01` is FAIL; it exits 3, not 1.
#[test]
fn v3_conformance_fail_exits_three() {
    let output = conformance(&[
        "--value",
        "10.5",
        "--lower",
        "9.9",
        "--upper",
        "10.1",
        "--u",
        "gauge=0.01",
    ]);
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    let output = conformance(&[
        "--value",
        "0.15",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "--u",
        "scanner=0.02",
    ]);
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
}

/// F-11: `--value 10.09 --lower 9.9 --upper 10.1 --u gauge=0.01` is in the uncertainty zone; it exits 5, not 2.
#[test]
fn v3_conformance_uncertainty_zone_exits_five() {
    let output = conformance(&[
        "--value",
        "10.09",
        "--lower",
        "9.9",
        "--upper",
        "10.1",
        "--u",
        "gauge=0.01",
    ]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
}

/// Control that stays PASS: a value well inside the limits still exits 0.
#[test]
fn v3_conformance_pass_control_stays_zero() {
    let output = conformance(&[
        "--value",
        "0",
        "--lower",
        "-0.1",
        "--upper",
        "0.1",
        "--u",
        "scanner=0.02",
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["verdict"], "PASS");
}

/// F-11: a probability limit of exactly 0.5 is outside "(0.5, 1)" and is a usage error for both flags.
/// On 2.x `--p-accept 0.5` with a value on the limit was PASS (exit 0).
#[test]
fn v3_conformance_probability_limit_of_exactly_one_half_is_usage() {
    for flag in ["--p-accept", "--p-reject"] {
        let output = conformance(&[
            "--value",
            "10.1",
            "--lower",
            "9.9",
            "--upper",
            "10.1",
            "--u",
            "gauge=0.01",
            flag,
            "0.5",
        ]);
        assert_eq!(output.status.code(), Some(4), "{flag}: {}", text(&output));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("probability limits"),
            "{flag}: {}",
            text(&output)
        );
    }
}

/// Control: a limit just above 0.5 is still accepted and a conforming value stays PASS.
#[test]
fn v3_conformance_probability_limit_just_above_one_half_is_accepted() {
    for flag in ["--p-accept", "--p-reject"] {
        let output = conformance(&[
            "--value",
            "0",
            "--lower",
            "-0.1",
            "--upper",
            "0.1",
            "--u",
            "scanner=0.02",
            flag,
            "0.5000001",
        ]);
        assert_eq!(output.status.code(), Some(0), "{flag}: {}", text(&output));
    }
}

// ------------------------------------------------------- 3. cli-surface / list

fn snapshot_exit_map(command: &str) -> Value {
    let doc: Value = serde_json::from_str(SNAPSHOT).unwrap();
    doc["commands"][command]["exit_map"].clone()
}

#[test]
fn v3_cli_surface_snapshot_has_the_new_conformance_exit_map() {
    assert_eq!(
        snapshot_exit_map("conformance"),
        serde_json::json!({"pass":0,"fail":3,"degraded":null,"usage":4,"inconclusive":5})
    );
}

/// Control: the snapshot entries of check-fits and check-assembly-sequence do not change (extras that map to
/// 0 or 2 are not shown in the snapshot).
#[test]
fn v3_cli_surface_snapshot_keeps_fit_and_sequence_exit_maps() {
    assert_eq!(
        snapshot_exit_map("check-fits"),
        serde_json::json!({"pass":0,"fail":3,"degraded":null,"usage":4,"inconclusive":5})
    );
    assert_eq!(
        snapshot_exit_map("check-assembly-sequence"),
        serde_json::json!({"pass":0,"fail":3,"degraded":2,"usage":4,"inconclusive":5})
    );
}

#[test]
fn v3_list_exit_map_prints_the_new_conformance_map() {
    let scratch = Scratch::new("list");
    let output = scratch.run(&["list", "--exit-map"]);
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines.contains(&"conformance pass=0 fail=3 degraded=None usage=4 inconclusive=5"),
        "{stdout}"
    );
    // Controls: unchanged lines.
    assert!(
        lines.contains(&"check-fits pass=0 fail=3 degraded=None usage=4 inconclusive=5"),
        "{stdout}"
    );
    assert!(
        lines.contains(
            &"check-assembly-sequence pass=0 fail=3 degraded=Some(2) usage=4 inconclusive=5"
        ),
        "{stdout}"
    );
}
