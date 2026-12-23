//! F-10 (audit fable-04): `audit` passed a failure mode as covered when `covered_by` named any passing
//! check, for example `receipt`. The administrative checks `env`, `receipt`, `declarations` and `limits`
//! do not cover a failure mode: such an entry is reported as not covered.
//!
//! Project: a copy of examples/minimal_fit (AGENTS.md) with an fmea.json written before
//! `validate --all`, as in `f10.sh` (a new JSON file after the run would void the receipt).
//! `audit` exit map (schema/cli-surface.json): pass 0, fail 0, degraded 2, usage 4.
//! Needs OpenSCAD for the signed receipt; without it the test prints SKIP and returns, unless
//! SCAD_TEST_REQUIRE_TOOLS=1. Throwaway SCAD_RECEIPT_KEY and SCAD_MODELER_LOG_DIR per run.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const ADMINISTRATIVE: [&str; 4] = ["env", "receipt", "declarations", "limits"];

struct Fixture {
    root: PathBuf,
    project: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn openscad() -> Option<std::ffi::OsString> {
    let exe = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let banner = Command::new(&exe)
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
    if banner {
        return Some(exe);
    }
    assert_ne!(
        env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
        Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but the OpenSCAD version banner was not found"
    );
    eprintln!("SKIP: OpenSCAD version banner unavailable");
    None
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn text(output: &Output) -> String {
    format!(
        "exit={:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn command(fixture: &Fixture, openscad: &std::ffi::OsStr) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command
        .current_dir(&fixture.project)
        .env("OPENSCAD", openscad)
        .env(
            "SCAD_RECEIPT_KEY",
            fixture.root.join("throwaway-receipt.key"),
        )
        .env("SCAD_MODELER_LOG_DIR", fixture.root.join("log"))
        .env("SCAD_PYTHON", fixture.root.join("missing-python"))
        .env("SCAD_NO_CACHE", "1")
        .env_remove("BUILD_DIR")
        .env_remove("SCAD_GEOMETRY_STATS")
        .env_remove("BACKEND");
    command
}

/// Each administrative check alone is not cover (not covered, never PASS); the control entry
/// covered by `fits`, a geometry check that passes on minimal_fit, stays PASS and covered.
#[test]
fn audit_reports_a_failure_mode_covered_only_by_an_administrative_check_as_not_covered() {
    let Some(openscad) = openscad() else {
        return;
    };
    let root = env::temp_dir().join(format!(
        "scad-f10-audit-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    let fixture = Fixture {
        project: root.join("project"),
        root,
    };
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
    copy_tree(&example, &fixture.project);
    let mut entries = ADMINISTRATIVE
        .iter()
        .map(|name| {
            json!({"id": format!("FM-{name}"), "failure_mode": "shaft fracture", "part": "peg",
                   "effect": "peg snaps", "severity": 9, "covered_by": [name]})
        })
        .collect::<Vec<_>>();
    entries.push(
        json!({"id": "FM-control", "failure_mode": "other", "part": "peg",
        "effect": "peg does not fit", "severity": 5, "covered_by": ["fits"]}),
    );
    fs::write(
        fixture.project.join("fmea.json"),
        Value::Array(entries).to_string(),
    )
    .unwrap();

    let validate = command(&fixture, &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(validate.status.code(), Some(0), "{}", text(&validate));
    let receipt: Value = serde_json::from_slice(
        &fs::read(fixture.project.join("build/.validation_state.json")).unwrap(),
    )
    .unwrap();
    let passing = |name: &str| receipt["checks"][name]["status"] == "PASS";
    assert!(passing("fits"), "control precondition: {receipt:#}");
    // The finding is only exercised by administrative checks that the receipt records as PASS.
    assert!(
        ADMINISTRATIVE.iter().any(|name| passing(name)),
        "no administrative check is PASS in the receipt: {receipt:#}"
    );

    let result = fixture.root.join("audit.json");
    let audit = command(&fixture, &openscad)
        .arg("audit")
        .arg(&fixture.project)
        .arg("--result-json")
        .arg(&result)
        .output()
        .unwrap();
    assert_eq!(audit.status.code(), Some(0), "{}", text(&audit));
    let json: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
    let rows = json["data"]["fmea"]["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("no fmea entries: {json:#}\n{}", text(&audit)));
    let row = |id: &str| {
        rows.iter()
            .find(|row| row["id"] == id)
            .unwrap_or_else(|| panic!("no fmea row {id}: {json:#}"))
    };
    for name in ADMINISTRATIVE {
        let entry = row(&format!("FM-{name}"));
        assert_eq!(
            entry["covered"], false,
            "{name} must not cover a failure mode: {entry:#}"
        );
        assert_ne!(entry["verdict"], "PASS", "{name}: {entry:#}");
    }
    let control = row("FM-control");
    assert_eq!(control["verdict"], "PASS", "{control:#}");
    assert_eq!(control["covered"], true, "{control:#}");
    assert_eq!(control["check"], "fits", "{control:#}");
}
