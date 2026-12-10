#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{Mesh, write_stl};
use std::{fs, process::Command};

#[test]
fn scan_register_rejects_corrupt_inputs_with_usage_exit_four() {
    let dir = std::env::temp_dir().join(format!("scan-register-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let scan = dir.join("bad.xyz");
    let nominal = dir.join("bad.stl");
    fs::write(&scan, "not xyz\n").unwrap();
    fs::write(&nominal, "not stl\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-register", "--scan"])
        .arg(&scan)
        .arg("--nominal")
        .arg(&nominal)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr).contains("scan-register"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_register_requires_both_named_inputs() {
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-register", "--scan", "missing.xyz"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4));
}

#[test]
fn scan_register_cli_emits_measured_record_with_nominal_hash() {
    let dir = std::env::temp_dir().join(format!("scan-register-pass-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let nominal = dir.join("box.stl");
    let scan = dir.join("box.xyz");
    let result_path = dir.join("result.json");
    let mesh = Mesh {
        vertices: vec![
            [-50., -40., -30.],
            [50., -40., -30.],
            [50., 40., -30.],
            [-50., 40., -30.],
            [-50., -40., 30.],
            [50., -40., 30.],
            [50., 40., 30.],
            [-50., 40., 30.],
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
    let mut stl = Vec::new();
    write_stl(&mut stl, &mesh).unwrap();
    fs::write(&nominal, stl).unwrap();
    let mut points = Vec::new();
    for (x, y, z) in [
        (0.0, 0., -30.0_f64),
        (0., 0., 30.),
        (-50.0_f64, 0., 0.),
        (50., 0., 0.),
        (0., -40., 0.),
        (0., 40., 0.),
    ] {
        for (u, v) in [(-10., -5.), (10., -5.), (-10., 5.), (10., 5.), (0., 0.)] {
            let p = if z.abs() > 20. {
                [u, v, z]
            } else if x.abs() > 20. {
                [x, u, v]
            } else {
                [u, y, v]
            };
            points.push(format!("{} {} {}", p[0], p[1], p[2]));
        }
    }
    fs::write(&scan, points.join("\n")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-register", "--scan"])
        .arg(&scan)
        .arg("--nominal")
        .arg(&nominal)
        .args(["--json", "--result-json"])
        .arg(&result_path)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(data["rms_mm"].as_f64().unwrap() < 1e-5);
    assert!(data["overlap_fraction"].as_f64().unwrap() > 0.9);
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap();
    assert_eq!(record["verdict"], "PASS");
    assert_eq!(record["records"][0]["evidence_class"], "MEASURED");
    assert!(
        record["records"][0]["derived_from"]["geometry"][0]["sha256"]
            .as_str()
            .unwrap()
            .len()
            == 64
    );
    let _ = fs::remove_dir_all(dir);
}
