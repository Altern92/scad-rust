//! AC-R27.1 executed evidence, group A: each test runs the binary on a tiny fixture and checks the
//! exit code from `cli-surface.json` and the verdict in `--result-json`, so the Full CI exit log
//! (`SCAD_CHECK_EXIT_LOG`) records that command/verdict pair.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const SNAPSHOT: &str = include_str!("../../../../schema/cli-surface.json");
const TRIANGLE: &str = "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 3 0\nendloop\nendfacet\nendsolid t\n";

fn fixture_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../target/182a")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create fixture directory");
    dir
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

/// Runs `scad-check --result-json <dir>/result.json <args>` and checks exit code and verdict.
fn expect(command: &str, class: &str, dir: &Path, mut cmd: Command, args: &[&str]) {
    let snapshot: Value = serde_json::from_str(SNAPSHOT).unwrap();
    let expected =
        serde_json::from_value::<i32>(snapshot["commands"][command]["exit_map"][class].clone())
            .expect("exit map entry");
    let result = dir.join("result.json");
    let output = cmd
        .arg("--result-json")
        .arg(&result)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run scad-check");
    assert_eq!(
        output.status.code(),
        Some(expected),
        "{command}/{class}: stdout {} stderr {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let doc: Value = serde_json::from_slice(&fs::read(&result).expect("result JSON")).unwrap();
    assert_eq!(doc["command"], command);
    assert_eq!(
        doc["verdict"],
        class.to_ascii_uppercase(),
        "{command}/{class}"
    );
    assert_eq!(doc["exit_code"], expected);
    let _ = fs::remove_dir_all(dir);
}

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
}

/// A stand-in `openscad` that answers `--version`, so doctor/selftest see a working binary.
#[cfg(unix)]
fn stub_openscad(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let stub = dir.join("openscad");
    fs::write(&stub, "#!/bin/sh\necho 'OpenSCAD version 2021.01'\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    stub
}

#[test]
fn model_pass_imports_a_project() {
    let dir = fixture_dir("model-pass");
    fs::write(dir.join("plate.scad"), "cube(1);\n").unwrap();
    let project = dir.to_string_lossy().into_owned();
    expect(
        "model",
        "pass",
        &dir,
        bin(),
        &["model", "--project-dir", &project],
    );
}

#[test]
fn materials_pass_lists_the_shipped_database() {
    let dir = fixture_dir("materials-pass");
    let file = repo_root().join("scad-modeler/materials/materials.toml");
    let file = file.to_string_lossy().into_owned();
    expect(
        "materials",
        "pass",
        &dir,
        bin(),
        &["materials", "--file", &file],
    );
}

#[cfg(unix)]
#[test]
fn doctor_pass_with_openscad_and_calibration_measured_today() {
    let dir = fixture_dir("doctor-pass");
    let stub = stub_openscad(&dir);
    fs::write(
        dir.join("printer_profile.json"),
        r#"{"material":"PLA","measured":"2026-01-01","holes":[{"nominal":5,"measured":5.1}]}"#,
    )
    .unwrap();
    let mut cmd = bin();
    cmd.current_dir(&dir)
        .env("OPENSCAD", &stub)
        .env("HOME", &dir)
        .env("SCAD_CHECK_TODAY", "2026-01-01");
    expect("doctor", "pass", &dir, cmd, &["doctor", "--json"]);
}

#[test]
fn doctor_fail_without_openscad() {
    if [
        "/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD",
        "/Applications/OpenSCAD-nightly.app/Contents/MacOS/OpenSCAD",
    ]
    .iter()
    .any(|path| Path::new(path).exists())
    {
        eprintln!("SKIP: doctor always finds the installed OpenSCAD.app on this machine");
        return;
    }
    let dir = fixture_dir("doctor-fail");
    let mut cmd = bin();
    cmd.current_dir(&dir)
        .env("OPENSCAD", dir.join("missing-openscad"))
        .env("PATH", &dir)
        .env("HOME", &dir)
        .env("SCAD_CHECK_TODAY", "2026-01-01");
    expect("doctor", "fail", &dir, cmd, &["doctor", "--json"]);
}

#[test]
fn selftest_pass_with_real_openscad_and_patterns() {
    let openscad = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let output = Command::new(&openscad).arg("--version").output().ok();
    let available = output.is_some_and(|output| {
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .contains("OpenSCAD")
    });
    assert!(
        available || std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
    );
    if !available {
        eprintln!("SKIP: selftest PASS needs OpenSCAD");
        return;
    }
    let dir = fixture_dir("selftest-pass");
    let mut cmd = bin();
    // openscad-cad/references/patterns.scad is found relative to the repo root.
    cmd.current_dir(repo_root());
    expect("selftest", "pass", &dir, cmd, &["selftest"]);
}

#[cfg(unix)]
#[test]
fn selftest_fail_without_patterns_scad() {
    let dir = fixture_dir("selftest-fail");
    let stub = stub_openscad(&dir);
    let mut cmd = bin();
    cmd.current_dir(&dir)
        .env("OPENSCAD", &stub)
        .env("HOME", &dir);
    expect("selftest", "fail", &dir, cmd, &["selftest"]);
}

#[test]
fn mcp_pass_serves_until_stdin_closes() {
    let dir = fixture_dir("mcp-pass");
    let root = dir.to_string_lossy().into_owned();
    expect("mcp", "pass", &dir, bin(), &["mcp", "--root", &root]);
}

#[test]
fn view_pass_writes_the_viewer() {
    let dir = fixture_dir("view-pass");
    let records = dir.join("records.json");
    fs::write(
        &records,
        r#"{"records":[{"id":"r1","check":"collisions","verdict":"PASS"}]}"#,
    )
    .unwrap();
    let out = dir.join("view.html");
    let (records, out) = (
        records.to_string_lossy().into_owned(),
        out.to_string_lossy().into_owned(),
    );
    expect(
        "view",
        "pass",
        &dir,
        bin(),
        &["view", "--result", &records, "--out", &out],
    );
}

#[test]
fn audit_pass_on_a_positioned_mesh() {
    let dir = fixture_dir("audit-pass");
    fs::create_dir_all(dir.join("build/positioned")).unwrap();
    fs::write(dir.join("build/positioned/plate.stl"), TRIANGLE).unwrap();
    let project = dir.to_string_lossy().into_owned();
    expect("audit", "pass", &dir, bin(), &["audit", &project]);
}

#[test]
fn check_plan_pass_on_an_exempt_plan_with_a_confirmed_decision() {
    let dir = fixture_dir("check-plan-pass");
    let plan = dir.join("plan.md");
    fs::write(
        &plan,
        "<!-- PLAN_EXEMPT: flat spacer -->\n\n## Decision\n| ID | Type | Impact | Text | Status |\n|---|---|---|---|---|\n| 1 | Decision | Low | Keep the plate | Confirmed |\n",
    )
    .unwrap();
    let plan = plan.to_string_lossy().into_owned();
    expect(
        "check-plan",
        "pass",
        &dir,
        bin(),
        &["check-plan", "--plan", &plan],
    );
}
