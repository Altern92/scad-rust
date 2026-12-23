#![allow(clippy::panic, clippy::unwrap_used)]

use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch(label: &str) -> Scratch {
    let stamp = scad_core::unique_suffix();
    let path = env::temp_dir().join(format!(
        "scad-measure-{label}-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&path).unwrap();
    Scratch(path)
}

fn render(scad: &Path) -> PathBuf {
    let stl = scad.with_extension("stl");
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let output = Command::new(openscad)
        .arg("--backend=Manifold")
        .arg("--render")
        .arg("-o")
        .arg(&stl)
        .arg(scad)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "OpenSCAD render failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    stl
}

fn openscad_available() -> bool {
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let banner = Command::new(openscad)
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
            .contains("OpenSCAD")
        });
    assert!(
        banner || env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
    );
    banner
}

fn cli(args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn committed_seat_obstruction_stl_fails_and_clean_seat_passes() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/seat_obstruction");
    for (name, declaration, expected) in [
        ("obstructed", "bores.json", 3),
        ("clean", "clean_bore.json", 0),
    ] {
        let stl = fixtures.join(format!("{name}.stl"));
        let bores = fixtures.join(declaration);
        let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args([Path::new("check-bore-reachability"), Path::new("--bores")])
            .arg(&bores)
            .arg(&stl)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(expected), "{name}: {text}");
        if name == "obstructed" {
            assert!(
                text.contains("BLOCKED:")
                    && text.contains("inferred) diameter")
                    && text.contains("Hint:")
                    && text.contains("bore/pocket geometry"),
                "{text}"
            );
        } else {
            assert!(text.contains("OK: 1 declared bore(s) clear"), "{text}");
        }
    }
}

#[test]
fn committed_rotated_slab_stl_fails_attachment_feature_check() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/attachment_rotated_slab");
    for (declaration, stl, expected) in [
        ("attachments.json", "rotated_slab.stl", 3),
        ("control.json", "boss_control.stl", 0),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .arg("check-attachment")
            .arg("--attachments")
            .arg(fixtures.join(declaration))
            .arg(fixtures.join(stl))
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(expected), "{stl}: {text}");
        if expected == 3 {
            assert!(
                text.contains("bare block") && text.contains("Hint:"),
                "{text}"
            );
        } else {
            assert!(
                text.contains("OK: all 1 declared attachment point(s)"),
                "{text}"
            );
        }
    }
}

