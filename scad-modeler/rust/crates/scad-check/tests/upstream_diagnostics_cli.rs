#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{env, fs, path::PathBuf, process::Command};

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let stamp = scad_core::unique_suffix();
        let path = env::temp_dir().join(format!("scad-{label}-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn render(openscad: &std::ffi::OsStr, scad: &PathBuf, stl: &PathBuf, source: &str) {
    fs::write(scad, source).unwrap();
    let result = Command::new(openscad)
        .arg("--backend=Manifold")
        .arg("-o")
        .arg(stl)
        .arg(scad)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "OpenSCAD failed for {}:\n{}",
        scad.display(),
        String::from_utf8_lossy(&result.stderr)
    );
}

fn octahedral_cavity_with_drain(diameter: u32) -> String {
    format!(
        r#"difference() {{
    cube(20, center=true);
    union() {{
        hull() {{
            for (p = [[5,0,0],[-5,0,0],[0,5,0],[0,-5,0],[0,0,5],[0,0,-5]])
                translate(p) cube(0.01, center=true);
        }}
        cylinder(d={diameter}, h=12, center=false, $fn=64);
    }}
}}
"#
    )
}

#[test]
fn attachment_requires_a_feature_near_the_declared_point() {
    let Some(openscad) = env::var_os("OPENSCAD") else {
        return;
    };
    let scratch = Scratch::new("attachment-local-feature");
    let stl = scratch.0.join("panel.stl");
    render(
        &openscad,
        &scratch.0.join("panel.scad"),
        &stl,
        "$fa=2; $fs=0.3; difference() { union() { cube([3,60,40], center=true); translate([4.5,20,15]) rotate([0,90,0]) cylinder(d=8,h=6,center=true); } translate([0,-20,10]) rotate([0,90,0]) cylinder(d=3.4,h=10,center=true); }",
    );
    let declarations = scratch.0.join("attachments.json");
    for (point, exit) in [
        ([0.0, -20.0, -12.0], 3),
        ([4.5, 20.0, 15.0], 0),
        ([0.0, -20.0, 13.0], 0),
    ] {
        fs::write(
            &declarations,
            serde_json::json!([{
                "name": "panel_to_post", "part": "panel", "at": point,
                "feature": "m3_boss", "min_material_mm": 2.0
            }])
            .to_string(),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["check-attachment", "--attachments"])
            .arg(&declarations)
            .arg(&stl)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(exit), "{point:?}\n{stdout}");
        if exit == 3 {
            assert!(
                stdout.contains("only plain block material within 5 mm"),
                "{stdout}"
            );
        }
    }
}

#[test]
fn printability_uses_the_last_declared_bed() {
    let Some(openscad) = env::var_os("OPENSCAD") else {
        return;
    };
    let scratch = Scratch::new("printability-bed");
    let stl = scratch.0.join("part.stl");
    render(&openscad, &scratch.0.join("part.scad"), &stl, "cube(20);\n");
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args([
            "check-printability",
            "--min-wall",
            "0",
            "--bed",
            "100",
            "100",
            "100",
            "--bed",
            "10",
            "10",
            "10",
            "--stl",
        ])
        .arg(stl)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert_eq!(result.status.code(), Some(3), "{stdout}");
    assert!(stdout.contains("vs bed 10 x 10 x 10 mm"), "{stdout}");
}

#[test]
fn printability_measures_bridges_layers_and_support_volume() {
    let Some(openscad) = env::var_os("OPENSCAD") else {
        return;
    };
    let scratch = Scratch::new("p38-printability");
    let cases = [
        (
            "short-bridge",
            "difference() { cube([30,20,10]); translate([13,-1,-1]) cube([4,22,6]); }",
            0,
            "span 4.0 mm",
        ),
        (
            "long-bridge",
            "difference() { cube([30,20,10]); translate([11,-1,-1]) cube([8,22,6]); }",
            3,
            "BRIDGE SPAN:",
        ),
        (
            "stair-step",
            "rotate([90,0,0]) linear_extrude(20) polygon([[0,0],[40,0],[40,2+40*tan(10)],[0,2]]);",
            0,
            "step width 2.3 mm",
        ),
        (
            "support-volume",
            "$fn=96; cylinder(h=10, r=5); translate([0,0,10]) cylinder(h=2, r=15);",
            3,
            "SUPPORT VOLUME: about 6278 mm^3",
        ),
        (
            "unbacked-layer",
            "cube([10,40,20]); translate([10,0,16]) cube([7,40,4]); translate([15,40,16]) rotate([90,0,0]) linear_extrude(40) polygon([[0,0],[2,0],[1,-1.732]]);",
            3,
            "UNSUPPORTED LAYER:",
        ),
    ];
    for (name, source, code, message) in cases {
        let stl = scratch.0.join(format!("{name}.stl"));
        render(
            &openscad,
            &scratch.0.join(format!("{name}.scad")),
            &stl,
            source,
        );
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command.args(["check-printability", "--min-wall", "0", "--stl"]);
        command.arg(&stl);
        if name == "stair-step" {
            command.args(["--layer", "0.4"]);
        }
        let output = command.output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(code), "{name}\n{stdout}");
        assert!(stdout.contains(message), "{name}\n{stdout}");
    }
}

