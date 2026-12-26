//! Project tests, coverage matrix, approval and release gate (NEXT.md [F]) end to end with a stub
//! OpenSCAD and a temporary SCAD_RECEIPT_KEY (never the user's key).
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[test]
fn approval_pause_environment_read_is_behind_the_test_feature() {
    let source = include_str!("../../scad-checks/src/requirements.rs");
    let read = source
        .find("std::env::var(\"SCAD_CHECK_TEST_APPROVAL_PAUSE_MS\")")
        .expect("approval pause seam exists");
    let gate = source[..read]
        .rfind("#[cfg(feature = \"test-seams\")]")
        .expect("approval pause seam is feature gated");
    assert!(
        read - gate < 100,
        "feature gate must directly guard the env read"
    );
}

struct Project {
    root: PathBuf,
    dir: PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

const LINT: &str =
    r#"{"id":"REQ-001","require":"sources lint clean","select":{"check":"scad_lint"}}"#;
const RENDER: &str =
    r#"{"id":"REQ-003","require":"every part renders","select":{"check":"render"}}"#;
const STRENGTH: &str = r#"{"id":"REQ-002","require":"lid survives 20 N","applies":"assembled, 20 C","select":{"check":"strength"}}"#;
const JOINTS: &str = r#"{"id":"REQ-004","require":"joints declared","select":{"check":"joints"}}"#;

fn tests_file(requirements: &[&str], profiles: &str) -> String {
    format!(
        r#"{{"schema":1,"requirements":[{}]{profiles}}}"#,
        requirements.join(",")
    )
}

impl Project {
    fn new() -> Self {
        let root = env::temp_dir().join(format!(
            "scad-req-cli-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        let dir = root.join("project");
        fs::create_dir_all(dir.join("parts")).unwrap();
        fs::write(dir.join("parts/board.scad"), "cube(1);\n").unwrap();
        fs::write(dir.join("parts/lid.scad"), "cube(1);\n").unwrap();
        stub_openscad(&root);
        Self { root, dir }
    }

    fn binary(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .current_dir(&self.dir)
            .env("SCAD_RECEIPT_KEY", self.root.join("receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.root.join("log"))
            .env("SCAD_PYTHON", self.root.join("missing-python"))
            .env("OPENSCAD", self.root.join("openscad-stub"))
            .env("FAKE_MESH", self.root.join("mesh.stl"))
            .env("SCAD_NO_CACHE", "1")
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_GEOMETRY_STATS")
            .env_remove("BACKEND");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.binary().args(args).output().unwrap()
    }

    fn validate(&self) {
        let out = self.run(&["validate", "--all"]);
        assert!(self.receipt_path().is_file(), "{}", stdout(&out));
    }

    /// A test file outside the project root, so rewriting it never stales the receipt.
    fn spec(&self, body: &str) -> String {
        let path = self.root.join("tests.json");
        fs::write(&path, body).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn receipt_path(&self) -> PathBuf {
        self.dir.join("build/.validation_state.json")
    }

    /// Edit the receipt and re-sign it with the test key (a same-rights agent can do this too).
    fn resign(&self, edit: impl FnOnce(&mut Value)) {
        let path = self.receipt_path();
        let mut receipt: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        receipt.as_object_mut().unwrap().remove("hmac");
        edit(&mut receipt);
        fs::write(&path, receipt.to_string()).unwrap();
        let out = self
            .binary()
            .args(["receipt-sign", "sign"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn set_record(&self, check: &str, verdict: &str, class: &str) {
        self.resign(|receipt| {
            for record in receipt["records"].as_array_mut().unwrap() {
                if record["check"] == check {
                    record["verdict"] = verdict.into();
                    record["evidence_class"] = class.into();
                }
            }
        });
    }
}

fn use_minimal_fit(p: &Project) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
    fs::remove_dir_all(p.dir.join("parts")).unwrap();
    fs::create_dir_all(p.dir.join("parts")).unwrap();
    for path in [
        "assembly.scad",
        "behavior.json",
        "joints.json",
        "params.scad",
        "parts/peg.scad",
    ] {
        fs::copy(example.join(path), p.dir.join(path)).unwrap();
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

/// COMPLETE as a word of its own; PROPOSED_COMPLETE and INCOMPLETE do not count.
fn says_complete(out: &Output) -> bool {
    stdout(out)
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| word == "COMPLETE")
}

fn stub_openscad(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let corners = [
        (0, 0, 0),
        (1, 0, 0),
        (1, 1, 0),
        (0, 1, 0),
        (0, 0, 1),
        (1, 0, 1),
        (1, 1, 1),
        (0, 1, 1),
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
    let mut stl = String::from("solid cube\n");
    for face in faces {
        stl.push_str("facet normal 0 0 1\nouter loop\n");
        for index in face {
            let (x, y, z) = corners[index];
            stl.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        stl.push_str("endloop\nendfacet\n");
    }
    stl.push_str("endsolid cube\n");
    fs::write(root.join("mesh.stl"), stl).unwrap();
    let fake = root.join("openscad-stub");
    fs::write(&fake, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version requirements-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncp \"$FAKE_MESH\" \"$out\"\n").unwrap();
    let mut permissions = fs::metadata(&fake).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&fake, permissions).unwrap();
}

// AC-1, AC-5 (coverage part), AC-6 and INCONCLUSIVE: each blocking condition alone keeps the
// matrix from exiting 0, and the all-PASS matrix says PROPOSED_COMPLETE, never COMPLETE.
#[test]
fn coverage_matrix_exits_by_the_worst_requirement() {
    let p = Project::new();
    p.validate();
    let pass = p.run(&["coverage", &p.spec(&tests_file(&[LINT, RENDER], ""))]);
    assert_eq!(code(&pass), 0, "{}", stdout(&pass));
    assert!(stdout(&pass).contains("REQUIREMENT REQ-001 PASS evidence=- records=1"));
    assert!(stdout(&pass).contains("STATUS: PROPOSED_COMPLETE"));
    assert!(!says_complete(&pass), "{}", stdout(&pass));

    // AC-1: a requirement without a PASS record (strength did not apply) is UNVERIFIED, exit 2.
    let unverified = p.run(&["coverage", &p.spec(&tests_file(&[LINT, STRENGTH], ""))]);
    assert_eq!(code(&unverified), 2, "{}", stdout(&unverified));
    assert!(stdout(&unverified).contains("REQUIREMENT REQ-002 UNVERIFIED"));
    assert!(stdout(&unverified).contains("STATUS: INCOMPLETE"));

    // AC-6: a FAIL record wins over an UNVERIFIED requirement.
    let fail = p.run(&["coverage", &p.spec(&tests_file(&[JOINTS, STRENGTH], ""))]);
    assert_eq!(code(&fail), 3, "{}", stdout(&fail));
    assert!(stdout(&fail).contains("REQUIREMENT REQ-004 FAIL"));

    // An INCONCLUSIVE record (signed) wins over UNVERIFIED, exit 5.
    p.set_record("scad_lint", "INCONCLUSIVE", "UNKNOWN");
    let inconclusive = p.run(&["coverage", &p.spec(&tests_file(&[LINT, STRENGTH], ""))]);
    assert_eq!(code(&inconclusive), 5, "{}", stdout(&inconclusive));
    assert!(!says_complete(&inconclusive));
}

#[test]
fn approval_inconclusive_is_not_an_exit_class() {
    let p = Project::new();
    let spec = p.spec(&tests_file(&[LINT], ""));
    p.validate();
    p.set_record("scad_lint", "INCONCLUSIVE", "UNKNOWN");

    let approval = p.run(&[
        "approval",
        "approve",
        &spec,
        "--quote",
        "reviewed inconclusive result",
    ]);
    // Skip approval/INCONCLUSIVE: approve records the human decision, so only its own
    // approval result determines the exit class; an inconclusive source record is not a verdict.
    assert_eq!(code(&approval), 0, "{}", stdout(&approval));
    assert!(
        stdout(&approval).contains("approved"),
        "{}",
        stdout(&approval)
    );
}

// AC-8: unsigned, edited, stale, single-part, other-version or record-less receipts are NOT
// CHECKED (exit 2) even when every requirement would PASS.
#[test]
fn coverage_is_not_checked_without_a_current_signed_receipt() {
    let p = Project::new();
    let spec = p.spec(&tests_file(&[LINT], ""));
    let before = p.run(&["coverage", &spec]);
    assert_eq!(code(&before), 2);
    assert!(stdout(&before).contains("NOT CHECKED (no validation artifacts)"));
    p.validate();
    assert_eq!(code(&p.run(&["coverage", &spec])), 0);

    let not_checked = |why: &str| {
        let out = p.run(&["coverage", &spec]);
        assert_eq!(code(&out), 2, "{why}: {}", stdout(&out));
        assert!(
            stdout(&out).contains("COVERAGE_MATRIX: NOT CHECKED"),
            "{why}"
        );
        assert!(!stdout(&out).contains("PROPOSED_COMPLETE"), "{why}");
    };
    let receipt = fs::read(p.receipt_path()).unwrap();
    let restore = || fs::write(p.receipt_path(), &receipt).unwrap();

    // Edited after signing.
    let mut edited: Value = serde_json::from_slice(&receipt).unwrap();
    edited["records"][0]["verdict"] = "PASS".into();
    edited["verdict"] = "PASS".into();
    fs::write(p.receipt_path(), edited.to_string()).unwrap();
    not_checked("edited after signing");
    restore();
    // Signed with another key.
    let out = p
        .binary()
        .env("SCAD_RECEIPT_KEY", p.root.join("other.key"))
        .args(["coverage", &spec])
        .output()
        .unwrap();
    assert_eq!(code(&out), 2);
    // Re-signed but missing records, from another checker version or a single-part run.
    p.resign(|r| {
        r.as_object_mut().unwrap().remove("records");
    });
    not_checked("no records");
    restore();
    p.resign(|r| r["skill"] = "scad-rust-0.0.0".into());
    not_checked("other version");
    restore();
    p.resign(|r| r["mode"] = "parts/lid.scad".into());
    not_checked("single-part receipt");
    restore();
    assert_eq!(
        code(&p.run(&["coverage", &spec])),
        0,
        "restored receipt passes"
    );
    // A declaration newer than the receipt, a changed source, a changed STL.
    fs::write(p.dir.join("joints.json"), r#"{"contacts":[]}"#).unwrap();
    not_checked("new declaration");
    fs::remove_file(p.dir.join("joints.json")).unwrap();
    assert_eq!(code(&p.run(&["coverage", &spec])), 0);
    fs::write(p.dir.join("build/lid.stl"), "solid x\nendsolid x\n").unwrap();
    not_checked("changed STL");
    p.validate();
    fs::write(p.dir.join("parts/lid.scad"), "cube(2);\n").unwrap();
    not_checked("changed source");
}

#[test]
fn define_receipt_cannot_support_coverage_or_release() {
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[LINT],
        ",\"profiles\":{\"print\":{\"requirements\":\"all\"}}",
    ));
    let validation = p.run(&["validate", "--all", "--define", "width=42"]);
    assert!(p.receipt_path().is_file(), "{}", stdout(&validation));
    assert_eq!(p.run(&["coverage", &spec]).status.code(), Some(2));
    assert!(stdout(&p.run(&["coverage", &spec])).contains("user supplied OpenSCAD defines"));
    let gate = p.run(&["release-gate", &spec, "--profile", "print"]);
    assert_ne!(code(&gate), 0);
    assert!(!says_complete(&gate));
}

#[test]
fn line_check_failure_beats_a_passing_subcheck_record() {
    let p = Project::new();
    p.validate();
    let spec = p.spec(&tests_file(
        &[r#"{"id":"DIM","require":"measured dimensions","select":{"check":"dimensions"}}"#],
        "",
    ));
    p.resign(|receipt| {
        receipt["checks"]["dimensions"]["status"] = "FAIL".into();
        let records = receipt["records"].as_array_mut().unwrap();
        records.retain(|record| {
            record["check"] != "dimensions" || record["id"] == "validate dimensions"
        });
        let line = records
            .iter_mut()
            .find(|record| record["id"] == "validate dimensions")
            .unwrap();
        line["verdict"] = "FAIL".into();
        records.push(serde_json::json!({"id":"parts/board.scad volume formula",
            "check":"volume_formula","verdict":"PASS","evidence_class":"MEASURED"}));
    });
    let out = p.run(&["coverage", &spec]);
    assert_eq!(code(&out), 3, "{}", stdout(&out));
    assert!(stdout(&out).contains("REQUIREMENT DIM FAIL"));
}

#[test]
fn selected_record_absence_cannot_fall_back_to_a_passing_check_line() {
    let joint_id = "joints.json contacts[board|lid]";
    for (check, id, required_record) in [
        ("collisions", joint_id, joint_id),
        ("strength", "loads.json cases[c1]", "loads.json cases[c1]"),
        ("fits", joint_id, joint_id),
    ] {
        let p = Project::new();
        fs::write(
            p.dir.join("joints.json"),
            r#"{"contacts":[{"pair":["board","lid"],"min_clearance_mm":0.2}]}"#,
        )
        .unwrap();
        fs::write(
            p.dir.join("loads.json"),
            r#"{"cases":[{"name":"c1","part":"lid"}]}"#,
        )
        .unwrap();
        p.validate();
        let select = format!(r#"{{"check":"{check}","id":"{id}"}}"#);
        let spec = p.spec(&tests_file(
            &[&format!(
                r#"{{"id":"SELECTED","require":"selected evidence","select":{select}}}"#
            )],
            "",
        ));
        p.resign(|receipt| {
            receipt["checks"][check]["status"] = "PASS".into();
            let version = receipt["checks"]["render"]["version"]
                .as_str()
                .unwrap_or("unknown")
                .to_owned();
            let records = receipt["records"].as_array_mut().unwrap();
            records.retain(|record| record["id"] != required_record);
            if let Some(line) = records
                .iter_mut()
                .find(|record| record["id"] == format!("validate {check}"))
            {
                line["verdict"] = "PASS".into();
            } else {
                let record = scad_core::record::Record::new(
                    format!("validate {check}"),
                    check,
                    version,
                    scad_core::record::Judged::Pass,
                    scad_core::record::EvidenceClass::Unknown,
                );
                scad_core::record::push(&record, records).unwrap();
            }
        });
        let out = p.run(&["coverage", &spec]);
        assert_eq!(code(&out), 2, "{check}: {}", stdout(&out));
        assert!(
            stdout(&out).contains("REQUIREMENT SELECTED UNVERIFIED"),
            "{check}: {}",
            stdout(&out)
        );
    }
}

#[test]
fn check_wide_coverage_requires_every_part_to_pass() {
    let p = Project::new();
    p.validate();
    let spec = p.spec(&tests_file(
        &[r#"{"id":"DIM","require":"all dimensions","select":{"check":"dimensions"}}"#],
        "",
    ));
    p.resign(|receipt| {
        receipt["checks"]["dimensions"]["status"] = "PASS".into();
        let records = receipt["records"].as_array_mut().unwrap();
        records.retain(|record| record["check"] != "dimensions");
        records.push(serde_json::json!({"id":"parts/board.scad dimensions",
            "check":"dimensions","verdict":"PASS","evidence_class":"MEASURED"}));
    });
    let out = p.run(&["coverage", &spec]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
    assert!(stdout(&out).contains("REQUIREMENT DIM UNVERIFIED"));
    assert!(stdout(&out).contains("1 of 2 subjects"));
}

#[test]
fn coverage_rechecks_a_damaged_interval_in_a_signed_receipt() {
    let p = Project::new();
    p.validate();
    let spec = p.spec(&tests_file(
        &[r#"{"id":"DIM","require":"all dimensions","select":{"check":"dimensions"}}"#],
        "",
    ));
    p.resign(|receipt| {
        receipt["checks"]["dimensions"]["status"] = "PASS".into();
        let records = receipt["records"].as_array_mut().unwrap();
        records.retain(|record| record["check"] != "dimensions");
        for part in ["board", "lid"] {
            records.push(serde_json::json!({
                "id": format!("parts/{part}.scad dimensions"),
                "check":"dimensions",
                "verdict":"PASS",
                "evidence_class":"MEASURED",
                "measured":{"uncertainty":{"hi":2},"limit":1,"sense":"at_least"}
            }));
        }
    });
    let out = p.run(&["coverage", &spec]);
    assert_eq!(code(&out), 5, "{}", stdout(&out));
    assert!(stdout(&out).contains("REQUIREMENT DIM INCONCLUSIVE"));
}

#[test]
fn audit_rechecks_signed_dynamics_pass_intervals_for_scenarios() {
    fn check(record_verdict: &str, uncertainty: Value, expected: &str) {
        let p = Project::new();
        fs::write(
            p.dir.join("scenarios.json"),
            r#"{"required":[{"id":"use","kind":"normal","reason":"everyday handling"}]}"#,
        )
        .unwrap();
        fs::write(
            p.dir.join("dynamics.json"),
            r#"{"modal":[{"name":"beam_modal","part":"board","E_mpa":210000,"nu":0.3,"density_kg_m3":7850,"min_freq_hz":1,"h_mm":[40,20,10],"max_dofs":500000,"fixed":[{"plane":"x","at":0,"dof":"xyz"}],"excitations":[{"scenario":"use","source":"test motor","rpm":600,"orders":[1,2],"separation":0.2,"reason":"test margin"}]}]}"#,
        )
        .unwrap();
        p.validate();
        p.resign(|receipt| {
            let records = receipt["records"].as_array_mut().unwrap();
            records.retain(|record| record["check"] != "dynamics");
            records.push(serde_json::json!({
                "id":"dynamics.json modal[beam_modal]",
                "check":"dynamics",
                "verdict":record_verdict,
                "evidence_class":"MEASURED",
                "measured":{"uncertainty":uncertainty,"limit":1,"sense":"at_least"}
            }));
        });
        let result = p.root.join("audit.json");
        let out = p
            .binary()
            .arg("audit")
            .arg(&p.dir)
            .args(["--result-json"])
            .arg(&result)
            .output()
            .unwrap();
        assert!(result.is_file(), "{}", stdout(&out));
        let json: Value = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
        let row = json["data"]["scenarios"]["required"]
            .as_array()
            .unwrap_or_else(|| panic!("scenario result missing: {json:#}\n{}", stdout(&out)))
            .iter()
            .find(|row| row["id"] == "use")
            .unwrap();
        assert_eq!(row["verdict"], expected, "{row:#}\n{}", stdout(&out));
    }

    check("PASS", serde_json::json!({"hi":2}), "UNVERIFIED");
    check(
        "PASS",
        serde_json::json!({"lo":1.1,"hi":1.2,"bound":"proven"}),
        "PASS",
    );
    check("PASS", Value::Null, "PASS");
    check("FAIL", serde_json::json!({"hi":2}), "FAIL");
}

#[test]
fn dimensions_check_wide_subjects_skip_parts_with_no_bbox() {
    let p = Project::new();
    fs::write(
        p.dir.join("parts/board.scad"),
        "// EXPECTED_BBOX: [1, 1, 1]\ncube(1);\n",
    )
    .unwrap();
    fs::write(
        p.dir.join("parts/lid.scad"),
        "// NO_BBOX: intentionally outside the dimension requirement\ncube(1);\n",
    )
    .unwrap();
    let spec = p.spec(&tests_file(
        &[r#"{"id":"DIM","require":"all applicable dimensions","select":{"check":"dimensions"}}"#],
        "",
    ));
    p.validate();
    let out = p.run(&["coverage", &spec]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    assert!(
        stdout(&out).contains("REQUIREMENT DIM PASS"),
        "{}",
        stdout(&out)
    );
    assert!(stdout(&out).contains("1 of 1 subjects"), "{}", stdout(&out));
}

#[test]
fn aggregate_check_requirements_use_real_validation_line_records() {
    let p = Project::new();
    p.validate();
    let checks = [
        "topology",
        "proportions",
        "silhouette",
        "bore_reachability",
        "printability",
        "fasteners",
    ];
    let requirements: Vec<_> = checks
        .iter()
        .enumerate()
        .map(|(index, check)| {
            format!(
                r#"{{"id":"AGG-{index}","require":"{check} whole check","select":{{"check":"{check}"}}}}"#
            )
        })
        .collect();
    let requirement_refs: Vec<_> = requirements.iter().map(String::as_str).collect();
    let spec = p.spec(&tests_file(&requirement_refs, ""));
    let out = p.run(&["coverage", &spec]);
    let receipt: Value = serde_json::from_slice(&fs::read(p.receipt_path()).unwrap()).unwrap();
    for (index, check) in checks.iter().enumerate() {
        let line = format!("validate {check}");
        assert!(
            receipt["records"]
                .as_array()
                .unwrap()
                .iter()
                .any(|record| record["id"] == line),
            "missing real validation status for {check}"
        );
        assert!(stdout(&out).contains(&format!("REQUIREMENT AGG-{index}")));
    }
    assert!(
        !stdout(&out).contains("subjects"),
        "aggregate checks are line-scoped"
    );
    assert!(
        stdout(&out).contains("REQUIREMENT AGG-4 UNVERIFIED"),
        "the real printability advisory is not PASS evidence: {}",
        stdout(&out)
    );
}

#[test]
fn sensitivity_effect_requires_parameter_and_part_selectors() {
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[r#"{"id":"EFFECT","require":"width changes x","select":{"check":"sensitivity","effect":{"quantity":"x","direction":"increase","part":"board"}}}"#],
        "",
    ));
    let out = p.run(&["coverage", &spec]);
    assert_eq!(code(&out), 4, "{}", stdout(&out));
    assert!(String::from_utf8_lossy(&out.stderr).contains("parameter"));
}

#[test]
fn nested_markdown_declaration_changes_invalidate_coverage_receipt() {
    let p = Project::new();
    p.validate();
    let spec = p.spec(&tests_file(&[LINT], ""));
    fs::create_dir_all(p.dir.join("docs/nested")).unwrap();
    fs::write(p.dir.join("docs/nested/plan.md"), "updated design input\n").unwrap();
    let out = p.run(&["coverage", &spec]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
    assert!(stdout(&out).contains("NOT CHECKED"));
}

#[test]
fn library_files_are_hashed_under_lib_keys_and_invalidate_coverage() {
    let p = Project::new();
    let library_root = p.root.join("openscad-libraries");
    fs::create_dir_all(library_root.join("TestLib")).unwrap();
    let library = library_root.join("TestLib/helper.scad");
    fs::write(&library, "module helper() {}\n").unwrap();
    fs::write(
        p.dir.join("parts/board.scad"),
        "use <TestLib/helper.scad>;\ncube(1);\n",
    )
    .unwrap();
    let spec = p.spec(&tests_file(&[LINT], ""));
    let validation = p
        .binary()
        .env("OPENSCADPATH", &library_root)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert!(p.receipt_path().is_file(), "{}", stdout(&validation));
    let receipt: Value = serde_json::from_slice(&fs::read(p.receipt_path()).unwrap()).unwrap();
    assert!(
        receipt["sources"]["lib:TestLib/helper.scad"]
            .as_str()
            .is_some(),
        "{:?}",
        receipt["sources"]
    );
    fs::write(&library, "module helper() { sphere(1); }\n").unwrap();
    let stale = p
        .binary()
        .env("OPENSCADPATH", &library_root)
        .args(["coverage", &spec])
        .output()
        .unwrap();
    assert_eq!(code(&stale), 2, "{}", stdout(&stale));
    assert!(
        stdout(&stale).contains("SCAD sources changed"),
        "{}",
        stdout(&stale)
    );
}

#[test]
fn direct_library_file_is_hashed_and_invalidates_coverage() {
    let p = Project::new();
    let library_root = p.root.join("openscad-libraries");
    fs::create_dir_all(&library_root).unwrap();
    let library = library_root.join("threads.scad");
    fs::write(&library, "module thread() {}\n").unwrap();
    fs::write(
        p.dir.join("parts/board.scad"),
        "use <threads.scad>;\ncube(1);\n",
    )
    .unwrap();
    let spec = p.spec(&tests_file(&[LINT], ""));
    let validation = p
        .binary()
        .env("OPENSCADPATH", &library_root)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert!(p.receipt_path().is_file(), "{}", stdout(&validation));
    let receipt: Value = serde_json::from_slice(&fs::read(p.receipt_path()).unwrap()).unwrap();
    assert!(receipt["sources"]["lib:threads.scad"].as_str().is_some());
    fs::write(&library, "module thread() { sphere(1); }\n").unwrap();
    let stale = p
        .binary()
        .env("OPENSCADPATH", &library_root)
        .args(["coverage", &spec])
        .output()
        .unwrap();
    assert_eq!(code(&stale), 2, "{}", stdout(&stale));
    assert!(
        stdout(&stale).contains("SCAD sources changed"),
        "{}",
        stdout(&stale)
    );
}

#[test]
fn stackup_sample_file_is_hashed_and_invalidates_coverage() {
    let p = Project::new();
    fs::write(
        p.dir.join("stackup.json"),
        r#"{"chains":[{"links":[{"dist":{"samples_file":"samples.txt"}}]}]}"#,
    )
    .unwrap();
    fs::write(p.dir.join("samples.txt"), "0.1\n0.2\n").unwrap();
    let spec = p.spec(&tests_file(&[LINT], ""));
    let validation = p.run(&["validate", "--all"]);
    assert!(p.receipt_path().is_file(), "{}", stdout(&validation));
    let receipt: Value = serde_json::from_slice(&fs::read(p.receipt_path()).unwrap()).unwrap();
    assert!(receipt["declarations"]["samples.txt"].as_str().is_some());
    fs::write(p.dir.join("samples.txt"), "0.1\n0.9\n").unwrap();
    let stale = p.run(&["coverage", &spec]);
    assert_eq!(code(&stale), 2, "{}", stdout(&stale));
    assert!(
        stdout(&stale).contains("project declarations changed"),
        "{}",
        stdout(&stale)
    );
}

// The default file name, --result-json rows, and usage errors (exit 4) for a bad file.
#[test]
fn coverage_default_file_result_json_and_usage_errors() {
    let p = Project::new();
    fs::write(p.dir.join("scad_tests.json"), tests_file(&[LINT], "")).unwrap();
    p.validate();
    let result = p.root.join("result.json");
    let out = p
        .binary()
        .args(["coverage", "--result-json"])
        .arg(&result)
        .output()
        .unwrap();
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    let doc: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
    assert_eq!(doc["requirements"][0]["id"], "REQ-001");
    assert_eq!(doc["requirements"][0]["verdict"], "PASS");
    let schema: Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json")).unwrap();
    assert!(jsonschema::validator_for(&schema).unwrap().is_valid(&doc));

    let limit =
        r#"{"id":"REQ-009","require":"x","select":{"check":"fits"},"min_clearance_mm":0.01}"#;
    for (body, want) in [
        (tests_file(&[limit], ""), "min_clearance_mm"),
        (
            tests_file(
                &[r#"{"id":"R1","require":"x","select":{"check":"fits","parts":["ghost","lid"]}}"#],
                "",
            ),
            "no part named 'ghost'",
        ),
        ("{".into(), "EOF"),
    ] {
        let out = p.run(&["coverage", &p.spec(&body)]);
        assert_eq!(code(&out), 4, "{body}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(want),
            "{body}"
        );
        assert!(out.stdout.is_empty());
    }
    let missing = p.run(&["coverage", "no-such-file.json"]);
    assert_eq!(code(&missing), 4);
}

// select.check is a closed list: every CHECK_RESULT name validate prints must be in it.
#[test]
fn every_announced_check_name_is_selectable() {
    let p = Project::new();
    fs::write(p.dir.join("joints.json"), r#"{"contacts":[]}"#).unwrap();
    let out = p.run(&["validate", "--all"]);
    let names: Vec<String> = stdout(&out)
        .lines()
        .filter_map(|l| {
            Some(
                l.strip_prefix("CHECK_RESULT ")?
                    .split_once('=')?
                    .0
                    .to_owned(),
            )
        })
        .collect();
    assert!(names.len() > 20, "{}", stdout(&out));
    assert!(
        names.contains(&"wear".to_owned()),
        "wear gate was not announced: {}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("CHECK_RESULT wear=SKIP"),
        "absent wear.json must be SKIP"
    );
    for name in names {
        assert!(
            scad_checks::requirements::CHECKS.contains(&name.as_str()),
            "{name}"
        );
    }
}

// F3: `test` validates first, so a fresh project goes straight to a matrix; a validate that
// cannot run is NOT CHECKED even with an older, still-current receipt on disk.
#[test]
fn test_command_validates_then_reports_coverage() {
    let p = Project::new();
    let spec = p.spec(&tests_file(&[LINT, RENDER], ""));
    let out = p.run(&["test", &spec]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    let text = stdout(&out);
    assert!(text.contains("CHECK_RESULT scad_lint=PASS"), "{text}");
    assert!(text.contains("STATUS: PROPOSED_COMPLETE"), "{text}");
    assert!(!says_complete(&out));
    let out = p.run(&["test", &p.spec(&tests_file(&[LINT, STRENGTH], ""))]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));

    let spec = p.spec(&tests_file(&[LINT], ""));
    assert_eq!(code(&p.run(&["coverage", &spec])), 0);
    let no_openscad = p
        .binary()
        .env("OPENSCAD", p.root.join("missing-openscad"))
        .args(["test", &spec])
        .output()
        .unwrap();
    assert_eq!(code(&no_openscad), 2, "{}", stdout(&no_openscad));
    assert!(stdout(&no_openscad).contains("NOT CHECKED (validate --all could not run)"));
    assert!(!stdout(&no_openscad).contains("PROPOSED_COMPLETE"));
    // A bad file is a usage error before anything renders.
    let bad = p.run(&["test", &p.spec("{}")]);
    assert_eq!(code(&bad), 4);
    assert!(bad.stdout.is_empty());
}

fn status_lines(out: &Output) -> Vec<String> {
    stdout(out).lines().map(str::to_owned).collect()
}

fn approval_status(p: &Project, spec: &str) -> (i32, Vec<String>) {
    let out = p.run(&["approval", "status", spec]);
    let lines = status_lines(&out)
        .into_iter()
        .filter(|line| {
            [
                "SPEC_CHECKSUM ",
                "GEOMETRY ",
                "INPUTS ",
                "CHECKER ",
                "HUMAN_APPROVAL ",
            ]
            .iter()
            .any(|prefix| line.starts_with(prefix))
        })
        .collect();
    (code(&out), lines)
}

fn expect(states: [&str; 5]) -> Vec<String> {
    vec![
        format!("SPEC_CHECKSUM {}", states[0]),
        format!("GEOMETRY {}", states[1]),
        format!("INPUTS {}", states[2]),
        format!("CHECKER {}", states[3]),
        format!("HUMAN_APPROVAL {}", states[4]),
    ]
}

// AC-2 / P76: checksum state and approval apart; a changed spec, geometry or checker voids it.
#[test]
fn approval_is_voided_by_a_changed_spec_geometry_or_checker() {
    use sha2::{Digest, Sha256};
    let p = Project::new();
    let body = tests_file(&[LINT], "");
    let spec = p.spec(&body);
    let early = p.run(&["approval", "approve", &spec, "--quote", "taip, tinka"]);
    assert_eq!(code(&early), 4, "no receipt yet: {}", stdout(&early));
    p.validate();
    assert_eq!(
        approval_status(&p, &spec),
        (
            2,
            expect([
                "UNRECORDED",
                "UNRECORDED",
                "UNRECORDED",
                "UNRECORDED",
                "WAITING"
            ])
        )
    );
    for quote in [None, Some("   "), Some("short")] {
        let mut args = vec!["approval", "approve", spec.as_str()];
        args.extend(quote.map(|q| ["--quote", q]).into_iter().flatten());
        assert_eq!(code(&p.run(&args)), 4);
    }
    assert!(!p.dir.join("requirements.lock").exists());
    let ok = p.run(&["approval", "approve", &spec, "--quote", "taip, tinka"]);
    assert_eq!(code(&ok), 0, "{}", stdout(&ok));
    let approved = (0, expect(["MATCH", "MATCH", "MATCH", "MATCH", "APPROVED"]));
    assert_eq!(approval_status(&p, &spec), approved);
    let other_profile = p
        .binary()
        .env("SCAD_REQUIREMENTS_PROFILE", "print")
        .args(["approval", "status", &spec])
        .output()
        .unwrap();
    assert_eq!(code(&other_profile), 2);
    assert!(stdout(&other_profile).contains("APPROVAL_PROFILE CHANGED"));

    // Spec changed.
    p.spec(&format!("{body}\n"));
    assert_eq!(
        approval_status(&p, &spec),
        (2, expect(["CHANGED", "MATCH", "MATCH", "MATCH", "VOID"]))
    );
    p.spec(&body);
    assert_eq!(approval_status(&p, &spec), approved);

    // One STL digest changed (re-rendered and re-signed): geometry changed.
    let stl = p.dir.join("build/lid.stl");
    let original = fs::read(&stl).unwrap();
    let mut changed = original.clone();
    changed.extend_from_slice(b"\n");
    fs::write(&stl, &changed).unwrap();
    let digest = format!("{:x}", Sha256::digest(&changed));
    p.resign(|r| r["rendered_stls"]["build/lid.stl"] = digest.into());
    assert_eq!(
        approval_status(&p, &spec),
        (2, expect(["MATCH", "STALE", "MATCH", "MATCH", "STALE"]))
    );
    // Changed on disk but not re-validated: geometry unverified, still void.
    fs::write(&stl, &original).unwrap();
    assert_eq!(
        approval_status(&p, &spec),
        (
            2,
            expect(["MATCH", "UNVERIFIED", "STALE", "MATCH", "STALE"])
        )
    );
    p.validate();
    assert_eq!(approval_status(&p, &spec), approved);

    // Checker version changed.
    let lock_path = p.dir.join("requirements.lock");
    let lock_bytes = fs::read(&lock_path).unwrap();
    let mut lock: Value = serde_json::from_slice(&lock_bytes).unwrap();
    lock["checker_version"] = "scad-rust-0.0.1".into();
    fs::write(&lock_path, lock.to_string()).unwrap();
    assert_eq!(
        approval_status(&p, &spec),
        (2, expect(["MATCH", "MATCH", "MATCH", "CHANGED", "VOID"]))
    );
    // Every checksum matches but nobody approved: waiting, not approved.
    let mut lock: Value = serde_json::from_slice(&lock_bytes).unwrap();
    lock["quote"] = "".into();
    fs::write(&lock_path, lock.to_string()).unwrap();
    assert_eq!(
        approval_status(&p, &spec),
        (2, expect(["MATCH", "MATCH", "MATCH", "MATCH", "WAITING"]))
    );
    fs::write(&lock_path, "not json").unwrap();
    assert_eq!(
        approval_status(&p, &spec),
        (
            2,
            expect([
                "UNVERIFIED",
                "UNVERIFIED",
                "UNVERIFIED",
                "UNVERIFIED",
                "VOID"
            ])
        )
    );
}

#[test]
fn approval_is_refused_when_coverage_has_a_fail() {
    let p = Project::new();
    fs::write(p.dir.join("attachments.json"), "{}\n").unwrap();
    let spec = p.spec(&tests_file(&[LINT], ""));
    p.validate();
    p.resign(|receipt| {
        receipt["checks"]["scad_lint"]["status"] = "FAIL".into();
        let line = receipt["records"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|record| record["id"] == "validate scad_lint")
            .unwrap();
        line["verdict"] = "FAIL".into();
    });
    let approval = p
        .binary()
        .env(
            "SCAD_CHECK_TEST_APPROVAL_EDIT_DECLARATION",
            "attachments.json",
        )
        .args([
            "approval",
            "approve",
            &spec,
            "--quote",
            "reviewed after failure",
        ])
        .output()
        .unwrap();
    assert_eq!(code(&approval), 3, "{}", stdout(&approval));
    assert!(stdout(&approval).contains("approval refused: coverage contains FAIL"));
    assert!(!p.dir.join("requirements.lock").exists());
    assert_eq!(fs::read(p.dir.join("attachments.json")).unwrap(), b"{}\n");
}

#[test]
fn approval_rechecks_declarations_before_publishing_and_status_reports_stale() {
    let p = Project::new();
    fs::write(p.dir.join("attachments.json"), "{}\n").unwrap();
    let profiles = r#", "profiles":{"print":{"requirements":["REQ-001","REQ-003"]}}"#;
    let spec = p.spec(&tests_file(&[LINT, RENDER], profiles));
    p.validate();
    let child = p
        .binary()
        .env("SCAD_REQUIREMENTS_PROFILE", "print")
        .env("SCAD_CHECK_TEST_APPROVAL_PAUSE_MS", "3000")
        .args(["approval", "approve", &spec, "--quote", "reviewed inputs"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Edit a declaration after approve wrote its temporary lock and before it rechecks the inputs.
    let tmp = p.dir.join("requirements.lock.tmp");
    let start = std::time::Instant::now();
    while !tmp.exists() {
        assert!(
            // This is a hang deadline around a child process on loaded macOS runners.
            start.elapsed().as_secs() < 120,
            "approve never wrote {}",
            tmp.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    fs::write(p.dir.join("attachments.json"), "{\"edited\": true}\n").unwrap();
    let changed = child.wait_with_output().unwrap();
    assert_eq!(
        code(&changed),
        2,
        "{} {}",
        stdout(&changed),
        String::from_utf8_lossy(&changed.stderr)
    );
    assert!(stdout(&changed).contains("inputs changed since the checking run: declarations"));
    assert!(!p.dir.join("requirements.lock").exists());

    p.validate();
    assert_eq!(
        code(
            &p.binary()
                .env("SCAD_REQUIREMENTS_PROFILE", "print")
                .args(["approval", "approve", &spec, "--quote", "reviewed inputs"])
                .output()
                .unwrap()
        ),
        0
    );
    fs::write(p.dir.join("attachments.json"), "{ }\n").unwrap();
    let status = p
        .binary()
        .env("SCAD_REQUIREMENTS_PROFILE", "print")
        .args(["approval", "status", &spec])
        .output()
        .unwrap();
    assert_eq!(code(&status), 2);
    assert!(
        stdout(&status).contains("INPUTS STALE"),
        "{}",
        stdout(&status)
    );
    let gate = p.run(&["release-gate", &spec, "--profile", "print"]);
    assert_eq!(code(&gate), 2, "{}", stdout(&gate));
    assert!(
        stdout(&gate).contains("APPROVAL_STATUS: STALE"),
        "{}",
        stdout(&gate)
    );
}

#[test]
fn approval_refuses_when_the_spec_changes_before_publishing() {
    let p = Project::new();
    let profiles = r#", "profiles":{"print":{"requirements":["REQ-001","REQ-003"]}}"#;
    let spec = p.spec(&tests_file(&[LINT, RENDER], profiles));
    p.validate();
    let child = p
        .binary()
        .env("SCAD_REQUIREMENTS_PROFILE", "print")
        .env("SCAD_CHECK_TEST_APPROVAL_PAUSE_MS", "3000")
        .args(["approval", "approve", &spec, "--quote", "reviewed inputs"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let tmp = p.dir.join("requirements.lock.tmp");
    let start = std::time::Instant::now();
    while !tmp.exists() {
        assert!(
            // This is a hang deadline around a child process on loaded macOS runners.
            start.elapsed().as_secs() < 120,
            "approve never wrote {}",
            tmp.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let spec_path = p.dir.join(&spec);
    let mut text = fs::read_to_string(&spec_path).unwrap();
    text.push('\n');
    fs::write(&spec_path, text).unwrap();
    let changed = child.wait_with_output().unwrap();
    assert_eq!(code(&changed), 2, "{}", stdout(&changed));
    assert!(stdout(&changed).contains("inputs changed since the checking run: spec"));
    assert!(!p.dir.join("requirements.lock").exists());
    assert!(!tmp.exists());
}

#[test]
fn concurrent_approvals_leave_a_complete_lock() {
    let p = Project::new();
    let profiles = r#", "profiles":{"print":{"requirements":["REQ-001","REQ-003"]}}"#;
    let spec = p.spec(&tests_file(&[LINT, RENDER], profiles));
    p.validate();
    let mut first = p.binary();
    first.env("SCAD_REQUIREMENTS_PROFILE", "print");
    first.args(["approval", "approve", &spec, "--quote", "first approval"]);
    let mut second = p.binary();
    second.env("SCAD_REQUIREMENTS_PROFILE", "print");
    second.args(["approval", "approve", &spec, "--quote", "second approval"]);
    let a = first.spawn().unwrap();
    let b = second.spawn().unwrap();
    assert!(a.wait_with_output().unwrap().status.success());
    assert!(b.wait_with_output().unwrap().status.success());
    let lock: Value =
        serde_json::from_slice(&fs::read(p.dir.join("requirements.lock")).unwrap()).unwrap();
    assert!(lock["quote"] == "first approval" || lock["quote"] == "second approval");
    let status = p
        .binary()
        .env("SCAD_REQUIREMENTS_PROFILE", "print")
        .args(["approval", "status", &spec])
        .output()
        .unwrap();
    assert_eq!(code(&status), 0);
}

const STRICT: &str = r#"{"id":"REQ-005","require":"renders, proven","select":{"check":"render"},"min_evidence":"BOUNDED"}"#;
const PROFILES: &str = r#","profiles":{
  "print":{"requirements":["REQ-001","REQ-003"],"min_evidence":"UNKNOWN"},
  "measured":{"requirements":["REQ-001","REQ-003"],"min_evidence":"MEASURED"},
  "strict":{"requirements":["REQ-005"]},
  "strength":{"requirements":["REQ-001","REQ-002"]},
  "joints":{"requirements":["REQ-004","REQ-002"]},
  "everything":{"requirements":"all"}}"#;

fn gate(p: &Project, spec: &str, profile: &str) -> Output {
    p.run(&["release-gate", spec, "--profile", profile])
}

/// Exit code of the gate; any non-zero gate must not say COMPLETE.
fn gate_code(p: &Project, spec: &str, profile: &str) -> i32 {
    let out = gate(p, spec, profile);
    let c = code(&out);
    assert_eq!(says_complete(&out), c == 0, "{profile}: {}", stdout(&out));
    if c != 0 {
        assert!(stdout(&out).contains("RELEASE_STATUS: BLOCKED") || out.stdout.is_empty());
    }
    c
}

// AC-1, AC-3, AC-5 and the gate steps: the PASS path, then each blocking condition alone.
/// The stub project fails or cannot decide several checks that no requirement covers, and each of
/// them blocks the gate on its own. Tests of the later gate steps start from a receipt without them.
fn pass_open_checks(p: &Project) {
    fn pass(verdict: &mut Value) {
        if *verdict == "FAIL" || *verdict == "INCONCLUSIVE" {
            *verdict = "PASS".into();
        }
    }
    p.resign(|receipt| {
        for check in receipt["checks"].as_object_mut().unwrap().values_mut() {
            pass(&mut check["status"]);
        }
        for record in receipt["records"].as_array_mut().unwrap() {
            pass(&mut record["verdict"]);
            // A PASS whose interval crosses its limit still counts as inconclusive.
            record.as_object_mut().unwrap().remove("measured");
        }
    });
}

#[test]
fn release_gate_completes_only_when_every_step_passes() {
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[LINT, STRENGTH, RENDER, JOINTS, STRICT],
        PROFILES,
    ));
    // Step 2: no receipt.
    assert_eq!(gate_code(&p, &spec, "print"), 2);
    p.validate();
    // A profile cannot hide a failing global check outside its requirement rows.
    p.resign(|receipt| receipt["checks"]["declarations"]["status"] = "FAIL".into());
    let out = gate(&p, &spec, "print");
    assert_eq!(code(&out), 3, "{}", stdout(&out));
    assert!(stdout(&out).contains("CHECK_RESULT declarations=FAIL"));
    assert!(stdout(&out).contains("RELEASE_STATUS: BLOCKED"));
    // With every global check passing, approval and the profile rows control completion.
    pass_open_checks(&p);
    assert_eq!(gate_code(&p, &spec, "print"), 2);
    assert!(stdout(&gate(&p, &spec, "print")).contains("HUMAN_APPROVAL WAITING"));
    let ok = p
        .binary()
        .env("SCAD_REQUIREMENTS_PROFILE", "print")
        .args(["approval", "approve", &spec, "--quote", "taip, tinka"])
        .output()
        .unwrap();
    assert_eq!(code(&ok), 0, "{}", stdout(&ok));
    let complete = gate(&p, &spec, "print");
    assert_eq!(code(&complete), 0, "{}", stdout(&complete));
    assert!(stdout(&complete).contains("RELEASE_STATUS: COMPLETE profile=print"));
    assert!(stdout(&complete).contains("APPROVAL_QUOTE taip, tinka"));
    assert_eq!(stdout(&complete).matches("APPROVAL_QUOTE").count(), 1);
    assert!(stdout(&complete).contains("APPROVAL_DATE "));
    let lock: serde_json::Value =
        serde_json::from_slice(&fs::read(p.dir.join("requirements.lock")).unwrap()).unwrap();
    assert_eq!(lock["quote"], "taip, tinka");
    assert_ne!(lock["quote"], "not the approved quote");
    // Schema 2 TBR blocks the gate, even with current approval.
    let baseline_spec = fs::read_to_string(&spec).unwrap();
    fs::write(
        &spec,
        r#"{"schema":2,"requirements":[{"id":"REQ-TBR","require":"future","select":{"check":"scad_lint"},"status":"tbr"}],"profiles":{"print":{"requirements":"all"}}}"#,
    )
    .unwrap();
    let pending = gate(&p, &spec, "print");
    assert_eq!(code(&pending), 2, "{}", stdout(&pending));
    assert!(stdout(&pending).contains("REQUIREMENT REQ-TBR status=tbr"));
    fs::write(&spec, baseline_spec).unwrap();
    assert_eq!(gate_code(&p, &spec, "print"), 0);

    // FAIL outranks missing data and INCONCLUSIVE remains distinct.
    p.set_record("joints", "FAIL", "UNKNOWN");
    assert_eq!(gate_code(&p, &spec, "joints"), 3);
    assert_eq!(gate_code(&p, &spec, "everything"), 3);
    p.set_record("joints", "PASS", "UNKNOWN");
    p.set_record("strength", "NOT_APPLICABLE", "UNKNOWN");
    assert_eq!(gate_code(&p, &spec, "strength"), 2);
    assert!(stdout(&gate(&p, &spec, "strength")).contains("REQUIREMENT REQ-002 UNVERIFIED"));
    assert_eq!(gate_code(&p, &spec, "measured"), 2);
    assert!(
        stdout(&gate(&p, &spec, "measured")).contains("EVIDENCE REQ-001 UNKNOWN below MEASURED")
    );
    assert_eq!(gate_code(&p, &spec, "strict"), 2);
    p.set_record("render", "PASS", "PROVEN");
    let strict_approval = p
        .binary()
        .env("SCAD_REQUIREMENTS_PROFILE", "strict")
        .args([
            "approval",
            "approve",
            &spec,
            "--quote",
            "strict is approved",
        ])
        .output()
        .unwrap();
    assert_eq!(code(&strict_approval), 0, "{}", stdout(&strict_approval));
    // The test edited only the synthesized line record; that record cannot satisfy BOUNDED evidence.
    assert_eq!(gate_code(&p, &spec, "strict"), 2);
    p.set_record("scad_lint", "INCONCLUSIVE", "UNKNOWN");
    assert_eq!(gate_code(&p, &spec, "print"), 5);
    p.set_record("scad_lint", "PASS", "UNKNOWN");
    let print_approval = p
        .binary()
        .env("SCAD_REQUIREMENTS_PROFILE", "print")
        .args(["approval", "approve", &spec, "--quote", "print is approved"])
        .output()
        .unwrap();
    assert_eq!(code(&print_approval), 0, "{}", stdout(&print_approval));
    assert_eq!(gate_code(&p, &spec, "print"), 0);
    let receipt_bytes = fs::read(p.receipt_path()).unwrap();
    let mut edited: Value = serde_json::from_slice(&receipt_bytes).unwrap();
    edited["when"] = "later".into();
    fs::write(p.receipt_path(), edited.to_string()).unwrap();
    assert_eq!(gate_code(&p, &spec, "print"), 2);
    fs::write(p.receipt_path(), receipt_bytes).unwrap();
    assert_eq!(gate_code(&p, &spec, "print"), 0);
    fs::write(&spec, format!("{} ", fs::read_to_string(&spec).unwrap())).unwrap();
    let changed = gate(&p, &spec, "print");
    assert_eq!(code(&changed), 2, "{}", stdout(&changed));
    assert!(stdout(&changed).contains("HUMAN_APPROVAL VOID"));
    assert!(!says_complete(&changed));
    p.resign(|receipt| receipt["checks"]["env"]["status"] = "FAIL".into());
    let env_failure = gate(&p, &spec, "print");
    assert_eq!(code(&env_failure), 3, "{}", stdout(&env_failure));
    assert!(stdout(&env_failure).contains("CHECK_RESULT env=FAIL"));
    // An INCONCLUSIVE global check stays INCONCLUSIVE (5), not "not checked" (2).
    p.resign(|receipt| receipt["checks"]["env"]["status"] = "INCONCLUSIVE".into());
    let env_unsure = gate(&p, &spec, "print");
    assert_eq!(code(&env_unsure), 5, "{}", stdout(&env_unsure));
    assert!(stdout(&env_unsure).contains("CHECK_RESULT env=INCONCLUSIVE"));
    // Unknown profiles are usage errors before receipt checks run.
    assert_eq!(gate_code(&p, &spec, "ghost"), 4);
}

#[test]
fn release_gate_selected_failure_wins_over_uncovered_inconclusive() {
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[RENDER],
        r#", "profiles":{"print":{"requirements":["REQ-003"]}}"#,
    ));
    p.validate();
    p.resign(|receipt| {
        for (_, check) in receipt["checks"].as_object_mut().unwrap() {
            check["status"] = "PASS".into();
        }
        for record in receipt["records"].as_array_mut().unwrap() {
            record["verdict"] = if record["check"] == "render" {
                "FAIL".into()
            } else if record["check"] == "joints" {
                "INCONCLUSIVE".into()
            } else {
                "PASS".into()
            };
        }
    });
    // The chosen profile includes a failing selected check and an uncovered inconclusive record.
    let out = gate(&p, &spec, "print");
    assert_eq!(code(&out), 3, "{}", stdout(&out));
    assert!(stdout(&out).contains("RELEASE_STATUS: BLOCKED"));
}

#[test]
fn release_gate_uncovered_inconclusive_wins_over_tbr_exit_2() {
    let p = Project::new();
    let spec = p.spec(
        r#"{"schema":2,"requirements":[{"id":"REQ-TBR","require":"future","select":{"check":"render"},"status":"tbr"}],"profiles":{"print":{"requirements":"all"}}}"#,
    );
    p.validate();
    pass_open_checks(&p);
    p.resign(|receipt| {
        receipt["checks"]["behavior"]["status"] = "INCONCLUSIVE".into();
    });
    let out = gate(&p, &spec, "print");
    assert_eq!(code(&out), 5, "{}", stdout(&out));
    assert!(stdout(&out).contains("CHECK_RESULT behavior=INCONCLUSIVE (no requirement covers it)"));
}

#[test]
fn approval_approve_reports_uncovered_status_only_fail_and_inconclusive() {
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[RENDER],
        r#", "profiles":{"print":{"requirements":["REQ-003"]}}"#,
    ));
    p.validate();
    p.resign(|receipt| {
        receipt["checks"]["behavior"]["status"] = "FAIL".into();
        receipt["checks"]["joints"]["status"] = "INCONCLUSIVE".into();
    });
    let out = p
        .binary()
        .args([
            "approval",
            "approve",
            &spec,
            "--quote",
            "patvirtinu pakeitima",
            "--profile",
            "print",
        ])
        .output()
        .unwrap();
    assert_eq!(
        code(&out),
        0,
        "{} {}",
        stdout(&out),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout(&out).contains("CHECK_RESULT behavior=FAIL (no requirement covers it)"));
    assert!(stdout(&out).contains("CHECK_RESULT joints=INCONCLUSIVE (no requirement covers it)"));
}

#[test]
fn release_gate_blocks_unselected_fail_record_and_passes_without_it() {
    let p = Project::new();
    use_minimal_fit(&p);
    let spec = p.spec(&tests_file(
        &[RENDER],
        r#", "profiles":{"print":{"requirements":["REQ-003"]}}"#,
    ));
    p.validate();
    pass_open_checks(&p);
    let approval = p.run(&[
        "approval",
        "approve",
        &spec,
        "--profile",
        "print",
        "--quote",
        "render reviewed",
    ]);
    assert_eq!(code(&approval), 0, "{}", stdout(&approval));
    p.resign(|receipt| {
        let record = receipt["records"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|record| record["check"] == "render")
            .unwrap();
        record["check"] = "behavior".into();
        record["verdict"] = "FAIL".into();
    });
    let failed = gate(&p, &spec, "print");
    assert_eq!(code(&failed), 3, "{}", stdout(&failed));
    assert!(stdout(&failed).contains("CHECK_RESULT behavior=FAIL (no requirement covers it)"));
    p.resign(|receipt| {
        let record = receipt["records"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|record| record["check"] == "behavior")
            .unwrap();
        record["check"] = "render".into();
        record["verdict"] = "PASS".into();
    });
    let control = gate(&p, &spec, "print");
    assert_eq!(code(&control), 0, "{}", stdout(&control));
}

#[test]
fn release_gate_reports_override_date_and_rejects_date_before_receipt() {
    let p = Project::new();
    use_minimal_fit(&p);
    let spec = p.spec(&tests_file(
        &[RENDER],
        r#", "profiles":{"print":{"requirements":["REQ-003"]}}"#,
    ));
    p.validate();
    pass_open_checks(&p);
    let approval = p.run(&[
        "approval",
        "approve",
        &spec,
        "--profile",
        "print",
        "--quote",
        "render reviewed",
    ]);
    assert_eq!(code(&approval), 0, "{}", stdout(&approval));
    let stale = p
        .binary()
        .env("SCAD_CHECK_TODAY", "2000-01-01")
        .args(["release-gate", &spec, "--profile", "print"])
        .output()
        .unwrap();
    assert_eq!(code(&stale), 2, "{}", stdout(&stale));
    assert!(stdout(&stale).contains("TODAY 2000-01-01 (from SCAD_CHECK_TODAY)"));
    let current = p
        .binary()
        .env("SCAD_CHECK_TODAY", "2099-01-01")
        .args(["release-gate", &spec, "--profile", "print"])
        .output()
        .unwrap();
    assert_eq!(code(&current), 0, "{}", stdout(&current));
    assert!(stdout(&current).contains("TODAY 2099-01-01 (from SCAD_CHECK_TODAY)"));
}

#[test]
fn stale_approval_status_and_release_gate_return_not_checked_but_legacy_manifest_passes() {
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[LINT],
        r#", "profiles":{"print":{"requirements":"all"}}"#,
    ));
    p.validate();
    pass_open_checks(&p);
    let approved = p.run(&[
        "approval",
        "approve",
        &spec,
        "--profile",
        "print",
        "--quote",
        "reviewed inputs approved",
    ]);
    assert_eq!(code(&approved), 0, "{}", stdout(&approved));
    let approved_path = p.dir.join("approved.json");
    fs::write(
        &approved_path,
        serde_json::json!({"freshness": []}).to_string(),
    )
    .unwrap();
    let result = p.root.join("status.json");
    let fresh_status = p
        .binary()
        .args([
            "approval",
            "status",
            &spec,
            "--profile",
            "print",
            "--result-json",
        ])
        .arg(&result)
        .output()
        .unwrap();
    assert_eq!(code(&fresh_status), 0, "{}", stdout(&fresh_status));
    let fresh_gate = p.run(&["release-gate", &spec, "--profile", "print"]);
    assert_eq!(code(&fresh_gate), 0, "{}", stdout(&fresh_gate));
    let fresh_approval = fs::read(&approved_path).unwrap();
    let missing = p
        .root
        .join("gone-materials.json")
        .to_string_lossy()
        .to_string();
    fs::write(&approved_path, serde_json::json!({"freshness":[{"kind":"input","identity":missing,"used_by":["REQ-001"]}]}).to_string()).unwrap();
    let status = p
        .binary()
        .args([
            "approval",
            "status",
            &spec,
            "--profile",
            "print",
            "--result-json",
        ])
        .arg(&result)
        .output()
        .unwrap();
    assert_eq!(code(&status), 2, "{}", stdout(&status));
    let status_json: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
    assert_eq!(status_json["verdict"], "DEGRADED");
    assert_eq!(status_json["data"]["verdict"], "NOT_CHECKED");
    let stale_gate = p
        .binary()
        .args(["release-gate", &spec, "--profile", "print", "--result-json"])
        .arg(&result)
        .output()
        .unwrap();
    assert_eq!(code(&stale_gate), 2, "{}", stdout(&stale_gate));
    assert!(stdout(&stale_gate).contains("STALE"));
    assert!(stdout(&stale_gate).contains("RELEASE_STATUS: BLOCKED"));
    assert!(!says_complete(&stale_gate));
    let gate_json: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
    assert_eq!(gate_json["verdict"], "DEGRADED");
    assert_eq!(gate_json["data"]["verdict"], "NOT_CHECKED");

    fs::write(&approved_path, fresh_approval).unwrap();
    let restored_gate = p.run(&["release-gate", &spec, "--profile", "print"]);
    assert_eq!(code(&restored_gate), 0, "{}", stdout(&restored_gate));
    fs::remove_file(&approved_path).unwrap();
    fs::write(
        &approved_path,
        serde_json::json!({"approved":true}).to_string(),
    )
    .unwrap();
    let legacy_gate = p.run(&["release-gate", &spec, "--profile", "print"]);
    assert_eq!(code(&legacy_gate), 0, "{}", stdout(&legacy_gate));
}

#[test]
fn release_gate_checks_named_material_table_hash_and_keeps_unchanged_table_complete() {
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[LINT],
        r#", "profiles":{"print":{"requirements":"all"}}"#,
    ));
    p.validate();
    p.resign(|receipt| {
        for check in receipt["checks"].as_object_mut().unwrap().values_mut() {
            check["status"] = "PASS".into();
        }
        for record in receipt["records"].as_array_mut().unwrap() {
            record["verdict"] = "PASS".into();
            record.as_object_mut().unwrap().remove("measured");
        }
    });
    let skill_root = p.root.join("skill");
    fs::create_dir_all(skill_root.join("references")).unwrap();
    let material = skill_root.join("references/materials.json");
    fs::write(&material, "original material table").unwrap();
    let hash = format!("{:x}", Sha256::digest(fs::read(&material).unwrap()));
    p.resign(|receipt| {
        let checker = receipt["records"][0]["checker_version"]
            .as_str()
            .unwrap()
            .to_owned();
        let record = scad_core::record::Record::new(
            "strength material source",
            "strength",
            checker,
            scad_core::record::Judged::Pass,
            scad_core::record::EvidenceClass::Estimated,
        );
        let mut record = record;
        record.derived_from.material_source = Some(scad_core::record::Source {
            name: "references/materials.json".into(),
            sha256: Some(hash),
        });
        let mut records = receipt["records"].as_array().unwrap().clone();
        scad_core::record::push(&record, &mut records).unwrap();
        receipt["records"] = serde_json::Value::Array(records);
    });
    let approval = p
        .binary()
        .env("SCAD_MODELER_SKILL_ROOT", &skill_root)
        .args([
            "approval",
            "approve",
            &spec,
            "--profile",
            "print",
            "--quote",
            "material table reviewed",
        ])
        .output()
        .unwrap();
    assert_eq!(
        code(&approval),
        0,
        "{}{}",
        stdout(&approval),
        String::from_utf8_lossy(&approval.stderr)
    );
    let unchanged = p
        .binary()
        .env("SCAD_MODELER_SKILL_ROOT", &skill_root)
        .args(["release-gate", &spec, "--profile", "print"])
        .output()
        .unwrap();
    assert_eq!(code(&unchanged), 0, "{}", stdout(&unchanged));
    fs::write(&material, "changed material table").unwrap();
    let changed = p
        .binary()
        .env("SCAD_MODELER_SKILL_ROOT", &skill_root)
        .args(["release-gate", &spec, "--profile", "print"])
        .output()
        .unwrap();
    assert_eq!(code(&changed), 2, "{}", stdout(&changed));
    assert!(
        stdout(&changed).contains("references/materials.json"),
        "{}",
        stdout(&changed)
    );
}

#[test]
fn release_gate_does_not_apply_evidence_minimum_to_a_waived_row() {
    // Owner decision 2026-12-15: a waived row skips the evidence minimum in release-gate,
    // as it already does in gate_status; the gate then waits for human approval.
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[LINT, STRENGTH, RENDER, JOINTS, STRICT],
        PROFILES,
    ));
    fs::write(
        p.dir.join("waivers.json"),
        r#"[{"id":"W-STRICT","requirement":"REQ-005","reason":"no proven render bound yet","approver":"owner","expiry":"2999-12-31"}]"#,
    )
    .unwrap();
    p.validate();
    p.resign(|receipt| {
        for check in ["limits", "env", "declarations", "receipt"] {
            receipt["checks"][check]["status"] = "PASS".into();
        }
    });
    p.set_record("render", "NOT_APPLICABLE", "UNKNOWN");
    let out = gate(&p, &spec, "strict");
    assert_eq!(
        code(&out),
        2,
        "{}{}",
        stdout(&out),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !stdout(&out).contains("EVIDENCE REQ-005"),
        "{}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("HUMAN_APPROVAL WAITING"),
        "{}",
        stdout(&out)
    );
    assert!(!says_complete(&out));
}

#[test]
fn approval_rejects_short_quotes_and_coverage_failures() {
    let p = Project::new();
    let spec = p.spec(&tests_file(
        &[LINT],
        r#", "profiles":{"print":{"requirements":"all"}}"#,
    ));
    p.validate();

    let short_quote = p.run(&[
        "approval",
        "approve",
        &spec,
        "--profile",
        "print",
        "--quote",
        "nope",
    ]);
    assert_eq!(code(&short_quote), 4, "{}", stdout(&short_quote));
    assert!(String::from_utf8_lossy(&short_quote.stderr).contains("at least 8 characters"));

    p.set_record("scad_lint", "FAIL", "UNKNOWN");
    let failed_coverage = p.run(&[
        "approval",
        "approve",
        &spec,
        "--profile",
        "print",
        "--quote",
        "coverage reviewed",
    ]);
    assert_eq!(code(&failed_coverage), 3, "{}", stdout(&failed_coverage));
    assert!(stdout(&failed_coverage).contains("coverage contains FAIL"));
    assert!(!p.dir.join("requirements.lock").exists());
}

#[test]
fn validate_approval_release_gate_uses_unmodified_real_receipt() {
    let p = Project::new();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
    fs::remove_dir_all(p.dir.join("parts")).unwrap();
    fs::create_dir_all(p.dir.join("parts")).unwrap();
    // Not behavior.json or joints.json: the stub renders cubes, so those checks FAIL and block the gate.
    for path in ["assembly.scad", "params.scad", "parts/peg.scad"] {
        fs::copy(example.join(path), p.dir.join(path)).unwrap();
    }
    let requirement = r#"{"id":"REQ-CLI","require":"parts render","select":{"check":"render"}}"#;
    let spec = p.spec(&tests_file(
        &[requirement],
        r#", "profiles":{"print":{"requirements":["REQ-CLI"]}}"#,
    ));
    let validation = p.run(&["validate", "--all"]);
    assert!(p.receipt_path().is_file(), "{}", stdout(&validation));
    let receipt: Value = serde_json::from_slice(&fs::read(p.receipt_path()).unwrap()).unwrap();
    assert_eq!(receipt["checks"]["receipt"]["status"], "PASS");
    let approval = p.run(&[
        "approval",
        "approve",
        &spec,
        "--profile",
        "print",
        "--quote",
        "parts render as requested",
    ]);
    assert_eq!(code(&approval), 0, "{}", stdout(&approval));
    let gate = p.run(&["release-gate", &spec, "--profile", "print"]);
    assert_eq!(code(&gate), 0, "{}", stdout(&gate));
    assert!(says_complete(&gate), "{}", stdout(&gate));
    assert!(stdout(&gate).contains("APPROVAL_QUOTE parts render as requested"));
    assert_eq!(stdout(&gate).matches("APPROVAL_QUOTE").count(), 1);
    assert!(stdout(&gate).contains("APPROVAL_DATE "));
}

#[test]
fn real_dimensions_records_resolve_the_part_subject() {
    let p = Project::new();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
    fs::remove_dir_all(p.dir.join("parts")).unwrap();
    fs::create_dir_all(p.dir.join("parts")).unwrap();
    // Not behavior.json or joints.json: the stub renders cubes, so those checks FAIL and block the gate.
    for path in ["assembly.scad", "params.scad"] {
        fs::copy(example.join(path), p.dir.join(path)).unwrap();
    }
    fs::write(
        p.dir.join("parts/peg.scad"),
        "// EXPECTED_BBOX: [1, 1, 1]\n// NO_THROUGH_HOLES_CHECK: minimal fixture\n// NO_RETENTION: minimal fixture\ninclude <../params.scad>\nmodule peg() { cube(1); }\npeg();\n",
    )
    .unwrap();
    let requirement =
        r#"{"id":"REQ-DIM","require":"measured part dimensions","select":{"check":"dimensions"}}"#;
    let spec = p.spec(&tests_file(
        &[requirement],
        r#", "profiles":{"measured":{"requirements":["REQ-DIM"],"min_evidence":"MEASURED"},"proven":{"requirements":["REQ-DIM"],"min_evidence":"PROVEN"}}"#,
    ));
    let validation = p.run(&["validate", "--all"]);
    assert!(p.receipt_path().is_file(), "{}", stdout(&validation));
    let coverage = p.run(&["coverage", &spec]);
    assert_eq!(code(&coverage), 0, "{}", stdout(&coverage));
    assert!(
        stdout(&coverage).contains("REQUIREMENT REQ-DIM PASS evidence=BOUNDED"),
        "{}",
        stdout(&coverage)
    );
    let approve_measured = p.run(&[
        "approval",
        "approve",
        &spec,
        "--profile",
        "measured",
        "--quote",
        "measured dimensions reviewed",
    ]);
    assert_eq!(code(&approve_measured), 0, "{}", stdout(&approve_measured));
    let measured_gate = gate(&p, &spec, "measured");
    assert_eq!(code(&measured_gate), 0, "{}", stdout(&measured_gate));

    let approve_proven = p.run(&[
        "approval",
        "approve",
        &spec,
        "--profile",
        "proven",
        "--quote",
        "proven evidence reviewed",
    ]);
    assert_eq!(code(&approve_proven), 0, "{}", stdout(&approve_proven));
    let proven_gate = gate(&p, &spec, "proven");
    assert_eq!(code(&proven_gate), 2, "{}", stdout(&proven_gate));
    assert!(!says_complete(&proven_gate));
    assert!(
        stdout(&proven_gate).contains("below PROVEN"),
        "{}",
        stdout(&proven_gate)
    );
}

// AC-7: the test file cannot set or loosen limits: a limit-like key is a usage error and
// limits.lock is never written.
#[test]
fn release_gate_rejects_limit_keys_and_leaves_limits_lock_alone() {
    let p = Project::new();
    fs::write(p.dir.join("limits.lock"), "{\"locked\": true}\n").unwrap();
    let limit =
        r#"{"id":"REQ-009","require":"x","select":{"check":"fits","min_clearance_mm":0.01}}"#;
    let spec = p.spec(&tests_file(
        &[limit],
        r#","profiles":{"print":{"requirements":"all"}}"#,
    ));
    for args in [
        vec!["release-gate", spec.as_str(), "--profile", "print"],
        vec!["coverage", spec.as_str()],
        vec!["test", spec.as_str()],
        vec![
            "approval",
            "approve",
            spec.as_str(),
            "--quote",
            "taip, tinka",
        ],
    ] {
        let out = p.run(&args);
        assert_eq!(code(&out), 4, "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("min_clearance_mm"));
    }
    assert_eq!(
        fs::read_to_string(p.dir.join("limits.lock")).unwrap(),
        "{\"locked\": true}\n"
    );
    assert!(!p.dir.join("requirements.lock").exists());
}

#[test]
fn r53_1_fail_receipt_blocks_release_gate_even_with_other_checks_passing() {
    let project = Project::new();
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
