#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Job 217 (audit 07 F-01, F-04, F-05, F-06): writes, locks and rule detectors stay inside the
//! project directory, and a project input that is not a regular file is a usage error, not a hang.
//! Symlinks and FIFOs are Unix-only.
#![cfg(unix)]

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs};

/// A scratch directory; the "outside" directory of every test is a sibling inside it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(prefix: &str) -> Self {
        // Not canonicalized: on macOS the temp dir sits below the /var symlink, and an ancestor of
        // the project being a symlink must not be refused.
        let dir = env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn dir(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
}

fn text(output: &Output) -> String {
    format!(
        "exit {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Every entry below `dir` (relative paths, sorted), without following symlinks.
fn entries(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            out.push(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            );
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                walk(root, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples")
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

/// Run `command` with a watchdog; a process still running at `limit` is killed (code None).
fn run_bounded(mut command: Command, limit: Duration) -> (Option<i32>, Duration, String) {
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
            return (status.code(), start.elapsed(), log);
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return (None, start.elapsed(), "killed by the test watchdog".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn mkfifo(path: &Path) {
    let status = Command::new("mkfifo").arg(path).status().unwrap();
    assert!(status.success(), "mkfifo {}", path.display());
}

// ---------------------------------------------------------------------------------------------
// F-01: emit-part refuses any symlink among its destinations, writes nothing, exit 4.
// ---------------------------------------------------------------------------------------------

const BOX_WITH_LID: &str = r#"{"version":1,"kind":"box_with_lid","params":{"w":80,"d":60,"h":30},"source":{"brief":"Portable enclosure","date":"2026-12-03"}}"#;
const PLATE: &str = r#"{"version":1,"kind":"plate","params":{"w":24,"d":16,"t":4},"source":{"brief":"Test plate","date":"2026-12-03"}}"#;

/// Requirements outside the project, project directory and outside directory as siblings.
fn emit_setup(scratch: &Scratch, doc: &str) -> (PathBuf, PathBuf, PathBuf) {
    let requirements = scratch.0.join("requirements.json");
    fs::write(&requirements, doc).unwrap();
    (requirements, scratch.dir("project"), scratch.dir("outside"))
}

fn emit(requirements: &Path, output: &Path) -> Output {
    binary()
        .arg("emit-part")
        .arg(requirements)
        .arg("--output")
        .arg(output)
        .output()
        .unwrap()
}

#[test]
fn emit_part_box_with_lid_refuses_a_symlinked_parts_directory_and_writes_nothing() {
    let scratch = Scratch::new("scad-217-emit-parts");
    let (requirements, project, outside) = emit_setup(&scratch, BOX_WITH_LID);
    let user_dir = outside.join("dir");
    fs::create_dir(&user_dir).unwrap();
    fs::write(user_dir.join("box.scad"), "ORIGINAL USER FILE\n").unwrap();
    symlink(&user_dir, project.join("parts")).unwrap();

    let output = emit(&requirements, &project.join("assembly.scad"));
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert_eq!(
        fs::read_to_string(user_dir.join("box.scad")).unwrap(),
        "ORIGINAL USER FILE\n"
    );
    assert_eq!(entries(&outside), ["dir", "dir/box.scad"]);
    assert_eq!(entries(&project), ["parts"], "nothing may be written");
}

#[test]
fn emit_part_box_with_lid_refuses_a_dangling_joints_json_symlink_and_writes_nothing() {
    let scratch = Scratch::new("scad-217-emit-joints");
    let (requirements, project, outside) = emit_setup(&scratch, BOX_WITH_LID);
    symlink(
        outside.join("new_file_any_name"),
        project.join("joints.json"),
    )
    .unwrap();

    let output = emit(&requirements, &project.join("assembly.scad"));
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert!(entries(&outside).is_empty(), "{:?}", entries(&outside));
    assert_eq!(entries(&project), ["joints.json"], "nothing may be written");
}

#[test]
fn emit_part_box_with_lid_refuses_a_symlinked_genkit_directory_and_writes_nothing() {
    let scratch = Scratch::new("scad-217-emit-genkit");
    let (requirements, project, outside) = emit_setup(&scratch, BOX_WITH_LID);
    let genkit = outside.join("genkit");
    fs::create_dir(&genkit).unwrap();
    symlink(&genkit, project.join("_genkit")).unwrap();

    let output = emit(&requirements, &project.join("assembly.scad"));
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert_eq!(
        entries(&outside),
        ["genkit"],
        "the kit must not be copied out"
    );
    assert_eq!(entries(&project), ["_genkit"], "nothing may be written");
}

#[test]
fn emit_part_box_with_lid_refuses_a_dangling_output_symlink() {
    let scratch = Scratch::new("scad-217-emit-output");
    let (requirements, project, outside) = emit_setup(&scratch, BOX_WITH_LID);
    symlink(outside.join("any_new_name"), project.join("assembly.scad")).unwrap();

    let output = emit(&requirements, &project.join("assembly.scad"));
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert!(entries(&outside).is_empty(), "{:?}", entries(&outside));
    assert_eq!(
        entries(&project),
        ["assembly.scad"],
        "nothing may be written"
    );
}

#[test]
fn emit_part_box_with_lid_refuses_a_parts_symlink_that_stays_inside_the_project() {
    // "any symlink, dangling or not, is refused": also one whose target is inside the project.
    let scratch = Scratch::new("scad-217-emit-inside-link");
    let (requirements, project, outside) = emit_setup(&scratch, BOX_WITH_LID);
    fs::create_dir(project.join("real_parts")).unwrap();
    symlink(project.join("real_parts"), project.join("parts")).unwrap();

    let output = emit(&requirements, &project.join("assembly.scad"));
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert!(entries(&outside).is_empty());
    assert_eq!(entries(&project), ["parts", "real_parts"]);
}

#[test]
fn emit_part_plate_refuses_a_dangling_output_symlink() {
    let scratch = Scratch::new("scad-217-emit-plate-output");
    let (requirements, project, outside) = emit_setup(&scratch, PLATE);
    symlink(
        outside.join("plate_target.scad"),
        project.join("plate.scad"),
    )
    .unwrap();

    let output = emit(&requirements, &project.join("plate.scad"));
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert!(entries(&outside).is_empty(), "{:?}", entries(&outside));
    assert_eq!(entries(&project), ["plate.scad"], "nothing may be written");
}

#[test]
fn emit_part_plate_refuses_a_symlinked_genkit_directory() {
    let scratch = Scratch::new("scad-217-emit-plate-genkit");
    let (requirements, project, outside) = emit_setup(&scratch, PLATE);
    let genkit = outside.join("genkit");
    fs::create_dir(&genkit).unwrap();
    symlink(&genkit, project.join("_genkit")).unwrap();

    let output = emit(&requirements, &project.join("plate.scad"));
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    assert_eq!(entries(&outside), ["genkit"]);
    assert_eq!(entries(&project), ["_genkit"], "nothing may be written");
}

// Negative control: without symlinks every file lands inside the project, below the /var symlink
// on macOS.
#[test]
fn emit_part_without_symlinks_still_writes_every_file_inside_the_project() {
    let scratch = Scratch::new("scad-217-emit-control");
    let (requirements, project, outside) = emit_setup(&scratch, BOX_WITH_LID);
    let output = emit(&requirements, &project.join("assembly.scad"));
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    for file in [
        "parts/box.scad",
        "parts/lid.scad",
        "assembly.scad",
        "joints.json",
        "behavior.json",
    ] {
        assert!(project.join(file).is_file(), "{file} missing");
    }
    assert!(project.join("_genkit").is_dir());
    assert!(entries(&outside).is_empty());

    let plate_requirements = scratch.0.join("plate.json");
    fs::write(&plate_requirements, PLATE).unwrap();
    let plate_project = scratch.dir("plate-project");
    let plate = emit(&plate_requirements, &plate_project.join("plate.scad"));
    assert_eq!(plate.status.code(), Some(0), "{}", text(&plate));
    assert!(plate_project.join("plate.scad").is_file());
    assert!(entries(&outside).is_empty());
}

const INJECTED: &str = "echo INJECTED_LINE_FROM_FILE_NAME #";

fn assert_no_injected_line(dir: &Path) {
    let mut scanned = 0;
    for relative in entries(dir) {
        let path = dir.join(&relative);
        if !fs::symlink_metadata(&path).unwrap().is_file() {
            continue;
        }
        let Ok(body) = fs::read_to_string(&path) else {
            continue;
        };
        scanned += 1;
        assert!(
            !body.lines().any(|line| line.starts_with("echo INJECTED")),
            "{relative} carries a line chosen by the requirements file name:\n{body}"
        );
    }
    assert!(scanned > 0, "no generated file in {}", dir.display());
}

#[test]
fn emit_part_replaces_control_characters_of_the_label_in_box_with_lid_files() {
    let scratch = Scratch::new("scad-217-emit-label-box");
    let requirements = scratch.0.join(format!("a\n{INJECTED}.json"));
    fs::write(&requirements, BOX_WITH_LID).unwrap();
    let project = scratch.dir("project");
    let output = emit(&requirements, &project.join("assembly.scad"));
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    for file in ["assembly.scad", "parts/box.scad", "parts/lid.scad"] {
        let body = fs::read_to_string(project.join(file)).unwrap();
        let first = body.lines().next().unwrap();
        assert!(first.starts_with("// GENERATED:"), "{file}: {first}");
        // The label is kept, with the newline replaced, on the comment line.
        assert!(
            first.contains("INJECTED_LINE_FROM_FILE_NAME"),
            "{file}: {first}"
        );
        assert!(!first.chars().any(char::is_control), "{file}: {first:?}");
    }
    assert_no_injected_line(&project);
}

#[test]
fn emit_part_replaces_control_characters_of_the_label_in_a_plate() {
    let scratch = Scratch::new("scad-217-emit-label-plate");
    let requirements = scratch.0.join(format!("a\r\n\t{INJECTED}.json"));
    fs::write(&requirements, PLATE).unwrap();
    let project = scratch.dir("project");
    let output = emit(&requirements, &project.join("plate.scad"));
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let body = fs::read_to_string(project.join("plate.scad")).unwrap();
    let first = body.lines().next().unwrap();
    assert!(first.starts_with("// GENERATED:"), "{first}");
    assert!(first.contains("INJECTED_LINE_FROM_FILE_NAME"), "{first}");
    assert!(!first.chars().any(char::is_control), "{first:?}");
    assert_no_injected_line(&project);
}

// ---------------------------------------------------------------------------------------------
// F-04: a symlinked .scad-check.lock is refused with a usage exit; the link target is not touched.
// ---------------------------------------------------------------------------------------------

fn minimal_fit(scratch: &Scratch) -> PathBuf {
    let project = scratch.0.join("project");
    copy_dir(&examples().join("minimal_fit"), &project);
    project
}

fn validate(project: &Path, scratch: &Scratch) -> Command {
    let mut command = binary();
    command
        .current_dir(project)
        .env("SCAD_RECEIPT_KEY", scratch.0.join("receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", scratch.0.join("log"))
        .env("SCAD_PYTHON", scratch.0.join("missing-python"))
        .env("SCAD_NO_CACHE", "1")
        .env_remove("BUILD_DIR")
        .env_remove("SCAD_GEOMETRY_STATS")
        .env_remove("BACKEND")
        .args(["validate", "--all"]);
    command
}

/// Validate with the stub OpenSCAD: without a usage refusal the run gets past the environment
/// gate (exit 5 when OpenSCAD is missing), so a usage exit here comes from the check under test.
fn validate_with_stub(project: &Path, scratch: &Scratch) -> Output {
    let (fake, mesh) = stub_openscad(scratch);
    validate(project, scratch)
        .env("OPENSCAD", &fake)
        .env("FAKE_MESH", &mesh)
        .output()
        .unwrap()
}

/// The task allows "exit 4 or validate's own usage code" (5 in validate's exit map).
fn is_usage(code: Option<i32>) -> bool {
    matches!(code, Some(4 | 5))
}

#[test]
fn validate_refuses_a_dangling_lock_symlink_and_creates_nothing_outside() {
    let scratch = Scratch::new("scad-217-lock-dangling");
    let project = minimal_fit(&scratch);
    let outside = scratch.dir("outside");
    let target = outside.join("created_by_lock_symlink");
    symlink(&target, project.join(".scad-check.lock")).unwrap();

    let output = validate_with_stub(&project, &scratch);
    assert!(
        !target.exists(),
        "the lock link created {}",
        target.display()
    );
    assert!(entries(&outside).is_empty(), "{:?}", entries(&outside));
    assert!(is_usage(output.status.code()), "{}", text(&output));
}

#[test]
fn validate_refuses_a_lock_symlink_to_an_existing_file() {
    let scratch = Scratch::new("scad-217-lock-existing");
    let project = minimal_fit(&scratch);
    let outside = scratch.dir("outside");
    let target = outside.join("other_project.lock");
    fs::write(&target, "kept\n").unwrap();
    symlink(&target, project.join(".scad-check.lock")).unwrap();

    let output = validate_with_stub(&project, &scratch);
    assert!(is_usage(output.status.code()), "{}", text(&output));
    assert_eq!(fs::read_to_string(&target).unwrap(), "kept\n");
}

fn openscad_available() -> bool {
    let exe = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let banner = Command::new(exe).arg("--version").output().is_ok_and(|o| {
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
        .contains("OpenSCAD")
    });
    assert!(
        banner || env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
    );
    banner
}

// Negative control: a regular lock file left by an earlier run does not stop validation.
#[test]
fn validate_with_a_regular_lock_file_still_passes() {
    if !openscad_available() {
        eprintln!("SKIP: OpenSCAD not available");
        return;
    }
    let scratch = Scratch::new("scad-217-lock-regular");
    let project = minimal_fit(&scratch);
    fs::write(project.join(".scad-check.lock"), "").unwrap();
    let output = validate(&project, &scratch).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}

// ---------------------------------------------------------------------------------------------
// F-05: check_rules detector paths that are absolute or contain a `..` part are usage errors.
// ---------------------------------------------------------------------------------------------

/// A project with one manual rule whose detector is `applies`; returns the check-rules output.
fn check_rules_with(applies: &str) -> (Output, Scratch) {
    let scratch = Scratch::new("scad-217-rules");
    let project = scratch.dir("project");
    let outside = scratch.dir("outside");
    fs::write(outside.join("secret.json"), r#"{"flag": true}"#).unwrap();
    fs::write(outside.join("other.json"), "{}").unwrap();
    fs::create_dir_all(project.join("parts")).unwrap();
    fs::write(project.join("parts/peg.scad"), "cube(1);\n").unwrap();
    fs::write(project.join("inside.txt"), "x\n").unwrap();
    fs::write(project.join("notes..txt"), "x\n").unwrap();
    fs::write(project.join("flags.json"), r#"{"flag": true}"#).unwrap();
    let applies = applies.replace("{outside}", &outside.to_string_lossy());
    let manifest = project.join("rules.yaml");
    fs::write(
        &manifest,
        format!(
            "rules:\n  - id: R-1\n    rule: reviewed by hand\n    applies: \"{applies}\"\n    kind: manual\n"
        ),
    )
    .unwrap();
    let output = binary()
        .current_dir(&project)
        .arg("check-rules")
        .arg("--project-dir")
        .arg(&project)
        .arg("--manifest")
        .arg(&manifest)
        .output()
        .unwrap();
    (output, scratch)
}

#[test]
fn check_rules_refuses_absolute_detector_paths_with_usage_exit_4() {
    for applies in [
        "file_exists:{outside}/secret.json",
        "file_exists:{outside}/missing.json",
        "glob_min:1:{outside}/*.json",
        "glob_exists:{outside}/*.json",
        "json_true:{outside}/secret.json#flag",
        "file_exists:inside.txt,{outside}/secret.json",
    ] {
        let (output, _scratch) = check_rules_with(applies);
        assert_eq!(
            output.status.code(),
            Some(4),
            "{applies}: {}",
            text(&output)
        );
    }
}

#[test]
fn check_rules_refuses_detector_paths_with_a_dot_dot_part_with_usage_exit_4() {
    for applies in [
        "file_exists:../outside/secret.json",
        "file_exists:../outside/missing.json",
        "file_exists:parts/../../outside/secret.json",
        "file_exists:parts/../inside.txt",
        "glob_min:1:../outside/*.json",
        "glob_exists:parts/*.scad,../outside/*.json",
        "json_true:../outside/secret.json#flag",
        "json_true:../outside/missing.json#flag",
    ] {
        let (output, _scratch) = check_rules_with(applies);
        assert_eq!(
            output.status.code(),
            Some(4),
            "{applies}: {}",
            text(&output)
        );
    }
}

// Negative control: detectors that stay inside the project (a `..` inside a file name is not a
// `..` part) keep working: the manual rule applies and check-rules passes.
#[test]
fn check_rules_detectors_inside_the_project_still_pass() {
    for applies in [
        "file_exists:inside.txt",
        "file_exists:notes..txt",
        "glob_min:1:parts/*.scad",
        "glob_exists:parts/*.scad,assembly.scad",
        "json_true:flags.json#flag",
    ] {
        let (output, _scratch) = check_rules_with(applies);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{applies}: {}",
            text(&output)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.contains("MANUAL") && line.contains("R-1")),
            "{applies}: the detector must still apply: {}",
            text(&output)
        );
    }
}

// ---------------------------------------------------------------------------------------------
// F-06: a project input that is not a regular file is a usage error, not a hang.
// ---------------------------------------------------------------------------------------------

const CUBE_STL: &str = "solid c\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 1 1 1\nendloop\nendfacet\nendsolid c\n";

#[test]
fn stl_extent_on_a_fifo_is_usage_exit_4_without_hanging() {
    let scratch = Scratch::new("scad-217-fifo-stl");
    let fifo = scratch.0.join("x.stl");
    mkfifo(&fifo);
    let mut command = binary();
    command.current_dir(&scratch.0).arg("stl-extent").arg(&fifo);
    let (code, elapsed, log) = run_bounded(command, Duration::from_secs(5));
    assert_eq!(code, Some(4), "after {elapsed:?}: {log}");
}

// Negative controls: a regular STL, and /dev/stdin redirected from a regular file, still measure.
#[test]
fn stl_extent_still_reads_a_regular_file_and_stdin_redirected_from_a_file() {
    let scratch = Scratch::new("scad-217-stl-control");
    let stl = scratch.0.join("cube.stl");
    fs::write(&stl, CUBE_STL).unwrap();
    let direct = binary().arg("stl-extent").arg(&stl).output().unwrap();
    assert_eq!(direct.status.code(), Some(0), "{}", text(&direct));
    assert!(
        String::from_utf8_lossy(&direct.stdout).contains("1.000000 1.000000 1.000000"),
        "{}",
        text(&direct)
    );
    let piped = binary()
        .arg("stl-extent")
        .arg("/dev/stdin")
        .stdin(fs::File::open(&stl).unwrap())
        .output()
        .unwrap();
    assert_eq!(piped.status.code(), Some(0), "{}", text(&piped));
    assert!(
        String::from_utf8_lossy(&piped.stdout).contains("1.000000 1.000000 1.000000"),
        "{}",
        text(&piped)
    );
}

fn write_exec(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

/// A stub OpenSCAD that copies a cube STL to every `-o` target, so validation does not stop at
/// the environment gate and reaches every declaration read.
fn stub_openscad(scratch: &Scratch) -> (PathBuf, PathBuf) {
    let mesh = scratch.0.join("stub-mesh.stl");
    fs::write(&mesh, CUBE_STL).unwrap();
    let fake = scratch.0.join("openscad-stub");
    write_exec(
        &fake,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version 217-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncp \"$FAKE_MESH\" \"$out\"\n",
    );
    (fake, mesh)
}

fn validate_with_fifo(declaration: &str) {
    let scratch = Scratch::new("scad-217-fifo-validate");
    let project = minimal_fit(&scratch);
    fs::remove_file(project.join(declaration)).unwrap();
    mkfifo(&project.join(declaration));
    let (fake, mesh) = stub_openscad(&scratch);
    let mut command = validate(&project, &scratch);
    command.env("OPENSCAD", &fake).env("FAKE_MESH", &mesh);
    let (code, elapsed, log) = run_bounded(command, Duration::from_secs(8));
    assert!(
        is_usage(code),
        "{declaration} as a FIFO: exit {code:?} after {elapsed:?}: {log}"
    );
}

#[test]
fn validate_with_a_fifo_joints_json_is_a_usage_error_without_hanging() {
    validate_with_fifo("joints.json");
}

#[test]
fn validate_with_a_fifo_behavior_json_is_a_usage_error_without_hanging() {
    validate_with_fifo("behavior.json");
}
