use std::{fs, path::PathBuf, process::Command};

#[allow(clippy::panic)]
fn stl(name: &str, body: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("scad-voxel-{name}-{}.stl", std::process::id()));
    if let Err(error) = fs::write(&path, body) {
        panic!("failed to write test STL {}: {error}", path.display());
    }
    path
}

fn cube(size: f64) -> String {
    let v = [
        [0.0, 0.0, 0.0],
        [size, 0.0, 0.0],
        [size, size, 0.0],
        [0.0, size, 0.0],
        [0.0, 0.0, size],
        [size, 0.0, size],
        [size, size, size],
        [0.0, size, size],
    ];
    let faces = [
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
    let mut out = String::from("solid cube\n");
    for face in faces {
        out.push_str("facet normal 0 0 0\nouter loop\n");
        for index in face {
            let p = v[index];
            out.push_str(&format!("vertex {} {} {}\n", p[0], p[1], p[2]));
        }
        out.push_str("endloop\nendfacet\n");
    }
    out.push_str("endsolid cube\n");
    out
}

#[test]
fn voxel_audit_cli_reports_open_mesh_as_not_checked_exit_two() {
    let path = stl(
        "open",
        "solid open\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid open\n",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["voxel-audit", path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = fs::remove_file(path);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stdout).contains("not closed"));
}

#[test]
fn voxel_audit_cli_grid_limit_names_fitting_pitch() {
    let path = stl("large-cube", &cube(100.0));
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["voxel-audit", path.to_str().unwrap(), "--pitch", "0.001"])
        .output()
        .unwrap();
    let _ = fs::remove_file(path);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout.contains("pitch at least"), "{stdout}");
}

#[test]
fn voxel_audit_100mm_cube_preflight_times_at_half_and_point_two_mm() {
    let path = stl("timed-cube", &cube(100.0));
    for pitch in ["0.5", "0.2"] {
        let start = std::time::Instant::now();
        let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["voxel-audit", path.to_str().unwrap(), "--pitch", pitch])
            .output()
            .unwrap();
        let elapsed = start.elapsed();
        eprintln!(
            "100 mm cube pitch {pitch} mm grid preflight: {elapsed:?}; exit {:?}",
            output.status.code()
        );
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stdout).contains("pitch at least"));
    }
    let _ = fs::remove_file(path);
}

#[test]
fn voxel_audit_cli_emits_sampled_record_and_optional_data() {
    let mesh = stl("record-cube", &cube(1.0));
    let result =
        std::env::temp_dir().join(format!("scad-voxel-result-{}.json", std::process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args([
            "voxel-audit",
            mesh.to_str().unwrap(),
            "--pitch",
            "0.5",
            "--result-json",
        ])
        .arg(&result)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let document: serde_json::Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
    let _ = fs::remove_file(mesh);
    let _ = fs::remove_file(result);
    assert!(document["data"]["voxel_audit"].is_array());
    assert_eq!(document["records"][0]["evidence_class"], "SAMPLED");
    assert_eq!(document["records"][0]["verdict"], "ADVISORY");
    assert!(
        document["records"][0]["derived_from"]["solver"]
            .as_str()
            .unwrap()
            .contains("scanline")
    );
    assert!(document["records"][0]["measured"]["uncertainty"].is_object());
    // AC-R72.1 (owner decision 2026-12-15): the voxel pitch is reported as the location
    // resolution (grid-centre covering radius sqrt(3) * pitch); it does not bound volume error.
    assert_eq!(
        document["records"][0]["resolve"]["min_detectable_mm"],
        serde_json::json!(3.0_f64.sqrt() * 0.5)
    );
    assert!(
        document["records"][0]["resolve"]["volume_claim"]
            .as_str()
            .unwrap()
            .contains("pitch does not bound volume error")
    );
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let errors: Vec<_> = validator.iter_errors(&document).collect();
    assert!(
        errors.is_empty(),
        "schema errors: {errors:#?}\n{document:#}"
    );
}

#[test]
fn voxel_audit_cli_records_location_resolution_at_two_pitches() {
    let mesh = stl("resolution-cube", &cube(1.0));
    for pitch in [0.5_f64, 0.25] {
        let result = std::env::temp_dir().join(format!(
            "scad-voxel-resolution-{}-{pitch}.json",
            std::process::id()
        ));
        let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["voxel-audit", mesh.to_str().unwrap(), "--pitch"])
            .arg(pitch.to_string())
            .arg("--result-json")
            .arg(&result)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let document: serde_json::Value =
            serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
        let _ = fs::remove_file(result);
        // The record expresses location resolution in millimetres as the grid-centre
        // covering radius; the measured uncertainty remains a separate volume interval.
        assert_eq!(
            document["records"][0]["resolve"]["min_detectable_mm"],
            serde_json::json!(3.0_f64.sqrt() * pitch)
        );
        assert_eq!(document["records"][0]["measured"]["unit"], "mm^3");
    }
    let _ = fs::remove_file(mesh);
}

/// A closed box with an inward-facing inner box: one enclosed cavity.
fn hollow_box() -> String {
    let shell = |origin: f64, size: f64, inward: bool| -> String {
        let body = cube(size);
        body.lines()
            .filter_map(|line| {
                let rest = line.strip_prefix("vertex ")?;
                let p: Vec<f64> = rest.split(' ').map(|v| v.parse().unwrap_or(0.0)).collect();
                Some(format!(
                    "vertex {} {} {}",
                    p[0] + origin,
                    p[1] + origin,
                    p[2] + origin
                ))
            })
            .collect::<Vec<_>>()
            .chunks(3)
            .map(|tri| {
                let tri = if inward {
                    [&tri[0], &tri[2], &tri[1]]
                } else {
                    [&tri[0], &tri[1], &tri[2]]
                };
                format!(
                    "facet normal 0 0 0\nouter loop\n{}\n{}\n{}\nendloop\nendfacet\n",
                    tri[0], tri[1], tri[2]
                )
            })
            .collect()
    };
    format!(
        "solid hollow\n{}{}endsolid hollow\n",
        shell(0.0, 10.0, false),
        shell(3.0, 4.0, true)
    )
}

#[test]
fn voxel_audit_cavity_result_validates_against_the_result_schema() {
    let mesh = stl("hollow", &hollow_box());
    let result =
        std::env::temp_dir().join(format!("scad-voxel-hollow-{}.json", std::process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args([
            "voxel-audit",
            mesh.to_str().unwrap(),
            "--pitch",
            "0.5",
            "--result-json",
        ])
        .arg(&result)
        .output()
        .unwrap();
    let document: serde_json::Value =
        serde_json::from_slice(&fs::read(&result).unwrap_or_default()).unwrap_or_default();
    let _ = fs::remove_file(mesh);
    let _ = fs::remove_file(result);
    let cavities = &document["data"]["voxel_audit"][0]["cavities"];
    assert!(
        cavities.as_array().is_some_and(|c| !c.is_empty()),
        "no cavity found: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(&document)
        .map(|e| e.to_string())
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
}
