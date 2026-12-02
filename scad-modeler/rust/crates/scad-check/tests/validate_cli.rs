use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let project =
            env::temp_dir().join(format!("scad-native-test-{}-{stamp}", std::process::id()));
        fs::create_dir_all(project.join("parts")).unwrap();
        Self(project)
    }

    fn binary(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .current_dir(&self.0)
            .env("SCAD_RECEIPT_KEY", self.0.join("receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.0.join("log"))
            .env("SCAD_PYTHON", self.0.join("missing-python"))
            .env_remove("BUILD_DIR")
            .env_remove("BACKEND");
        command
    }

    fn read_receipt(&self) -> Value {
        serde_json::from_slice(&fs::read(self.0.join("build/.validation_state.json")).unwrap())
            .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn verify_success(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout.into_owned()
}

#[test]
fn native_validation_renders_checks_and_preserves_a_signed_project_receipt() {
    let Some(openscad) = env::var_os("OPENSCAD") else {
        return;
    };
    let project = Project::new();
    let part = project.0.join("parts/test.part.scad");
    fs::write(&part, "// EXPECTED_BBOX: [10, 10, 10]\n// NO_THROUGH_HOLES_CHECK: solid block\n// NO_JOINT: independent coupon\n// NO_RETENTION: independent coupon\ncube(10);\n").unwrap();
    fs::write(project.0.join("fixture.json"), "{}").unwrap();
    let all = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = verify_success(&all);
    for line in [
        "CHECK_RESULT render=PASS",
        "CHECK_RESULT dimensions=PASS",
        "CHECK_RESULT connectivity=PASS",
        "COVERAGE:",
    ] {
        assert!(stdout.contains(line), "missing {line}: {stdout}");
    }
    assert!(project.0.join("build/test.part.stl").is_file());
    let original = project.read_receipt();
    assert_eq!(original["mode"], "--all");
    assert!(original["sources"]["parts/test.part.scad"].is_string());
    assert!(original["declarations"]["fixture.json"].is_string());

    let single = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "test.part"])
        .output()
        .unwrap();
    verify_success(&single);
    let receipt = project.read_receipt();
    assert_eq!(receipt["mode"], "--all");
    assert_eq!(receipt["last_single"]["mode"], "test.part");
    assert_eq!(receipt["declarations"], original["declarations"]);
    let verified = project
        .binary()
        .args(["receipt-sign", "verify"])
        .arg(Path::new("build/.validation_state.json"))
        .output()
        .unwrap();
    verify_success(&verified);

    fs::write(
        project.0.join("rules.yaml"),
        r#"rules:
  - id: NATIVE
    rule: Part dimensions pass
    applies: always
    kind: auto
    gate: scad-check validate --all
    success_pattern: CHECK_RESULT dimensions=PASS
"#,
    )
    .unwrap();
    let rules = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["check-rules", "--manifest", "rules.yaml"])
        .output()
        .unwrap();
    assert!(verify_success(&rules).contains("[PASS  ] NATIVE"));

    let unsigned = project
        .binary()
        .env("OPENSCAD", &openscad)
        .env("SCAD_RECEIPT_KEY", &project.0)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(unsigned.status.code(), Some(2));
    let stdout = String::from_utf8_lossy(&unsigned.stdout);
    assert!(
        stdout.contains("CHECK_RESULT receipt=INCONCLUSIVE") && stdout.contains("NOT VERIFIED:")
    );

    let wrong_dimensions = fs::read_to_string(&part)
        .unwrap()
        .replace("[10, 10, 10]", "[5, 10, 10]");
    fs::write(&part, wrong_dimensions).unwrap();
    let failed = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&failed.stdout);
    assert!(stdout.contains("CHECK_RESULT connectivity=PASS"));
    assert!(stdout.contains("CHECK_RESULT dimensions=FAIL"));
    assert_eq!(project.read_receipt()["verdict"], "FAIL");
}

#[test]
fn missing_openscad_exits_before_writing_a_receipt() {
    let project = Project::new();
    let output = project
        .binary()
        .env("OPENSCAD", project.0.join("nonexistent-openscad"))
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(5));
    assert!(String::from_utf8_lossy(&output.stdout).contains("CHECK_RESULT env=FAIL"));
    assert!(!project.0.join("build/.validation_state.json").exists());
}
