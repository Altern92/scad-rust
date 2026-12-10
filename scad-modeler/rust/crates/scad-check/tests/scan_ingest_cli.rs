#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use e57::{E57Writer, Record, RecordDataType, RecordName, RecordValue};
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
