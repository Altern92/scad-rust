use std::{fs, path::PathBuf, process::Command};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn mm_step_ignores_metre_used_only_by_density_unit() -> Result<(), Box<dyn std::error::Error>> {
    let Some(openscad) = openscad_or_skip("mm_step_ignores_metre_used_only_by_density_unit") else {
        return Ok(());
    };
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-density-{id}")));
    fs::create_dir(&scratch.0)?;
    let source = scratch.0.join("cube.scad");
    let stl = scratch.0.join("cube.stl");
    let step = scratch.0.join("cube.step");
    fs::write(&source, "cube([10,10,10]);\n")?;
    let openscad = Command::new(openscad)
        .args(["-o"])
        .arg(&stl)
        .arg(&source)
        .output()?;
    assert!(
        openscad.status.success(),
        "{}",
        String::from_utf8_lossy(&openscad.stderr)
    );
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let exported = Command::new(binary)
        .args(["export-step", "--stl"])
        .arg(&stl)
        .args(["--deviation-mm", "0.01", "--output"])
        .arg(&step)
        .output()?;
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let mut text = fs::read_to_string(&step)?;
    let data_end = text.rfind("ENDSEC;").expect("DATA end");
    text.insert_str(data_end,
        "#999991=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.METRE.));\n#999992=DERIVED_UNIT_ELEMENT(#999991,-3.);\n#999993=DERIVED_UNIT((#999992));\n");
    let with_density_unit = scratch.0.join("density.step");
    fs::write(&with_density_unit, text)?;
    let imported = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&with_density_unit)
        .arg("--output")
        .arg(scratch.0.join("imported.stl"))
        .output()?;
    let stdout = String::from_utf8_lossy(&imported.stdout);
    assert_eq!(
        imported.status.code(),
        Some(0),
        "{stdout}\n{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert!(
        stdout.contains("PASS gvp volume")
            && stdout.contains("PASS gvp area")
            && stdout.contains("PASS gvp centroid"),
        "{stdout}"
    );
    Ok(())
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
        .arg("--deviation-mm")
        .arg("0.01")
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
    let import_stdout = String::from_utf8_lossy(&import.stdout);
    assert!(
        import_stdout.contains("NOTE faceted export, declared deviation 0.01 mm"),
        "{import_stdout}"
    );
    assert!(import_stdout.contains("PASS gvp volume"), "{import_stdout}");
    assert!(import_stdout.contains("PASS gvp area"), "{import_stdout}");
    assert!(
        import_stdout.contains("PASS gvp centroid"),
        "{import_stdout}"
    );
    let step_text = fs::read_to_string(&step)?;
    let volume_start = step_text
        .find("VOLUME_MEASURE(")
        .expect("exported GVP volume");
    let number_start = volume_start + "VOLUME_MEASURE(".len();
    let number_end = step_text[number_start..].find(')').unwrap() + number_start;
    let volume: f64 = step_text[number_start..number_end].parse()?;
    let mut wrong_text = step_text.clone();
    wrong_text.replace_range(number_start..number_end, &format!("{:.12}", volume * 1.5));
    let wrong_step = scratch.0.join("wrong-volume.step");
    fs::write(&wrong_step, wrong_text)?;
    let wrong = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&wrong_step)
        .arg("--output")
        .arg(scratch.0.join("wrong-volume.stl"))
        .output()?;
    assert_eq!(
        wrong.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&wrong.stderr)
    );
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("FAIL gvp volume"));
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

#[cfg(not(feature = "occt"))]
#[test]
fn brep_step_export_without_occt_is_not_checked_and_writes_no_file()
-> Result<(), Box<dyn std::error::Error>> {
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-no-occt-{id}")));
    fs::create_dir(&scratch.0)?;
    let source = scratch.0.join("source.step");
    let output_path = scratch.0.join("output.step");
    fs::write(&source, "ISO-10303-21;\n")?;
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["export-step", "--step"])
        .arg(&source)
        .arg("--output")
        .arg(&output_path)
        .output()?;
    assert_eq!(
        result.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("requires a build with the occt feature")
    );
    assert!(!output_path.exists());
    Ok(())
}

