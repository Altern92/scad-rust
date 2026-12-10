//! H4 (bench/H4_MUTANTS.md): a gear centre distance that cannot be checked keeps motion-sweep DEGRADED.
#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;
use std::fs;
use std::process::Command;

fn box_stl(min: [f64; 3], max: [f64; 3]) -> String {
    let v = |i: usize| {
        [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ]
    };
    // Outward-facing triangles of an axis-aligned box (vertex bits: x=1, y=2, z=4).
    let faces = [
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    let mut text = String::from("solid box\n");
    for face in faces {
        text.push_str(" facet normal 0 0 0\n  outer loop\n");
        for i in face {
            let p = v(i);
            writeln!(text, "   vertex {} {} {}", p[0], p[1], p[2]).unwrap();
        }
        text.push_str("  endloop\n endfacet\n");
    }
    text.push_str("endsolid box\n");
    text
}

#[test]
fn unavailable_gear_dist_keeps_motion_sweep_degraded() {
    let dir = std::env::temp_dir().join(format!("scad-h4-motion-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("pinion.stl"),
        box_stl([-1.0, -1.0, 0.0], [1.0, 1.0, 2.0]),
    )
    .unwrap();
    fs::write(
        dir.join("spur.stl"),
        box_stl([37.5, -1.0, 0.0], [39.5, 1.0, 2.0]),
    )
    .unwrap();
    fs::write(
        dir.join("joints.json"),
        r#"{"contacts":[{"pair":["pinion","spur"],"joint_type":"gear_mesh","module":2,"expected_interference_mm":[0.5,2.0]}],
"motion":[{"id":"stage","range_deg":[0,30],"step_deg":5,"drivers":[
{"part":"pinion","type":"revolute","axis":[0,0,1],"origin":[0,0,0],"ratio":1.0,"teeth":11},
{"part":"spur","type":"revolute","axis":[0,0,1],"origin":[38.5,0,0],"ratio":-0.16667,"teeth":66}]}]}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args([
            "motion-sweep",
            "--joints",
            "joints.json",
            "pinion.stl",
            "spur.stl",
        ])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
    assert!(text.contains("NOT CHECKED: centre distance"), "{text}");
    assert!(text.contains("DEGRADED"), "{text}");
    assert_ne!(output.status.code(), Some(0), "{text}");
}
