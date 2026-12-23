#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Job 217 (audit 07 F-06), review follow-up: a FIFO `loads.json` or `dfm.json` makes
//! `validate --all` a usage error instead of a hang. Unix-only.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!(
            "scad-217-fifo-extra-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let dest = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &dest);
        } else {
            fs::copy(&path, &dest).unwrap();
        }
    }
}

fn run_bounded(mut command: Command, limit: Duration) -> (Option<i32>, String) {
    let start = Instant::now();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let output = child.wait_with_output().unwrap();
            let log = format!(
                "stdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return (status.code(), log);
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return (None, "killed by the test watchdog".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

const CUBE_STL: &str = "solid c\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 1 1 1\nendloop\nendfacet\nendsolid c\n";

/// Validate a copy of `minimal_fit` where `declaration` (absent from the example) is a FIFO, or,
/// as the negative control, stays absent.
fn validate(declaration: &str, with_fifo: bool) -> (Option<i32>, String) {
    let scratch = Scratch::new();
    let project = scratch.0.join("project");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit"),
        &project,
    );
    if with_fifo {
        let made = Command::new("mkfifo")
            .arg(project.join(declaration))
            .status()
            .unwrap();
        assert!(made.success());
    }
    let mesh = scratch.0.join("stub-mesh.stl");
    fs::write(&mesh, CUBE_STL).unwrap();
    let stub = scratch.0.join("openscad-stub");
    fs::write(
        &stub,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version 217-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncp \"$FAKE_MESH\" \"$out\"\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command
        .current_dir(&project)
        .env("SCAD_RECEIPT_KEY", scratch.0.join("receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", scratch.0.join("log"))
        .env("SCAD_PYTHON", scratch.0.join("missing-python"))
        .env("SCAD_NO_CACHE", "1")
        .env_remove("BUILD_DIR")
        .env_remove("SCAD_GEOMETRY_STATS")
        .env_remove("BACKEND")
        .env("OPENSCAD", &stub)
        .env("FAKE_MESH", &mesh)
        .args(["validate", "--all"]);
    // A FIFO must be refused at once; the control may take a full run, so it gets more time.
    run_bounded(
        command,
        Duration::from_secs(if with_fifo { 8 } else { 170 }),
    )
}

fn is_usage(code: Option<i32>) -> bool {
    matches!(code, Some(4 | 5))
}

#[test]
fn validate_with_a_fifo_loads_json_is_a_usage_error_without_hanging() {
    let (code, log) = validate("loads.json", true);
    assert!(is_usage(code), "exit {code:?}: {log}");
}

#[test]
fn validate_with_a_fifo_dfm_json_is_a_usage_error_without_hanging() {
    let (code, log) = validate("dfm.json", true);
    assert!(is_usage(code), "exit {code:?}: {log}");
}

#[test]
fn validate_without_loads_or_dfm_json_is_not_a_usage_error() {
    let (code, log) = validate("loads.json", false);
    assert!(code.is_some(), "the control run did not finish: {log}");
    assert!(!is_usage(code), "exit {code:?}: {log}");
}
