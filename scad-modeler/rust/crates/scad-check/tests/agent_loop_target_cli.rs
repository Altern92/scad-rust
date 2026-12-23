#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Job 217 (audit 07 F-02): `examples/agent-loop/agent-loop.sh` refuses a target that is absolute,
//! has a `..` part, is a symlink, does not end in `.scad` or resolves outside the project copy, and
//! a task directory that contains symlinks: exit 4, nothing written outside. The script runs under
//! /bin/sh with a local stub model (no network); it needs jq and skips without it.
#![cfg(unix)]

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

/// Scratch directory, not canonicalized: on macOS it sits below the /var symlink, which the
/// script's resolution of the project copy must tolerate.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!(
            "scad-217-agent-loop-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        for sub in ["tmp", "out", "outside", "bin"] {
            fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Self(dir)
    }

    fn outside(&self) -> PathBuf {
        self.0.join("outside")
    }

    fn task(&self) -> PathBuf {
        self.0.join("task")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn example_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/agent-loop")
}

fn jq_available() -> bool {
    Command::new("jq")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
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

/// A copy of the shipped task `pin_d6_l10` plus a stub model that answers one fenced block.
fn setup() -> Option<Scratch> {
    if !jq_available() {
        eprintln!("SKIP: jq missing (agent-loop.sh requires it)");
        return None;
    }
    let scratch = Scratch::new();
    copy_dir(&example_dir().join("tasks/pin_d6_l10"), &scratch.task());
    let stub = scratch.0.join("bin/stub.sh");
    fs::write(
        &stub,
        "#!/bin/sh\ncat >/dev/null\nprintf '%s' '{\"usage\":{\"total_tokens\":0},\"choices\":[{\"message\":{\"content\":\"```openscad\\n// content chosen by the model reply\\necho(\\\"marker written by the model\\\");\\n```\\n\"}}]}'\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    }
    Some(scratch)
}

fn set_target(scratch: &Scratch, target: &str) {
    fs::write(
        scratch.task().join("agent-loop.json"),
        serde_json::json!({ "target": target }).to_string(),
    )
    .unwrap();
}

fn run(scratch: &Scratch) -> Output {
    Command::new("/bin/sh")
        .arg(example_dir().join("agent-loop.sh"))
        .arg(scratch.task())
        .current_dir(&scratch.0)
        .env("TMPDIR", scratch.0.join("tmp"))
        .env("AGENT_LOOP_MAX_ROUNDS", "1")
        .env("AGENT_LOOP_MAX_REQUESTS", "1")
        .env("AGENT_LOOP_OUT_DIR", scratch.0.join("out"))
        .env("LLM_CMD", scratch.0.join("bin/stub.sh"))
        .env_remove("LLM_API_KEY")
        .env_remove("LLM_BASE_URL")
        .env_remove("LLM_MODEL")
        .env("SCAD_CHECK_BIN", env!("CARGO_BIN_EXE_scad-check"))
        // Renders are not needed: the refusals come before any check, and the control only needs
        // the loop to reach a verdict.
        .env("OPENSCAD", scratch.0.join("no-openscad"))
        .env("SCAD_NO_CACHE", "1")
        .env("SCAD_RECEIPT_KEY", scratch.0.join("receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", scratch.0.join("log"))
        .env("SCAD_PYTHON", scratch.0.join("missing-python"))
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "exit {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Exit 4, nothing outside the project copy: `outside/` and the script's TMPDIR stay empty
/// (the project copy itself is removed by the script's trap).
fn assert_refused(scratch: &Scratch, output: &Output) {
    assert_eq!(output.status.code(), Some(4), "{}", text(output));
    assert!(
        names(&scratch.outside()).is_empty(),
        "{:?}",
        names(&scratch.outside())
    );
    assert!(
        names(&scratch.0.join("tmp")).is_empty(),
        "{:?}",
        names(&scratch.0.join("tmp"))
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("final verdict: PASS"),
        "{}",
        text(output)
    );
}

#[test]
fn agent_loop_refuses_a_target_with_a_dot_dot_part_leaving_the_project() {
    let Some(scratch) = setup() else { return };
    set_target(&scratch, "../../ESCAPED_by_target.txt");
    let output = run(&scratch);
    assert!(!scratch.0.join("tmp/ESCAPED_by_target.txt").exists());
    assert_refused(&scratch, &output);
}

#[test]
fn agent_loop_refuses_a_target_with_a_dot_dot_part_that_stays_inside() {
    let Some(scratch) = setup() else { return };
    set_target(&scratch, "parts/../parts/peg.scad");
    let output = run(&scratch);
    assert_refused(&scratch, &output);
}

#[test]
fn agent_loop_refuses_an_absolute_target() {
    let Some(scratch) = setup() else { return };
    let absolute = scratch.outside().join("absolute.scad");
    set_target(&scratch, &absolute.to_string_lossy());
    let output = run(&scratch);
    assert!(!absolute.exists());
    assert_refused(&scratch, &output);
}

#[test]
fn agent_loop_refuses_a_target_that_does_not_end_in_scad() {
    let Some(scratch) = setup() else { return };
    set_target(&scratch, "parts/peg.txt");
    let output = run(&scratch);
    assert_refused(&scratch, &output);
}

#[test]
fn agent_loop_refuses_a_target_that_is_a_symlink() {
    let Some(scratch) = setup() else { return };
    let escaped = scratch.outside().join("ESCAPED_by_symlink.scad");
    symlink(&escaped, scratch.task().join("zz_link.scad")).unwrap();
    set_target(&scratch, "zz_link.scad");
    let output = run(&scratch);
    assert!(!escaped.exists());
    assert_refused(&scratch, &output);
}

#[test]
fn agent_loop_refuses_a_target_below_a_symlinked_directory() {
    let Some(scratch) = setup() else { return };
    let dir = scratch.outside().join("dir");
    fs::create_dir(&dir).unwrap();
    symlink(&dir, scratch.task().join("linked")).unwrap();
    set_target(&scratch, "linked/peg.scad");
    let output = run(&scratch);
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert!(names(&dir).is_empty(), "{:?}", names(&dir));
    assert!(names(&scratch.0.join("tmp")).is_empty());
}

#[test]
fn agent_loop_refuses_a_task_directory_that_contains_a_symlink() {
    let Some(scratch) = setup() else { return };
    // The shipped target, but the task carries an unrelated symlink.
    let secret = scratch.outside().join("secret.txt");
    fs::write(&secret, "outside\n").unwrap();
    symlink(&secret, scratch.task().join("notes.md")).unwrap();
    let output = run(&scratch);
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert_eq!(fs::read_to_string(&secret).unwrap(), "outside\n");
    assert!(names(&scratch.0.join("tmp")).is_empty());
}

// Negative control: the shipped target still runs with the stub model to a verdict (here not PASS,
// the reply has no peg and no OpenSCAD is used), not to a usage refusal, also below /var on macOS.
#[test]
fn agent_loop_shipped_target_still_runs_with_the_stub_model() {
    let Some(scratch) = setup() else { return };
    let output = run(&scratch);
    assert_ne!(output.status.code(), Some(4), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("final verdict:"),
        "{}",
        text(&output)
    );
    assert!(
        scratch.0.join("out/task/run.json").is_file(),
        "{}",
        text(&output)
    );
    assert!(names(&scratch.outside()).is_empty());
}
