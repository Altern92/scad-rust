//! F-11 (audit fable-04), three smaller points:
//! 1. `model_hash` (cmd/variants.rs) used `DirEntry::file_type`, so a symlinked file or directory inside
//!    the project was left out of the hash. It must follow symlinks inside the project, without looping
//!    and without leaving the project.
//! 2. The variant approval manifest searched libraries only under OPENSCADPATH; validate.rs also
//!    searches the user library folder (`~/.local/share/OpenSCAD/libraries` on Linux,
//!    `~/Documents/OpenSCAD/libraries` on macOS).
//! 3. The receipt's `coverage.passed` was taken before `receipt=PASS` was announced, one lower than the
//!    COVERAGE line on stdout.
//!
//! Projects start from examples/minimal_fit (AGENTS.md) or from the one-part cube project of
//! variants_cli.rs. Every run sets a throwaway SCAD_RECEIPT_KEY and SCAD_MODELER_LOG_DIR outside the
//! project. Tests that render need OpenSCAD; without it they print SKIP and return, unless
//! SCAD_TEST_REQUIRE_TOOLS=1. Symlink tests are Unix-only; the library-folder test is Linux-only
//! because OpenSCAD on macOS finds ~/Documents without reading HOME.
//!
//! Exit maps (schema/cli-surface.json): validate 0 PASS / 1 FAIL; variants and approval use the
//! common map 0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive.
// The symlink tests are Unix only; elsewhere their helpers have no caller.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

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

