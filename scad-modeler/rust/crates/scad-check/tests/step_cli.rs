use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn closed_stl_can_be_exported_as_step_and_checked_against_the_original()
-> Result<(), Box<dyn std::error::Error>> {
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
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
