use std::{fs, path::PathBuf, process::Command};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn closed_stl_can_be_exported_as_step_and_checked_against_the_original()
-> Result<(), Box<dyn std::error::Error>> {
    let id = scad_core::unique_suffix();
    let scratch =
        Scratch(std::env::temp_dir().join(format!("scad-step-{}-{id}", std::process::id())));
    fs::create_dir(&scratch.0)?;
    let stl = scratch.0.join("part.stl");
    let step = scratch.0.join("part.step");
    fs::write(
        &stl,
        "solid part
facet normal 0 0 -1
outer loop
vertex 0 0 0
vertex 0 1 0
vertex 1 0 0
endloop
endfacet
facet normal 0 -1 0
outer loop
vertex 0 0 0
vertex 1 0 0
vertex 0 0 1
endloop
endfacet
facet normal -1 0 0
outer loop
vertex 0 0 0
vertex 0 0 1
vertex 0 1 0
endloop
endfacet
facet normal 1 1 1
outer loop
vertex 1 0 0
vertex 0 1 0
vertex 0 0 1
endloop
endfacet
endsolid part
",
    )?;
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let export = Command::new(binary)
        .arg("export-step")
        .arg("--stl")
        .arg(&stl)
        .arg("--output")
        .arg(&step)
        .output()?;
    assert!(
        export.status.success(),
        "{}",
        String::from_utf8_lossy(&export.stderr)
    );
    assert!(fs::read_to_string(&step)?.starts_with("ISO-10303-21;"));
    let check = Command::new(binary)
        .arg("check-step")
        .arg("--step")
        .arg(&step)
        .arg("--stl")
        .arg(&stl)
        .output()?;
    assert!(
        check.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    let imported = scratch.0.join("imported.stl");
    let import = Command::new(binary)
        .arg("import-step")
        .arg("--step")
        .arg(&step)
        .arg("--output")
        .arg(&imported)
        .output()?;
    assert!(
        import.status.success(),
        "{}",
        String::from_utf8_lossy(&import.stderr)
    );
    let recheck = Command::new(binary)
        .arg("check-step")
        .arg("--step")
        .arg(&step)
        .arg("--stl")
        .arg(&imported)
        .output()?;
    assert!(
        recheck.status.success(),
        "{}",
        String::from_utf8_lossy(&recheck.stdout)
    );
    Ok(())
}

// CADEngBench (BenchCAD-derived, CC-BY-4.0) solids that the native reader cannot prove:
// 000333 has B-spline pcurves on cylinders (unsupported), 000522 tessellates open.
#[cfg(not(feature = "occt"))]
#[test]
fn valid_step_the_native_reader_cannot_prove_is_not_checked_not_fail()
-> Result<(), Box<dyn std::error::Error>> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, reason) in [
        (
            "cadengbench_000333_unsupported.step",
            "unsupported surface/entity",
        ),
        ("cadengbench_000522_unproven.step", "STEP failed proof"),
    ] {
        let id = scad_core::unique_suffix();
        let output =
            std::env::temp_dir().join(format!("scad-import-{}-{id}.stl", std::process::id()));
        let run = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .arg("import-step")
            .arg("--step")
            .arg(fixtures.join(name))
            .arg("--output")
            .arg(&output)
            .output()?;
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(2), "{name}: {stderr}");
        assert!(
            stderr.contains("NOT CHECKED") && stderr.contains(reason),
            "{name}: {stderr}"
        );
        assert!(!output.exists(), "{name}: no STL for an unproven import");
    }
    Ok(())
}

