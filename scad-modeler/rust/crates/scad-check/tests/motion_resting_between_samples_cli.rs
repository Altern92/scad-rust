//! Task 220 (audit fable-03, finding F-05): a pair declared `resting` touches its support, so conservative
//! advancement cannot certify it and only the samples are judged. A narrow clash between two samples must FAIL.
//!
//! Fixture `fd` from the audit, built here as meshes instead of rendering the `.scad` sources:
//! - `turntable.scad`: `cylinder(r=90,h=5,$fn=180); translate([85,-0.5,0]) cube([15,1,5]);`
//! - `base.scad`: `translate([0,0,-5]) cylinder(r=80,h=5,$fn=180); rotate([0,0,31]) {
//!   translate([70,-3,-5]) cube([29,6,3]); translate([94,-0.5,-5]) cube([5,1,10]); }`
//! - `base_nopost.scad`: the same base without the post.
//!
//! The cylinders use fewer facets than `$fn=180`; the blade and the post are boxes, so the clash window
//! (about 30.4..31.6 deg) stays between the 30 and 32 deg samples of the default 2 deg step.
//! The joints files are copied byte for byte from the audit's `fd` directory.
//! Exit codes come from `scad-modeler/schema/cli-surface.json`, motion-sweep: pass 0, fail 3.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use scad_mesh::{Mesh, boolean, write_stl};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

/// `fd/joints_resting.json`, byte for byte.
const JOINTS_RESTING: &str = r#"{"static":["base"],"contacts":[{"pair":["base","turntable"],"joint_type":"resting"}],
 "motion":[{"id":"turn","range_deg":[0,90],"drivers":[{"part":"turntable","type":"revolute","axis":[0,0,1],"origin":[0,0,0]}]}]}
"#;

/// `fd/joints_nopost.json`, byte for byte.
const JOINTS_NOPOST: &str = r#"{"static":["base_nopost"],"contacts":[{"pair":["base_nopost","turntable"],"joint_type":"resting"}],
 "motion":[{"id":"turn","range_deg":[0,90],"drivers":[{"part":"turntable","type":"revolute","axis":[0,0,1],"origin":[0,0,0]}]}]}
"#;

/// Facets per cylinder; OpenSCAD places the first vertex at angle 0.
const FACETS: u32 = 60;

