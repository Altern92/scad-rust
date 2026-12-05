//! G6 (NEXT.md [G] Parametric diagnostics): a check-sensitivity FAIL carries a record naming the
//! parameter and its dependent parts; a PASS carries none; stdout is unchanged by --result-json.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

fn cube(size: u32) -> String {
    let s = size;
    let v = [
        (0, 0, 0),
        (s, 0, 0),
        (s, s, 0),
        (0, s, 0),
        (0, 0, s),
        (s, 0, s),
        (s, s, s),
        (0, s, s),
    ];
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
    let mut out = String::from("solid c\n");
    for face in faces {
        out.push_str("facet normal 0 0 1\nouter loop\n");
        for i in face {
            let (x, y, z) = v[i];
            out.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        out.push_str("endloop\nendfacet\n");
    }
    out + "endsolid c\n"
}

fn run(dir: &Path, changed_mesh: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(dir)
        .env("OPENSCAD", dir.join("openscad-stub"))
        .env("CHANGED_MESH", changed_mesh)
        .env("BASE_MESH", dir.join("base.stl"))
        .args([
            "check-sensitivity",
            "--scad",
            "parts/lid.scad",
            "--stl",
            "base.stl",
        ])
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn sensitivity_fail_names_parameter_and_parts_and_pass_has_no_record() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("scad-sens-rec-{}", scad_core::unique_suffix()));
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::write(dir.join("parts/params.scad"), "wall = 4;\n").unwrap();
    std::fs::write(
        dir.join("parts/lid.scad"),
        "include <params.scad>\n// SENSITIVE_TO: wall\ncube(4);\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("parts/box.scad"),
        "include <params.scad>\ncube(wall);\n",
    )
    .unwrap();
    std::fs::write(dir.join("parts/plate.scad"), "cube(2);\n").unwrap();
    std::fs::write(dir.join("base.stl"), cube(4)).unwrap();
    std::fs::write(dir.join("bigger.stl"), cube(6)).unwrap();
    // A -D re-render gets CHANGED_MESH; a plain render the base mesh.
    let stub = dir.join("openscad-stub");
    std::fs::write(&stub, "#!/bin/sh\nmesh=$BASE_MESH; out=\nwhile [ $# -gt 0 ]; do case $1 in -D) mesh=$CHANGED_MESH; shift 2;; -o) out=$2; shift 2;; *) shift;; esac; done\ncp \"$mesh\" \"$out\"\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o700)).unwrap();
    let out = dir.join("r.json");
    let out_s = out.to_str().unwrap();
    let schema: Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();

    let base = dir.join("base.stl");
    let plain = run(&dir, &base, &[]);
    let flagged = run(&dir, &base, &["--result-json", out_s]);
    assert_eq!(
        plain.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&plain.stderr)
    );
    assert_eq!(plain.stdout, flagged.stdout);
    assert_eq!(plain.status.code(), flagged.status.code());
    let doc: Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert!(validator.is_valid(&doc), "{doc:#}");
    let record = &doc["records"][0];
    assert_eq!(record["verdict"], "FAIL", "{doc:#}");
    assert_eq!(record["check"], "sensitivity");
    let p = &record["parametric"];
    assert_eq!(p["parameter"], "wall");
    assert_eq!(p["value"].as_f64(), Some(4.0));
    assert_eq!(p["allowed"], Value::Null);
    assert_eq!(
        p["dependent_parts"],
        serde_json::json!(["box", "lid"]),
        "{p:#}"
    );

    let passing = run(&dir, &dir.join("bigger.stl"), &["--result-json", out_s]);
    assert_eq!(passing.status.code(), Some(0));
    let doc: Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(doc["verdict"], "PASS");
    assert_eq!(
        doc["records"],
        serde_json::json!([]),
        "a PASS carries no parametric record"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
