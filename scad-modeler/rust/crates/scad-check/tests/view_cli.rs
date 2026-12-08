#![allow(clippy::unwrap_used, clippy::expect_used)]

use sha2::{Digest, Sha256};
use std::{fs, process::Command};

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .expect("run scad-check")
}

#[test]
fn view_cli_exit_codes_cover_written_stale_traversal_and_usage() {
    let dir = std::env::temp_dir().join(format!("scad-view-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let root = dir.join("root");
    fs::create_dir(&root).unwrap();
    let stl = root.join("part.stl");
    let source = b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";
    fs::write(&stl, source).unwrap();
    let digest = format!("{:x}", Sha256::digest(source));
    let result = root.join("result.json");
    let html = root.join("viewer.html");
    let result_doc = |path: &str, hash: &str| serde_json::json!({"records":[{"id":"fixture-fail","check":"collisions","verdict":"FAIL","derived_from":{"geometry":[{"path":path,"sha256":hash,"repaired":false}]}}]});
    fs::write(&result, result_doc("part.stl", &digest).to_string()).unwrap();
    let (result_s, html_s, root_s) = (
        result.to_str().unwrap(),
        html.to_str().unwrap(),
        root.to_str().unwrap(),
    );
    let success = run(&[
        "view", "--result", result_s, "--out", html_s, "--root", root_s,
    ]);
    assert_eq!(
        success.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&success.stderr)
    );
    assert!(fs::read_to_string(&html).unwrap().contains("fixture-fail"));
    // Default root from a bare relative result path (empty parent) must still load the mesh.
    let relative = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&root)
        .args(["view", "--result", "result.json", "--out", "viewer.html"])
        .output()
        .unwrap();
    assert_eq!(
        relative.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&relative.stderr)
    );
    assert!(fs::read_to_string(&html).unwrap().contains("\"triangles\""));

    fs::write(&stl, b"changed").unwrap();
    let stale = run(&[
        "view", "--result", result_s, "--out", html_s, "--root", root_s,
    ]);
    assert_eq!(stale.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&stale.stderr).contains("STALE: part.stl"));

    fs::write(dir.join("outside.stl"), source).unwrap();
    fs::write(&result, result_doc("../outside.stl", &digest).to_string()).unwrap();
    let traversal = run(&[
        "view", "--result", result_s, "--out", html_s, "--root", root_s,
    ]);
    assert_eq!(traversal.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&traversal.stderr).contains("outside root"));
    assert_eq!(run(&["view"]).status.code(), Some(4));
    fs::remove_dir_all(dir).unwrap();
}