#[test]
fn printability_narrow_drain_process_controls_match_upstream_p80() {
    let Some(openscad) = env::var_os("OPENSCAD") else {
        return;
    };
    let scratch = Scratch::new("p80-drain");
    for diameter in [2, 4] {
        let scad = scratch.0.join(format!("drain-{diameter}.scad"));
        let stl = scratch.0.join(format!("drain-{diameter}.stl"));
        render(
            &openscad,
            &scad,
            &stl,
            &octahedral_cavity_with_drain(diameter),
        );
    }

    let check = |diameter: u32, process: &str| {
        Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["check-printability", "--process", process])
            .arg("--stl")
            .arg(scratch.0.join(format!("drain-{diameter}.stl")))
            .output()
            .unwrap()
    };
    let narrow_fdm = check(2, "fdm");
    let narrow_fdm_out = String::from_utf8_lossy(&narrow_fdm.stdout);
    assert_eq!(narrow_fdm.status.code(), Some(0), "{narrow_fdm_out}");
    assert!(
        narrow_fdm_out.contains("WARN: TRAPPED VOLUME"),
        "{narrow_fdm_out}"
    );
    assert!(narrow_fdm_out.contains("3.5 mm drain"), "{narrow_fdm_out}");

    for process in ["sla", "sls"] {
        let narrow = check(2, process);
        let output = String::from_utf8_lossy(&narrow.stdout);
        assert_eq!(narrow.status.code(), Some(3), "{process}: {output}");
        assert!(output.contains("TRAPPED VOLUME"), "{process}: {output}");
    }
    for process in ["fdm", "sla", "sls"] {
        let wide = check(4, process);
        let output = String::from_utf8_lossy(&wide.stdout);
        assert_eq!(wide.status.code(), Some(0), "{process}: {output}");
        assert!(!output.contains("TRAPPED VOLUME"), "{process}: {output}");
    }
}