#[test]
fn export_step_requires_deviation_only_for_stl() -> Result<(), Box<dyn std::error::Error>> {
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-args-{id}")));
    fs::create_dir(&scratch.0)?;
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let stl = scratch.0.join("input.stl");
    fs::write(&stl, "solid empty\nendsolid empty\n")?;
    let missing = Command::new(binary)
        .args(["export-step", "--stl"])
        .arg(&stl)
        .arg("--output")
        .arg(scratch.0.join("missing.step"))
        .output()?;
    assert_eq!(missing.status.code(), Some(4));
    let conflict = Command::new(binary)
        .args([
            "export-step",
            "--box-mm",
            "10",
            "10",
            "10",
            "--deviation-mm",
            "0.01",
            "--output",
        ])
        .arg(scratch.0.join("conflict.step"))
        .output()?;
    assert_eq!(conflict.status.code(), Some(4));

    let source = scratch.0.join("source.step");
    fs::write(&source, "ISO-10303-21;\n")?;
    for args in [
        vec![
            "--step",
            "source.step",
            "--stl",
            "input.stl",
            "--deviation-mm",
            "0.01",
        ],
        vec!["--step", "source.step", "--box-mm", "10", "10", "10"],
        vec!["--step", "source.step", "--deviation-mm", "0.01"],
    ] {
        let output = Command::new(binary)
            .arg("export-step")
            .args(args)
            .args(["--output", "conflict-step.step"])
            .current_dir(&scratch.0)
            .output()?;
        assert_eq!(
            output.status.code(),
            Some(4),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

#[test]
fn ten_mm_cube_export_writes_checked_gvp_and_faceted_metadata()
-> Result<(), Box<dyn std::error::Error>> {
    let Some(openscad) =
        openscad_or_skip("ten_mm_cube_export_writes_checked_gvp_and_faceted_metadata")
    else {
        return Ok(());
    };
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-cube-{id}")));
    fs::create_dir(&scratch.0)?;
    let source = scratch.0.join("cube.scad");
    let stl = scratch.0.join("cube.stl");
    let step = scratch.0.join("cube.step");
    fs::write(&source, "cube([10,10,10]);\n")?;
    let rendered = Command::new(openscad)
        .args(["-o"])
        .arg(&stl)
        .arg(&source)
        .output()?;
    assert!(
        rendered.status.success(),
        "{}",
        String::from_utf8_lossy(&rendered.stderr)
    );
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let exported = Command::new(binary)
        .args(["export-step", "--stl"])
        .arg(&stl)
        .args(["--deviation-mm", "0.01", "--output"])
        .arg(&step)
        .output()?;
    assert_eq!(
        exported.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let imported = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&step)
        .arg("--output")
        .arg(scratch.0.join("roundtrip.stl"))
        .output()?;
    assert_eq!(
        imported.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let stdout = String::from_utf8_lossy(&imported.stdout);
    for expected in [
        "PASS gvp volume",
        "PASS gvp area",
        "PASS gvp centroid",
        "NOTE faceted export, declared deviation 0.01 mm",
    ] {
        assert!(stdout.contains(expected), "missing {expected}: {stdout}");
    }
    let original = fs::read_to_string(&step)?;
    // CAx-IF chain: GVP attach to the PRODUCT_DEFINITION_SHAPE and volume carries an mm^3 unit.
    let shape = original
        .lines()
        .find(|line| line.contains("PRODUCT_DEFINITION_SHAPE("))
        .and_then(|line| line.split('=').next())
        .map(str::trim)
        .expect("product definition shape");
    assert!(
        original.contains(&format!(
            "PROPERTY_DEFINITION('geometric validation property','volume',{shape});"
        )),
        "GVP must reference {shape}"
    );
    assert!(original.contains("DERIVED_UNIT_ELEMENT(") && original.contains(",3.);"));
    let start = original.find("VOLUME_MEASURE(").expect("GVP volume") + "VOLUME_MEASURE(".len();
    let end = original[start..].find(')').unwrap() + start;
    let value: f64 = original[start..end].parse()?;
    let mut changed = original;
    changed.replace_range(start..end, &format!("{:.12}", value * 1.05));
    let bad = scratch.0.join("bad.step");
    fs::write(&bad, changed)?;
    let rejected = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(bad)
        .arg("--output")
        .arg(scratch.0.join("bad.stl"))
        .output()?;
    assert_eq!(
        rejected.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("FAIL gvp volume"));
    Ok(())
}

#[test]
fn inch_gvp_and_unknown_context_unit_are_reported() -> Result<(), Box<dyn std::error::Error>> {
    let Some(openscad) = openscad_or_skip("inch_gvp_and_unknown_context_unit_are_reported") else {
        return Ok(());
    };
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-inch-{id}")));
    fs::create_dir(&scratch.0)?;
    let source = scratch.0.join("cube.scad");
    let stl = scratch.0.join("cube.stl");
    let step = scratch.0.join("cube.step");
    fs::write(&source, "cube([10,10,10]);\n")?;
    let rendered = Command::new(openscad)
        .args(["-o"])
        .arg(&stl)
        .arg(&source)
        .output()?;
    assert!(
        rendered.status.success(),
        "{}",
        String::from_utf8_lossy(&rendered.stderr)
    );
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let exported = Command::new(binary)
        .args(["export-step", "--stl"])
        .arg(&stl)
        .args(["--deviation-mm", "0.01", "--output"])
        .arg(&step)
        .output()?;
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let mut inch = fs::read_to_string(&step)?;
    // Scale geometry and declared GVP independently; replace numeric fields
    // only in their STEP entities so identifiers and topology stay intact.
    inch = inch
        .lines()
        .map(|line| {
            if line.contains("= CARTESIAN_POINT(") {
                line.replace("10.0", "0.3937007874")
            } else if line.contains("VOLUME_MEASURE(") {
                line.replace("1000.000000000000", "0.0610237441")
            } else if line.contains("AREA_MEASURE(") {
                line.replace("600.000000000000", "0.9300018600")
            } else if line.contains("CARTESIAN_POINT('centre point'") {
                line.replace("5.000000000000", "0.19685039370")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let unit_line = inch
        .lines()
        .find(|line| line.contains("SI_UNIT(.MILLI.,.METRE.)") && line.contains("LENGTH_UNIT"))
        .map(str::to_owned)
        .expect("exported geometric length unit");
    let unit_id = unit_line.split('=').next().expect("unit id").trim();
    inch = inch.replace(
        &unit_line,
        &format!("{unit_id}=(LENGTH_UNIT()NAMED_UNIT(*)CONVERSION_BASED_UNIT('INCH',#999999));"),
    );
    // A real conversion factor is represented as a length measure.
    let data_end = inch.rfind("ENDSEC;").expect("DATA end");
    inch.insert_str(data_end, "#999999=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#999998);\n#999998=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.METRE.));\n");
    let inch_path = scratch.0.join("inch.step");
    fs::write(&inch_path, &inch)?;
    let run = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&inch_path)
        .arg("--output")
        .arg(scratch.0.join("inch.stl"))
        .output()?;
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{stdout}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        stdout.contains("PASS gvp volume")
            && stdout.contains("PASS gvp area")
            && stdout.contains("PASS gvp centroid"),
        "{stdout}"
    );

    let unknown = inch.replace("'INCH'", "'FURLONG'");
    let unknown_path = scratch.0.join("unknown.step");
    fs::write(&unknown_path, unknown)?;
    let unknown_stl = scratch.0.join("unknown.stl");
    let result_json = scratch.0.join("unknown-result.json");
    let run = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&unknown_path)
        .arg("--output")
        .arg(&unknown_stl)
        .args(["--result-json"])
        .arg(&result_json)
        .output()?;
    let output = format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.status.code(), Some(2), "{output}");
    assert!(
        output.contains("NOT CHECKED gvp") && output.contains("FURLONG"),
        "{output}"
    );
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("NOT CHECKED STEP import:"),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(result_json)?)?["verdict"],
        "INCONCLUSIVE"
    );
    assert!(!unknown_stl.exists(), "failed import must not write an STL");

    Ok(())
}

#[test]
fn inch_gvp_volume_five_percent_high_fails() -> Result<(), Box<dyn std::error::Error>> {
    let Some(openscad) = openscad_or_skip("inch_gvp_volume_five_percent_high_fails") else {
        return Ok(());
    };
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-inch-fail-{id}")));
    fs::create_dir(&scratch.0)?;
    let source = scratch.0.join("cube.scad");
    let stl = scratch.0.join("cube.stl");
    let step = scratch.0.join("cube.step");
    fs::write(&source, "cube([10,10,10]);\n")?;
    let openscad = Command::new(openscad)
        .args(["-o"])
        .arg(&stl)
        .arg(&source)
        .output()?;
    assert!(
        openscad.status.success(),
        "{}",
        String::from_utf8_lossy(&openscad.stderr)
    );
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let exported = Command::new(binary)
        .args(["export-step", "--stl"])
        .arg(&stl)
        .args(["--deviation-mm", "0.01", "--output"])
        .arg(&step)
        .output()?;
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let mut text = fs::read_to_string(&step)?;
    text = text
        .lines()
        .map(|line| {
            if line.contains("= CARTESIAN_POINT(") {
                line.replace("10.0", "0.3937007874")
            } else if line.contains("VOLUME_MEASURE(") {
                line.replace("1000.000000000000", "0.064074931305")
            } else if line.contains("AREA_MEASURE(") {
                line.replace("600.000000000000", "0.9300018600")
            } else if line.contains("CARTESIAN_POINT('centre point'") {
                line.replace("5.000000000000", "0.19685039370")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let unit_line = text
        .lines()
        .find(|line| line.contains("SI_UNIT(.MILLI.,.METRE.)") && line.contains("LENGTH_UNIT"))
        .map(str::to_owned)
        .expect("exported geometric length unit");
    let unit_id = unit_line.split('=').next().expect("unit id").trim();
    text = text.replace(
        &unit_line,
        &format!("{unit_id}=(LENGTH_UNIT()NAMED_UNIT(*)CONVERSION_BASED_UNIT('INCH',#999999));"),
    );
    let data_end = text.rfind("ENDSEC;").expect("DATA end");
    text.insert_str(data_end, "#999999=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#999998);\n#999998=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.METRE.));\n");
    let inch = scratch.0.join("bad-inch.step");
    fs::write(&inch, text)?;
    let rejected = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(inch)
        .arg("--output")
        .arg(scratch.0.join("bad.stl"))
        .output()?;
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert_eq!(rejected.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("FAIL gvp volume"), "{stderr}");
    Ok(())
}

#[test]
fn one_product_shape_with_two_solids_checks_combined_gvp() -> Result<(), Box<dyn std::error::Error>>
{
    let Some(openscad) = openscad_or_skip("one_product_shape_with_two_solids_checks_combined_gvp")
    else {
        return Ok(());
    };
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-multisolid-{id}")));
    fs::create_dir(&scratch.0)?;
    let source = scratch.0.join("two.scad");
    let stl = scratch.0.join("two.stl");
    let step = scratch.0.join("two.step");
    fs::write(&source, "cube(10); translate([20,0,0]) cube(5);\n")?;
    let openscad = Command::new(openscad)
        .args(["-o"])
        .arg(&stl)
        .arg(&source)
        .output()?;
    assert!(
        openscad.status.success(),
        "{}",
        String::from_utf8_lossy(&openscad.stderr)
    );
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let exported = Command::new(binary)
        .args(["export-step", "--stl"])
        .arg(&stl)
        .args(["--deviation-mm", "0.01", "--output"])
        .arg(&step)
        .output()?;
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let imported = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&step)
        .arg("--output")
        .arg(scratch.0.join("imported.stl"))
        .output()?;
    let stdout = String::from_utf8_lossy(&imported.stdout);
    assert_eq!(
        imported.status.code(),
        Some(0),
        "{stdout}\n{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert!(
        stdout.contains("PASS gvp volume") && stdout.contains("1125.000000 mm^3"),
        "{stdout}"
    );
    assert!(!stdout.contains("multi-product"), "{stdout}");
    Ok(())
}

#[test]
fn sphere_export_keeps_faceted_label_and_mesh_area() -> Result<(), Box<dyn std::error::Error>> {
    let Some(openscad) = openscad_or_skip("sphere_export_keeps_faceted_label_and_mesh_area") else {
        return Ok(());
    };
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-sphere-export-{id}")));
    fs::create_dir(&scratch.0)?;
    let source = scratch.0.join("sphere.scad");
    let stl = scratch.0.join("sphere.stl");
    let step = scratch.0.join("sphere.step");
    fs::write(&source, "$fn=24; sphere(r=5);\n")?;
    let rendered = Command::new(openscad)
        .args(["-o"])
        .arg(&stl)
        .arg(&source)
        .output()?;
    assert!(
        rendered.status.success(),
        "{}",
        String::from_utf8_lossy(&rendered.stderr)
    );
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let exported = Command::new(binary)
        .args(["export-step", "--stl"])
        .arg(&stl)
        .args(["--deviation-mm", "0.01", "--output"])
        .arg(&step)
        .output()?;
    assert_eq!(
        exported.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(&step)?;
    let start = text.find("AREA_MEASURE(").expect("GVP surface area") + "AREA_MEASURE(".len();
    let end = text[start..].find(')').unwrap() + start;
    let declared_area: f64 = text[start..end].parse()?;
    assert!(
        declared_area < 4.0 * std::f64::consts::PI * 25.0,
        "faceted mesh area {declared_area}"
    );
    let imported = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&step)
        .arg("--output")
        .arg(scratch.0.join("roundtrip.stl"))
        .output()?;
    assert_eq!(
        imported.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let stdout = String::from_utf8_lossy(&imported.stdout);
    assert!(stdout.contains("PASS gvp area"), "{stdout}");
    assert!(stdout.contains("NOTE faceted export"), "{stdout}");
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

// Truck-path exit codes; with --features occt import-step uses OCCT (covered by occt_step_cli.rs).
#[cfg(not(feature = "occt"))]
#[test]
fn l1_l2_fixtures_have_explicit_truck_exit_codes() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let temp =
        std::env::temp_dir().join(format!("scad-step-levels-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&temp)?;

    // L1: the native exporter writes a planar box and Truck proves its solid shell.
    let box_stl = temp.join("box.stl");
    let box_step = temp.join("box.step");
    fs::write(
        &box_stl,
        "solid box\nfacet normal 0 0 -1\nouter loop\nvertex 0 0 0\nvertex 0 1 0\nvertex 1 0 0\nendloop\nendfacet\nfacet normal 0 -1 0\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 0 1\nendloop\nendfacet\nfacet normal -1 0 0\nouter loop\nvertex 0 0 0\nvertex 0 0 1\nvertex 0 1 0\nendloop\nendfacet\nfacet normal 1 1 1\nouter loop\nvertex 1 0 0\nvertex 0 1 0\nvertex 0 0 1\nendloop\nendfacet\nendsolid box\n",
    )?;
    let export = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["export-step", "--stl"])
        .arg(&box_stl)
        .arg("--deviation-mm")
        .arg("0.01")
        .arg("--output")
        .arg(&box_step)
        .output()?;
    assert_eq!(
        export.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&export.stderr)
    );
    let imported_box = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["import-step", "--step"])
        .arg(&box_step)
        .arg("--output")
        .arg(temp.join("box-roundtrip.stl"))
        .output()?;
    assert_eq!(
        imported_box.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&imported_box.stderr)
    );

    // L2: this minimal analytic cylinder remains provable by Truck.
    let cylinder = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["import-step", "--step"])
        .arg(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../scad-checks/tests/fixtures/step/analytic-cylinder.step"),
        )
        .arg("--output")
        .arg(temp.join("cylinder.stl"))
        .output()?;
    assert_eq!(
        cylinder.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&cylinder.stderr)
    );

    // A B-spline face is not a bounded Truck approximation and must stay unproven.
    let spline = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["import-step", "--step"])
        .arg(fixtures.join("cadengbench_000333_unsupported.step"))
        .arg("--output")
        .arg(temp.join("spline.stl"))
        .output()?;
    assert_eq!(
        spline.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&spline.stderr)
    );
    assert!(String::from_utf8_lossy(&spline.stderr).contains("NOT CHECKED"));

    let _ = fs::remove_dir_all(temp);
    Ok(())
}