#[test]
fn coarse_hole_fails_as_inscribed_polygon_and_fine_hole_passes() {
    if !openscad_available() {
        return;
    }
    let dir = scratch("feature");
    for (fn_value, expected_code) in [(12, 3), (128, 0)] {
        let scad = dir.0.join(format!("hole-{fn_value}.scad"));
        let result_json = dir.0.join(format!("hole-{fn_value}.json"));
        fs::write(&scad, format!("difference() {{ cube([20,20,5], center=true); cylinder(d=10, h=6, center=true, $fn={fn_value}); }}\n// EXPECTED_HOLE: [0, 0, 0, \"Z\", 10]\n")).unwrap();
        let stl = render(&scad);
        let output = cli(&[
            Path::new("check-features"),
            Path::new("--stl"),
            &stl,
            Path::new("--scad"),
            &scad,
            Path::new("--tol"),
            Path::new("0.2"),
            Path::new("--result-json"),
            &result_json,
        ]);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            output.status.code(),
            Some(expected_code),
            "$fn={fn_value}: {text}"
        );
        if fn_value == 12 {
            assert!(
                text.contains("FAIL:") && text.contains("inscribed-polygon undersizing"),
                "{text}"
            );

            let mixed_scad = dir.0.join("coarse-plus-definite-failure.scad");
            fs::write(
                &mixed_scad,
                concat!(
                    "// EXPECTED_HOLE: [0, 0, 0, \"Z\", 10]\n",
                    "// EXPECTED_HOLE: [0, 0, 0, \"Z\", 9]\n",
                ),
            )
            .unwrap();
            let mixed = cli(&[
                Path::new("check-features"),
                Path::new("--stl"),
                &stl,
                Path::new("--scad"),
                &mixed_scad,
                Path::new("--tol"),
                Path::new("0.2"),
            ]);
            let mixed_text = format!(
                "{}{}",
                String::from_utf8_lossy(&mixed.stdout),
                String::from_utf8_lossy(&mixed.stderr)
            );
            assert_eq!(mixed.status.code(), Some(3), "{mixed_text}");
            assert!(
                mixed_text.contains("FAIL:") && !mixed_text.contains("INCONCLUSIVE:"),
                "{mixed_text}"
            );

            let offset_scad = dir.0.join("coarse-offset.scad");
            fs::write(&offset_scad, "// EXPECTED_HOLE: [1, 0, 0, \"Z\", 10]\n").unwrap();
            let offset = cli(&[
                Path::new("check-features"),
                Path::new("--stl"),
                &stl,
                Path::new("--scad"),
                &offset_scad,
                Path::new("--tol"),
                Path::new("0.2"),
            ]);
            let offset_text = format!(
                "{}{}",
                String::from_utf8_lossy(&offset.stdout),
                String::from_utf8_lossy(&offset.stderr)
            );
            assert_eq!(offset.status.code(), Some(3), "{offset_text}");
            assert!(
                offset_text.contains("axis offset") && !offset_text.contains("INCONCLUSIVE:"),
                "{offset_text}"
            );
        } else {
            assert!(
                text.contains("OK: ") && text.contains("across-flats"),
                "{text}"
            );
            let result: Value = serde_json::from_slice(&fs::read(&result_json).unwrap()).unwrap();
            let requirement = scad_checks::requirements::Requirement {
                id: "FEATURES".into(),
                parent: None,
                rationale: None,
                method: None,
                status: None,
                check: "features".into(),
                record_id: None,
                feature_id: None,
                selected_part: None,
                subjects: vec!["hole-128".into()],
                min_evidence: None,
                motion_range: None,
                parameter_effect: None,
            };
            let row = scad_checks::requirements::matrix(
                &[&requirement],
                result["records"].as_array().unwrap(),
            );
            assert_eq!(row[0].verdict, scad_checks::requirements::Covered::Pass);
            assert_eq!((row[0].subjects_passed, row[0].subjects_total), (1, 1));
        }
    }
}

#[test]
fn localized_seat_obstruction_fails_and_clean_or_stepped_bores_pass() {
    if !openscad_available() {
        return;
    }
    let dir = scratch("bore");
    let obstructed = dir.0.join("obstructed.scad");
    fs::write(
        &obstructed,
        r#"union() {
      difference() {
      cylinder(d=20, h=20, center=true, $fn=96);
      cylinder(d=8, h=20, center=true, $fn=96);
      }
      // Local terminal rib narrows only one angular sector; the axis remains open.
      translate([3,-0.5,8.5]) cube([1.5,1,1]);
    }
    "#,
    )
    .unwrap();
    let blocked_stl = render(&obstructed);
    let bores = dir.0.join("bores.json");
    fs::write(
        &bores,
        r#"[{"name":"seat","part":"obstructed","start":[0,0,-9.5],"end":[0,0,9.5]}]"#,
    )
    .unwrap();
    let blocked = cli(&[
        Path::new("check-bore-reachability"),
        Path::new("--bores"),
        &bores,
        &blocked_stl,
    ]);
    let blocked_text = format!(
        "{}{}",
        String::from_utf8_lossy(&blocked.stdout),
        String::from_utf8_lossy(&blocked.stderr)
    );
    assert_eq!(blocked.status.code(), Some(3), "{blocked_text}");
    assert!(
        blocked_text.contains("BLOCKED:")
            && (blocked_text.contains("seat (inferred) diameter")
                || blocked_text.contains("inferred seat diameter")
                    && blocked_text.contains("3D gauge")),
        "{blocked_text}"
    );

    let smooth = dir.0.join("smooth.scad");
    fs::write(&smooth, "difference() { cylinder(d=20,h=20,center=true,$fn=96); cylinder(d=8,h=20,center=true,$fn=96); }\n").unwrap();
    let smooth_stl = render(&smooth);
    fs::write(&bores, r#"[{"name":"smooth-seat","part":"smooth","start":[0,0,-9.5],"end":[0,0,9.5],"step_mm":0.25}]"#).unwrap();
    let inferred_clear = cli(&[
        Path::new("check-bore-reachability"),
        Path::new("--bores"),
        &bores,
        &smooth_stl,
    ]);
    let inferred_text = format!(
        "{}{}",
        String::from_utf8_lossy(&inferred_clear.stdout),
        String::from_utf8_lossy(&inferred_clear.stderr)
    );
    assert_eq!(inferred_clear.status.code(), Some(0), "{inferred_text}");
    assert!(
        inferred_text.contains("inferred") && inferred_text.contains("OK:"),
        "{inferred_text}"
    );

    let stepped = dir.0.join("stepped.scad");
    fs::write(
        &stepped,
        r#"difference() {
      cylinder(d=20, h=20, center=true, $fn=96);
      translate([0,0,-5]) cylinder(d=6, h=10, center=true, $fn=96);
      translate([0,0,5]) cylinder(d=8, h=10, center=true, $fn=96);
    }
    "#,
    )
    .unwrap();
    let stepped_stl = render(&stepped);
    fs::write(&bores, r#"[{"name":"stepped-seat","part":"stepped","start":[0,0,-10],"end":[0,0,10],"diameter":6,"step_mm":0.25}]"#).unwrap();
    let clear = cli(&[
        Path::new("check-bore-reachability"),
        Path::new("--bores"),
        &bores,
        &stepped_stl,
    ]);
    let clear_text = format!(
        "{}{}",
        String::from_utf8_lossy(&clear.stdout),
        String::from_utf8_lossy(&clear.stderr)
    );
    assert_eq!(clear.status.code(), Some(0), "{clear_text}");
    assert!(
        clear_text.contains("OK:") && clear_text.contains("full path"),
        "{clear_text}"
    );
}

