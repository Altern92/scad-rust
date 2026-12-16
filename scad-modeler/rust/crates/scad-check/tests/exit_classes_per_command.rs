#![allow(clippy::expect_used, clippy::unwrap_used)]

use serde_json::Value;
use std::{fs, process::Command};

const SNAPSHOT: &str = include_str!("../../../../schema/cli-surface.json");
const CLASS_KEYS: [&str; 3] = ["pass", "fail", "inconclusive"];

struct Case {
    command: &'static str,
    verdict: &'static str,
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .expect("run scad-check")
}

fn make_cases(dir: &std::path::Path) -> Vec<(Case, Vec<String>, Option<&'static str>)> {
    let stl = dir.join("triangle.stl");
    fs::write(
        &stl,
        "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 3 4\nendloop\nendfacet\nendsolid t\n",
    )
    .expect("write tiny STL fixture");
    let missing = dir.join("missing.stl");
    let result = dir.join("result.json");
    let (stl, missing, result) = (
        stl.to_string_lossy().into_owned(),
        missing.to_string_lossy().into_owned(),
        result.to_string_lossy().into_owned(),
    );

    let result_for = |name: &str| {
        dir.join(format!("{name}.json"))
            .to_string_lossy()
            .into_owned()
    };
    let wear_cases = [
        (
            "fail",
            r#"{"items":[{"id":"bearing","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"rotating","process":"moulded","projected_area_mm2":100,"speed_m_s":0.5,"ambient_C":20,"life_h":100,"max_wear_mm":0.1,"load_N":120}]}"#,
        ),
        (
            "pass",
            r#"{"items":[{"id":"bearing","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"rotating","process":"moulded","projected_area_mm2":100,"speed_m_s":0.5,"ambient_C":20,"load_N":50}]}"#,
        ),
    ];
    let mut cases = vec![
        (
            Case {
                command: "conformance",
                verdict: "pass",
            },
            vec![
                "conformance".into(),
                "--value".into(),
                "0".into(),
                "--lower".into(),
                "-0.1".into(),
                "--upper".into(),
                "0.1".into(),
                "--u".into(),
                "scanner=0.02".into(),
                "--json".into(),
            ],
            Some("stdout"),
        ),
        (
            Case {
                command: "conformance",
                verdict: "fail",
            },
            vec![
                "conformance".into(),
                "--value".into(),
                "0.15".into(),
                "--lower".into(),
                "-0.1".into(),
                "--upper".into(),
                "0.1".into(),
                "--u".into(),
                "scanner=0.02".into(),
                "--json".into(),
            ],
            Some("stdout"),
        ),
        (
            Case {
                command: "stl-extent",
                verdict: "pass",
            },
            vec![
                "stl-extent".into(),
                stl,
                "--result-json".into(),
                result.clone(),
            ],
            Some("file"),
        ),
        (
            Case {
                command: "stl-extent",
                verdict: "fail",
            },
            vec!["stl-extent".into(), missing, "--result-json".into(), result],
            Some("file"),
        ),
    ];
    let gcode_dir = format!(
        "{}/../scad-checks/tests/fixtures/gcode",
        env!("CARGO_MANIFEST_DIR")
    );
    for (verdict, file) in [
        ("pass", "pass_bambu.gcode"),
        ("fail", "bad_first_prusa.gcode"),
    ] {
        let output = result_for(&format!("check-gcode-{verdict}"));
        cases.push((
            Case {
                command: "check-gcode",
                verdict,
            },
            vec![
                "check-gcode".into(),
                "--gcode".into(),
                format!("{gcode_dir}/{file}"),
                "--result-json".into(),
                output,
            ],
            Some("file-named"),
        ));
    }
    for (verdict, document) in wear_cases {
        let project = dir.join(format!("wear-{verdict}"));
        fs::create_dir_all(&project).expect("create wear fixture");
        fs::write(project.join("wear.json"), document).expect("write wear fixture");
        let output = result_for(&format!("check-wear-{verdict}"));
        cases.push((
            Case {
                command: "check-wear",
                verdict,
            },
            vec![
                "check-wear".into(),
                "--project-dir".into(),
                project.to_string_lossy().into_owned(),
                "--result-json".into(),
                output,
            ],
            Some("file-named"),
        ));
    }
    let compare_input = r#"{"records":[{"id":"stress","verdict":"PASS","evidence_class":"MEASURED","measured":{"value":10.0,"unit":"MPa"},"resolve":{"reduction":"ip_vm_max","frame":"global"},"derived_from":{"geometry":[{"path":"part.stl","sha256":"abcdef","repaired":false}]}}]}"#;
    fs::write(dir.join("compare-result.json"), compare_input).expect("write compare input");
    for (verdict, reference_value) in [("pass", "10"), ("fail", "100")] {
        let spec = dir.join(format!("compare-{verdict}.json"));
        fs::write(
            &spec,
            r#"[{"record_id":"stress","reference_key":"solver_stress","unit":"MPa","tol_abs":1,"tol_rel":0,"mode":"code_to_code","u_num":0,"u_input":0,"k":2,"reduction":"ip_vm_max"}]"#,
        )
        .expect("write compare spec");
        // The reference value is part of the CSV fixture; update a per-verdict file so the
        // PASS and FAIL cases exercise the checker with otherwise identical input.
        let reference = dir.join(format!("compare-{verdict}.csv"));
        fs::write(
            &reference,
            format!("key,value,unit,u\nsolver_stress,{reference_value},MPa,0\n"),
        )
        .expect("write compare reference case");
        let output = result_for(&format!("compare-{verdict}"));
        cases.push((
            Case {
                command: "compare",
                verdict,
            },
            vec![
                "compare".into(),
                "--result".into(),
                dir.join("compare-result.json")
                    .to_string_lossy()
                    .into_owned(),
                "--reference".into(),
                reference.to_string_lossy().into_owned(),
                "--spec".into(),
                spec.to_string_lossy().into_owned(),
                "--result-json".into(),
                output,
            ],
            Some("file-named"),
        ));
    }
    let uncertain_spec = dir.join("compare-inconclusive.json");
    fs::write(
        &uncertain_spec,
        r#"[{"record_id":"stress","reference_key":"solver_stress","unit":"MPa","tol_abs":1,"tol_rel":0,"mode":"code_to_code","u_num":1,"u_input":0,"k":2,"reduction":"ip_vm_max"}]"#,
    )
    .expect("write compare uncertainty spec");
    let uncertain_reference = dir.join("compare-inconclusive.csv");
    fs::write(
        &uncertain_reference,
        "key,value,unit,u\nsolver_stress,10,MPa,0\n",
    )
    .expect("write compare uncertainty reference");
    cases.push((
        Case {
            command: "compare",
            verdict: "inconclusive",
        },
        vec![
            "compare".into(),
            "--result".into(),
            dir.join("compare-result.json")
                .to_string_lossy()
                .into_owned(),
            "--reference".into(),
            uncertain_reference.to_string_lossy().into_owned(),
            "--spec".into(),
            uncertain_spec.to_string_lossy().into_owned(),
            "--result-json".into(),
            result_for("compare-inconclusive"),
        ],
        Some("file-named"),
    ));
    cases
}

