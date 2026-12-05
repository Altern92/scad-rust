#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{env, fs, path::PathBuf, process::Command};

struct Scratch(PathBuf);

#[test]
fn validate_schema_is_a_named_emit_part_check_with_exit_classes() {
    let stamp = scad_core::unique_suffix();
    let scratch =
        Scratch(env::temp_dir().join(format!("scad-schema-{}-{stamp}", std::process::id())));
    fs::create_dir(&scratch.0).unwrap();
    let good = scratch.0.join("good.json");
    let bad = scratch.0.join("bad.json");
    fs::write(
        &good,
        r#"{"version":1,"kind":"plate","params":{"w":24,"d":16,"t":4},"source":{"brief":"valid test","date":"2026-12-03"}}"#,
    )
    .unwrap();
    fs::write(&bad, r#"{"version":1,"kind":"unknown","params":{}}"#).unwrap();
    let valid = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("validate-schema")
        .arg(&good)
        .output()
        .unwrap();
    assert_eq!(
        valid.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    let invalid = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("validate-schema")
        .arg(&bad)
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(4));
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn genkit_emits_a_portable_part_and_check_does_not_write_output() {
    let stamp = scad_core::unique_suffix();
    let scratch =
        Scratch(env::temp_dir().join(format!("scad-genkit-{}-{stamp}", std::process::id())));
    fs::create_dir(&scratch.0).unwrap();
    let requirements = scratch.0.join("requirements.json");
    fs::write(&requirements, concat!(
        "\u{feff}",
        r#"{"version":1,"kind":"plate","params":{"w":24,"d":16,"t":4},"source":{"brief":"Test plate","date":"2026-12-03"}}"#,
    )).unwrap();
    let run = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command.arg("emit-part").arg(&requirements);
        command
    };
    let checked = run().arg("--check").output().unwrap();
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    let project = scratch.0.join("original");
    fs::create_dir(&project).unwrap();
    let out = run()
        .arg("--output")
        .arg(project.join("plate.scad"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let moved = scratch.0.join("moved project");
    fs::rename(project, &moved).unwrap();
    let part = moved.join("plate.scad");
    let source = fs::read_to_string(&part).unwrap();
    assert!(source.contains("_genkit/"), "{source}");
    assert!(source.contains("EXPECTED_BBOX"), "{source}");
    if let Some(openscad) = env::var_os("OPENSCAD") {
        let mesh = moved.join("plate.stl");
        let render = Command::new(openscad)
            .arg("--backend=Manifold")
            .arg("-o")
            .arg(&mesh)
            .arg(&part)
            .output()
            .unwrap();
        assert!(
            render.status.success(),
            "{}",
            String::from_utf8_lossy(&render.stderr)
        );
        assert!(fs::metadata(mesh).unwrap().len() > 84);
    }
}

#[test]
fn genkit_emits_a_portable_box_with_lid_composite_and_bundles_nested_kit_files() {
    let stamp = scad_core::unique_suffix();
    let scratch = Scratch(env::temp_dir().join(format!(
        "scad-genkit-composite-{}-{stamp}",
        std::process::id()
    )));
    fs::create_dir_all(&scratch.0).unwrap();
    let requirements = scratch.0.join("requirements.json");
    fs::write(&requirements, r#"{"version":1,"kind":"box_with_lid","params":{"w":80,"d":60,"h":30},"source":{"brief":"Portable enclosure","date":"2026-12-03"}}"#).unwrap();

    let custom_kit = scratch.0.join("custom-kit");
    fs::create_dir_all(custom_kit.join("helpers")).unwrap();
    fs::write(
        custom_kit.join("lib.scad"),
        "function kit_hole_d(hole) = hole == \"M3\" ? 3.2 : 4.3;\n",
    )
    .unwrap();
    fs::write(custom_kit.join("box.scad"), "include <helpers/shared.scad>\nmodule kit_box(w,d,h,wall=2.4,floor=2.4,corner_r=0,hole=\"\",inset=0) { cube([w,d,h]); }\n").unwrap();
    fs::write(custom_kit.join("lid.scad"), "include <helpers/shared.scad>\nmodule kit_lid(w,d,t=3,lip=1.8,clearance=0.2,wall=2.4,corner_r=0,hole=\"\",inset=0) { cube([w,d,t+lip]); }\n").unwrap();
    fs::write(
        custom_kit.join("helpers/shared.scad"),
        "// nested reusable dependency\n",
    )
    .unwrap();

    let run = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .arg("emit-part")
            .arg(&requirements)
            .arg("--kit-root")
            .arg(&custom_kit);
        command
    };
    let checked = run().arg("--check").output().unwrap();
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert_eq!(
        fs::read_dir(&scratch.0).unwrap().count(),
        2,
        "--check must not create output files"
    );

    let project = scratch.0.join("project");
    fs::create_dir(&project).unwrap();
    let out = run()
        .arg("--output")
        .arg(project.join("assembly.scad"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for path in [
        "assembly.scad",
        "parts/box.scad",
        "parts/lid.scad",
        "joints.json",
        "behavior.json",
    ] {
        assert!(project.join(path).is_file(), "missing generated {path}");
    }
    let box_source = fs::read_to_string(project.join("parts/box.scad")).unwrap();
    assert!(
        box_source.contains("EXPECTED_BBOX: [80, 60, 30]"),
        "{box_source}"
    );
    assert!(box_source.contains("include <../_genkit/"), "{box_source}");
    let lid_source = fs::read_to_string(project.join("parts/lid.scad")).unwrap();
    assert!(
        lid_source.contains("EXPECTED_BBOX: [80, 60, 4.8]"),
        "{lid_source}"
    );
    let assembly = fs::read_to_string(project.join("assembly.scad")).unwrap();
    assert!(
        assembly.contains("MODE = is_undef(MODE) ? \"assembly\" : MODE;"),
        "{assembly}"
    );
    let snapshot = fs::read_dir(project.join("_genkit"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(
        snapshot.join("helpers/shared.scad").is_file(),
        "nested kit source must be preserved"
    );

    let moved = scratch.0.join("relocated project");
    fs::rename(&project, &moved).unwrap();
    let relocated_part = fs::read_to_string(moved.join("parts/box.scad")).unwrap();
    let relative_include = relocated_part
        .lines()
        .find(|line| line.starts_with("include <../_genkit/"))
        .unwrap();
    let include_path = relative_include
        .trim_start_matches("include <")
        .trim_end_matches(">");
    assert!(
        moved.join("parts").join(include_path).is_file(),
        "relative kit include must survive relocation: {include_path}"
    );
}

#[test]
fn genkit_bad_input_is_exit_4_without_panic_and_writes_nothing() {
    let stamp = scad_core::unique_suffix();
    let scratch =
        Scratch(env::temp_dir().join(format!("scad-genkit-bad-{}-{stamp}", std::process::id())));
    fs::create_dir(&scratch.0).unwrap();
    let project = scratch.0.join("project");
    for (name, body) in [
        ("array", r"[1, 2]"),
        (
            "nan",
            r#"{"version":1,"kind":"plate","params":{"w":NaN,"d":16,"t":4}}"#,
        ),
        ("kind_number", r#"{"version":1,"kind":7,"params":{}}"#),
        (
            "kind_unknown",
            r#"{"version":1,"kind":"gearbox","params":{}}"#,
        ),
        // lip 40 mm into a 30 mm box with a 2.4 mm floor: rejected before any file is written
        (
            "deep_lip",
            r#"{"version":1,"kind":"box_with_lid","params":{"w":80,"d":60,"h":30,"lip":40},"source":{"brief":"lip test","date":"2026-12-04"}}"#,
        ),
    ] {
        let requirements = scratch.0.join(format!("{name}.json"));
        fs::write(&requirements, body).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .arg("emit-part")
            .arg(&requirements)
            .arg("--output")
            .arg(project.join("assembly.scad"))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(4), "{name}: {stderr}");
        assert!(!stderr.contains("panicked"), "{name}: {stderr}");
        assert!(!project.exists(), "{name}: wrote output before rejecting");
    }
}
