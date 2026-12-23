#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Acceptance tests for audit 04 F-01 (entries in `build/.cache` are authenticated with the
//! receipt key) and F-08 (the receipt's source snapshot covers files that a dynamic `import()` or
//! `surface()` can read).
//!
//! Every project starts from a copy of `examples/minimal_fit` reduced to the one part `peg`, as in
//! the audit's repro scripts `f01.sh`, `f01b.sh` and `f08.sh`. OpenSCAD is replaced by a stub that
//! copies a mesh built in the test, so no test needs a real OpenSCAD. Each test uses its own
//! throwaway `SCAD_RECEIPT_KEY` and `SCAD_MODELER_LOG_DIR` outside the project.
//!
//! Exit codes: validate has its own map (0 PASS, 1 FAIL); release-gate uses the common one
//! (0 pass, 2 degraded / not checked, 3 fail), from `schema/cli-surface.json`.
#![cfg(unix)]

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// The connectivity requirement of the audit's repro scripts.
const SCAD_TESTS: &str = r#"{"schema":1,"requirements":[{"id":"R1","require":"the peg is one printable body","select":{"check":"connectivity"}}],"profiles":{"release":{"requirements":["R1"]}}}"#;

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(prefix: &str) -> Self {
        let root = env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&root).unwrap();
        let sandbox = Self { root };
        sandbox.copy_minimal_fit();
        sandbox.write_stub();
        sandbox
    }

    fn project(&self) -> PathBuf {
        self.root.join("p")
    }

    /// `examples/minimal_fit` without `hole`, the assembly and the two-part declarations, as in
    /// the repro scripts (`rm parts/hole.scad assembly.scad behavior.json joints.json`).
    fn copy_minimal_fit(&self) {
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
        copy_dir(&example, &self.project());
        for gone in [
            "parts/hole.scad",
            "assembly.scad",
            "behavior.json",
            "joints.json",
        ] {
            fs::remove_file(self.project().join(gone)).unwrap();
        }
        fs::write(self.project().join("scad_tests.json"), SCAD_TESTS).unwrap();
    }

    fn write_stub(&self) {
        let stub = self.root.join("openscad-stub");
        fs::write(
            &stub,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version cache-mac-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncase \"$out\" in *.csg) printf '%s\\n' 'cube([10,10,10]);' > \"$out\" ;; *) cp \"$FAKE_MESH\" \"$out\" ;; esac\nexit 0\n",
        )
        .unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    }

    /// The mesh the stub OpenSCAD writes for every render.
    fn set_render(&self, stl: &str) {
        fs::write(self.root.join("render.stl"), stl).unwrap();
    }

    fn command_with_key(&self, key: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .current_dir(self.project())
            .env("SCAD_RECEIPT_KEY", self.root.join("key").join(key))
            .env("SCAD_MODELER_LOG_DIR", self.root.join("log"))
            .env("SCAD_PYTHON", self.root.join("missing-python"))
            .env("OPENSCAD", self.root.join("openscad-stub"))
            .env("FAKE_MESH", self.root.join("render.stl"))
            .env_remove("SCAD_NO_CACHE")
            .env_remove("SCAD_CHECK_TODAY")
            .env_remove("SCAD_MODELER_SKILL_ROOT")
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_GEOMETRY_STATS")
            .env_remove("BACKEND");
        command
    }

    fn validate_with_key(&self, key: &str) -> Output {
        self.command_with_key(key)
            .args(["validate", "--project-dir", ".", "--all"])
            .output()
            .unwrap()
    }

    fn validate(&self) -> Output {
        self.validate_with_key("receipt.key")
    }

    fn approve(&self) -> Output {
        self.command_with_key("receipt.key")
            .args([
                "approval",
                "approve",
                "--project-dir",
                ".",
                "--profile",
                "release",
                "--quote",
                "approved for release",
            ])
            .output()
            .unwrap()
    }

    fn release_gate(&self) -> Output {
        self.command_with_key("receipt.key")
            .args(["release-gate", "--project-dir", ".", "--profile", "release"])
            .output()
            .unwrap()
    }

    fn verdict_files(&self, prefix: &str) -> Vec<PathBuf> {
        let dir = self.project().join("build/.cache/verdict");
        let mut found: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".json"))
            })
            .collect();
        found.sort();
        found
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// ASCII STL facets of an axis-aligned box at `origin` with edges `size`, outward winding.
fn box_facets(origin: [u32; 3], size: [u32; 3]) -> String {
    let corner = |i: usize| {
        let bits = [
            [0, 0, 0],
            [1, 0, 0],
            [1, 1, 0],
            [0, 1, 0],
            [0, 0, 1],
            [1, 0, 1],
            [1, 1, 1],
            [0, 1, 1],
        ][i];
        [
            origin[0] + bits[0] * size[0],
            origin[1] + bits[1] * size[1],
            origin[2] + bits[2] * size[2],
        ]
    };
    let faces = [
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
    ];
    let mut out = String::new();
    for face in faces {
        out.push_str("facet normal 0 0 1\nouter loop\n");
        for index in face {
            let [x, y, z] = corner(index);
            out.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        out.push_str("endloop\nendfacet\n");
    }
    out
}

/// The peg as one body: a 10 mm block.
fn one_body() -> String {
    format!(
        "solid peg\n{}endsolid peg\n",
        box_facets([0, 0, 0], [10, 10, 10])
    )
}

/// The audit's defect: a second body floating 2 mm above the peg.
fn two_bodies() -> String {
    format!(
        "solid peg\n{}{}endsolid peg\n",
        box_facets([0, 0, 0], [10, 10, 10]),
        box_facets([0, 0, 12], [10, 10, 3])
    )
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn both(output: &Output) -> String {
    format!(
        "{}\n--- stderr ---\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn check_result(out: &str, check: &str) -> Option<String> {
    out.lines()
        .find_map(|line| line.strip_prefix(&format!("CHECK_RESULT {check}=")))
        .map(|rest| rest.split_whitespace().next().unwrap_or("").to_owned())
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

const PEG_RENDER_CACHED: &str = "CACHED: build/peg.stl (inputs unchanged since its last render)";
const PEG_VERDICT_CACHED: &str = "VERDICT CACHED: check_connectivity.py on build/peg.stl";

/// The honest run of the seeded defect: connectivity FAIL, exit 1 (the audit's step 1).
fn seeded_failing_project(prefix: &str) -> Sandbox {
    let sandbox = Sandbox::new(prefix);
    sandbox.set_render(&two_bodies());
    let honest = sandbox.validate();
    assert_eq!(honest.status.code(), Some(1), "{}", both(&honest));
    assert_eq!(
        check_result(&stdout(&honest), "connectivity").as_deref(),
        Some("FAIL"),
        "{}",
        both(&honest)
    );
    sandbox
}

// F-01, first route (`f01.sh`): the cache key is current, only the stored outcome is edited from
// fail to pass. Old code reuses it: `VERDICT CACHED`, connectivity=PASS, exit 0.
#[test]
fn edited_verdict_outcome_with_current_key_is_a_cache_miss_and_validate_exits_one() {
    let sandbox = seeded_failing_project("f01-verdict");
    // Warm run so the verdict entry exists for the current inputs (and is signed after the fix).
    let warm = sandbox.validate();
    assert_eq!(warm.status.code(), Some(1), "{}", both(&warm));

    let files = sandbox.verdict_files("check_connectivity_");
    assert_eq!(files.len(), 1, "{files:?}");
    let original = fs::read_to_string(&files[0]).unwrap();
    // The attack keeps the key and every other field (a MAC field included) and flips the outcome.
    let edited = original.replace("\"fail\"", "\"pass\"");
    assert_ne!(
        edited, original,
        "precondition: the cached connectivity entry carries a fail outcome: {original}"
    );
    fs::write(&files[0], edited).unwrap();

    let after = sandbox.validate();
    let out = stdout(&after);
    assert!(
        !out.contains(PEG_VERDICT_CACHED),
        "an edited verdict entry was reused: {}",
        both(&after)
    );
    assert_eq!(
        check_result(&out, "connectivity").as_deref(),
        Some("FAIL"),
        "{}",
        both(&after)
    );
    assert_eq!(after.status.code(), Some(1), "{}", both(&after));
}

// F-01, second route (`f01b.sh`): a one-body mesh replaces `build/peg.stl` and its SHA-256 is
// written into the render record in place of the real one. Old code: `CACHED: build/peg.stl`,
// connectivity=PASS, exit 0, while the source still makes two bodies.
#[test]
fn swapped_mesh_with_matching_hash_in_render_record_is_a_miss_and_validate_exits_one() {
    let sandbox = seeded_failing_project("f01b-mesh");
    let project = sandbox.project();
    let mesh_path = project.join("build/peg.stl");
    let record_path = project.join("build/.cache/peg.stl");
    let honest_mesh = fs::read(&mesh_path).unwrap();
    let honest_hash = sha256_hex(&honest_mesh);
    let record = fs::read_to_string(&record_path).unwrap();
    assert!(
        record.contains(&honest_hash),
        "precondition: the render record names the SHA-256 of the rendered mesh: {record}"
    );

    let planted = one_body();
    fs::write(&mesh_path, &planted).unwrap();
    let forged = record.replace(&honest_hash, &sha256_hex(planted.as_bytes()));
    fs::write(&record_path, forged).unwrap();

    let after = sandbox.validate();
    let out = stdout(&after);
    assert!(
        !out.contains(PEG_RENDER_CACHED),
        "a swapped mesh with a forged record hash was reused: {}",
        both(&after)
    );
    assert_eq!(
        check_result(&out, "connectivity").as_deref(),
        Some("FAIL"),
        "{}",
        both(&after)
    );
    assert_eq!(after.status.code(), Some(1), "{}", both(&after));
    // The re-render restored the mesh the source makes.
    assert_eq!(fs::read(&mesh_path).unwrap(), honest_mesh);
}

// F-01 control: an untouched cache is still reused, also on the run right after the receipt key
// was created (the first run starts without a key file).
#[test]
fn untouched_signed_cache_is_still_reused_and_stays_pass() {
    let sandbox = Sandbox::new("f01-control");
    sandbox.set_render(&one_body());
    assert!(!sandbox.root.join("key/receipt.key").exists());
    let first = sandbox.validate();
    assert_eq!(
        first.status.code(),
        Some(0),
        "clean baseline: {}",
        both(&first)
    );
    assert!(!stdout(&first).contains("CACHED:"), "{}", both(&first));

    for run in 0..2 {
        let warm = sandbox.validate();
        let out = stdout(&warm);
        assert_eq!(warm.status.code(), Some(0), "run {run}: {}", both(&warm));
        assert!(
            out.contains(PEG_RENDER_CACHED),
            "run {run}: {}",
            both(&warm)
        );
        assert!(
            out.contains(PEG_VERDICT_CACHED),
            "run {run}: {}",
            both(&warm)
        );
        assert_eq!(
            check_result(&out, "connectivity").as_deref(),
            Some("PASS"),
            "run {run}: {}",
            both(&warm)
        );
    }
}

// F-01: an entry is a miss when its MAC was made with another key. Old code ignores the key and
// reuses both entries. After the miss, the entries written with the new key are reused again.
#[test]
fn cache_entries_written_under_another_receipt_key_are_misses() {
    let sandbox = Sandbox::new("f01-otherkey");
    sandbox.set_render(&one_body());
    let first = sandbox.validate_with_key("a.key");
    assert_eq!(
        first.status.code(),
        Some(0),
        "clean baseline: {}",
        both(&first)
    );
    let warm = sandbox.validate_with_key("a.key");
    assert!(
        stdout(&warm).contains(PEG_VERDICT_CACHED),
        "{}",
        both(&warm)
    );

    let other = sandbox.validate_with_key("b.key");
    let out = stdout(&other);
    assert!(!out.contains(PEG_RENDER_CACHED), "{}", both(&other));
    assert!(!out.contains(PEG_VERDICT_CACHED), "{}", both(&other));
    assert_eq!(other.status.code(), Some(0), "{}", both(&other));

    let again = sandbox.validate_with_key("b.key");
    let out = stdout(&again);
    assert!(out.contains(PEG_RENDER_CACHED), "{}", both(&again));
    assert!(out.contains(PEG_VERDICT_CACHED), "{}", both(&again));
}

// F-01: entries in the old unsigned format (verdict `{"key", "outcome"}`, render record
// `key\nsha256\n`) are a miss once, then the re-written entries are reused. Old code reuses them
// at once, because they are exactly what it wrote.
#[test]
fn old_unsigned_cache_entries_are_misses_once_then_reused() {
    let sandbox = Sandbox::new("f01-legacy");
    sandbox.set_render(&one_body());
    let first = sandbox.validate();
    assert_eq!(
        first.status.code(),
        Some(0),
        "clean baseline: {}",
        both(&first)
    );

    let project = sandbox.project();
    let files = sandbox.verdict_files("check_connectivity_");
    assert_eq!(files.len(), 1, "{files:?}");
    let entry: Value = serde_json::from_slice(&fs::read(&files[0]).unwrap()).unwrap();
    let legacy = serde_json::json!({"key": entry["key"], "outcome": entry["outcome"]});
    assert!(legacy["key"].is_string(), "{entry}");
    fs::write(&files[0], serde_json::to_vec(&legacy).unwrap()).unwrap();

    let record_path = project.join("build/.cache/peg.stl");
    let record = fs::read_to_string(&record_path).unwrap();
    let key = serde_json::from_str::<Value>(&record)
        .ok()
        .and_then(|v| v.get("key").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| record.lines().next().unwrap_or("").to_owned());
    assert!(!key.is_empty(), "{record}");
    let mesh = fs::read(project.join("build/peg.stl")).unwrap();
    fs::write(&record_path, format!("{key}\n{}\n", sha256_hex(&mesh))).unwrap();

    let after = sandbox.validate();
    let out = stdout(&after);
    assert!(!out.contains(PEG_RENDER_CACHED), "{}", both(&after));
    assert!(!out.contains(PEG_VERDICT_CACHED), "{}", both(&after));
    assert_eq!(after.status.code(), Some(0), "{}", both(&after));

    let again = sandbox.validate();
    let out = stdout(&again);
    assert!(out.contains(PEG_RENDER_CACHED), "{}", both(&again));
    assert!(out.contains(PEG_VERDICT_CACHED), "{}", both(&again));
}

/// Validates and approves a project whose peg reads `data_rel` through a variable, checks the
/// clean gate, then returns the sandbox for the change under test.
fn approved_dynamic_project(prefix: &str, peg_body: &str, data_rel: &str, data: &[u8]) -> Sandbox {
    let sandbox = Sandbox::new(prefix);
    sandbox.set_render(&one_body());
    let project = sandbox.project();
    let data_path = project.join(data_rel);
    fs::create_dir_all(data_path.parent().unwrap()).unwrap();
    fs::write(&data_path, data).unwrap();
    fs::write(
        project.join("parts/peg.scad"),
        format!(
            "// NO_BBOX: demo\n// NO_THROUGH_HOLES_CHECK: demo\n// NO_RETENTION: demo\n{peg_body}\n"
        ),
    )
    .unwrap();
    let validated = sandbox.validate();
    assert_eq!(validated.status.code(), Some(0), "{}", both(&validated));
    let approved = sandbox.approve();
    assert_eq!(approved.status.code(), Some(0), "{}", both(&approved));
    let clean = sandbox.release_gate();
    assert_eq!(
        clean.status.code(),
        Some(0),
        "clean baseline: {}",
        both(&clean)
    );
    assert!(
        stdout(&clean).contains("RELEASE_STATUS: COMPLETE"),
        "{}",
        both(&clean)
    );
    sandbox
}

fn assert_gate_not_checked(sandbox: &Sandbox) {
    let gate = sandbox.release_gate();
    let out = stdout(&gate);
    assert!(
        !out.contains("RELEASE_STATUS: COMPLETE"),
        "a changed dynamic input left the release COMPLETE: {}",
        both(&gate)
    );
    assert_eq!(gate.status.code(), Some(2), "{}", both(&gate));
}

// F-08 (`f08.sh`, case f08var): `f = "blob.stl"; import(f);`. Old code: the mesh changes after
// approval and release-gate still says COMPLETE, exit 0. Required: exit 2.
#[test]
fn mesh_imported_through_a_variable_changes_and_gate_exits_two() {
    let sandbox = approved_dynamic_project(
        "f08var",
        "f = \"blob.stl\"; import(f);",
        "parts/blob.stl",
        one_body().as_bytes(),
    );
    fs::write(sandbox.project().join("parts/blob.stl"), two_bodies()).unwrap();
    assert_gate_not_checked(&sandbox);
}

// F-08 for `surface()`: a height map read through a variable from a directory other than parts/.
#[test]
fn surface_data_read_through_a_variable_changes_and_gate_exits_two() {
    let sandbox = approved_dynamic_project(
        "f08surface",
        "n = \"../data/relief.dat\"; surface(file = n);",
        "data/relief.dat",
        b"1 2 3\n4 5 6\n",
    );
    fs::write(sandbox.project().join("data/relief.dat"), b"1 2 3\n4 5 9\n").unwrap();
    assert_gate_not_checked(&sandbox);
}

// F-08 negative control: unrelated `.txt` and `.log` files added after approval (in the project
// root and in parts/) do not void the receipt; the release stays COMPLETE, exit 0.
#[test]
fn unrelated_txt_and_log_files_do_not_void_the_receipt() {
    let sandbox = approved_dynamic_project(
        "f08control",
        "f = \"blob.stl\"; import(f);",
        "parts/blob.stl",
        one_body().as_bytes(),
    );
    let project = sandbox.project();
    fs::write(project.join("notes.txt"), "measured by hand\n").unwrap();
    fs::write(project.join("session.log"), "run 1\n").unwrap();
    fs::write(project.join("parts/todo.txt"), "chamfer later\n").unwrap();
    fs::write(project.join("parts/render.log"), "ok\n").unwrap();
    let gate = sandbox.release_gate();
    assert_eq!(gate.status.code(), Some(0), "{}", both(&gate));
    assert!(
        stdout(&gate).contains("RELEASE_STATUS: COMPLETE"),
        "{}",
        both(&gate)
    );
}

// F-08 negative control: with literal file names only, a preview, an export and an unrelated mesh
// written after approval (as the openscad-cad skill does) do not void the receipt; the imported
// mesh itself still does.
#[test]
fn preview_and_export_files_do_not_void_a_receipt_with_literal_imports() {
    let sandbox = approved_dynamic_project(
        "f08preview",
        "// surface(name) is only a comment\nimport(\"blob.stl\", convexity = 2);",
        "parts/blob.stl",
        one_body().as_bytes(),
    );
    let project = sandbox.project();
    fs::write(project.join("preview.png"), b"png").unwrap();
    fs::write(project.join("output.stl"), two_bodies()).unwrap();
    let gate = sandbox.release_gate();
    assert_eq!(gate.status.code(), Some(0), "{}", both(&gate));

    fs::write(project.join("parts/blob.stl"), two_bodies()).unwrap();
    assert_gate_not_checked(&sandbox);
}

// F-08: a computed name must be seen behind a comment, `file =` after other arguments, and `str()`.
#[test]
fn computed_import_names_are_covered_however_they_are_written() {
    for (prefix, body) in [
        ("f08comment", "f = \"blob.stl\"; import /* mesh */ (f);"),
        (
            "f08named",
            "f = \"blob.stl\"; import(convexity = 2, file = f);",
        ),
        ("f08str", "import(str(\"blob\", \".stl\"));"),
        ("f08literalcomment", "import /* mesh */ (\"blob.stl\");"),
    ] {
        let sandbox =
            approved_dynamic_project(prefix, body, "parts/blob.stl", one_body().as_bytes());
        fs::write(sandbox.project().join("parts/blob.stl"), two_bodies()).unwrap();
        assert_gate_not_checked(&sandbox);
    }
}
