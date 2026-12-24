//! Acceptance CLI regressions for evidence criteria. Every case below uses a fresh CLI run.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "fasteners_record_paths_cli.rs"]
mod fastener_fixture;
#[path = "fit_missing_param_cli.rs"]
mod fit_fixture;
#[path = "press_fit_cli.rs"]
mod press_fixture;
#[path = "requirements_cli.rs"]
mod requirements_fixture;
#[path = "motion_resting_between_samples_cli.rs"]
mod resting_fixture;

use serde_json::Value;
use std::fs;

#[test]
fn r68_2_missing_drive_type_is_not_checked_and_hex_key_control_passes() {
    let root = fastener_fixture::sandbox("ac-r68-2");
    let dir = root.0.join("project");
    let [plate, block] = fastener_fixture::project(&dir, "hex_key");
    let args = [
        "--fasteners",
        "fasteners.json",
        plate.to_str().unwrap(),
        block.to_str().unwrap(),
    ];

    let (control, _) = fastener_fixture::run(&root.0, &dir, &args);
    assert_eq!(control.status.code(), Some(0), "hex-key control must PASS");

    let mut declaration: Value =
        serde_json::from_slice(&fs::read(dir.join("fasteners.json")).unwrap()).unwrap();
    declaration["fasteners"][0]
        .as_object_mut()
        .unwrap()
        .remove("drive_type");
    fs::write(dir.join("fasteners.json"), declaration.to_string()).unwrap();
    let (missing, json) = fastener_fixture::run(&root.0, &dir, &args);
    let output = format!(
        "stdout:\n{}\nstderr:\n{}\nresult:\n{json:#}",
        String::from_utf8_lossy(&missing.stdout),
        String::from_utf8_lossy(&missing.stderr)
    );
    assert_eq!(missing.status.code(), Some(2), "{output}");
    assert!(
        output.contains("NOT CHECKED tool access bolt A: no drive_type"),
        "{output}"
    );
}

