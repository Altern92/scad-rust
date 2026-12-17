//! AC-R27.1 executed evidence: Full CI runs the workspace tests, the shell fixtures and the benchmarks with
//! `SCAD_CHECK_EXIT_LOG` set, so every `scad-check` run appends `command<TAB>verdict<TAB>exit`. This test then
//! reads that log (path in `SCAD_CHECK_EXIT_LOG_VERIFY`) and checks that every judged run exited with the code
//! its command's exit map in `cli-surface.json` gives for that verdict, and that every PASS/FAIL/INCONCLUSIVE
//! entry of every exit map was reached at least once, except the pairs in `UNREACHABLE` (each with a reason).
//! Without `SCAD_CHECK_EXIT_LOG_VERIFY` (an ordinary `cargo test`) it only checks the log parser.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const SNAPSHOT: &str = include_str!("../../../../schema/cli-surface.json");
const CLASSES: [(&str, &str); 3] = [
    ("PASS", "pass"),
    ("FAIL", "fail"),
    ("INCONCLUSIVE", "inconclusive"),
];

/// Inconclusive findings with an intentionally different legacy code, per the reviewed command contract.
const INCONCLUSIVE_CODE_ALLOWLIST: &[(&str, i64, &str)] = &[
    (
        "check-fasteners",
        4,
        "unknown insert remains a usage-class legacy result",
    ),
    (
        "check-assembly-sequence",
        0,
        "no-positioned remains not applicable",
    ),
    ("check-fits", 0, "no-positioned remains not applicable"),
    ("check-step", 2, "legacy degraded STEP import result"),
    ("export-step", 2, "legacy degraded STEP export result"),
    ("import-step", 2, "legacy degraded STEP import result"),
];

/// Exit-map entries no run can reach, with the reason. Keep this list short and specific.
const UNREACHABLE: &[(&str, &str, &str)] = &[
    (
        "check-behavior",
        "inconclusive",
        "no Full CI fixture produces geometry-query or untraceable behavior evidence; behavior.rs EXIT_MAP",
    ),
    (
        "diff",
        "inconclusive",
        "no Full CI fixture exceeds the mesh error bound (diff.rs mesh-error-bound)",
    ),
    (
        "check-features",
        "inconclusive",
        "no Full CI fixture hits a gauge-limited feature measurement (check_features.rs gauge)",
    ),
    (
        "check-collisions",
        "inconclusive",
        "no Full CI fixture produces an uncertain collision (collisions.rs collisions-uncertain)",
    ),
    (
        "check-step",
        "inconclusive",
        "5 needs an OCCT failure (step.rs step-occt-failure); degraded imports exit 2 by the allowlist",
    ),
    (
        "export-step",
        "inconclusive",
        "5 needs an OCCT failure (step.rs step-occt-failure); degraded exports exit 2 by the allowlist",
    ),
    (
        "check-dimensions",
        "inconclusive",
        "no Full CI fixture hits a gauge-limited dimension (dimensions.rs gauge)",
    ),
    (
        "check-stackup",
        "inconclusive",
        "no Full CI fixture hits a gauge-limited stackup input (check_stackup.rs gauge)",
    ),
    (
        "check-fasteners",
        "inconclusive",
        "untraceable engagement and unknown tool access are covered by fasteners unit tests (fasteners/tests.rs)",
    ),
    (
        "check-printability",
        "inconclusive",
        "no Full CI fixture uses --wall-samples subsampling or produces ray misses; wall sampling is covered by printability unit tests (printability/tests.rs); unreadable source hash is also covered there",
    ),
    (
        "check-assembly-sequence",
        "inconclusive",
        "unknown sweeps and untraceable insertion are covered by assembly-sequence unit tests (assembly_sequence.rs)",
    ),
    (
        "check-strength",
        "inconclusive",
        "the unhashed materials source is a readback seam race; covered by strength unit tests (strength.rs)",
    ),
    (
        "check-metal-strength",
        "inconclusive",
        "the unhashed materials source is a readback seam race; covered by metal_strength unit tests (metal_strength.rs)",
    ),
    (
        "check-wear",
        "inconclusive",
        "the unhashed materials source is a readback seam race; covered by wear unit tests (wear.rs)",
    ),
    (
        "check-relations",
        "inconclusive",
        "coaxial declarations with missing axis or tolerance are covered by check_relations unit tests (check_relations.rs)",
    ),
    (
        "model",
        "fail",
        "an import error is bad input: usage, exit 4 (cmd/model.rs Model::run)",
    ),
    (
        "materials",
        "fail",
        "a broken database is a usage error by design (cmd/materials.rs Materials::run)",
    ),
    (
        "mcp",
        "fail",
        "the server exits 0 when stdin closes or 4 on a bad --root (src/mcp.rs serve)",
    ),
    (
        "view",
        "fail",
        "the viewer exits 0, 2 or 4; it judges nothing (cmd/view.rs View::run)",
    ),
    (
        "audit",
        "fail",
        "informational: pass, degraded or usage (scad-checks/src/audit.rs run)",
    ),
    (
        "validation-log",
        "fail",
        "always PASS (scad-checks/src/validation_log.rs run)",
    ),
    (
        "validate-schema",
        "fail",
        "genkit gives PASS or usage (scad-checks/src/genkit.rs err/ok)",
    ),
    (
        "emit-part",
        "fail",
        "genkit gives PASS or usage (scad-checks/src/genkit.rs err/ok)",
    ),
    (
        "discover-features",
        "fail",
        "discovery gives usage, degraded or PASS (scad-checks/src/feature_discovery.rs run)",
    ),
    (
        "voxel-audit",
        "fail",
        "advisory: usage, PASS or degraded (scad-checks/src/voxel_audit.rs run)",
    ),
    (
        "diff",
        "fail",
        "a change is data, not a failure: usage, degraded, inconclusive or PASS (scad-checks/src/diff.rs run)",
    ),
    (
        "scan-info",
        "fail",
        "reports only: PASS or usage (cmd/scan.rs ScanInfo::run)",
    ),
    (
        "scan-register",
        "fail",
        "registration_verdict(false, ..) never fails; errors are usage, exit 4 (cmd/scan.rs ScanRegister::run)",
    ),
    (
        "export-step",
        "fail",
        "PASS, INCONCLUSIVE, degraded or usage (cmd/step.rs ExportStep::run)",
    ),
    (
        "check-dependencies",
        "fail",
        "only reachable if a constant Regex fails to compile (scad-checks/src/dependencies.rs run_change)",
    ),
];