#[test]
fn import_step_json_reports_parts_in_assembly_coordinates_and_rejects_missing_product()
-> Result<(), Box<dyn std::error::Error>> {
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-json-{id}")));
    fs::create_dir(&scratch.0)?;
    let fixture = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/step/ap214-two-part-assembly.step"),
    )?;
    let input = scratch.0.join("assembly.step");
    let output = scratch.0.join("assembly.stl");
    fs::write(&input, &fixture)?;
    let imported = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("import-step")
        .arg("--step")
        .arg(&input)
        .arg("--output")
        .arg(&output)
        .arg("--json")
        .output()?;
    assert_eq!(
        imported.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&imported.stdout)?;
    let parts = json["parts"].as_array().expect("parts array");
    assert_eq!(parts.len(), 2);
    let names = parts
        .iter()
        .filter_map(|part| part["product_name"].as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names, ["Assembly Part A", "Assembly Part B"].into());
    let measured_volume = parts
        .iter()
        .map(|part| part["volume"].as_f64().expect("measured volume"))
        .sum::<f64>();
    assert!(
        (measured_volume - 960.0).abs() < 1.0e-9,
        "volume={measured_volume}"
    );
    let part_a = parts
        .iter()
        .find(|part| part["product_name"] == "Assembly Part A")
        .ok_or_else(|| std::io::Error::other("part A is absent"))?;
    let part_b = parts
        .iter()
        .find(|part| part["product_name"] == "Assembly Part B")
        .ok_or_else(|| std::io::Error::other("part B is absent"))?;
    assert!((json_number(&part_a["volume"])? - 480.0).abs() < 1.0e-9);
    assert!((json_number(&part_b["volume"])? - 480.0).abs() < 1.0e-9);
    assert_bbox_close(&part_a["bbox"], [[0.0, 0.0, 0.0], [10.0, 8.0, 6.0]])?;
    assert_eq!(part_a["instance_id"], "1");
    assert_eq!(part_b["instance_id"], "2");
    assert_transform(
        &part_a["transform"],
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    )?;
    // Rz(90°) maps the 10 x 8 x 6 mm box to an 8 x 10 x 6 mm box,
    // anchored at the occurrence translation (20, 10, 0) mm.
    assert_bbox_close(&part_b["bbox"], [[12.0, 10.0, 0.0], [20.0, 20.0, 6.0]])?;
    assert_transform(
        &part_b["transform"],
        [
            [0.0, -1.0, 0.0, 20.0],
            [1.0, 0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    )?;
    for part in parts {
        assert!(
            part["product_name"]
                .as_str()
                .is_some_and(|name| !name.is_empty())
        );
        assert!(part["product_id"].as_u64().is_some());
        assert!(
            part["instance_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );
        assert_eq!(part["transform"].as_array().map(Vec::len), Some(3));
        assert!(part["volume"].as_f64().is_some_and(|volume| volume > 0.0));
        assert_eq!(part["bbox"].as_array().map(Vec::len), Some(2));
    }

    let broken = fixture.replace(
        "#493 = NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','','',#5,#380,$);",
        "#493 = NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','','',#5,#999999,$);",
    );
    assert_ne!(broken, fixture, "fixture occurrence anchor must exist");
    fs::write(&input, broken)?;
    let rejected = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("import-step")
        .arg("--step")
        .arg(&input)
        .arg("--output")
        .arg(scratch.0.join("broken.stl"))
        .output()?;
    assert_eq!(
        rejected.status.code(),
        Some(4),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("missing product definition"));
    Ok(())
}

fn assert_bbox_close(
    actual: &serde_json::Value,
    expected: [[f64; 3]; 2],
) -> Result<(), Box<dyn std::error::Error>> {
    let bounds = actual
        .as_array()
        .ok_or_else(|| std::io::Error::other("bbox bounds are absent"))?;
    assert_eq!(bounds.len(), 2);
    for (actual_row, expected_row) in bounds.iter().zip(expected) {
        let actual_row = actual_row
            .as_array()
            .ok_or_else(|| std::io::Error::other("bbox row is absent"))?;
        for (actual_value, expected_value) in actual_row.iter().zip(expected_row) {
            let actual_value = json_number(actual_value)?;
            assert!(
                (actual_value - expected_value).abs() < 1.0e-9,
                "bbox value {} differs from {expected_value}",
                actual_value
            );
        }
    }
    Ok(())
}

fn json_number(value: &serde_json::Value) -> Result<f64, Box<dyn std::error::Error>> {
    value
        .as_f64()
        .ok_or_else(|| std::io::Error::other("expected a JSON number").into())
}

fn assert_transform(
    actual: &serde_json::Value,
    expected: [[f64; 4]; 3],
) -> Result<(), Box<dyn std::error::Error>> {
    let rows = actual
        .as_array()
        .ok_or_else(|| std::io::Error::other("4x3 transform is absent"))?;
    assert_eq!(rows.len(), 3);
    for (row, expected_row) in rows.iter().zip(expected) {
        let row = row
            .as_array()
            .ok_or_else(|| std::io::Error::other("transform row is absent"))?;
        assert_eq!(row.len(), 4);
        for (value, expected_value) in row.iter().zip(expected_row) {
            assert!((json_number(value)? - expected_value).abs() < 1.0e-9);
        }
    }
    Ok(())
}

#[test]
fn import_step_checks_geometric_validation_properties() -> Result<(), Box<dyn std::error::Error>> {
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-gvp-{id}")));
    fs::create_dir(&scratch.0)?;
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let base = scratch.0.join("base.step");
    let export = Command::new(binary)
        .args(["export-step", "--output"])
        .arg(&base)
        .args(["--box-mm", "10", "10", "10"])
        .output()?;
    assert!(
        export.status.success(),
        "{}",
        String::from_utf8_lossy(&export.stderr)
    );
    let base_text = fs::read_to_string(&base)?;
    let end = base_text.rfind("ENDSEC;").expect("DATA ENDSEC");
    let properties = "#900001=PROPERTY_DEFINITION('geometric validation property','volume',#1);\n#900002=PROPERTY_DEFINITION_REPRESENTATION(#900001,#900003);\n#900003=REPRESENTATION('volume',(#900004),#1);\n#900004=MEASURE_REPRESENTATION_ITEM('volume',VOLUME_MEASURE(1000.));\n#900005=PROPERTY_DEFINITION('geometric validation property','surface area',#1);\n#900006=PROPERTY_DEFINITION_REPRESENTATION(#900005,#900007);\n#900007=REPRESENTATION('surface area',(#900008),#1);\n#900008=MEASURE_REPRESENTATION_ITEM('area',AREA_MEASURE(600.));\n#900009=PROPERTY_DEFINITION('geometric validation property','centroid',#1);\n#900010=PROPERTY_DEFINITION_REPRESENTATION(#900009,#900011);\n#900011=REPRESENTATION('centroid',(#900012),#1);\n#900012=CARTESIAN_POINT('',(5.,5.,5.));\n";
    let correct = scratch.0.join("correct.step");
    let mut correct_text = base_text.clone();
    correct_text.insert_str(end, properties);
    fs::write(&correct, correct_text)?;
    let result = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&correct)
        .args(["--output"])
        .arg(scratch.0.join("correct.stl"))
        .output()?;
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(stdout.contains("PASS gvp volume"), "{stdout}");
    assert!(stdout.contains("PASS gvp area"), "{stdout}");
    assert!(stdout.contains("PASS gvp centroid"), "{stdout}");

    let wrong = scratch.0.join("wrong.step");
    let mut wrong_text = base_text.clone();
    // Missing area/centroid declarations must not hide a volume FAIL.
    let volume_only = properties
        .split("#900005=")
        .next()
        .expect("volume declaration");
    wrong_text.insert_str(end, &volume_only.replace("1000.", "1050."));
    fs::write(&wrong, wrong_text)?;
    let result = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&wrong)
        .args(["--output"])
        .arg(scratch.0.join("wrong.stl"))
        .output()?;
    assert_eq!(
        result.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("FAIL gvp volume"));

    let shifted = scratch.0.join("shifted.step");
    let mut shifted_text = base_text.clone();
    shifted_text.insert_str(end, &properties.replace("(5.,5.,5.)", "(6.,5.,5.)"));
    fs::write(&shifted, shifted_text)?;
    let result = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&shifted)
        .args(["--output"])
        .arg(scratch.0.join("shifted.stl"))
        .output()?;
    assert_eq!(
        result.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("FAIL gvp centroid"));

    let no_gvp = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&base)
        .args(["--output"])
        .arg(scratch.0.join("no-gvp.stl"))
        .output()?;
    assert_eq!(
        no_gvp.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&no_gvp.stderr)
    );
    assert!(String::from_utf8_lossy(&no_gvp.stdout).contains("NOT CHECKED gvp"));
    Ok(())
}
