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

/// Exit-map entries no run can reach, with the reason. Keep this list short and specific.
const UNREACHABLE: &[(&str, &str, &str)] = &[];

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
        if code != expected {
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
