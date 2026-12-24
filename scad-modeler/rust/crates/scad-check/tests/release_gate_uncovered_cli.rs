//! Job 233 (3.0): release-gate blocks on every INCONCLUSIVE or FAIL check that no requirement of
//! the specification selects, from records and from `checks[*].status` of checks that wrote no
//! record. A stub OpenSCAD and a throwaway SCAD_RECEIPT_KEY / SCAD_MODELER_LOG_DIR per test.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const RENDER: &str =
    r#"{"id":"REQ-003","require":"every part renders","select":{"check":"render"}}"#;
const BEHAVIOR: &str =
    r#"{"id":"REQ-BEH","require":"behaviour declared","select":{"check":"behavior"}}"#;
const REQ_BEH_ON_RENDER: &str =
    r#"{"id":"REQ-BEH","require":"parts render again","select":{"check":"render"}}"#;
const PRINT_RENDER: &str = r#", "profiles":{"print":{"requirements":["REQ-003"]}}"#;
const PRINT_BOTH: &str = r#", "profiles":{"print":{"requirements":["REQ-003","REQ-BEH"]}}"#;
const UNCOVERED_BEHAVIOR_INCONCLUSIVE: &str =
    "CHECK_RESULT behavior=INCONCLUSIVE (no requirement covers it)";
const UNCOVERED_BEHAVIOR_FAIL: &str = "CHECK_RESULT behavior=FAIL (no requirement covers it)";

