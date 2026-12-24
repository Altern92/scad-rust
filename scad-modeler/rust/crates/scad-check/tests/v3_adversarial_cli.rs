#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Adversarial CLI coverage for the 3.0 verdict rules.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(label: &str) -> Project {
    let root = std::env::temp_dir().join(format!(
        "scad-v3-adversarial-{label}-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    let parts = root.join("parts");
    fs::create_dir_all(&parts).unwrap();
    fs::write(parts.join("insert.scad"), "// heat-set insert\ncube(1);\n").unwrap();
    fs::write(root.join("fasteners.json"), "[]\n").unwrap();
    fake_openscad(&root);
    Project(root)
}

fn fake_openscad(root: &Path) {
    let stl = root.join("mesh.stl");
    // Closed unit cube; validate only needs a deterministic render for this verdict test.
    let triangles = [
        [[0, 0, 0], [1, 1, 0], [1, 0, 0]],
        [[0, 0, 0], [0, 1, 0], [1, 1, 0]],
        [[0, 0, 1], [1, 0, 1], [1, 1, 1]],
        [[0, 0, 1], [1, 1, 1], [0, 1, 1]],
        [[0, 0, 0], [1, 0, 0], [1, 0, 1]],
        [[0, 0, 0], [1, 0, 1], [0, 0, 1]],
        [[1, 0, 0], [1, 1, 0], [1, 1, 1]],
        [[1, 0, 0], [1, 1, 1], [1, 0, 1]],
        [[1, 1, 0], [0, 1, 0], [0, 1, 1]],
        [[1, 1, 0], [0, 1, 1], [1, 1, 1]],
        [[0, 1, 0], [0, 0, 0], [0, 0, 1]],
        [[0, 1, 0], [0, 0, 1], [0, 1, 1]],
    ];
    let mut body = String::from("solid cube\n");
    for tri in triangles {
        body.push_str("facet normal 0 0 1\nouter loop\n");
        for [x, y, z] in tri {
            body.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        body.push_str("endloop\nendfacet\n");
    }
    body.push_str("endsolid cube\n");
    fs::write(&stl, body).unwrap();
    let script = root.join("openscad");
    fs::write(
        &script,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version v3-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncp \"$SCAD_V3_MESH\" \"$out\"\n",
    )
    .unwrap();
    let mut permissions = fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(script, permissions).unwrap();
}

fn validate(p: &Project) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["validate", "--all", "--project-dir"])
        .arg(&p.0)
        .env("OPENSCAD", p.0.join("openscad"))
        .env("SCAD_V3_MESH", p.0.join("mesh.stl"))
        .env("SCAD_NO_CACHE", "1")
        .env("SCAD_RECEIPT_KEY", p.0.join("receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", p.0.join("logs"))
        .output()
        .unwrap()
}

fn output_text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn declared_insert_with_spring_missing_its_limit_is_not_misclassified_as_no_strength_declaration() {
    let p = project("insert-spring-no-limit");
    fs::write(
        p.0.join("loads.json"),
        r#"{"cases":[{"name":"spring","type":"spring","wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"G_mpa":79300,"free_length_mm":30,"installed_length_mm":25,"working_length_mm":15}]}"#,
    )
    .unwrap();
    let out = validate(&p);
    let text = output_text(&out);
    assert!(
        !text.contains("declared inserts require strength evidence"),
        "{text}"
    );
    assert!(text.contains("CHECK_RESULT strength=SKIP"), "{text}");
}

#[test]
fn declared_insert_with_no_strength_declaration_is_a_failure() {
    let p = project("insert-no-strength");
    let out = validate(&p);
    let text = output_text(&out);
    assert!(text.contains("CHECK_RESULT strength=FAIL"), "{text}");
    assert!(
        text.contains("declared inserts require strength evidence"),
        "{text}"
    );
}
