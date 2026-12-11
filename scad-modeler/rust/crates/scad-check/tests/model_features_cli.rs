#![allow(clippy::unwrap_used)]

use std::{fs, process::Command};

#[test]
fn model_json_lists_declared_feature_ids_and_geometry() {
    let project = std::env::temp_dir().join(format!(
        "model-cli-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(project.join("parts")).unwrap();
    fs::write(
        project.join("parts/plate.scad"),
        "// EXPECTED_HOLE: [1, 2, 0, Z, 4, 8]\ncube(1);\n",
    )
    .unwrap();
    fs::write(
        project.join("drawing.json"),
        r#"{"parts":{"plate":{"datums":{"A":"+Z"}}}}"#,
    )
    .unwrap();
    fs::write(
        project.join("parts/plate.step"),
        "#1=DATUM('',#9,.F.,'B');\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["model", "--project-dir"])
        .arg(&project)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let feature = value["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|feature| feature["kind"] == "Hole")
        .unwrap();
    assert_eq!(feature["kind"], "Hole");
    assert_eq!(feature["origin"], "Declared");
    assert_eq!(feature["origins"], serde_json::json!(["Declared"]));
    assert_eq!(feature["part"], "plate");
    assert_eq!(feature["geometry"]["diameter_mm"], 4.0);
    assert!(
        feature["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("plate:hole:"))
    );
    let datum = value["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|feature| feature["kind"] == "Datum")
        .unwrap();
    assert_eq!(datum["id"], "plate:datum:A");
    assert_eq!(datum["kind"], "Datum");
    assert_eq!(datum["origin"], "Declared");
    assert_eq!(datum["origins"], serde_json::json!(["Declared"]));
    let imported = value["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|feature| feature["id"] == "plate:datum:B")
        .unwrap();
    assert_eq!(imported["kind"], "Datum");
    assert_eq!(imported["origin"], "Imported");
    assert_eq!(imported["origins"], serde_json::json!(["Imported"]));
    fs::remove_dir_all(project).unwrap();
}
