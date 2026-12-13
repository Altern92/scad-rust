//! Source-tree contracts linked to AC-R31.1 and AC-R35.3.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::{path::Path, process::Command};

#[path = "../../../../../bench/external/mesh_facts.rs"]
mod mesh_facts;

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn git_files(pattern: &str) -> Vec<String> {
    let output = Command::new("git")
        .args(["ls-files", pattern])
        .current_dir(repo_root())
        .output()
        .expect("git ls-files");
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn raw_float_reads_outside_num(path: &str, source: &str) -> bool {
    path.ends_with(".rs") && !path.ends_with("scad-core/src/num.rs") && source.contains("as_f64")
}

fn is_python_path(path: &str) -> bool {
    path.ends_with(".py")
}

fn licence_inventory_covers(names: &[&str], inventory: &str) -> bool {
    names.iter().all(|name| {
        inventory.lines().any(|line| {
            line.starts_with('|')
                && line.contains(name)
                && [
                    "MIT",
                    "Apache-2.0",
                    "BSL-1.0",
                    "LGPL-2.1",
                    "GPL-2.0",
                    "GPL-2.0-or-later",
                    "AGPL-3.0",
                    "BSD-2-Clause",
                    "OS component",
                ]
                .iter()
                .any(|licence| line.contains(licence))
        })
    })
}

#[test]
fn licence_audit_lists_manifest_native_dependencies_and_external_programs() {
    let root = repo_root();
    let mesh_manifest =
        std::fs::read_to_string(root.join("scad-modeler/rust/crates/scad-mesh/Cargo.toml"))
            .unwrap();
    let check_manifest =
        std::fs::read_to_string(root.join("scad-modeler/rust/crates/scad-check/Cargo.toml"))
            .unwrap();
    let checks_manifest =
        std::fs::read_to_string(root.join("scad-modeler/rust/crates/scad-checks/Cargo.toml"))
            .unwrap();
    assert!(mesh_manifest.contains("manifold3d"));
    assert!(check_manifest.contains("occt = [") && check_manifest.contains("opencascade"));
    assert!(checks_manifest.contains("occt = [") && checks_manifest.contains("opencascade-sys"));
    let inventory = std::fs::read_to_string(root.join("docs/licences.md")).unwrap();
    let defaults = ["Manifold", "Clipper2", "oneTBB", "C++ standard library"];
    let occt = ["OpenCASCADE", "cxx bridge", "C++ standard library"];
    let tools = ["OpenSCAD", "Gmsh", "CalculiX"];
    assert!(
        licence_inventory_covers(&defaults, &inventory),
        "default native dependencies lack licence rows"
    );
    assert!(
        licence_inventory_covers(&occt, &inventory),
        "OCCT feature dependencies lack licence rows"
    );
    assert!(
        licence_inventory_covers(&tools, &inventory),
        "runtime tools lack licence rows"
    );
}

#[test]
fn licence_audit_rejects_an_extra_unlicensed_name() {
    let inventory = "| Manifold | static | Apache-2.0 ✓ |\n";
    assert!(licence_inventory_covers(&["Manifold"], inventory));
    assert!(!licence_inventory_covers(
        &["Manifold", "Injected unknown library"],
        inventory
    ));
}

#[test]
fn tracked_repository_contains_no_python_files() {
    if !repo_root().join(".git").exists() {
        return;
    }
    let output = Command::new("git")
        .args(["ls-files", "*.py"])
        .current_dir(repo_root())
        .output();
    let output = output.expect("run git ls-files in the repository");
    assert!(output.status.success(), "git ls-files failed");
    let indexed: Vec<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|path| repo_root().join(path).exists())
        .map(str::to_owned)
        .collect();
    assert!(
        indexed.is_empty(),
        "tracked Python files still present: {indexed:?}"
    );
}

#[test]
fn python_file_scanner_detects_a_mutant() {
    assert!(is_python_path("bench/rogue.py"));
    assert!(!is_python_path("bench/allowed.rs"));
}

#[test]
fn no_raw_float_reads_outside_the_validated_number_module() {
    let offenders: Vec<_> = git_files("*.rs")
        .into_iter()
        .filter_map(|path| {
            if path.contains("/tests/") {
                return None;
            }
            let source = std::fs::read_to_string(repo_root().join(&path)).ok()?;
            raw_float_reads_outside_num(&path, &source).then_some(path)
        })
        .collect();
    assert!(offenders.is_empty(), "raw float reads: {offenders:?}");
}

#[test]
fn raw_float_reader_scanner_detects_a_mutant() {
    assert!(raw_float_reads_outside_num(
        "scad-modeler/rust/crates/example.rs",
        "let value = input.as_f64();"
    ));
    assert!(raw_float_reads_outside_num(
        "scad-modeler/rust/crates/example.rs",
        "let value = input.get(\"d\").and_then(Value::as_f64);"
    ));
    assert!(!raw_float_reads_outside_num(
        "scad-modeler/rust/crates/scad-core/src/num.rs",
        "let value = input.as_f64();"
    ));
}