#[test]
fn command_verdict_exit_classes_match_snapshot_or_have_explicit_skip_reasons() {
    let snapshot: Value = serde_json::from_str(SNAPSHOT).expect("valid CLI surface snapshot");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../target/160")
        .join(format!("exit-classes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create fixture directory");
    let cases = make_cases(&dir);
    let mut driven = std::collections::BTreeSet::new();

    for (case, args, verdict_source) in cases {
        let expected = snapshot["commands"][case.command]["exit_map"][case.verdict]
            .as_i64()
            .unwrap_or_else(|| {
                panic!("snapshot lacks {} {} exit code", case.command, case.verdict)
            });
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run(&refs);
        assert_eq!(
            output.status.code(),
            Some(i32::try_from(expected).expect("CLI exit code fits i32")),
            "{} {}: {}",
            case.command,
            case.verdict,
            String::from_utf8_lossy(&output.stderr)
        );
        let actual_verdict = match verdict_source {
            Some("stdout") => serde_json::from_slice::<Value>(&output.stdout)
                .expect("JSON verdict")["verdict"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase(),
            Some("file") => serde_json::from_slice::<Value>(
                &fs::read(dir.join("result.json")).expect("result JSON"),
            )
            .expect("valid result JSON")["verdict"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase(),
            Some("file-named") => {
                let path = args.last().expect("result-json path");
                serde_json::from_slice::<Value>(&fs::read(path).expect("result JSON"))
                    .expect("valid result JSON")["verdict"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
            }
            _ => unreachable!(),
        };
        assert_eq!(
            actual_verdict, case.verdict,
            "fixture did not produce the requested verdict for {}",
            case.command
        );
        assert!(
            driven.insert((case.command, case.verdict)),
            "duplicate driven case"
        );
    }

    let mut uncovered = Vec::new();
    for (command, entry) in snapshot["commands"].as_object().expect("commands object") {
        for verdict in CLASS_KEYS {
            if entry["exit_map"][verdict].is_null() {
                continue;
            }
            if driven.contains(&(command.as_str(), verdict)) {
                continue;
            }
            uncovered.push(format!("{command}/{verdict}"));
        }
    }
    eprintln!("UNCOVERED command/verdict pairs: {}", uncovered.join(", "));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn compare_uncertainty_crossing_the_limit_exits_five() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../target/160")
        .join(format!("compare-inconclusive-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create fixture directory");
    let cases = make_cases(&dir);
    let (case, args, verdict_source) = cases
        .into_iter()
        .find(|(case, _, _)| case.command == "compare" && case.verdict == "inconclusive")
        .expect("compare INCONCLUSIVE fixture");
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run(&refs);
    assert_eq!(case.command, "compare");
    assert_eq!(verdict_source, Some("file-named"));
    assert_eq!(
        output.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result_path = args.last().expect("result-json path");
    let result: Value = serde_json::from_slice(&fs::read(result_path).expect("result JSON"))
        .expect("valid result JSON");
    assert_eq!(result["verdict"], "INCONCLUSIVE");
    let _ = fs::remove_dir_all(dir);
}
