#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use e57::{
    E57Writer, Quaternion, Record, RecordDataType, RecordName, RecordValue, Transform, Translation,
};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("scan-info-cli-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(path: &PathBuf) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("scan-info")
        .arg(path)
        .output()
        .unwrap()
}

fn write_e57(path: &PathBuf, points_xyz: &[[f64; 3]], quaternion: Option<[f64; 4]>) {
    let prototype = [
        RecordName::CartesianX,
        RecordName::CartesianY,
        RecordName::CartesianZ,
    ]
    .into_iter()
    .map(|name| Record {
        name,
        data_type: RecordDataType::Double {
            min: None,
            max: None,
        },
    })
    .collect();
    let mut writer = E57Writer::from_file(path, "scan audit regression").unwrap();
    {
        let mut points = writer.add_pointcloud("scan", prototype).unwrap();
        if let Some([w, x, y, z]) = quaternion {
            points.set_transform(Some(Transform {
                rotation: Quaternion { w, x, y, z },
                translation: Translation {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
            }));
        }
        for [x, y, z] in points_xyz {
            points
                .add_point(vec![
                    RecordValue::Double(*x),
                    RecordValue::Double(*y),
                    RecordValue::Double(*z),
                ])
                .unwrap();
        }
        points.finalize().unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn declared_vs_read_vertex_count_failure_reaches_cli_usage_exit() {
    let scratch = Scratch::new();
    let path = scratch.file("wrong.ply");
    fs::write(&path, "ply\nformat ascii 1.0\nelement vertex 6\nproperty double x\nproperty double y\nproperty double z\nend_header\n1 2 3\n4 5 6\n7 8 9\n10 11 12\n13 14 15\n").unwrap();
    let output = run(&path);
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr).contains("count"));
}

#[test]
fn malformed_ply_header_is_not_success() {
    let scratch = Scratch::new();
    let path = scratch.file("corrupt.ply");
    fs::write(&path, "ply\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nend_header\n1 2 3\n").unwrap();
    let output = run(&path);
    assert_eq!(output.status.code(), Some(4));
}

#[test]
fn scan_info_names_rejected_xyz_normals_as_extra_columns() {
    let scratch = Scratch::new();
    let path = scratch.file("rgb.xyz");
    fs::write(&path, "1 2 3 255 0 0\n").unwrap();
    let output = run(&path);
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("extra columns, not normals"));
}

#[test]
fn truncated_e57_is_not_success() {
    let scratch = Scratch::new();
    let full_path = scratch.file("full.e57");
    let mut writer = E57Writer::from_file(&full_path, "cli-truncated-test").unwrap();
    let prototype = [
        RecordName::CartesianX,
        RecordName::CartesianY,
        RecordName::CartesianZ,
    ]
    .into_iter()
    .map(|name| Record {
        name,
        data_type: RecordDataType::Double {
            min: None,
            max: None,
        },
    })
    .collect();
    {
        let mut points = writer.add_pointcloud("scan", prototype).unwrap();
        points
            .add_point(vec![
                RecordValue::Double(1.0),
                RecordValue::Double(2.0),
                RecordValue::Double(3.0),
            ])
            .unwrap();
        points.finalize().unwrap();
    }
    writer.finalize().unwrap();
    assert_eq!(run(&full_path).status.code(), Some(0));
    let scaled = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-info", "--units-mm-per-unit", "25.4"])
        .arg(&full_path)
        .output()
        .unwrap();
    assert_eq!(
        scaled.status.code(),
        Some(4),
        "E57 is metres; a unit override must be refused"
    );
    let complete = fs::read(&full_path).unwrap();
    assert!(complete.len() > 2);
    let path = scratch.file("truncated.e57");
    fs::write(&path, &complete[..complete.len() / 2]).unwrap();
    let output = run(&path);
    assert_eq!(output.status.code(), Some(4));
}

#[test]
fn json_cli_reports_scaled_bounds_and_scan_counts() {
    let scratch = Scratch::new();
    let path = scratch.file("points.xyz");
    fs::write(&path, "1 2 3\n4 5 6\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("scan-info")
        .arg(&path)
        .args(["--units-mm-per-unit", "2.5", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["declared_count"], serde_json::Value::Null);
    assert_eq!(result["loaded_count"], 2);
    assert_eq!(result["units_mm_per_unit"], 2.5);
    assert_eq!(
        result["bounding_box_mm"]["min"],
        serde_json::json!([2.5, 5.0, 7.5])
    );
}

#[test]
fn scan_info_pass_writes_done_verdict_to_result_json() {
    let scratch = Scratch::new();
    let path = scratch.file("points.xyz");
    let result_path = scratch.file("result.json");
    fs::write(&path, "1 2 3\n4 5 6\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("scan-info")
        .arg(&path)
        .arg("--result-json")
        .arg(&result_path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap();
    assert_eq!(record["command"], "scan-info");
    assert_eq!(record["exit_code"], 0);
    assert_eq!(record["verdict"], "PASS");
}

#[test]
fn e57_non_unit_and_zero_pose_quaternions_are_usage_errors() {
    let scratch = Scratch::new();
    for (name, quaternion) in [
        ("nonunit.e57", [2.0, 0.0, 0.0, 0.0]),
        ("zero.e57", [0.0, 0.0, 0.0, 0.0]),
    ] {
        let path = scratch.file(name);
        write_e57(
            &path,
            &[[1.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 3.0]],
            Some(quaternion),
        );
        let output = run(&path);
        assert_eq!(
            output.status.code(),
            Some(4),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("quaternion"));
    }
}

#[test]
fn e57_overflow_after_metre_to_millimetre_scaling_is_counted_non_finite() {
    let scratch = Scratch::new();
    let path = scratch.file("overflow.e57");
    write_e57(
        &path,
        &[[1.0, 0.0, 0.0], [1e306, 2.0, 0.0], [0.0, 0.0, 3.0]],
        None,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("scan-info")
        .arg("--json")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["declared_count"], 3);
    assert_eq!(data["loaded_count"], 2);
    assert_eq!(data["rejected_non_finite"], 1);
}