#[test]
fn r57_1_failing_fit_reports_parameter_and_its_allowed_band() {
    let project = fit_fixture::Project::new();
    let (output, json) =
        project.check_fits_with_json(r#""clearance_mm":0.5,"param":"lid_gap","gain":1.0"#);
    let text = format!(
        "exit={:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(3), "{text}");
    let parametric = json["records"]
        .as_array()
        .and_then(|records| records.iter().find_map(|r| r.get("parametric")))
        .unwrap_or_else(|| panic!("missing fit parameter evidence: {json:#}\n{text}"));
    assert_eq!(parametric["parameter"], "lid_gap", "{parametric:#}");
    assert_eq!(parametric["dependent_parts"][0], "hole", "{parametric:#}");
    let allowed = &parametric["allowed"];
    let lo = scad_core::num::produced(&allowed["lo"]).unwrap();
    let hi = scad_core::num::produced(&allowed["hi"]).unwrap();
    assert!((0.44..0.47).contains(&lo), "{allowed:#}");
    assert!((0.54..0.57).contains(&hi), "{allowed:#}");
    let pass_control = project.check_fits(r#""clearance_mm":0.2"#);
    assert_eq!(pass_control.status.code(), Some(0), "fit PASS control");
}

#[test]
fn r53_1_fail_receipt_blocks_release_gate_even_with_other_checks_passing() {
    let project = requirements_fixture::Project::new();
    project.validate();
    let spec = project.spec(
        r#"{"schema":1,"requirements":[{"id":"REQ-001","require":"source lint","select":{"check":"scad_lint"}}],"profiles":{"print":{"requirements":["REQ-001"]}}}"#,
    );
    let clean_coverage = project.run(&["coverage", &spec]);
    assert_eq!(
        clean_coverage.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&clean_coverage.stdout)
    );
    project.resign(|receipt| {
        receipt["checks"]["collisions"]["status"] = "FAIL".into();
        receipt["checks"]["joints"]["status"] = "PASS".into();
        receipt["checks"]["declarations"]["status"] = "PASS".into();
        if let Some(records) = receipt["records"].as_array_mut() {
            for record in records {
                if record["check"] == "collisions"
                    || record["check"] == "joints"
                    || record["check"] == "declarations"
                {
                    record["verdict"] = "PASS".into();
                }
            }
        }
    });
    let blocked = project.run(&["release-gate", &spec, "--profile", "print"]);
    let output = format!(
        "exit={:?}\nstdout:\n{}\nstderr:\n{}",
        blocked.status.code(),
        String::from_utf8_lossy(&blocked.stdout),
        String::from_utf8_lossy(&blocked.stderr)
    );
    assert_eq!(blocked.status.code(), Some(3), "{output}");
    assert!(output.contains("CHECK_RESULT collisions=FAIL"), "{output}");
    assert!(output.contains("uncovered validation failure"), "{output}");

    project.resign(|receipt| {
        receipt["checks"]["collisions"]["status"] = "PASS".into();
        receipt["checks"]["joints"]["status"] = "PASS".into();
        receipt["checks"]["declarations"]["status"] = "PASS".into();
        if let Some(records) = receipt["records"].as_array_mut() {
            for record in records {
                if record["check"] == "joints" || record["check"] == "declarations" {
                    record["verdict"] = "PASS".into();
                }
            }
        }
    });
    let pass = project.run(&["release-gate", &spec, "--profile", "print"]);
    let pass_output = String::from_utf8_lossy(&pass.stdout);
    assert_eq!(pass.status.code(), Some(2), "{pass_output}");
    assert!(
        pass_output.contains("HUMAN_APPROVAL WAITING"),
        "{pass_output}"
    );
    assert!(
        !pass_output.contains("RELEASE_STATUS: BLOCKED (uncovered validation failure)"),
        "{pass_output}"
    );
}

#[test]
fn r66_1_resting_pair_clash_between_samples_fails_with_a_no_clash_control() {
    resting_fixture::resting_turntable_clash_between_default_samples_fails();
}

#[test]
fn r68_1_two_headed_press_fit_rivet_fails_insertion_and_free_pin_control_passes() {
    let root = std::env::temp_dir().join(format!("ac-r68-1-{}", scad_core::unique_suffix()));
    let positioned = root.join("build/positioned");
    std::fs::create_dir_all(&positioned).unwrap();
    let plate = scad_mesh::boolean::difference(
        &press_fixture::box_mesh([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]),
        &press_fixture::cylinder(2.0, -1.0, 11.0),
    )
    .unwrap();
    let shaft = press_fixture::cylinder(1.5, 0.0, 10.0);
    let lower_head = press_fixture::cylinder(4.0, 0.0, 1.0);
    let upper_head = press_fixture::cylinder(4.0, 9.0, 10.0);
    let rivet = scad_mesh::boolean::union(&shaft, &lower_head)
        .and_then(|mesh| scad_mesh::boolean::union(&mesh, &upper_head))
        .unwrap();
    for (name, mesh) in [("plate", plate), ("rivet", rivet)] {
        scad_mesh::write_stl(
            &mut std::fs::File::create(positioned.join(format!("{name}.stl"))).unwrap(),
            &mesh,
        )
        .unwrap();
    }
    std::fs::write(
        root.join("assembly.json"),
        r#"{"press_fit":[{"pair":["rivet","plate"],"direction":[0,0,1]}]}"#,
    )
    .unwrap();
    let blocked = std::process::Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-assembly-sequence", "--project-dir"])
        .arg(&root)
        .output()
        .unwrap();
    let text = format!(
        "exit={:?}\nstdout:\n{}\nstderr:\n{}",
        blocked.status.code(),
        String::from_utf8_lossy(&blocked.stdout),
        String::from_utf8_lossy(&blocked.stderr)
    );
    assert_eq!(blocked.status.code(), Some(3), "{text}");
    assert!(text.contains("rivet"), "{text}");

    press_fixture::declared_six_point_one_mm_pin_keeps_a_free_press_fit_path();
    let _ = std::fs::remove_dir_all(root);
}