struct Fixture {
    root: PathBuf,
    project: PathBuf,
    openscad: std::ffi::OsString,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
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

impl Fixture {
    fn empty(tag: &str) -> Option<Self> {
        let openscad = openscad()?;
        let root = env::temp_dir().join(format!(
            "scad-f11-{tag}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        let project = root.join("project");
        fs::create_dir_all(&project).unwrap();
        Some(Self {
            root,
            project,
            openscad,
        })
    }

    fn minimal_fit(tag: &str) -> Option<Self> {
        let fixture = Self::empty(tag)?;
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
        copy_tree(&example, &fixture.project);
        Some(fixture)
    }

    /// The one-part cube project of variants_cli.rs (`x` is the variant parameter).
    fn cube(tag: &str) -> Option<Self> {
        let fixture = Self::empty(tag)?;
        fs::create_dir_all(fixture.project.join("parts")).unwrap();
        fs::write(
            fixture.project.join("parts/part.scad"),
            "// NO_BBOX: minimal CLI fixture\n// NO_THROUGH_HOLES_CHECK: minimal CLI fixture\n// NO_RETENTION: minimal CLI fixture\ncube([x, 2, 2]);\n",
        )
        .unwrap();
        Some(fixture)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .current_dir(&self.project)
            .env("OPENSCAD", &self.openscad)
            .env("SCAD_RECEIPT_KEY", self.root.join("throwaway-receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.root.join("log"))
            .env("SCAD_PYTHON", self.root.join("missing-python"))
            .env("SCAD_NO_CACHE", "1")
            .env("SCAD_CHECK_TODAY", "2026-12-23")
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_GEOMETRY_STATS")
            .env_remove("BACKEND");
        command
    }

    /// `variants --grid` with one variant; returns the output and the report's model_hash.
    fn explore(&self, params: Value) -> (Output, Option<String>) {
        let grid = self.root.join("grid.json");
        fs::write(
            &grid,
            json!({"params": params, "max_variants": 1}).to_string(),
        )
        .unwrap();
        let report = self.root.join("report.json");
        let _ = fs::remove_file(&report);
        let mut command = self.command();
        command
            .args(["variants", "--project"])
            .arg(&self.project)
            .arg("--grid")
            .arg(&grid)
            .arg("--out")
            .arg(&report);
        let output = run_bounded(command, Duration::from_secs(60));
        let hash = fs::read(&report)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|report| report["model_hash"].as_str().map(str::to_owned));
        (output, hash)
    }
}

/// Runs `command`, killing it after `limit` (a symlink loop must not hang the suite).
fn run_bounded(mut command: Command, limit: Duration) -> Output {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            return child.wait_with_output().unwrap();
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!("command did not finish within {limit:?}\n{}", text(&output));
        }
        std::thread::sleep(Duration::from_millis(50));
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

fn hash_of(run: &(Output, Option<String>)) -> String {
    run.1
        .clone()
        .unwrap_or_else(|| panic!("no model_hash in the report\n{}", text(&run.0)))
}

// ---------------------------------------------------------------- 3. receipt passed count

/// `coverage.passed` in the receipt equals the `COVERAGE: N passed` count on stdout; the other counts
/// (negative control, equal before the fix too) stay equal.
#[test]
fn validate_receipt_passed_count_equals_the_coverage_line() {
    let Some(fixture) = Fixture::minimal_fit("coverage") else {
        return;
    };
    let output = fixture
        .command()
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find(|line| line.starts_with("COVERAGE: "))
        .unwrap_or_else(|| panic!("no COVERAGE line\n{}", text(&output)));
    let count = |label: &str| -> u64 {
        line.trim_start_matches("COVERAGE: ")
            .split(", ")
            .find_map(|part| part.strip_suffix(label))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or_else(|| panic!("no {label:?} count in {line:?}"))
    };
    let receipt: Value = serde_json::from_slice(
        &fs::read(fixture.project.join("build/.validation_state.json")).unwrap(),
    )
    .unwrap();
    let coverage = &receipt["coverage"];
    assert_eq!(
        coverage["failed"].as_u64(),
        Some(count(" failed")),
        "{line}\n{coverage}"
    );
    assert_eq!(
        coverage["not_applicable"].as_u64(),
        Some(count(" not-applicable")),
        "{line}\n{coverage}"
    );
    assert_eq!(
        coverage["passed"].as_u64(),
        Some(count(" passed")),
        "receipt passed count differs from the COVERAGE line: {line}\n{coverage}"
    );
}

// ---------------------------------------------------------------- 1. model_hash and symlinks

#[cfg(unix)]
fn relink(link: &Path, target: &str) {
    let _ = fs::remove_file(link);
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// A symlinked file and a symlinked directory inside the project: re-pointing either one at other
/// content inside the project changes model_hash. Control: a rerun with no change keeps it.
#[cfg(unix)]
#[test]
fn variants_model_hash_follows_symlinks_inside_the_project() {
    let Some(fixture) = Fixture::cube("symlink-inside") else {
        return;
    };
    let p = &fixture.project;
    fs::create_dir_all(p.join("store/v1")).unwrap();
    fs::create_dir_all(p.join("store/v2")).unwrap();
    fs::create_dir_all(p.join("docs")).unwrap();
    fs::write(p.join("store/spec_a.txt"), "spec a\n").unwrap();
    fs::write(p.join("store/spec_b.txt"), "spec b\n").unwrap();
    fs::write(p.join("store/v1/dims.txt"), "dims 1\n").unwrap();
    fs::write(p.join("store/v2/dims.txt"), "dims 2\n").unwrap();
    relink(&p.join("docs/spec.txt"), "../store/spec_a.txt");
    relink(&p.join("vendor"), "store/v1");
    let params = json!({"x": [3.0]});

    let first = fixture.explore(params.clone());
    let again = fixture.explore(params.clone());
    assert_eq!(
        hash_of(&first),
        hash_of(&again),
        "model_hash changed without a change\n{}",
        text(&again.0)
    );

    relink(&p.join("docs/spec.txt"), "../store/spec_b.txt");
    let file_swapped = fixture.explore(params.clone());
    assert_ne!(
        hash_of(&again),
        hash_of(&file_swapped),
        "a symlinked file now points at other content, model_hash must change\n{}",
        text(&file_swapped.0)
    );

    relink(&p.join("vendor"), "store/v2");
    let dir_swapped = fixture.explore(params);
    assert_ne!(
        hash_of(&file_swapped),
        hash_of(&dir_swapped),
        "a symlinked directory now points at other content, model_hash must change\n{}",
        text(&dir_swapped.0)
    );
}

/// Negative control (loop guard): a directory symlink back to the project root does not hang or crash
/// model_hash. It sits under `target/`, which validate's own scans skip, so only model_hash walks it.
#[cfg(unix)]
#[test]
fn variants_model_hash_survives_a_symlink_loop() {
    let Some(fixture) = Fixture::cube("symlink-loop") else {
        return;
    };
    fs::create_dir_all(fixture.project.join("target")).unwrap();
    relink(&fixture.project.join("target/loop"), "..");
    let run = fixture.explore(json!({"x": [3.0]}));
    assert!(
        matches!(run.0.status.code(), Some(0 | 3 | 5)),
        "{}",
        text(&run.0)
    );
    let _ = hash_of(&run);
}

/// Negative control (project guard): a symlink to a file outside the project is not followed out of
/// it, so editing that outside file does not change model_hash (or the run refuses it as usage).
#[cfg(unix)]
#[test]
fn variants_model_hash_does_not_follow_a_symlink_out_of_the_project() {
    let Some(fixture) = Fixture::cube("symlink-outside") else {
        return;
    };
    let outside = fixture.root.join("outside.txt");
    fs::write(&outside, "outside 1\n").unwrap();
    fs::create_dir_all(fixture.project.join("docs")).unwrap();
    std::os::unix::fs::symlink(&outside, fixture.project.join("docs/outside.txt")).unwrap();
    let params = json!({"x": [3.0]});
    let before = fixture.explore(params.clone());
    fs::write(&outside, "outside 2, changed\n").unwrap();
    let after = fixture.explore(params);
    if before.0.status.code() == Some(4) && after.0.status.code() == Some(4) {
        return; // refused as usage: also a guard
    }
    assert_eq!(
        hash_of(&before),
        hash_of(&after),
        "model_hash followed a symlink out of the project\n{}",
        text(&after.0)
    );
}

// ---------------------------------------------------------------- 2. manifest library folders

/// The variant approval manifest lists a library found in the user library folder that validate.rs
/// searches (Linux: $HOME/.local/share/OpenSCAD/libraries), not only one found under OPENSCADPATH.
/// Control in the same run: the OPENSCADPATH library is still listed.
#[cfg(target_os = "linux")]
#[test]
fn variant_approval_manifest_lists_a_library_from_the_user_library_folder() {
    let Some(fixture) = Fixture::minimal_fit("library-folder") else {
        return;
    };
    const QUOTE: &str = "reviewed the fit requirement for this variant";
    let home = fixture.root.join("home");
    let user_libraries = home.join(".local/share/OpenSCAD/libraries");
    fs::create_dir_all(&user_libraries).unwrap();
    let user_library = user_libraries.join("f11_user_lib.scad");
    fs::write(&user_library, "module f11_user_marker() {}\n").unwrap();
    let path_libraries = fixture.root.join("openscad-libs");
    fs::create_dir_all(&path_libraries).unwrap();
    let path_library = path_libraries.join("f11_path_lib.scad");
    fs::write(&path_library, "module f11_path_marker() {}\n").unwrap();
    let peg = fixture.project.join("parts/peg.scad");
    let source = fs::read_to_string(&peg).unwrap();
    fs::write(
        &peg,
        format!("use <f11_user_lib.scad>\nuse <f11_path_lib.scad>\n{source}"),
    )
    .unwrap();
    fs::write(
        fixture.project.join("scad_tests.json"),
        json!({"schema":1,"requirements":[
            {"id":"REQ-FIT","require":"the peg fits the hole","select":{"check":"fits"}}
        ]})
        .to_string(),
    )
    .unwrap();
    let command = || {
        let mut command = fixture.command();
        command
            .env("HOME", &home)
            .env("OPENSCADPATH", &path_libraries)
            .env_remove("XDG_DATA_HOME");
        command
    };

    let validate = command().args(["validate", "--all"]).output().unwrap();
    assert_eq!(validate.status.code(), Some(0), "{}", text(&validate));
    let requirements = command()
        .args(["approval", "approve", "--quote", QUOTE])
        .output()
        .unwrap();
    assert_eq!(
        requirements.status.code(),
        Some(0),
        "{}",
        text(&requirements)
    );
    let grid = fixture.root.join("grid.json");
    fs::write(
        &grid,
        json!({"params":{"fit_gap":[0.25]},"max_variants":1}).to_string(),
    )
    .unwrap();
    let report = fixture.root.join("report.json");
    let explore = command()
        .args(["variants", "--project"])
        .arg(&fixture.project)
        .arg("--grid")
        .arg(&grid)
        .arg("--out")
        .arg(&report)
        .output()
        .unwrap();
    assert_eq!(explore.status.code(), Some(0), "{}", text(&explore));
    let report: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    let id = report["variants"][0]["id"].as_str().unwrap().to_owned();
    let approve = command()
        .args(["approval", "approve", "--variant", &id, "--quote", QUOTE])
        .output()
        .unwrap();
    assert_eq!(approve.status.code(), Some(0), "{}", text(&approve));

    let approved: Value =
        serde_json::from_slice(&fs::read(fixture.project.join("approved.json")).unwrap()).unwrap();
    let listed = |library: &Path| {
        let identity = library.canonicalize().unwrap().display().to_string();
        approved["freshness"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|entry| entry["kind"] == "openscad_library" && entry["identity"] == identity)
    };
    assert!(
        listed(&path_library),
        "control: OPENSCADPATH library missing from the manifest: {approved:#}"
    );
    assert!(
        listed(&user_library),
        "user-folder library missing from the manifest: {approved:#}"
    );
}
