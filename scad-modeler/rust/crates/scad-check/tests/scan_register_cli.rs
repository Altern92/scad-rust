#![allow(clippy::unwrap_used, clippy::expect_used)]

use e57::{E57Writer, Record, RecordDataType, RecordName, RecordValue};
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
    // AC-R14.2: the result-json record itself reports RMS, overlap and the condition number.
    let icp = &record["records"][0];
    assert_eq!(icp["id"], "metrology.icp");
    assert_eq!(icp["measured"]["value"], data["rms_mm"]);
    for key in ["rms_mm", "overlap_fraction", "condition_number"] {
        let value = icp["resolve"][key].as_f64();
        assert!(value.is_some_and(f64::is_finite), "{key}: {icp:#}");
        assert_eq!(icp["resolve"][key], data[key], "{key}");
    }
    let condition = icp["resolve"]["condition_number"].as_f64().unwrap();
    assert!(condition >= 1.0 && condition < icp["resolve"]["condition_limit"].as_f64().unwrap());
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
    let result_path = std::env::temp_dir().join(format!(
        "scan-register-cylinder-result-{}.json",
        std::process::id()
    ));
    let _ = fs::remove_file(&result_path);
    let result_arg = result_path.to_string_lossy().into_owned();
    let output = run_register(
        "cylinder",
        &Mesh { vertices, faces },
        &points,
        &["--json", "--result-json", &result_arg],
    );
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
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(&result_path).unwrap()).unwrap();
    assert_eq!(record["exit_code"], 5);
    assert_eq!(record["verdict"], "INCONCLUSIVE");
    let _ = fs::remove_file(result_path);
}

#[test]
fn scan_register_rejects_unit_mismatch_before_icp_and_names_both_diagonals() {
    let (mesh, points) = box_nominal();
    let metres: Vec<[f64; 3]> = points
        .iter()
        .map(|p| [p[0] / 1000., p[1] / 1000., p[2] / 1000.])
        .collect();
    let output = run_register("metres", &mesh, &metres, &["--json"]);
    assert_eq!(output.status.code(), Some(4));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("scan bounding-box diagonal"), "{stderr}");
    assert!(stderr.contains("nominal bounding-box diagonal"), "{stderr}");
    assert!(stderr.contains("--units-mm-per-unit"), "{stderr}");
    let output = run_register(
        "metres-scaled",
        &mesh,
        &metres,
        &["--units-mm-per-unit", "1000", "--json"],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["units_mm_per_unit"], 1000.0);
}

#[test]
fn scan_register_reports_dropped_points_and_marks_majority_rejection_inconclusive() {
    let (mesh, mut points) = box_nominal();
    let loaded_before_rejection = points.len();
    points.extend((0..loaded_before_rejection + 1).map(|_| [f64::NAN, 0.0, 0.0]));
    let output = run_register("dropped", &mesh, &points, &["--json"]);
    assert_eq!(
        output.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["verdict"], "INCONCLUSIVE");
    assert_eq!(data["declared_count"], loaded_before_rejection * 2 + 1);
    assert_eq!(data["loaded_count"], loaded_before_rejection);
    assert_eq!(data["rejected_non_finite"], loaded_before_rejection + 1);
    assert_eq!(data["invalid_e57_points"], 0);
    assert!(data["rejected_fraction"].as_f64().unwrap() > 0.5);
    let output = run_register("dropped-text", &mesh, &points, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("declared points:"), "{stdout}");
    assert!(stdout.contains("rejected non-finite:"), "{stdout}");
    assert!(stdout.contains("invalid E57 points:"), "{stdout}");
    assert!(
        stdout.contains("INCONCLUSIVE: rejected point fraction"),
        "{stdout}"
    );
}

