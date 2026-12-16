#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{Mesh, write_stl};
use std::{fs, process::Command};

fn write_inputs(
    dir: &std::path::Path,
    mesh: &Mesh,
    points: &[[f64; 3]],
) -> (std::path::PathBuf, std::path::PathBuf) {
    let nominal = dir.join("nominal.stl");
    let scan = dir.join("scan.xyz");
    let mut stl = Vec::new();
    write_stl(&mut stl, mesh).unwrap();
    fs::write(&nominal, stl).unwrap();
    fs::write(
        &scan,
        points
            .iter()
            .map(|p| format!("{} {} {}", p[0], p[1], p[2]))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    (nominal, scan)
}

fn plate(divisions: usize) -> Mesh {
    let mut vertices = Vec::new();
    for y in 0..=divisions {
        for x in 0..=divisions {
            vertices.push([
                x as f64 * 10. / divisions as f64,
                y as f64 * 10. / divisions as f64,
                0.,
            ]);
        }
    }
    let row = divisions + 1;
    let mut faces = Vec::new();
    for y in 0..divisions {
        for x in 0..divisions {
            let a = u32::try_from(y * row + x).unwrap();
            let b = a + 1;
            let c = a + u32::try_from(row).unwrap();
            let d = c + 1;
            faces.extend([[a, b, d], [a, d, c]]);
        }
    }
    Mesh { vertices, faces }
}

#[test]
fn roadmap_deviation_acceptance_with_transform_and_point_ply() {
    let dir =
        std::env::temp_dir().join(format!("scan-deviation-acceptance-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mesh = plate(100);
    let mut points = Vec::new();
    let mut noise = 0x5eed_u32;
    for y in 0..100 {
        for x in 0..100 {
            // Remove a 1 mm × 10 mm strip, and raise a separate 1 mm² strip by 0.10 mm.
            if (40..50).contains(&x) {
                continue;
            }
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let signed_noise = (f64::from(noise >> 8) / f64::from(1_u32 << 24) - 0.5) * 0.01;
            let bump = if (20..30).contains(&x) { 0.1 } else { 0.0 };
            points.push([
                (x as f64 + 0.5) * 0.1,
                (y as f64 + 0.5) * 0.1,
                bump + signed_noise,
            ]);
        }
    }
    points.extend([[20., 20., 0.]; 5]);
    // The scan is stored in the inverse registered frame; scan-deviation must apply
    // the non-identity registration transform to recover the nominal coordinates.
    for point in &mut points {
        *point = [point[1] + 3.0, 2.0 - point[0], point[2] - 1.0];
    }
    let (nominal, scan) = write_inputs(&dir, &mesh, &points);
    let transform = dir.join("transform.json");
    fs::write(
        &transform,
        r#"{"transform":{"rotation":[[0,-1,0],[1,0,0],[0,0,1]],"translation_mm":[2,-3,1]}}"#,
    )
    .unwrap();
    let out = dir.join("deviation.ply");
    let result_file = dir.join("result.json");
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-deviation", "--nominal"])
        .arg(&nominal)
        .args(["--scan"])
        .arg(&scan)
        .args(["--transform"])
        .arg(&transform)
        .args([
            "--max-match-mm",
            "0.2",
            "--tolerance-band",
            "0.05",
            "--sampling-radius",
            "0.1",
            "--out",
        ])
        .arg(&out)
        .args(["--json", "--result-json"])
        .arg(&result_file)
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data["matched"], 9000);
    assert_eq!(data["unmatched"], 5);
    assert!(data["p99_mm"].as_f64().unwrap() >= 0.095, "{data:#}");
    assert_eq!(data["clusters"].as_array().unwrap().len(), 1, "{data:#}");
    assert_eq!(data["clusters"][0]["point_count"], 1000);
    assert!(
        data["clusters"][0]["peak_deviation_mm"]
            .as_f64()
            .unwrap()
            .is_sign_positive()
    );
    let uncovered = data["uncovered_area_mm2"].as_f64().unwrap();
    assert!(
        (7.0..=11.0).contains(&uncovered),
        "uncovered area {uncovered} mm²"
    );
    let ply = fs::read_to_string(&out).unwrap();
    assert!(ply.starts_with("ply\nformat ascii 1.0\nelement vertex 9005\n"));
    assert!(ply.contains("property int face_id\nproperty double deviation_mm\nproperty uchar red\nproperty uchar green\nproperty uchar blue\n"));
    let rows: Vec<_> = ply
        .lines()
        .skip_while(|line| *line != "end_header")
        .skip(1)
        .collect();
    assert_eq!(rows.len(), 9005);
    assert!(rows.iter().all(|row| row.split_whitespace().count() == 8));
    assert_eq!(
        rows.iter()
            .filter(|row| row
                .split_whitespace()
                .nth(4)
                .unwrap()
                .parse::<f64>()
                .unwrap()
                .abs()
                > 0.05)
            .count(),
        1000,
        "exactly the 10 mm² bump is flagged"
    );
    let records: serde_json::Value =
        serde_json::from_slice(&fs::read(result_file).unwrap()).unwrap();
    assert_eq!(records["records"][0]["evidence_class"], "MEASURED");
    assert_eq!(
        records["records"][0]["resolve"]["minimum_match_fraction"],
        0.5
    );
    assert!(records["records"][0]["resolve"].get("points").is_none());
    assert!(
        records["records"][0]["derived_from"]["geometry"][0]["sha256"]
            .as_str()
            .unwrap()
            .len()
            == 64
    );
    assert_eq!(
        records["records"][0]["resolve"]["sidecar"]["path"],
        out.display().to_string()
    );
    assert!(
        records["records"][0]["resolve"]["sidecar"]["sha256"]
            .as_str()
            .unwrap()
            .len()
            == 64
    );
    let scale = &records["records"][0]["resolve"]["colour_scale"];
    assert_eq!(
        scale["min_mm"].as_f64(),
        Some(-scale["max_mm"].as_f64().unwrap())
    );
    assert!(scale["max_mm"].as_f64().unwrap() >= 0.1);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn deviation_sample_limit_is_reported_as_sampled_evidence() {
    let dir = std::env::temp_dir().join(format!("scan-deviation-sample-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (nominal, scan) = write_inputs(&dir, &plate(1), &[[2.5, 2.5, 0.0], [7.5, 7.5, 0.0]]);
    let result_file = dir.join("result.json");
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-deviation", "--nominal"])
        .arg(&nominal)
        .args(["--scan"])
        .arg(&scan)
        .args([
            "--max-match-mm",
            "0.2",
            "--tolerance-band",
            "0.1",
            "--sampling-radius",
            "0.1",
            "--sample-points",
            "1",
            "--out",
        ])
        .arg(dir.join("deviation.ply"))
        .args(["--json", "--result-json"])
        .arg(&result_file)
        .output()
        .unwrap();
    assert!(matches!(result.status.code(), Some(0 | 3 | 5)));
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(result_file).unwrap()).unwrap();
    assert_eq!(record["records"][0]["evidence_class"], "SAMPLED");
    assert_eq!(record["records"][0]["resolve"]["loaded_points"], 2);
    assert_eq!(record["records"][0]["resolve"]["analyzed_points"], 1);
    assert_eq!(
        record["records"][0]["resolve"]["sampling_resolution"]["sample_count"],
        1
    );
    assert_eq!(
        record["records"][0]["resolve"]["sampling_resolution"]["unit"],
        "points"
    );
    assert_eq!(
        record["records"][0]["resolve"]["sampling_resolution"]["population_count"],
        2
    );
}

#[test]
fn zero_deviation_sample_limit_is_a_usage_error() {
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args([
            "scan-deviation",
            "--nominal",
            "missing.stl",
            "--scan",
            "missing.xyz",
            "--max-match-mm",
            "1",
            "--tolerance-band",
            "0.1",
            "--sample-points",
            "0",
            "--out",
            "missing.ply",
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(4));
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("--sample-points must be greater than zero")
    );
}

#[test]
fn fail_precedes_low_coverage_inconclusive() {
    let dir = std::env::temp_dir().join(format!("scan-deviation-fail-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [10., 0., 0.], [0., 10., 0.]],
        faces: vec![[0, 1, 2]],
    };
    let (nominal, scan) = write_inputs(
        &dir,
        &mesh,
        &[
            [1., 1., 0.2],
            [2., 1., -0.2],
            [3., 1., 0.],
            [30., 30., 0.],
            [40., 40., 0.],
            [50., 50., 0.],
            [60., 60., 0.],
        ],
    );
    let out = dir.join("map.ply");
    let result_file = dir.join("result.json");
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-deviation", "--nominal"])
        .arg(&nominal)
        .args(["--scan"])
        .arg(&scan)
        .args(["--max-match-mm", "0.5", "--tolerance-band", "0.1", "--out"])
        .arg(&out)
        .args(["--json", "--result-json"])
        .arg(&result_file)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(3));
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data["matched"], 3);
    assert_eq!(data["unmatched"], 4);
    let ply = fs::read_to_string(&out).unwrap();
    let rows: Vec<Vec<&str>> = ply
        .lines()
        .skip_while(|line| *line != "end_header")
        .skip(1)
        .map(|line| line.split_whitespace().collect())
        .collect();
    assert_eq!(rows[0][3].parse::<i64>().unwrap(), 0);
    assert_eq!(&rows[0][5..], ["255", "0", "0"]);
    assert_eq!(&rows[1][5..], ["0", "0", "255"]);
    assert_eq!(&rows[2][5..], ["255", "255", "255"]);
    assert_eq!(rows[3][3].parse::<i64>().unwrap(), -1);
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(result_file).unwrap()).unwrap();
    assert_eq!(record["records"][0]["verdict"], "FAIL");
    assert!(record["records"][0]["resolve"].get("points").is_none());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn zero_matches_are_inconclusive_and_not_pass() {
    let dir = std::env::temp_dir().join(format!("scan-deviation-empty-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [10., 0., 0.], [0., 10., 0.]],
        faces: vec![[0, 1, 2]],
    };
    let (nominal, scan) = write_inputs(&dir, &mesh, &[[30., 30., 0.], [40., 40., 0.]]);
    let out = dir.join("map.ply");
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-deviation", "--nominal"])
        .arg(&nominal)
        .args(["--scan"])
        .arg(&scan)
        .args(["--max-match-mm", "0.5", "--tolerance-band", "0.1", "--out"])
        .arg(&out)
        .args(["--json"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(5));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()["matched"],
        0
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn less_than_half_matched_without_flags_is_inconclusive() {
    let dir = std::env::temp_dir().join(format!(
        "scan-deviation-low-coverage-{}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [10., 0., 0.], [0., 10., 0.]],
        faces: vec![[0, 1, 2]],
    };
    let (nominal, scan) =
        write_inputs(&dir, &mesh, &[[1., 1., 0.], [30., 30., 0.], [40., 40., 0.]]);
    let out = dir.join("map.ply");
    let result_file = dir.join("result.json");
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-deviation", "--nominal"])
        .arg(&nominal)
        .args(["--scan"])
        .arg(&scan)
        .args(["--max-match-mm", "0.5", "--tolerance-band", "0.1", "--out"])
        .arg(&out)
        .args(["--json", "--result-json"])
        .arg(&result_file)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(5));
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        (data["matched"].as_u64(), data["unmatched"].as_u64()),
        (Some(1), Some(2))
    );
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(result_file).unwrap()).unwrap();
    assert_eq!(record["records"][0]["verdict"], "INCONCLUSIVE");
    let _ = fs::remove_dir_all(dir);
}
