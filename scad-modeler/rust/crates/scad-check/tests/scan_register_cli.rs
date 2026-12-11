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

fn run_register(
    name: &str,
    mesh: &Mesh,
    points: &[[f64; 3]],
    extra: &[&str],
) -> std::process::Output {
    let dir = std::env::temp_dir().join(format!("scan-register-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let nominal = dir.join("nominal.stl");
    let scan = dir.join("scan.xyz");
    let mut stl = Vec::new();
    write_stl(&mut stl, mesh).unwrap();
    fs::write(&nominal, stl).unwrap();
    let text: Vec<String> = points
        .iter()
        .map(|p| format!("{} {} {}", p[0], p[1], p[2]))
        .collect();
    fs::write(&scan, text.join("\n")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-register", "--scan"])
        .arg(&scan)
        .arg("--nominal")
        .arg(&nominal)
        .args(extra)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(dir);
    output
}

fn box_nominal() -> (Mesh, Vec<[f64; 3]>) {
    let (hx, hy, hz) = (50., 40., 30.);
    let vertices = vec![
        [-hx, -hy, -hz],
        [hx, -hy, -hz],
        [hx, hy, -hz],
        [-hx, hy, -hz],
        [-hx, -hy, hz],
        [hx, -hy, hz],
        [hx, hy, hz],
        [-hx, hy, hz],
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
    let mut points = Vec::new();
    for i in 1..20 {
        for j in 1..20 {
            let (u, v) = (f64::from(i) / 20. * 2. - 1., f64::from(j) / 20. * 2. - 1.);
            points.extend([
                [u * hx, v * hy, -hz],
                [u * hx, v * hy, hz],
                [-hx, u * hy, v * hz],
                [hx, u * hy, v * hz],
                [u * hx, -hy, v * hz],
                [u * hx, hy, v * hz],
            ]);
        }
    }
    (Mesh { vertices, faces }, points)
}

#[test]
fn scan_register_text_output_states_convergence_transform_and_pass() {
    let (mesh, points) = box_nominal();
    let moved: Vec<[f64; 3]> = points
        .iter()
        .map(|p| [p[0] - 0.5, p[1] + 0.3, p[2]])
        .collect();
    let output = run_register("text", &mesh, &moved, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("converged: true"), "{stdout}");
    assert!(
        stdout.contains("transform (scan -> nominal, mm)"),
        "{stdout}"
    );
    assert!(stdout.contains("| 0.500000]"), "{stdout}");
    assert!(stdout.contains("PASS"), "{stdout}");
}

#[test]
fn scan_register_wrong_pose_is_a_non_zero_error_not_a_pass() {
    let (mesh, points) = box_nominal();
    let (c, s) = (40_f64.to_radians().cos(), 40_f64.to_radians().sin());
    let turned: Vec<[f64; 3]> = points
        .iter()
        .map(|p| [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]])
        .collect();
    let output = run_register("wrong", &mesh, &turned, &["--json"]);
    assert_eq!(output.status.code(), Some(4));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("did not converge"));
}

#[test]
#[allow(clippy::cast_possible_truncation)]
fn scan_register_cylinder_is_inconclusive_exit_five_with_axis_named() {
    let segments = 64_u32;
    let mut vertices = vec![[0., 0., -20.], [0., 0., 20.]];
    for z in [-20., 20.] {
        for s in 0..segments {
            let a = std::f64::consts::TAU * f64::from(s) / f64::from(segments);
            vertices.push([10. * a.cos(), 10. * a.sin(), z]);
        }
    }
    let mut faces = Vec::new();
    for s in 0..segments {
        let n = (s + 1) % segments;
        let (b0, b1, t0, t1) = (2 + s, 2 + n, 2 + segments + s, 2 + segments + n);
        faces.extend([[b0, b1, t1], [b0, t1, t0], [0, b1, b0], [1, t0, t1]]);
    }
    let mut points = Vec::new();
    for k in 0..720 {
        let a = std::f64::consts::TAU * f64::from(k) / 720.;
        let z = -19. + 38. * f64::from(k % 37) / 36.;
        points.push([9.99 * a.cos(), 9.99 * a.sin(), z]);
        let r = 9. * f64::from(k % 11) / 10.;
        points.push([
            r * a.cos(),
            r * a.sin(),
            if k % 2 == 0 { 20. } else { -20. },
        ]);
    }
    let output = run_register("cylinder", &Mesh { vertices, faces }, &points, &["--json"]);
    assert_eq!(
        output.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let weak = data["degenerate_direction"].as_array().unwrap();
    assert!(weak[2].as_f64().unwrap().abs() > 0.999, "{weak:?}");
    assert!(data["condition_number"].as_f64().unwrap() > data["condition_limit"].as_f64().unwrap());
}