#[test]
fn scan_register_reports_invalid_e57_points_and_refuses_unit_override() {
    let (mesh, points) = box_nominal();
    let dir = std::env::temp_dir().join(format!("scan-register-e57-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let nominal = dir.join("nominal.stl");
    let scan = dir.join("scan.e57");
    let mut stl = Vec::new();
    write_stl(&mut stl, &mesh).unwrap();
    fs::write(&nominal, stl).unwrap();
    let prototype = [
        RecordName::CartesianX,
        RecordName::CartesianY,
        RecordName::CartesianZ,
        RecordName::CartesianInvalidState,
    ]
    .into_iter()
    .map(|name| {
        let is_state = name == RecordName::CartesianInvalidState;
        Record {
            name,
            data_type: if is_state {
                RecordDataType::Integer { min: 0, max: 2 }
            } else {
                RecordDataType::Double {
                    min: None,
                    max: None,
                }
            },
        }
    })
    .collect();
    let mut writer = E57Writer::from_file(&scan, "scan register invalid count regression").unwrap();
    {
        let mut cloud = writer.add_pointcloud("scan", prototype).unwrap();
        for [x, y, z] in &points {
            cloud
                .add_point(vec![
                    RecordValue::Double(x / 1000.0),
                    RecordValue::Double(y / 1000.0),
                    RecordValue::Double(z / 1000.0),
                    RecordValue::Integer(0),
                ])
                .unwrap();
        }
        cloud
            .add_point(vec![
                RecordValue::Double(0.0),
                RecordValue::Double(0.0),
                RecordValue::Double(0.0),
                RecordValue::Integer(1),
            ])
            .unwrap();
        cloud.finalize().unwrap();
    }
    writer.finalize().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-register", "--scan"])
        .arg(&scan)
        .arg("--nominal")
        .arg(&nominal)
        .args(["--json"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["declared_count"], points.len() + 1);
    assert_eq!(data["loaded_count"], points.len());
    assert_eq!(data["invalid_e57_points"], 1);
    assert_eq!(data["rejected_non_finite"], 0);
    let override_output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-register", "--scan"])
        .arg(&scan)
        .arg("--nominal")
        .arg(&nominal)
        .args(["--units-mm-per-unit", "25.4"])
        .output()
        .unwrap();
    assert_eq!(override_output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&override_output.stderr).contains("does not apply to E57"));
    let _ = fs::remove_dir_all(dir);
}

/// Registers a synthetic scan of `box_nominal` moved by a known pose and compares it with the
/// recovered transform; returns (register JSON, deviation exit code, deviation JSON).
fn register_then_compare(
    name: &str,
    bump: bool,
) -> (serde_json::Value, Option<i32>, serde_json::Value) {
    let dir = std::env::temp_dir().join(format!("scan-chain-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (mesh, mut points) = box_nominal();
    if bump {
        // A known +0.10 mm defect: a 4 mm x 4 mm patch raised off the top face (z = 30).
        for i in 0..9 {
            for j in 0..9 {
                points.push([18. + 0.5 * f64::from(i), 8. + 0.5 * f64::from(j), 30.1]);
            }
        }
    }
    let (rotation, translation) = known_pose();
    let moved: Vec<String> = points
        .iter()
        .map(|p| {
            let q: Vec<f64> = (0..3)
                .map(|r| (0..3).map(|c| rotation[r][c] * p[c]).sum::<f64>() + translation[r])
                .collect();
            format!("{} {} {}", q[0], q[1], q[2])
        })
        .collect();
    let nominal = dir.join("nominal.stl");
    let scan = dir.join("scan.xyz");
    let mut stl = Vec::new();
    write_stl(&mut stl, &mesh).unwrap();
    fs::write(&nominal, stl).unwrap();
    fs::write(&scan, moved.join("\n")).unwrap();
    let register = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-register", "--scan"])
        .arg(&scan)
        .arg("--nominal")
        .arg(&nominal)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(
        register.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&register.stderr)
    );
    let registered: serde_json::Value = serde_json::from_slice(&register.stdout).unwrap();
    let transform = dir.join("transform.json");
    fs::write(&transform, registered["transform"].to_string()).unwrap();
    let deviation = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-deviation", "--nominal"])
        .arg(&nominal)
        .arg("--scan")
        .arg(&scan)
        .arg("--transform")
        .arg(&transform)
        .args([
            "--max-match-mm",
            "0.5",
            "--tolerance-band",
            "0.05",
            "--sampling-radius",
            "1.0",
            "--max-uncovered-percent",
            "100",
            "--json",
            "--out",
        ])
        .arg(dir.join("deviation.ply"))
        .output()
        .unwrap();
    let compared: serde_json::Value = serde_json::from_slice(&deviation.stdout).unwrap_or_else(
        |_| serde_json::json!({"stderr": String::from_utf8_lossy(&deviation.stderr)}),
    );
    let _ = fs::remove_dir_all(dir);
    (registered, deviation.status.code(), compared)
}

/// Scan pose: 3 degrees about z, then 2 degrees about x, then (1.5, -2.0, 0.7) mm.
fn known_pose() -> ([[f64; 3]; 3], [f64; 3]) {
    let (cz, sz) = (3_f64.to_radians().cos(), 3_f64.to_radians().sin());
    let (cx, sx) = (2_f64.to_radians().cos(), 2_f64.to_radians().sin());
    let rz = [[cz, -sz, 0.], [sz, cz, 0.], [0., 0., 1.]];
    let rx = [[1., 0., 0.], [0., cx, -sx], [0., sx, cx]];
    let mut r = [[0.; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            *value = (0..3).map(|k| rx[i][k] * rz[k][j]).sum();
        }
    }
    (r, [1.5, -2.0, 0.7])
}

#[test]
fn synthetic_scan_with_known_pose_and_bump_registers_then_finds_the_defect() {
    let (registered, code, compared) = register_then_compare("bump", true);
    // Recovered transform (scan -> nominal) undoes the known pose: map the scan-frame image of
    // each nominal corner back and compare (0.005 mm at 78 mm radius is ~0.004 degrees).
    let (rotation, translation) = known_pose();
    let rec_r = &registered["transform"]["rotation"];
    let rec_t = &registered["transform"]["translation_mm"];
    for corner in [
        [-50., -40., -30.],
        [50., 40., 30.],
        [50., -40., 30.],
        [-50., 40., -30.],
    ] {
        let scan: Vec<f64> = (0..3)
            .map(|r| (0..3).map(|c| rotation[r][c] * corner[c]).sum::<f64>() + translation[r])
            .collect();
        for r in 0..3 {
            let back = (0..3)
                .map(|c| rec_r[r][c].as_f64().unwrap() * scan[c])
                .sum::<f64>()
                + rec_t[r].as_f64().unwrap();
            assert!(
                (back - corner[r]).abs() < 0.005,
                "{corner:?}[{r}] -> {back}: {registered:#}"
            );
        }
    }
    // The comparison through that transform finds exactly the +0.10 mm defect.
    assert_eq!(code, Some(3), "{compared:#}");
    let clusters = compared["clusters"].as_array().unwrap();
    assert_eq!(clusters.len(), 1, "{compared:#}");
    assert_eq!(clusters[0]["point_count"], 81);
    let peak = clusters[0]["peak_deviation_mm"].as_f64().unwrap();
    assert!((peak - 0.1).abs() < 0.01, "{peak}");

    // Without the defect the same chain finds nothing and passes.
    let (_, code, compared) = register_then_compare("clean", false);
    assert_eq!(code, Some(0), "{compared:#}");
    assert!(
        compared["clusters"].as_array().unwrap().is_empty(),
        "{compared:#}"
    );
}
