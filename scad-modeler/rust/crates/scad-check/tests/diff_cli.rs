#![allow(clippy::panic, clippy::unwrap_used)]

use std::{fs, path::PathBuf, process::Command};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn temp() -> Temp {
    let path = std::env::temp_dir().join(format!(
        "scad-diff-cli-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&path).unwrap_or_else(|e| panic!("create temp: {e}"));
    Temp(path)
}
fn tetra() -> &'static str {
    "solid tetra\n\
     facet normal 0 0 -1\nouter loop\nvertex 0 0 0\nvertex 0 2 0\nvertex 2 0 0\nendloop\nendfacet\n\
     facet normal 0 -1 0\nouter loop\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 0 2\nendloop\nendfacet\n\
     facet normal -1 0 0\nouter loop\nvertex 0 0 0\nvertex 0 0 2\nvertex 0 2 0\nendloop\nendfacet\n\
     facet normal 1 1 1\nouter loop\nvertex 2 0 0\nvertex 0 2 0\nvertex 0 0 2\nendloop\nendfacet\nendsolid tetra\n"
}
fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("run scad-check: {e}"))
}

#[test]
fn diff_cli_exit_contract_and_result_schema() {
    let dir = temp();
    let a = dir.0.join("a.stl");
    let b = dir.0.join("b.stl");
    let result = dir.0.join("result.json");
    fs::write(&a, tetra()).unwrap_or_else(|e| panic!("write a: {e}"));
    fs::write(&b, tetra()).unwrap_or_else(|e| panic!("write b: {e}"));
    let a_s = a.to_string_lossy();
    let b_s = b.to_string_lossy();
    let result_s = result.to_string_lossy();
    let computed = run(&["diff", &a_s, &b_s, "--result-json", &result_s]);
    assert_eq!(
        computed.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&computed.stderr)
    );
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json"))
            .unwrap_or_default();
    let document: serde_json::Value =
        serde_json::from_slice(&fs::read(&result).unwrap_or_default()).unwrap_or_default();
    let validator =
        jsonschema::validator_for(&schema).unwrap_or_else(|e| panic!("result schema: {e}"));
    assert!(
        validator.is_valid(&document),
        "invalid result JSON: {document}"
    );
    assert!(document["data"]["diff"]["parts"].is_array());

    let missing = dir.0.join("missing.stl");
    let missing_s = missing.to_string_lossy();
    assert_eq!(run(&["diff", &a_s, &missing_s]).status.code(), Some(2));
    assert_eq!(run(&["diff", &a_s]).status.code(), Some(4));
}