fn import_fixture(
    name: &str,
    output: &std::path::Path,
) -> Result<std::process::Output, std::io::Error> {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../scad-checks/tests/fixtures/step")
        .join(name);
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["import-step", "--step"])
        .arg(fixture)
        .arg("--output")
        .arg(output)
        .output()
}

#[test]
fn truck_imports_analytic_cylinder_with_analytic_volume_and_area()
-> Result<(), Box<dyn std::error::Error>> {
    let temp =
        std::env::temp_dir().join(format!("scad-step-cylinder-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&temp)?;
    let output = temp.join("cylinder.stl");
    let imported = import_fixture("analytic-cylinder.step", &output)?;
    assert_eq!(
        imported.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let mesh = scad_mesh::load(&output)?;
    let expected_volume = std::f64::consts::PI * 3.0_f64.powi(2) * 8.0;
    let expected_area = 2.0 * std::f64::consts::PI * 3.0 * (3.0 + 8.0);
    assert!((mesh.metrics().volume - expected_volume).abs() < 0.1);
    assert!((mesh.metrics().area - expected_area).abs() / expected_area < 0.005);

    // A scaled mesh has a concrete wrong volume; the proof must report FAIL.
    let mut wrong = mesh;
    for vertex in &mut wrong.vertices {
        for coordinate in vertex {
            *coordinate *= 0.9;
        }
    }
    let wrong_stl = temp.join("wrong-volume.stl");
    scad_mesh::write_stl(&mut fs::File::create(&wrong_stl)?, &wrong)?;
    let checked = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-step", "--step"])
        .arg(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../scad-checks/tests/fixtures/step/analytic-cylinder.step"),
        )
        .arg("--stl")
        .arg(wrong_stl)
        .output()?;
    assert_eq!(
        checked.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

// Truck-path exit codes; with --features occt import-step uses OCCT (covered by occt_step_cli.rs).
#[cfg(not(feature = "occt"))]
#[test]
fn truck_does_not_claim_a_spherical_surface_fixture() -> Result<(), Box<dyn std::error::Error>> {
    let temp =
        std::env::temp_dir().join(format!("scad-step-sphere-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&temp)?;
    let imported = import_fixture("analytic-sphere.step", &temp.join("sphere.stl"))?;
    assert_eq!(
        imported.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert!(String::from_utf8_lossy(&imported.stderr).contains("NOT CHECKED"));
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

// Truck-path exit codes; with --features occt import-step uses OCCT (covered by occt_step_cli.rs).
#[cfg(not(feature = "occt"))]
#[test]
fn truck_does_not_claim_a_conical_surface_fixture() -> Result<(), Box<dyn std::error::Error>> {
    let temp = std::env::temp_dir().join(format!("scad-step-cone-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&temp)?;
    let imported = import_fixture("analytic-cone.step", &temp.join("cone.stl"))?;
    assert_eq!(
        imported.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert!(String::from_utf8_lossy(&imported.stderr).contains("NOT CHECKED"));
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

// Truck-path exit codes; with --features occt import-step uses OCCT (covered by occt_step_cli.rs).
#[cfg(not(feature = "occt"))]
#[test]
fn truck_does_not_claim_a_toroidal_surface_fixture() -> Result<(), Box<dyn std::error::Error>> {
    let temp = std::env::temp_dir().join(format!("scad-step-torus-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&temp)?;
    let imported = import_fixture("analytic-torus.step", &temp.join("torus.stl"))?;
    assert_eq!(
        imported.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert!(String::from_utf8_lossy(&imported.stderr).contains("NOT CHECKED"));
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

// Truck-path exit codes; with --features occt import-step uses OCCT (covered by occt_step_cli.rs).
#[cfg(not(feature = "occt"))]
#[test]
fn truck_does_not_claim_a_bspline_surface_fixture() -> Result<(), Box<dyn std::error::Error>> {
    let temp =
        std::env::temp_dir().join(format!("scad-step-bspline-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&temp)?;
    let imported = import_fixture("analytic-bspline.step", &temp.join("bspline.stl"))?;
    assert_eq!(
        imported.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert!(String::from_utf8_lossy(&imported.stderr).contains("NOT CHECKED"));
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[test]
fn valid_header_with_unreadable_ap242_triangulated_set_is_not_checked_but_garbage_fails()
-> Result<(), Box<dyn std::error::Error>> {
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-reader-limit-{id}")));
    fs::create_dir(&scratch.0)?;
    let ap242 = scratch.0.join("ap242-e1-prefix.step");
    // This compact probe names the construct rejected at NIST AP242 entity
    // #341: COMPLEX_TRIANGULATED_SURFACE_SET with its triangle-index aggregate.
    fs::write(
        &ap242,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('NIST AP242 parser probe'),'2;1');\nFILE_NAME('probe.stp','2021-12-21T09:14:03',(''),(''),'','','');\nFILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'));\nENDSEC;\nDATA;\n#341=COMPLEX_TRIANGULATED_SURFACE_SET('diameter dimension',#380,202,((0.,-1.,0.)),(),(),((1,2,3),(3,2,4),(3,4,5),(5,4,6)));\nENDSEC;\nEND-ISO-10303-21;\n",
    )?;
    let output = scratch.0.join("ap242.stl");
    let imported = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["import-step", "--step"])
        .arg(&ap242)
        .arg("--output")
        .arg(&output)
        .output()?;
    let stderr = String::from_utf8_lossy(&imported.stderr);
    assert_eq!(imported.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("NOT CHECKED") && stderr.contains("COMPLEX_TRIANGULATED_SURFACE_SET"),
        "{stderr}"
    );
    assert!(!output.exists());

    let garbage = scratch.0.join("garbage.step");
    fs::write(&garbage, "not a STEP document")?;
    let rejected = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["import-step", "--step"])
        .arg(&garbage)
        .arg("--output")
        .arg(scratch.0.join("garbage.stl"))
        .output()?;
    assert_eq!(rejected.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("FAIL STEP import"));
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

#[test]
fn import_step_json_includes_density_and_resolves_only_known_material_ids()
-> Result<(), Box<dyn std::error::Error>> {
    let id = scad_core::unique_suffix();
    let scratch = Scratch(std::env::temp_dir().join(format!("scad-step-material-{id}")));
    fs::create_dir(&scratch.0)?;
    let fixture = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/step/ap214-two-part-assembly.step"),
    )?;
    for (name, density, expected_id) in [
        (
            "pla_song2017_machined_ud",
            "0.00124",
            Some("pla_song2017_machined_ud"),
        ),
        ("unknown-polymer", "0.00124", None),
    ] {
        let input = scratch.0.join(format!("{name}.step"));
        let output = scratch.0.join(format!("{name}.stl"));
        let decorated = fixture.replace(
            "ENDSEC;\nEND-ISO-10303-21;",
            &format!("#990001=PROPERTY_DEFINITION('Density','',#1);\n#990002=PROPERTY_DEFINITION_REPRESENTATION(#990001,#990003);\n#990003=REPRESENTATION('',(#990004),#1);\n#990004=MEASURE_REPRESENTATION_ITEM('',POSITIVE_RATIO_MEASURE({density}),#990005);\n#990005=DERIVED_UNIT((#990006,#990007));\n#990006=DERIVED_UNIT_ELEMENT(#990008,1.0);\n#990007=DERIVED_UNIT_ELEMENT(#990009,-3.0);\n#990008=(MASS_UNIT()NAMED_UNIT(*)SI_UNIT($,.GRAM.));\n#990009=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n#990012=MATERIAL_DESIGNATION('{name}');\nENDSEC;\nEND-ISO-10303-21;"),
        );
        fs::write(&input, decorated)?;
        let imported = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["import-step", "--step"])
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
        let material = &json["parts"][0]["properties"]["material"];
        assert_eq!(material["name"], name);
        assert_eq!(material["density_kg_m3"].as_f64(), Some(1240.0));
        assert_eq!(material["material_id"].as_str(), expected_id);
    }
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
    assert_eq!(stdout.matches("PASS gvp ").count(), 3, "{stdout}");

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
    assert!(scratch.0.join("no-gvp.stl").exists());

    let multi = scratch.0.join("multi-product.step");
    let multi_result = scratch.0.join("multi-result.json");
    let mut multi_text = base_text.clone();
    multi_text.insert_str(end, "#999001=PRODUCT_DEFINITION_SHAPE('','',#1);\n#999002=PRODUCT_DEFINITION_SHAPE('','',#1);\n");
    multi_text.insert_str(multi_text.rfind("ENDSEC;").unwrap(), properties);
    fs::write(&multi, multi_text)?;
    let result = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&multi)
        .args(["--output"])
        .arg(scratch.0.join("multi.stl"))
        .args(["--result-json"])
        .arg(&multi_result)
        .output()?;
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.status.code(), Some(2), "{all}");
    assert!(all.contains("NOT CHECKED gvp: multi-product file"), "{all}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(multi_result)?)?["verdict"],
        "DEGRADED"
    );
    assert!(
        scratch.0.join("multi.stl").exists(),
        "STL must still be written"
    );

    let missing_unit = scratch.0.join("missing-unit.step");
    let length_unit = base_text
        .lines()
        .find(|line| line.contains("LENGTH_UNIT") && line.contains("SI_UNIT"))
        .expect("exported length unit")
        .to_owned();
    let mut missing_unit_text = base_text.replace(&length_unit, "");
    let end = missing_unit_text.rfind("ENDSEC;").expect("DATA ENDSEC");
    missing_unit_text.insert_str(end, properties);
    fs::write(&missing_unit, missing_unit_text)?;
    let missing_unit_stl = scratch.0.join("missing-unit.stl");
    let missing_unit_json = scratch.0.join("missing-unit-result.json");
    let result = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&missing_unit)
        .arg("--output")
        .arg(&missing_unit_stl)
        .args(["--result-json"])
        .arg(&missing_unit_json)
        .output()?;
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.status.code(), Some(2), "{all}");
    assert!(all.contains("NOT CHECKED gvp:"), "{all}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(missing_unit_json)?)?["verdict"],
        "INCONCLUSIVE"
    );
    assert!(
        !missing_unit_stl.exists(),
        "failed import must not write an STL"
    );
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("NOT CHECKED STEP import:"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let unparsable = scratch.0.join("unparsable.step");
    let mut unparsable_text = base_text.clone();
    let end = unparsable_text.rfind("ENDSEC;").expect("DATA ENDSEC");
    unparsable_text.insert_str(end, properties);
    unparsable_text.insert_str(
        unparsable_text.rfind("ENDSEC;").expect("DATA ENDSEC"),
        "#999998=(;\n",
    );
    fs::write(&unparsable, unparsable_text)?;
    let unparsable_stl = scratch.0.join("unparsable.stl");
    let unparsable_json = scratch.0.join("unparsable-result.json");
    let result = Command::new(binary)
        .args(["import-step", "--step"])
        .arg(&unparsable)
        .arg("--output")
        .arg(&unparsable_stl)
        .args(["--result-json"])
        .arg(&unparsable_json)
        .output()?;
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.status.code(), Some(2), "{all}");
    assert!(
        all.contains("NOT CHECKED gvp: ruststep cannot parse"),
        "{all}"
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(unparsable_json)?)?["verdict"],
        "INCONCLUSIVE"
    );
    assert!(
        !unparsable_stl.exists(),
        "failed import must not write an STL"
    );
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("NOT CHECKED STEP import:"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    Ok(())
}

/// OpenSCAD for tests that render; None (the test skips) unless SCAD_TEST_REQUIRE_TOOLS=1 demands it.
/// The occt CI job has no OpenSCAD; the rust job sets OPENSCAD and runs these tests.
fn openscad_or_skip(test: &str) -> Option<std::ffi::OsString> {
    let openscad = std::env::var_os("OPENSCAD");
    if openscad.is_none() {
        assert_ne!(
            std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
            Ok("1"),
            "{test}: OPENSCAD is required"
        );
        eprintln!("SKIP {test}: OPENSCAD is not set");
    }
    openscad
}