#[test]
fn relations_coplanar_failure_names_the_part_to_move_and_measured_offset() {
    let Some(openscad) = env::var_os("OPENSCAD") else {
        return;
    };
    let scratch = Scratch::new("p83-relations");
    let positioned = scratch.0.join("build/positioned");
    fs::create_dir_all(&positioned).unwrap();
    let base_scad = positioned.join("base.scad");
    let base_stl = positioned.join("base.stl");
    let lid_scad = positioned.join("lid_proud.scad");
    let lid_stl = positioned.join("lid_proud.stl");
    render(&openscad, &base_scad, &base_stl, "cube([20,20,10]);\n");
    render(
        &openscad,
        &lid_scad,
        &lid_stl,
        "translate([0,0,10.3]) cube([20,20,10]);\n",
    );
    fs::write(
        scratch.0.join("relations.json"),
        r#"{"relations":[{"type":"coplanar","parts":["base","lid_proud"],"normals":[[0,0,1],[0,0,-1]],"tol_mm":0.05}]}"#,
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-relations", "--project-dir"])
        .arg(&scratch.0)
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert_eq!(result.status.code(), Some(3), "{output}");
    assert!(
        output.contains("FAIL coplanar base ~ lid_proud"),
        "{output}"
    );
    assert!(output.contains("offset 0.300 > 0.05 mm"), "{output}");
    assert!(output.contains("Hint: move lid_proud 0.300 mm"), "{output}");
    assert!(
        !output.contains("Hint: move base"),
        "wrong part in hint: {output}"
    );
}

#[test]
fn fasteners_load_the_catalog_next_to_the_installed_binary() {
    let scratch = Scratch::new("packaged-fasteners");
    let bin = scratch.0.join("bin");
    let references = scratch.0.join("references");
    fs::create_dir(&bin).unwrap();
    fs::create_dir(&references).unwrap();
    fs::write(references.join("materials.json"), "{}").unwrap();
    fs::write(references.join("inserts.json"), r#"{"test-insert":{}}"#).unwrap();
    let original = PathBuf::from(env!("CARGO_BIN_EXE_scad-check"));
    let binary = bin.join(original.file_name().unwrap());
    fs::copy(original, &binary).unwrap();
    let declarations = scratch.0.join("fasteners.json");
    fs::write(
        &declarations,
        r#"[{"name":"bolt","start":[0,0,0],"axis":[0,0,1],"d":3,"length":10,"insert":"M3"}]"#,
    )
    .unwrap();
    let output = Command::new(binary)
        .env_remove("SCAD_MODELER_SKILL_ROOT")
        .current_dir(&scratch.0)
        .args(["check-fasteners", "--fasteners"])
        .arg(declarations)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(4), "{stderr}");
    assert!(stderr.contains("test-insert"), "{stderr}");
}

#[test]
fn fasteners_nut_protrusion_diagnostic_is_tied_to_subject_measurements_and_hint() {
    let Some(openscad) = env::var_os("OPENSCAD") else {
        return;
    };
    let scratch = Scratch::new("p83-fastener");
    let parts = scratch.0.join("positioned");
    fs::create_dir_all(&parts).unwrap();
    let scad = parts.join("plate.scad");
    let stl = parts.join("plate.stl");
    render(
        &openscad,
        &scad,
        &stl,
        "difference() { cube([40,40,20], center=true); cylinder(d=10.2,h=22,center=true,$fn=96); }\n",
    );
    let spec_path = scratch.0.join("fasteners.json");
    let bolt = |length: u32, name: &str| {
        format!(
            r#"[{{"name":"{name}","start":[0,0,10],"axis":[0,0,-1],"d":10,"pitch":1.5,"length":{length},"head_d":16,"nut_at":20,"nut_h":8}}]"#
        )
    };
    let check = || {
        Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["check-fasteners", "--project-dir"])
            .arg(&scratch.0)
            .arg("--fasteners")
            .arg("fasteners.json")
            .arg(&stl)
            .output()
            .unwrap()
    };

    fs::write(&spec_path, bolt(30, "M10x30 bolt")).unwrap();
    let short = check();
    let output = String::from_utf8_lossy(&short.stdout);
    assert_eq!(short.status.code(), Some(3), "{output}");
    let block = output
        .split("FAIL M10x30 bolt")
        .nth(1)
        .and_then(|tail| tail.split("\nFAIL ").next())
        .expect("named failed fastener block");
    assert!(
        block.contains("bolt sticks out 2.0 mm past the nut < 2P = 3.0 mm"),
        "{output}"
    );
    assert!(
        block.contains("Hint: use a bolt at least 31 mm long"),
        "{output}"
    );

    fs::write(&spec_path, bolt(35, "M10x35 bolt")).unwrap();
    let long = check();
    let output = String::from_utf8_lossy(&long.stdout);
    assert_eq!(long.status.code(), Some(0), "{output}");
    assert!(output.contains("OK   M10x35 bolt"), "{output}");
    assert!(!output.contains("past the nut"), "{output}");

    fs::write(
        &spec_path,
        r#"[{"name":"M10 missing nut height","start":[0,0,10],"axis":[0,0,-1],"d":10,"pitch":1.5,"length":30,"head_d":16,"nut_at":20}]"#,
    )
    .unwrap();
    let invalid = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-fasteners", "--project-dir"])
        .arg(&scratch.0)
        .arg("--fasteners")
        .arg("fasteners.json")
        .output()
        .unwrap();
    let output = format!(
        "{}{}",
        String::from_utf8_lossy(&invalid.stdout),
        String::from_utf8_lossy(&invalid.stderr)
    );
    assert_eq!(invalid.status.code(), Some(4), "{output}");
    assert!(output.contains("nut_at needs nut_h > 0"), "{output}");
}
