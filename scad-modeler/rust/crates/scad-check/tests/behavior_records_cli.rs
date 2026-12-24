//! Behavior records are exercised through the checker CLI using positioned mesh inputs.

#![allow(clippy::panic, clippy::unwrap_used)]

use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Project(PathBuf);

impl Project {
    fn new(label: &str) -> Self {
        let path = env::temp_dir().join(format!(
            "scad-behavior-records-{label}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(path.join("parts")).unwrap();
        fs::create_dir_all(path.join("build/positioned")).unwrap();
        Self(path)
    }

    fn write_cube(&self, name: &str, offset_x: f32) -> PathBuf {
        fs::write(self.0.join(format!("parts/{name}.scad")), "cube(1);").unwrap();
        let path = self.0.join(format!("build/positioned/{name}.stl"));
        write_cube_stl(&path, offset_x);
        path
    }

    fn behavior(&self, text: &str) {
        fs::write(self.0.join("behavior.json"), text).unwrap();
    }

    /// Runs without `OPENSCAD`: the prebuilt meshes must be enough.
    fn run(&self) -> (Output, Value) {
        self.run_command(|command| command.env_remove("OPENSCAD"))
    }

    fn run_command(&self, set: impl Fn(&mut Command) -> &mut Command) -> (Output, Value) {
        let result_path = self.0.join("result.json");
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .args(["check-behavior", "--project-dir"])
            .arg(&self.0)
            .args(["--result-json"])
            .arg(&result_path);
        let output = set(&mut command).output().unwrap();
        let json = fs::read(&result_path)
            .map(|bytes| serde_json::from_slice(&bytes).unwrap())
            .unwrap_or_else(|_| Value::Null);
        (output, json)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_cube_stl(path: &Path, offset_x: f32) {
    let vertices = [
        [offset_x, 0.0, 0.0],
        [offset_x + 1.0, 0.0, 0.0],
        [offset_x + 1.0, 1.0, 0.0],
        [offset_x, 1.0, 0.0],
        [offset_x, 0.0, 1.0],
        [offset_x + 1.0, 0.0, 1.0],
        [offset_x + 1.0, 1.0, 1.0],
        [offset_x, 1.0, 1.0],
    ];
    let faces = [
        [0, 2, 1],
        [0, 3, 2], // bottom
        [4, 5, 6],
        [4, 6, 7], // top
        [0, 1, 5],
        [0, 5, 4], // front
        [1, 2, 6],
        [1, 6, 5], // right
        [2, 3, 7],
        [2, 7, 6], // back
        [3, 0, 4],
        [3, 4, 7], // left
    ];
    let mut bytes = vec![0_u8; 80];
    bytes.extend(u32::try_from(faces.len()).unwrap().to_le_bytes());
    for face in faces {
        bytes.extend([0_u8; 12]);
        for index in face {
            for coordinate in vertices[index] {
                bytes.extend(coordinate.to_le_bytes());
            }
        }
        bytes.extend([0_u8; 2]);
    }
    fs::write(path, bytes).unwrap();
}

fn record_for<'a>(result: &'a Value, gate: &str) -> &'a Value {
    result["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["id"] == format!("behavior {gate}"))
        .unwrap_or_else(|| panic!("missing behavior {gate} record: {result}"))
}

#[test]
fn passing_judged_behavior_gates_emit_sampled_records_with_mesh_hashes() {
    let project = Project::new("pass");
    project.write_cube("a", 0.0);
    project.behavior(r#"{"bodies":{"a":{"render":[{"PART":"a"}]}},"joints":[]}"#);

    let (output, result) = project.run();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    for gate in ["holds", "moves"] {
        let record = record_for(&result, gate);
        assert_eq!(record["verdict"], "PASS");
        assert_eq!(record["evidence_class"], "SAMPLED");
        assert_eq!(record["measured"]["value"], 0.0);
        assert!(
            record["derived_from"]["geometry"]
                .as_array()
                .unwrap()
                .iter()
                .any(|geometry| {
                    let Some(path) = geometry["path"].as_str() else {
                        return false;
                    };
                    let evidence = project.0.join(path);
                    path.starts_with("build/behavior/evidence/")
                        && evidence.is_file()
                        && geometry["sha256"]
                            .as_str()
                            .is_some_and(|hash| hash.len() == 64)
                })
        );
    }
    assert_eq!(result["records"].as_array().unwrap().len(), 2);
    assert!(
        result["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|record| { record["id"] != "behavior stands" })
    );
}

#[test]
fn overlapping_declared_clearance_pair_emits_fail_record_with_failure_count() {
    let project = Project::new("overlap");
    project.write_cube("a", 0.0);
    project.write_cube("b", 0.5);
    project.behavior(
        r#"{"bodies":{"a":{"render":[{"PART":"a"}]},"b":{"render":[{"PART":"b"}]}},"joints":[],"clearance":{"pairs":[{"a":"a","b":"b","min":0.1}]}}"#,
    );

    let (output, result) = project.run();
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let record = record_for(&result, "moves");
    assert_eq!(record["verdict"], "FAIL");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let fail_count = stdout
        .lines()
        .filter(|line| line.starts_with("FAIL moves:"))
        .count();
    assert!(fail_count > 0, "{stdout}");
    assert_eq!(record["measured"]["value"], fail_count as f64);
}

#[test]
fn missing_ground_declaration_does_not_emit_stands_record() {
    let project = Project::new("no-ground");
    project.write_cube("a", 0.0);
    project.behavior(r#"{"bodies":{"a":{"render":[{"PART":"a"}]}},"joints":[]}"#);

    let (output, result) = project.run();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        result["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|record| { record["id"] != "behavior stands" })
    );
    assert_eq!(result["records"].as_array().unwrap().len(), 2);
    record_for(&result, "holds");
    record_for(&result, "moves");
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

/// A 1 mm base cube on the ground and a motor cube beside it, 1 mm over the edge. 2.x took the motor for 1.0 g/cm3
/// and exited 0; a steel motor tips the assembly over.
#[test]
fn tip_over_that_depends_on_an_unknown_density_exits_five() {
    if !openscad_available("tip_over_that_depends_on_an_unknown_density_exits_five") {
        return;
    }
    let run = |label: &str, base: &str, motor: &str| {
        let project = Project::new(label);
        fs::write(
            project.0.join("assembly.scad"),
            "PART = \"\";\nif (PART == \"base\") cube(1);\nif (PART == \"motor\") translate([1, 0, 0]) cube(1);\n",
        )
        .unwrap();
        project.behavior(&format!(
            r#"{{"bodies":{{"base":{{"render":[{{"PART":"base"}}]{base}}},"motor":{{"render":[{{"PART":"motor"}}]{motor}}}}},
            "joints":[{{"a":"base","b":"motor","max_gap":0.1,"why":"glued"}}],"ground":{{"z":0,"bodies":["base"]}}}}"#
        ));
        // Rendered here, so the caller's `OPENSCAD` stays set: CI has no other OpenSCAD.
        let (output, json) = project.run_command(|command| command);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        (output.status.code(), text, json)
    };
    let (code, text, json) = run("tip-unknown", r#","density":2"#, "");
    assert_eq!(code, Some(5), "{text}");
    assert!(
        text.contains("INCONCLUSIVE: behavior: gate stands")
            && text.contains("for some densities")
            && text.contains("motor"),
        "{text}"
    );
    assert_eq!(record_for(&json, "stands")["verdict"], "INCONCLUSIVE");
    // Controls: a declared light motor stands, and a base too light for any motor FAILs.
    let (code, text, _) = run("tip-light", r#","density":2"#, r#","density":1"#);
    assert_eq!(code, Some(0), "{text}");
    let (code, text, json) = run("tip-always", r#","density":0.5"#, "");
    assert_eq!(code, Some(3), "{text}");
    assert_eq!(record_for(&json, "stands")["verdict"], "FAIL");
}
