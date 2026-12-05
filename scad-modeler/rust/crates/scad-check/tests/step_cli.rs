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
