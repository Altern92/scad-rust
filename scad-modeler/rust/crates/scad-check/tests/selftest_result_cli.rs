#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{Mesh, write_stl};
use serde_json::Value;
use std::{
    f64::consts::TAU,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "selftest-result-{name}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(path.join("openscad-cad/references")).unwrap();
        fs::write(
            path.join("openscad-cad/references/patterns.scad"),
            "// available\n",
        )
        .unwrap();
        Self(path)
    }

    fn stub(&self, body: &str) -> PathBuf {
        let path = self.0.join("openscad-stub");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    fn run(&self, stub: &Path) -> (std::process::Output, Value) {
        let result = self.0.join("result.json");
        let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("OPENSCAD", stub)
            .args(["selftest", "--result-json"])
            .arg(&result)
            .output()
            .unwrap();
        let record = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
        (output, record)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn selftest_missing_openscad_records_exit_five_without_verdict() {
    let scratch = Scratch::new("missing");
    let missing = scratch.0.join("not-installed");
    let (output, result) = scratch.run(&missing);
    assert_eq!(output.status.code(), Some(5));
    assert_eq!(result["exit_code"], 5);
    assert!(
        result["verdict"].is_null(),
        "real handler currently omits verdict: {result}"
    );
}

#[test]
fn selftest_nonzero_openscad_version_records_exit_five_without_verdict() {
    let scratch = Scratch::new("bad-version");
    let stub = scratch.stub("echo 'OpenSCAD failed' >&2\nexit 1");
    let (output, result) = scratch.run(&stub);
    assert_eq!(output.status.code(), Some(5));
    assert_eq!(result["exit_code"], 5);
    assert!(
        result["verdict"].is_null(),
        "real handler currently omits verdict: {result}"
    );
}

#[test]
fn selftest_nonzero_render_records_fail_exit_three() {
    let scratch = Scratch::new("bad-render");
    let stub = scratch
        .stub("if [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD test'; exit 0; fi\nexit 1");
    let (output, result) = scratch.run(&stub);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(result["exit_code"], 3);
    assert_eq!(result["verdict"], "FAIL");
}

#[test]
fn selftest_unlaunchable_render_records_fail_exit_three() {
    let scratch = Scratch::new("unlaunchable-render");
    let stub = scratch.stub(
        "if [ \"$1\" = \"--version\" ]; then chmod -x \"$0\"; echo 'OpenSCAD test'; exit 0; fi\nexit 0",
    );
    let (output, result) = scratch.run(&stub);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(result["exit_code"], 3);
    assert_eq!(result["verdict"], "FAIL");
}

#[test]
fn selftest_wrong_stl_dimensions_records_fail_exit_three() {
    let scratch = Scratch::new("wrong-stl");
    let mesh_path = scratch.0.join("wrong.stl");
    let mesh = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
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
    };
    let mut bytes = Vec::new();
    write_stl(&mut bytes, &mesh).unwrap();
    fs::write(&mesh_path, bytes).unwrap();
    let stub = scratch.stub(
        "if [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD test'; exit 0; fi\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then cp \"$FAKE_STL\" \"$2\"; exit 0; fi; shift; done\nexit 2",
    );
    let result_path = scratch.0.join("result.json");
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&scratch.0)
        .env("HOME", &scratch.0)
        .env("OPENSCAD", &stub)
        .env("FAKE_STL", &mesh_path)
        .args(["selftest", "--result-json"])
        .arg(&result_path)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap();
    assert_eq!(result["exit_code"], 3);
    assert_eq!(result["verdict"], "FAIL");
}

#[test]
fn selftest_single_failed_probe_records_fail_exit_three() {
    let scratch = Scratch::new("one-probe-fails");
    let mesh_path = scratch.0.join("plate-with-hole.stl");
    let mut angles: Vec<f64> = (0..64).map(|i| TAU * f64::from(i) / 64.0).collect();
    for x in [-10.0_f64, 30.0] {
        for y in [-10.0_f64, 10.0] {
            angles.push(y.atan2(x).rem_euclid(TAU));
        }
    }
    angles.sort_by(f64::total_cmp);
    angles.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
    let count = angles.len();
    let (cx, cy) = (-10.0, 0.0);
    let mut vertices = Vec::with_capacity(count * 4);
    for z in [0.0, 10.0] {
        for angle in &angles {
            vertices.push([cx + 4.0 * angle.cos(), cy + 4.0 * angle.sin(), z]);
        }
        for angle in &angles {
            let (cos, sin) = (angle.cos(), angle.sin());
            let x_hit = if cos > 1e-12 {
                30.0 / cos
            } else if cos < -1e-12 {
                -10.0 / cos
            } else {
                f64::INFINITY
            };
            let y_hit = if sin > 1e-12 {
                10.0 / sin
            } else if sin < -1e-12 {
                -10.0 / sin
            } else {
                f64::INFINITY
            };
            let t = x_hit.min(y_hit);
            vertices.push([cx + t * cos, cy + t * sin, z]);
        }
    }
    let (inner_bottom, outer_bottom, inner_top, outer_top) = (0, count, 2 * count, 3 * count);
    let mut faces = Vec::with_capacity(count * 8);
    for i in 0..count {
        let next = (i + 1) % count;
        faces.extend([
            [inner_top + i, outer_top + i, outer_top + next],
            [inner_top + i, outer_top + next, inner_top + next],
            [inner_bottom + i, outer_bottom + next, outer_bottom + i],
            [inner_bottom + i, inner_bottom + next, outer_bottom + next],
            [outer_bottom + i, outer_bottom + next, outer_top + next],
            [outer_bottom + i, outer_top + next, outer_top + i],
            [inner_bottom + i, inner_top + i, inner_top + next],
            [inner_bottom + i, inner_top + next, inner_bottom + next],
        ]);
    }
    let faces = faces
        .into_iter()
        .map(|face| face.map(|index| u32::try_from(index).unwrap()))
        .collect();
    assert!(
        vertices
            .iter()
            .flatten()
            .all(|coordinate| coordinate.abs() < 1000.0),
        "bad generated coordinates: {:?}",
        vertices
            .iter()
            .flatten()
            .filter(|coordinate| coordinate.abs() >= 1000.0)
            .take(3)
            .collect::<Vec<_>>()
    );
    let mut bytes = Vec::new();
    write_stl(&mut bytes, &Mesh { vertices, faces }).unwrap();
    fs::write(&mesh_path, bytes).unwrap();
    let stub = scratch.stub(
        "if [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD test'; exit 0; fi\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then cp \"$FAKE_STL\" \"$2\"; exit 0; fi; shift; done\nexit 2",
    );
    let result_path = scratch.0.join("result.json");
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&scratch.0)
        .env("HOME", &scratch.0)
        .env("OPENSCAD", &stub)
        .env("FAKE_STL", &mesh_path)
        .args(["selftest", "--result-json"])
        .arg(&result_path)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("PASS  envelope check passes on a correct plate"),
        "{stdout}"
    );
    assert!(stdout.contains("PASS  compensated bore passes"), "{stdout}");
    assert!(
        stdout.contains("FAIL  UNcompensated bore fails, as it must"),
        "{stdout}"
    );
    let result: Value = serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap();
    assert_eq!(result["exit_code"], 3);
    assert_eq!(result["verdict"], "FAIL");
}