struct Project {
    root: PathBuf,
    dir: PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn spec_file(requirements: &[&str], profiles: &str) -> String {
    format!(
        r#"{{"schema":1,"requirements":[{}]{profiles}}}"#,
        requirements.join(",")
    )
}

impl Project {
    /// A copy of examples/minimal_fit (AGENTS.md) rendered by a stub OpenSCAD.
    fn new() -> Self {
        let root = env::temp_dir().join(format!(
            "scad-gate-uncovered-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        let dir = root.join("project");
        fs::create_dir_all(dir.join("parts")).unwrap();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
        for path in [
            "assembly.scad",
            "behavior.json",
            "joints.json",
            "params.scad",
            "parts/peg.scad",
        ] {
            fs::copy(example.join(path), dir.join(path)).unwrap();
        }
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
            .env_remove("SCAD_CHECK_TODAY")
            .env_remove("SCAD_REQUIREMENTS_PROFILE")
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_GEOMETRY_STATS")
            .env_remove("BACKEND");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.binary().args(args).output().unwrap()
    }

    /// The spec lives outside the project, so writing it never stales the receipt.
    fn spec(&self, body: &str) -> String {
        let path = self.root.join("tests.json");
        fs::write(&path, body).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn receipt_path(&self) -> PathBuf {
        self.dir.join("build/.validation_state.json")
    }

    fn receipt(&self) -> Value {
        serde_json::from_slice(&fs::read(self.receipt_path()).unwrap()).unwrap()
    }

    /// Edit the receipt and re-sign it with this test's throwaway key.
    fn resign(&self, edit: impl FnOnce(&mut Value)) {
        let path = self.receipt_path();
        let mut receipt = self.receipt();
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

    /// Validate, then make every step pass: every check status and every record PASS (the
    /// stub cubes fail behaviour and joints). Records named in the test must exist.
    fn validate_all_pass(&self) {
        let out = self.run(&["validate", "--all"]);
        assert!(self.receipt_path().is_file(), "{}", stdout(&out));
        let receipt = self.receipt();
        for check in ["render", "behavior", "joints"] {
            assert!(
                receipt["records"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|record| record["check"] == check),
                "validate wrote no {check} record: {receipt}"
            );
            assert!(
                receipt["checks"][check]["status"].is_string(),
                "receipt has no {check} status: {receipt}"
            );
        }
        self.resign(|receipt| {
            for (_, check) in receipt["checks"].as_object_mut().unwrap() {
                check["status"] = "PASS".into();
            }
            for record in receipt["records"].as_array_mut().unwrap() {
                record["verdict"] = "PASS".into();
                record.as_object_mut().unwrap().remove("measured");
            }
        });
    }

    fn approve(&self, spec: &str) {
        let out = self.run(&[
            "approval",
            "approve",
            spec,
            "--profile",
            "print",
            "--quote",
            "reviewed by the owner",
        ]);
        assert_eq!(code(&out), 0, "{}", stdout(&out));
    }

    /// Set the verdict of every record of `check`.
    fn set_records(&self, check: &str, verdict: &str) {
        self.resign(|receipt| {
            for record in receipt["records"].as_array_mut().unwrap() {
                if record["check"] == check {
                    record["verdict"] = verdict.into();
                }
            }
        });
    }

    fn set_status(&self, check: &str, status: &str) {
        self.resign(|receipt| receipt["checks"][check]["status"] = status.into());
    }

    /// A check that failed before it could write a record: only `checks[check].status` is left.
    fn drop_records(&self, check: &str) {
        self.resign(|receipt| {
            receipt["records"]
                .as_array_mut()
                .unwrap()
                .retain(|record| record["check"] != check);
        });
    }

    fn gate(&self, spec: &str) -> Output {
        self.run(&["release-gate", spec, "--profile", "print"])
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

fn assert_blocked(out: &Output, exit: i32) {
    let text = stdout(out);
    assert_eq!(code(out), exit, "{text}");
    assert!(text.contains("RELEASE_STATUS: BLOCKED"), "{text}");
    assert!(!says_complete(out), "{text}");
}

fn assert_complete(out: &Output) {
    let text = stdout(out);
    assert_eq!(code(out), 0, "{text}");
    assert!(
        text.contains("RELEASE_STATUS: COMPLETE profile=print"),
        "{text}"
    );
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

/// A validated, all-PASS, approved project whose spec selects only `render`.
fn approved_render_only() -> (Project, String) {
    let p = Project::new();
    let spec = p.spec(&spec_file(&[RENDER], PRINT_RENDER));
    p.validate_all_pass();
    p.approve(&spec);
    (p, spec)
}

// Item 1: an INCONCLUSIVE record of a check no requirement selects blocks with exit 5, one line.
#[test]
fn release_gate_blocks_uncovered_inconclusive_record_with_exit_5() {
    let (p, spec) = approved_render_only();
    // Control: the clean, approved baseline completes.
    assert_complete(&p.gate(&spec));

    p.set_records("behavior", "INCONCLUSIVE");
    let out = p.gate(&spec);
    assert_blocked(&out, 5);
    assert!(
        stdout(&out).contains(UNCOVERED_BEHAVIOR_INCONCLUSIVE),
        "{}",
        stdout(&out)
    );

    // Back to PASS: the same approval completes again.
    p.set_records("behavior", "PASS");
    assert_complete(&p.gate(&spec));
}

// Item 1: one line per check, also when the record and the check status both say INCONCLUSIVE
// and two checks are uncovered.
#[test]
fn release_gate_prints_one_inconclusive_line_per_uncovered_check() {
    let (p, spec) = approved_render_only();
    p.set_records("behavior", "INCONCLUSIVE");
    p.set_status("behavior", "INCONCLUSIVE");
    p.set_records("joints", "INCONCLUSIVE");
    let out = p.gate(&spec);
    assert_blocked(&out, 5);
    let text = stdout(&out);
    assert_eq!(
        text.matches(UNCOVERED_BEHAVIOR_INCONCLUSIVE).count(),
        1,
        "{text}"
    );
    assert_eq!(
        text.matches("CHECK_RESULT joints=INCONCLUSIVE (no requirement covers it)")
            .count(),
        1,
        "{text}"
    );
}

// Item 1: FAIL (exit 3) wins over an uncovered INCONCLUSIVE, whether the FAIL is an uncovered
// record or an administrative check.
#[test]
fn release_gate_fail_wins_over_uncovered_inconclusive() {
    let (p, spec) = approved_render_only();
    p.set_records("behavior", "INCONCLUSIVE");
    assert_blocked(&p.gate(&spec), 5);

    p.set_records("joints", "FAIL");
    let out = p.gate(&spec);
    assert_blocked(&out, 3);
    assert!(
        stdout(&out).contains("CHECK_RESULT joints=FAIL (no requirement covers it)"),
        "{}",
        stdout(&out)
    );

    p.set_records("joints", "PASS");
    p.set_status("declarations", "FAIL");
    let admin = p.gate(&spec);
    assert_blocked(&admin, 3);
    assert!(
        stdout(&admin).contains("CHECK_RESULT declarations=FAIL"),
        "{}",
        stdout(&admin)
    );
}

// Item 2: a check that failed before it wrote a record is caught from checks[*].status.
#[test]
fn release_gate_blocks_status_only_fail_of_a_check_without_record() {
    let (p, spec) = approved_render_only();
    p.drop_records("behavior");
    // Control: a PASS status without records does not block.
    assert_complete(&p.gate(&spec));

    p.set_status("behavior", "FAIL");
    let out = p.gate(&spec);
    assert_blocked(&out, 3);
    assert_eq!(
        stdout(&out).matches(UNCOVERED_BEHAVIOR_FAIL).count(),
        1,
        "{}",
        stdout(&out)
    );
}

// Item 2: the same for an INCONCLUSIVE status, and FAIL from a status still wins over it.
#[test]
fn release_gate_blocks_status_only_inconclusive_and_status_fail_wins() {
    let (p, spec) = approved_render_only();
    p.drop_records("behavior");
    p.set_status("behavior", "INCONCLUSIVE");
    let out = p.gate(&spec);
    assert_blocked(&out, 5);
    assert_eq!(
        stdout(&out)
            .matches(UNCOVERED_BEHAVIOR_INCONCLUSIVE)
            .count(),
        1,
        "{}",
        stdout(&out)
    );

    p.drop_records("joints");
    p.set_status("joints", "FAIL");
    let fail = p.gate(&spec);
    assert_blocked(&fail, 3);
    assert!(
        stdout(&fail).contains("CHECK_RESULT joints=FAIL (no requirement covers it)"),
        "{}",
        stdout(&fail)
    );
}

// Item 2 control: SKIP, SKIPPED and ADVISORY never block and print no uncovered line.
#[test]
fn release_gate_skip_skipped_and_advisory_status_never_block() {
    let (p, spec) = approved_render_only();
    p.drop_records("behavior");
    for status in ["SKIP", "SKIPPED", "ADVISORY"] {
        p.set_status("behavior", status);
        let out = p.gate(&spec);
        assert_complete(&out);
        assert!(
            !stdout(&out).contains("(no requirement covers it)"),
            "{status}: {}",
            stdout(&out)
        );
    }
    // Negative case: the same project blocks once the status is INCONCLUSIVE.
    p.set_status("behavior", "INCONCLUSIVE");
    assert_blocked(&p.gate(&spec), 5);
}

// Item 2: administrative checks keep their own handling and get no second, uncovered line.
#[test]
fn release_gate_admin_check_status_gets_no_uncovered_line() {
    let (p, spec) = approved_render_only();
    p.drop_records("env");
    p.set_status("env", "INCONCLUSIVE");
    let out = p.gate(&spec);
    assert_blocked(&out, 5);
    let text = stdout(&out);
    assert!(text.contains("CHECK_RESULT env=INCONCLUSIVE"), "{text}");
    assert!(
        !text.contains("env=INCONCLUSIVE (no requirement covers it)"),
        "{text}"
    );
    assert_eq!(text.matches("CHECK_RESULT env=").count(), 1, "{text}");
}

// Item 2: a check that a spec requirement selects keeps today's path; profile rows decide.
#[test]
fn release_gate_selected_check_keeps_profile_row_path() {
    let p = Project::new();
    let outside_profile = p.spec(&spec_file(&[RENDER, BEHAVIOR], PRINT_RENDER));
    p.validate_all_pass();
    p.approve(&outside_profile);
    p.set_records("behavior", "INCONCLUSIVE");
    // Selected by the spec but not by the profile: not uncovered, the profile rows pass.
    let out = p.gate(&outside_profile);
    assert_complete(&out);
    assert!(
        !stdout(&out).contains("(no requirement covers it)"),
        "{}",
        stdout(&out)
    );

    // Selected by the profile: its row is INCONCLUSIVE (exit 5), not an uncovered line.
    let in_profile = p.spec(&spec_file(&[RENDER, BEHAVIOR], PRINT_BOTH));
    let row = p.gate(&in_profile);
    assert_blocked(&row, 5);
    assert!(
        stdout(&row).contains("REQUIREMENT REQ-BEH"),
        "{}",
        stdout(&row)
    );
    assert!(
        !stdout(&row).contains("(no requirement covers it)"),
        "{}",
        stdout(&row)
    );

    // A selected check with only a FAIL status and no record: the row has no evidence (exit 2).
    p.drop_records("behavior");
    p.set_status("behavior", "FAIL");
    let unverified = p.gate(&in_profile);
    assert_blocked(&unverified, 2);
    assert!(
        !stdout(&unverified).contains("(no requirement covers it)"),
        "{}",
        stdout(&unverified)
    );
}

// Item 3: a requirement that selects the inconclusive check plus a waiver accepts it on purpose.
#[test]
fn release_gate_waived_inconclusive_check_completes_after_approval() {
    let p = Project::new();
    fs::write(
        p.dir.join("waivers.json"),
        r#"[{"id":"W-BEH","requirement":"REQ-BEH","reason":"behaviour is inspected by hand","approver":"owner","expiry":"2999-12-31"}]"#,
    )
    .unwrap();
    // Without a requirement that selects behaviour, the waiver cannot apply and the gate blocks.
    // REQ-BEH exists (waivers.json names it) but selects render, not behavior.
    let uncovered = p.spec(&spec_file(&[RENDER, REQ_BEH_ON_RENDER], PRINT_BOTH));
    p.validate_all_pass();
    p.approve(&uncovered);
    p.set_records("behavior", "INCONCLUSIVE");
    let blocked = p.gate(&uncovered);
    assert_blocked(&blocked, 5);
    assert!(
        stdout(&blocked).contains(UNCOVERED_BEHAVIOR_INCONCLUSIVE),
        "{}",
        stdout(&blocked)
    );

    // Requirement plus waiver, then approval: COMPLETE.
    let waived = p.spec(&spec_file(&[RENDER, BEHAVIOR], PRINT_BOTH));
    let before = p.gate(&waived);
    assert_blocked(&before, 2);
    assert!(
        stdout(&before).contains("HUMAN_APPROVAL"),
        "{}",
        stdout(&before)
    );
    p.approve(&waived);
    let out = p.gate(&waived);
    assert_complete(&out);
    assert!(
        !stdout(&out).contains("(no requirement covers it)"),
        "{}",
        stdout(&out)
    );
}

// Item 3 control: the same requirement without a waiver ends BLOCKED with exit 5.
#[test]
fn release_gate_selected_inconclusive_check_without_waiver_blocks() {
    let p = Project::new();
    let spec = p.spec(&spec_file(&[RENDER, BEHAVIOR], PRINT_BOTH));
    p.validate_all_pass();
    p.approve(&spec);
    assert_complete(&p.gate(&spec));
    p.set_records("behavior", "INCONCLUSIVE");
    assert_blocked(&p.gate(&spec), 5);
}

// Item 4: references/requirements.md says an uncovered INCONCLUSIVE check blocks release.
#[test]
fn requirements_reference_documents_uncovered_inconclusive_block() {
    let doc = include_str!("../../../../../references/requirements.md");
    let flat = doc.replace('\n', " ");
    let documented = flat.split(". ").any(|sentence| {
        let s = sentence.to_lowercase();
        s.contains("inconclusive")
            && (s.contains("no requirement") || s.contains("not selected"))
            && s.contains("block")
    });
    assert!(
        documented,
        "references/requirements.md must say that an INCONCLUSIVE check no requirement selects blocks release-gate"
    );
}
