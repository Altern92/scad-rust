//! F-05 (audit fable-04, lead a): `check-fasteners` loads its STL files relative to `--project-dir`
//! (or from `build/positioned`) but built the records' geometry from the raw command-line arguments,
//! hashed relative to the working directory. The records must carry the sha256 of the files that were
//! measured, whatever the working directory.
//!
//! The repro script `f05.sh` renders the `fasteners_pass` fixture with OpenSCAD; these tests build their
//! meshes in Rust instead: a hex-key screw through a ring plate (the open-plate case of
//! `fasteners/tests.rs`, a known PASS) and an unrelated block far off the screw axis. Each test sets its
//! own throwaway SCAD_RECEIPT_KEY and SCAD_MODELER_LOG_DIR.
//!
//! check-fasteners exit map (schema/cli-surface.json): 0 PASS, 3 FAIL, 2 degraded, 4 usage, 5 inconclusive.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use scad_mesh::Mesh;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox(PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sandbox(tag: &str) -> Sandbox {
    let root = std::env::temp_dir().join(format!(
        "scad-f05-{tag}-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&root).unwrap();
    Sandbox(root)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
/// Watertight solid of revolution about Z from a closed chain of (radius, z) rings.
fn revolved(profile: &[(f64, f64)], facets: usize) -> Mesh {
    let mut vertices = Vec::new();
    for &(radius, z) in profile {
        for index in 0..facets {
            let angle = std::f64::consts::TAU * index as f64 / facets as f64;
            vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
        }
    }
    let mut faces = Vec::new();
    for ring in 0..profile.len() {
        let next_ring = (ring + 1) % profile.len();
        for index in 0..facets {
            let next = (index + 1) % facets;
            let a = (ring * facets + index) as u32;
            let b = (ring * facets + next) as u32;
            let c = (next_ring * facets + index) as u32;
            let d = (next_ring * facets + next) as u32;
            faces.extend([[a, b, d], [a, d, c]]);
        }
    }
    Mesh { vertices, faces }
}

/// Closed axis-aligned box from `lo` to `hi`, outward winding.
fn cuboid(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
    let v =
        |x: usize, y: usize, z: usize| [[lo[0], hi[0]][x], [lo[1], hi[1]][y], [lo[2], hi[2]][z]];
    Mesh {
        vertices: vec![
            v(0, 0, 0),
            v(1, 0, 0),
            v(1, 1, 0),
            v(0, 1, 0),
            v(0, 0, 1),
            v(1, 0, 1),
            v(1, 1, 1),
            v(0, 1, 1),
        ],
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

fn write_mesh(path: &Path, mesh: &Mesh) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    scad_mesh::write_stl(&mut fs::File::create(path).unwrap(), mesh).unwrap();
}

fn sha256(path: &Path) -> String {
    format!("{:x}", Sha256::digest(fs::read(path).unwrap()))
}

/// The screw of the open-plate PASS case in fasteners/tests.rs.
fn bolt(drive_type: &str) -> Value {
    json!({"name":"bolt A", "start":[0,0,10], "axis":[0,0,-1],
        "d":4, "length":15, "head_d":8, "head_h":3, "drive_type": drive_type})
}

/// Writes `fasteners.json`, `plate.stl` and `block.stl` into `dir`; returns the two mesh paths.
fn project(dir: &Path, drive_type: &str) -> [PathBuf; 2] {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("fasteners.json"),
        json!({"fasteners": [bolt(drive_type)]}).to_string(),
    )
    .unwrap();
    let plate = dir.join("plate.stl");
    let block = dir.join("block.stl");
    write_mesh(
        &plate,
        &revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64),
    );
    write_mesh(&block, &cuboid([40., 40., 0.], [60., 60., 10.]));
    [plate, block]
}

/// Different meshes under the same file names, in a directory that is not the project.
fn decoys(dir: &Path) -> [PathBuf; 2] {
    let plate = dir.join("plate.stl");
    let block = dir.join("block.stl");
    write_mesh(&plate, &cuboid([-3., -3., -3.], [3., 3., 3.]));
    write_mesh(&block, &cuboid([-4., -4., -4.], [4., 4., 4.]));
    [plate, block]
}

fn run(root: &Path, cwd: &Path, args: &[&str]) -> (Output, Value) {
    let result = root.join(format!("result-{}.json", scad_core::unique_suffix()));
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(cwd)
        .env("SCAD_RECEIPT_KEY", root.join("throwaway-receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", root.join("log"))
        .env_remove("BUILD_DIR")
        .arg("check-fasteners")
        .args(args)
        .arg("--result-json")
        .arg(&result)
        .output()
        .unwrap();
    let json = fs::read(&result)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    (output, json)
}

fn context(output: &Output, json: &Value) -> String {
    format!(
        "exit={:?}\nstdout:\n{}\nstderr:\n{}\nresult:\n{json:#}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn record<'a>(json: &'a Value, id: &str, context: &str) -> &'a Value {
    json["records"]
        .as_array()
        .and_then(|records| records.iter().find(|r| r["id"] == id))
        .unwrap_or_else(|| panic!("no record {id:?}\n{context}"))
}

/// The record's geometry hashes are exactly the hashes of the measured files.
fn assert_geometry_is(record: &Value, measured: &[PathBuf], context: &str) {
    let geometry = record["derived_from"]["geometry"]
        .as_array()
        .unwrap_or_else(|| panic!("record without geometry: {record:#}\n{context}"));
    let hashes = geometry
        .iter()
        .map(|g| g["sha256"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    assert!(
        hashes.iter().all(Option::is_some),
        "record geometry has an unhashed file: {record:#}\n{context}"
    );
    let hashes = hashes.into_iter().flatten().collect::<BTreeSet<_>>();
    let expected = measured.iter().map(|p| sha256(p)).collect::<BTreeSet<_>>();
    assert_eq!(
        hashes, expected,
        "record geometry does not carry the hashes of the measured files: {record:#}\n{context}"
    );
}

fn assert_pass_with_measured_hashes(output: &Output, json: &Value, measured: &[PathBuf]) {
    let context = context(output, json);
    assert_eq!(output.status.code(), Some(0), "{context}");
    for id in ["fasteners bolt A", "fasteners tool access bolt A"] {
        let found = record(json, id, &context);
        assert_eq!(found["verdict"], "PASS", "{context}");
        assert_geometry_is(found, measured, &context);
    }
}

/// Negative control (passes before and after the fix): run inside the project with relative names.
#[test]
fn check_fasteners_inside_the_project_records_the_measured_hashes() {
    let root = sandbox("inside");
    let dir = root.0.join("d");
    let measured = project(&dir, "hex_key");
    let (output, json) = run(&root.0, &dir, &["plate.stl", "block.stl"]);
    assert_pass_with_measured_hashes(&output, &json, &measured);
}

/// f05.sh case 2: from the parent with `--project-dir d`. Before the fix: MissingHash, exit 5.
#[test]
fn check_fasteners_from_the_parent_directory_is_pass_with_the_measured_hashes() {
    let root = sandbox("parent");
    let dir = root.0.join("d");
    let measured = project(&dir, "hex_key");
    let (output, json) = run(
        &root.0,
        &root.0,
        &["--project-dir", "d", "plate.stl", "block.stl"],
    );
    assert_pass_with_measured_hashes(&output, &json, &measured);
}

/// f05.sh case 3: the working directory holds other meshes with the same names. Before the fix: PASS
/// records carrying the hashes of the decoys, which were never measured.
#[test]
fn check_fasteners_never_records_the_hash_of_same_named_files_in_the_working_directory() {
    let root = sandbox("decoy");
    let dir = root.0.join("d");
    let measured = project(&dir, "hex_key");
    let elsewhere = root.0.join("elsewhere");
    let decoy = decoys(&elsewhere);
    assert_ne!(sha256(&decoy[0]), sha256(&measured[0]));
    assert_ne!(sha256(&decoy[1]), sha256(&measured[1]));
    let (output, json) = run(
        &root.0,
        &elsewhere,
        &["--project-dir", "../d", "plate.stl", "block.stl"],
    );
    assert_pass_with_measured_hashes(&output, &json, &measured);
}

/// f05.sh case 4: no STL arguments, meshes taken from `build/positioned`. Before the fix: `geometry: []`.
#[test]
fn check_fasteners_without_stl_arguments_records_the_build_positioned_hashes() {
    let root = sandbox("positioned");
    let dir = root.0.join("d");
    let sources = project(&dir, "hex_key");
    let positioned = dir.join("build/positioned");
    fs::create_dir_all(&positioned).unwrap();
    let mut measured = Vec::new();
    for source in &sources {
        let target = positioned.join(source.file_name().unwrap());
        fs::rename(source, &target).unwrap();
        measured.push(target);
    }
    let (output, json) = run(&root.0, &dir, &[]);
    assert_pass_with_measured_hashes(&output, &json, &measured);
}

#[test]
fn missing_drive_type_exits_not_checked_with_a_hint() {
    let root = sandbox("no-drive");
    let dir = root.0.join("project");
    let [plate, block] = project(&dir, "hex_key");
    let mut declaration: Value =
        serde_json::from_slice(&fs::read(dir.join("fasteners.json")).unwrap()).unwrap();
    declaration["fasteners"][0]
        .as_object_mut()
        .unwrap()
        .remove("drive_type");
    fs::write(dir.join("fasteners.json"), declaration.to_string()).unwrap();
    let args = [
        "--fasteners",
        "fasteners.json",
        plate.to_str().unwrap(),
        block.to_str().unwrap(),
    ];
    let (output, json) = run(&root.0, &dir, &args);
    let text = context(&output, &json);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(
        text.contains("NOT CHECKED tool access bolt A: no drive_type"),
        "{text}"
    );
    assert!(
        text.contains("drive_type to hex_key, screwdriver, or wrench"),
        "{text}"
    );
}

/// inconclusive_tool_record: an unknown drive type is INCONCLUSIVE (exit 5) and its record must still
/// carry the hashes of the measured files when run from outside the project. Before the fix the
/// record's geometry hashed `plate.stl` relative to the working directory and found nothing.
#[test]
fn check_fasteners_inconclusive_tool_record_hashes_the_measured_files() {
    let root = sandbox("unknown-drive");
    let dir = root.0.join("d");
    let measured = project(&dir, "ultrasonic");
    let (output, json) = run(
        &root.0,
        &root.0,
        &["--project-dir", "d", "plate.stl", "block.stl"],
    );
    let context = context(&output, &json);
    assert_eq!(output.status.code(), Some(5), "{context}");
    let tool = record(&json, "fasteners tool access bolt A", &context);
    assert_eq!(tool["verdict"], "INCONCLUSIVE", "{context}");
    assert_geometry_is(tool, &measured, &context);
}

#[test]
fn r68_2_missing_drive_type_is_not_checked_and_hex_key_control_passes() {
    let root = sandbox("ac-r68-2");
    let dir = root.0.join("project");
    let [plate, block] = project(&dir, "hex_key");
    let args = [
        "--fasteners",
        "fasteners.json",
        plate.to_str().unwrap(),
        block.to_str().unwrap(),
    ];

    let (control, _) = run(&root.0, &dir, &args);
    assert_eq!(control.status.code(), Some(0), "hex-key control must PASS");

    let mut declaration: Value =
        serde_json::from_slice(&fs::read(dir.join("fasteners.json")).unwrap()).unwrap();
    declaration["fasteners"][0]
        .as_object_mut()
        .unwrap()
        .remove("drive_type");
    fs::write(dir.join("fasteners.json"), declaration.to_string()).unwrap();
    let (missing, json) = run(&root.0, &dir, &args);
    let output = format!(
        "stdout:\n{}\nstderr:\n{}\nresult:\n{json:#}",
        String::from_utf8_lossy(&missing.stdout),
        String::from_utf8_lossy(&missing.stderr)
    );
    assert_eq!(missing.status.code(), Some(2), "{output}");
    assert!(
        output.contains("NOT CHECKED tool access bolt A: no drive_type"),
        "{output}"
    );
}
