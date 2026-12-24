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
    fs::write(
        parts.join("insert.scad"),
        "// heat-set insert\n// NO_BBOX: verdict-only fixture\n// NO_THROUGH_HOLES_CHECK: verdict-only fixture\ncube(1);\n",
    )
    .unwrap();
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
    assert_eq!(out.status.code(), Some(2), "{text}");
}

#[test]
#[ignore = "defect: validate reports exit 1 for a FAIL verdict; exit 3 is required"]
fn declared_insert_with_no_strength_declaration_is_a_failure() {
    let p = project("insert-no-strength");
    let out = validate(&p);
    let text = output_text(&out);
    assert!(text.contains("CHECK_RESULT strength=FAIL"), "{text}");
    assert!(
        text.contains("declared inserts require strength evidence"),
        "{text}"
    );
    assert_eq!(out.status.code(), Some(3), "{text}");
}

fn box_stl(lo: [f64; 3], hi: [f64; 3]) -> String {
    let faces = [
        ([0, 0, 0], [1, 1, 0], [1, 0, 0]),
        ([0, 0, 0], [0, 1, 0], [1, 1, 0]),
        ([0, 0, 1], [1, 0, 1], [1, 1, 1]),
        ([0, 0, 1], [1, 1, 1], [0, 1, 1]),
        ([0, 0, 0], [1, 0, 0], [1, 0, 1]),
        ([0, 0, 0], [1, 0, 1], [0, 0, 1]),
        ([1, 0, 0], [1, 1, 0], [1, 1, 1]),
        ([1, 0, 0], [1, 1, 1], [1, 0, 1]),
        ([1, 1, 0], [0, 1, 0], [0, 1, 1]),
        ([1, 1, 0], [0, 1, 1], [1, 1, 1]),
        ([0, 1, 0], [0, 0, 0], [0, 0, 1]),
        ([0, 1, 0], [0, 0, 1], [0, 1, 1]),
    ];
    let mut out = String::from("solid box\n");
    for tri in faces {
        out.push_str("facet normal 0 0 1\nouter loop\n");
        for corner in [tri.0, tri.1, tri.2] {
            let point = std::array::from_fn::<_, 3, _>(|axis| {
                if corner[axis] == 0 {
                    lo[axis]
                } else {
                    hi[axis]
                }
            });
            out.push_str(&format!("vertex {} {} {}\n", point[0], point[1], point[2]));
        }
        out.push_str("endloop\nendfacet\n");
    }
    out.push_str("endsolid box\n");
    out
}

#[test]
fn seeded_three_axis_bruteforce_collisions_are_never_reported_as_pass() {
    // LCG seed is fixed; brute force uses the same discrete parameter grid as the JSON ranges.
    let mut state = 0x236_u64;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((state >> 32) % 1000) as f64 / 100.0
    };
    let mut collision_cases = 0;
    // Fixed-seed configurations vary the three independent translations and clearances.
    for case in 0..4 {
        let p = project(&format!("motion-random-{case}"));
        let spans = [next() + 1.0, next() + 1.0, next() + 1.0];
        let target = [next() + 2.0, next() + 2.0, next() + 2.0];
        fs::write(p.0.join("a.stl"), box_stl([0.0; 3], [1.0; 3])).unwrap();
        fs::write(
            p.0.join("b.stl"),
            box_stl(target, [target[0] + 1.0, target[1] + 1.0, target[2] + 1.0]),
        )
        .unwrap();
        let axes = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
        let motions = (0..3)
            .map(|axis| format!(
                r#"{{"id":"m{axis}","range_deg":[0,{}],"drivers":[{{"part":"a","type":"prismatic","axis":[{},{},{}]}}]}}"#,
                spans[axis], axes[axis][0], axes[axis][1], axes[axis][2]
            ))
            .collect::<Vec<_>>().join(",");
        fs::write(
            p.0.join("joints.json"),
            format!(r#"{{"static":["b"],"motion":[{motions}]}}"#),
        )
        .unwrap();
        let brute_collision = (0..=20).any(|ix| {
            (0..=20).any(|iy| {
                (0..=20).any(|iz| {
                    let position = [ix, iy, iz].map(|i| f64::from(i) / 20.0);
                    (0..3).all(|axis| {
                        position[axis] * spans[axis] + 1.0 >= target[axis]
                            && position[axis] * spans[axis] <= target[axis] + 1.0
                    })
                })
            })
        });
        let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .current_dir(&p.0)
            .env("OPENSCAD", p.0.join("no-openscad"))
            .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
            .output()
            .unwrap();
        if brute_collision {
            collision_cases += 1;
            assert_eq!(
                out.status.code(),
                Some(3),
                "case {case}: {}",
                output_text(&out)
            );
        } else {
            assert_eq!(
                out.status.code(),
                Some(0),
                "case {case}: {}",
                output_text(&out)
            );
        }
    }
    assert!(
        collision_cases > 0,
        "seed must exercise at least one collision"
    );
}

#[test]
#[ignore = "defect: negative-ratio revolute over a nonzero range misses an actual collision"]
fn offset_revolute_with_negative_ratio_is_checked_over_a_nonzero_range() {
    let p = project("motion-offset-revolute-negative-ratio");
    // The small moving cube is on a 10 mm arm. The target box is placed in the negative
    // 73 degree arc, between coarse 40 degree sample points. Required clearance is 0.02 mm.
    fs::write(
        p.0.join("a.stl"),
        box_stl([9.9, -0.1, -0.1], [10.1, 0.1, 0.1]),
    )
    .unwrap();
    fs::write(
        p.0.join("b.stl"),
        box_stl([2.8, -9.9, -0.1], [3.2, -9.5, 0.1]),
    )
    .unwrap();
    fs::write(
        p.0.join("joints.json"),
        r#"{"static":["b"],"motion":[{"id":"offset","range_deg":[10,190],"step_deg":40,"min_clearance_mm":0.02,"drivers":[{"part":"a","type":"revolute","axis":[0,0,1],"origin":[0,0,0],"ratio":-1}]}]}"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&p.0)
        .env("OPENSCAD", p.0.join("no-openscad"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "{}", output_text(&out));
}