#[test]
fn rotated_plain_slab_is_not_accepted_as_attachment_feature() {
    if !openscad_available() {
        return;
    }
    let dir = scratch("attachment");
    let scad = dir.0.join("rotated_slab.scad");
    fs::write(&scad, "rotate([0,0,35]) cube([20,12,2], center=true);\n").unwrap();
    let stl = render(&scad);
    let declaration = dir.0.join("attachments.json");
    fs::write(&declaration, r#"[{"name":"mount","part":"rotated_slab","at":[0,0,0],"feature":"boss","min_material_mm":2}]"#).unwrap();
    let output = cli(&[
        Path::new("check-attachment"),
        Path::new("--attachments"),
        &declaration,
        &stl,
    ]);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(3), "{text}");
    assert!(
        text.contains("bare block") && text.contains("FAIL:"),
        "{text}"
    );
}

#[test]
fn a_short_oversize_band_between_depth_sections_exits_three() {
    if !openscad_available() {
        return;
    }
    let scratch = scratch("depth-band");
    let groove = "translate([0,0,30.15]) cylinder(d=14,h=0.3);";
    for (name, band, expected) in [("band", groove, 3), ("plain", "", 0)] {
        let scad = scratch.0.join(format!("{name}.scad"));
        let source = format!(
            "// EXPECTED_HOLE: [0, 0, 30, Z, 10, 60] tol 0.05\n$fn=96;\ndifference() {{ translate([-10,-10,0]) cube([20,20,60]); translate([0,0,-1]) cylinder(d=10/cos(180/96),h=62); {band} }}\n"
        );
        fs::write(&scad, source).unwrap();
        let stl = render(&scad);
        let result = cli(&[
            Path::new("check-features"),
            Path::new("--stl"),
            &stl,
            Path::new("--scad"),
            &scad,
        ]);
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert_eq!(result.status.code(), Some(expected), "{name}: {stdout}");
    }
}

#[test]
fn audit_lists_an_undeclared_hole_with_twelve_facets() {
    if !openscad_available() {
        return;
    }
    let scratch = scratch("audit-coarse-hole");
    fs::create_dir_all(scratch.0.join("parts")).unwrap();
    let source = "module plate() { difference() { cube([40,40,6]); translate([20,20,-1]) cylinder(d=3.4,h=8,$fn=12); } }\nplate();\n";
    fs::write(scratch.0.join("parts/plate.scad"), source).unwrap();
    let result = cli(&[Path::new("audit"), &scratch.0]);
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.contains("UNVERIFIED: hole Ø3.4 at [20.00, 20.00, 3.00] in plate"),
        "{stdout}"
    );
}