fn temp_dir(tag: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("scad-220-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(output: &Output) -> String {
    format!(
        "status {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// OpenSCAD `translate(min) cube(max - min)`, then `rotate([0,0,deg])`.
fn cube_rotated(min: [f64; 3], max: [f64; 3], deg: f64) -> Mesh {
    let (s, c) = deg.to_radians().sin_cos();
    let rot = |p: [f64; 3]| [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]];
    let vertices = vec![
        rot([min[0], min[1], min[2]]),
        rot([max[0], min[1], min[2]]),
        rot([max[0], max[1], min[2]]),
        rot([min[0], max[1], min[2]]),
        rot([min[0], min[1], max[2]]),
        rot([max[0], min[1], max[2]]),
        rot([max[0], max[1], max[2]]),
        rot([min[0], max[1], max[2]]),
    ];
    let faces = vec![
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
    Mesh { vertices, faces }
}

/// OpenSCAD `translate([0,0,z0]) cylinder(r=radius, h=z1-z0)` with `FACETS` facets.
fn cylinder(radius: f64, z0: f64, z1: f64) -> Mesh {
    let n = FACETS;
    let mut vertices = Vec::new();
    for z in [z0, z1] {
        for i in 0..n {
            let angle = f64::from(i) * std::f64::consts::TAU / f64::from(n);
            vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
        }
    }
    let bottom = u32::try_from(vertices.len()).unwrap();
    vertices.push([0.0, 0.0, z0]);
    let top = u32::try_from(vertices.len()).unwrap();
    vertices.push([0.0, 0.0, z1]);
    let mut faces = Vec::new();
    for i in 0..n {
        let next = (i + 1) % n;
        faces.push([i, next, i + n]);
        faces.push([next, next + n, i + n]);
        faces.push([bottom, next, i]);
        faces.push([top, i + n, next + n]);
    }
    Mesh { vertices, faces }
}

fn union_all(parts: &[Mesh]) -> Mesh {
    let mut acc = parts[0].clone();
    for part in &parts[1..] {
        acc = boolean::union(&acc, part).unwrap();
    }
    acc
}

fn turntable() -> Mesh {
    union_all(&[
        cylinder(90.0, 0.0, 5.0),
        cube_rotated([85.0, -0.5, 0.0], [100.0, 0.5, 5.0], 0.0),
    ])
}

fn base(with_post: bool) -> Mesh {
    let mut parts = vec![
        cylinder(80.0, -5.0, 0.0),
        cube_rotated([70.0, -3.0, -5.0], [99.0, 3.0, -2.0], 31.0),
    ];
    if with_post {
        parts.push(cube_rotated([94.0, -0.5, -5.0], [99.0, 0.5, 5.0], 31.0));
    }
    union_all(&parts)
}

fn write_mesh(dir: &Path, name: &str, mesh: &Mesh) {
    write_stl(&mut fs::File::create(dir.join(name)).unwrap(), mesh).unwrap();
}

fn motion_sweep(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .env("SCAD_NO_CACHE", "1")
        .env("SCAD_RECEIPT_KEY", dir.join("receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", dir.join("log"))
        .arg("motion-sweep")
        .args(args)
        .output()
        .unwrap()
}

/// F-05 main case: the 1 mm blade of a resting turntable runs into the base post between the 30 and 32 deg samples.
/// The audit recorded PASS, exit 0; the clash is real, so motion-sweep must FAIL with exit 3.
#[test]
pub fn resting_turntable_clash_between_default_samples_fails() {
    let dir = temp_dir("resting-post");
    write_mesh(&dir, "base.stl", &base(true));
    write_mesh(&dir, "turntable.stl", &turntable());
    fs::write(dir.join("joints_resting.json"), JOINTS_RESTING).unwrap();

    // The built geometry clashes: a fine step finds it at a sample (audit control: exit 3 with --step-deg 0.5).
    let fine = motion_sweep(
        &dir,
        &[
            "--joints",
            "joints_resting.json",
            "--step-deg",
            "0.5",
            "base.stl",
            "turntable.stl",
        ],
    );
    assert_eq!(
        fine.status.code(),
        Some(3),
        "fixture sanity: the blade must hit the post at a 0.5 deg sample\n{}",
        text(&fine)
    );

    // The task's case: default step, the clash lies only between samples.
    let output = motion_sweep(
        &dir,
        &[
            "--joints",
            "joints_resting.json",
            "base.stl",
            "turntable.stl",
        ],
    );
    assert_ne!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    let _ = fs::remove_dir_all(&dir);
}

/// Negative control: the same resting turntable on the base without the post has no clash and stays PASS, exit 0.
/// The lift into the support (-z) must never count as a clash, and the resting contact itself is not one.
#[test]
fn resting_turntable_without_post_stays_pass() {
    let dir = temp_dir("resting-nopost");
    write_mesh(&dir, "base_nopost.stl", &base(false));
    write_mesh(&dir, "turntable.stl", &turntable());
    fs::write(dir.join("joints_nopost.json"), JOINTS_NOPOST).unwrap();
    let output = motion_sweep(
        &dir,
        &[
            "--joints",
            "joints_nopost.json",
            "base_nopost.stl",
            "turntable.stl",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let _ = fs::remove_dir_all(&dir);
}

/// Slide variant of the same search: a 1 mm slider resting on a rail plate passes a 0.2 mm post between the 10 and
/// 15 mm samples (a 5 mm step is longer than conservative advancement covers, so the resting pair is sampled only).
fn slide_run(tag: &str, with_post: bool) -> Output {
    let dir = temp_dir(tag);
    let mut rail = vec![cube_rotated([-5.0, 0.0, 0.0], [40.0, 20.0, 5.0], 0.0)];
    if with_post {
        rail.push(cube_rotated([12.0, 0.0, 0.0], [12.2, 20.0, 10.0], 0.0));
    }
    write_mesh(&dir, "rail.stl", &union_all(&rail));
    let slider = cube_rotated([0.0, 2.0, 5.0], [1.0, 18.0, 8.0], 0.0);
    write_mesh(&dir, "slider.stl", &slider);
    fs::write(
        dir.join("joints.json"),
        r#"{"static":["rail"],"contacts":[{"pair":["rail","slider"],"joint_type":"resting"}],
 "motion":[{"id":"slide","range_deg":[0,20],"step_deg":5,"drivers":[{"part":"slider","type":"prismatic","axis":[1,0,0]}]}]}
"#,
    )
    .unwrap();
    let args = ["--joints", "joints.json", "rail.stl", "slider.stl"];
    let output = motion_sweep(&dir, &args);
    let _ = fs::remove_dir_all(&dir);
    output
}

/// A resting slide whose clash lies only between samples must FAIL, exit 3.
#[test]
fn resting_slide_clash_between_samples_fails() {
    let output = slide_run("slide-post", true);
    assert_ne!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
}

/// Negative control: the same resting slide without the post stays PASS, exit 0.
#[test]
fn resting_slide_without_post_stays_pass() {
    let output = slide_run("slide-nopost", false);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}