struct Report {
    violations: Vec<String>,
    missing: Vec<String>,
    judged_runs: usize,
}

fn check_log(snapshot: &Value, log: &str, unreachable: &[(&str, &str, &str)]) -> Report {
    let mut seen: BTreeSet<(String, &str)> = BTreeSet::new();
    let mut violations = Vec::new();
    let mut judged_runs = 0;
    for line in log.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        let [command, verdict, code] = fields[..] else {
            violations.push(format!("malformed log line {line:?}"));
            continue;
        };
        let Ok(code) = code.parse::<i64>() else {
            violations.push(format!("malformed exit code in {line:?}"));
            continue;
        };
        let Some((_, class)) = CLASSES.iter().find(|(name, _)| *name == verdict) else {
            continue;
        };
        let map = &snapshot["commands"][command]["exit_map"];
        let Some(expected) = map[*class].as_i64() else {
            continue;
        };
        judged_runs += 1;
        let allowed_inconclusive = *class == "inconclusive"
            && INCONCLUSIVE_CODE_ALLOWLIST
                .iter()
                .any(|(allowed_command, allowed_code, _)| {
                    *allowed_command == command && *allowed_code == code
                });
        if code != expected && !allowed_inconclusive {
            violations.push(format!(
                "{command} {verdict}: exit {code}, exit map says {expected}"
            ));
        }
        seen.insert((command.to_owned(), class));
    }
    let mut missing = Vec::new();
    let skipped: BTreeMap<(&str, &str), &str> = unreachable
        .iter()
        .map(|(command, class, reason)| ((*command, *class), *reason))
        .collect();
    for (command, entry) in snapshot["commands"].as_object().expect("commands object") {
        for (_, class) in CLASSES {
            if entry["exit_map"][class].is_null()
                || seen.contains(&(command.clone(), class))
                || skipped.contains_key(&(command.as_str(), class))
            {
                continue;
            }
            missing.push(format!("{command}/{class}"));
        }
    }
    Report {
        violations,
        missing,
        judged_runs,
    }
}

#[test]
fn exit_map_log_checker_flags_a_wrong_code_and_a_missing_pair() {
    let snapshot: Value = serde_json::from_str(
        r#"{"commands":{"a":{"exit_map":{"pass":0,"fail":3}},"b":{"exit_map":{"pass":0,"inconclusive":5}}}}"#,
    )
    .unwrap();
    let report = check_log(
        &snapshot,
        "a\tPASS\t0\na\tFAIL\t1\nb\t-\t0\nb\tPASS\t0\n",
        &[],
    );
    assert_eq!(report.violations, ["a FAIL: exit 1, exit map says 3"]);
    assert_eq!(report.missing, ["b/inconclusive"]);
    assert_eq!(report.judged_runs, 3);
    let report = check_log(
        &snapshot,
        "a\tPASS\t0\na\tFAIL\t3\nb\tPASS\t0\n",
        &[("b", "inconclusive", "test")],
    );
    assert!(report.violations.is_empty() && report.missing.is_empty());
    let legacy = serde_json::json!({"commands":{"check-fits":{"exit_map":{"pass":0,"fail":3,"inconclusive":5}}}});
    let report = check_log(&legacy, "check-fits\tINCONCLUSIVE\t0\n", &[]);
    assert!(report.violations.is_empty(), "{:#?}", report.violations);
}

#[test]
fn every_judged_run_in_the_full_ci_log_follows_its_exit_map_and_every_pair_is_reached() {
    let Some(path) = std::env::var_os("SCAD_CHECK_EXIT_LOG_VERIFY") else {
        eprintln!("SCAD_CHECK_EXIT_LOG_VERIFY not set: the Full CI step runs this check");
        return;
    };
    let log = std::fs::read_to_string(&path).expect("exit log written by the Full CI run");
    let snapshot: Value = serde_json::from_str(SNAPSHOT).expect("valid CLI surface snapshot");
    let report = check_log(&snapshot, &log, UNREACHABLE);
    assert!(
        report.judged_runs > 0,
        "the exit log has no judged run: was SCAD_CHECK_EXIT_LOG set?"
    );
    assert!(
        report.violations.is_empty(),
        "exit codes that break the exit map:\n{}",
        report.violations.join("\n")
    );
    assert!(
        report.missing.is_empty(),
        "exit-map entries no run reached ({}):\n{}",
        report.missing.len(),
        report.missing.join("\n")
    );
}
