//! Acceptance tests for audit 7 of `check-wear` (job 118): no PASS beyond the cited pressure or speed,
//! no PASS for a wear budget a `pv_limit` row cannot evaluate, and no PASS on empty input.
//!
//! The fixture project `tests/fixtures/wear_audit/` is a copy of `examples/minimal_fit/` with one wear
//! declaration per case under `cases/`. Files named `audit_<NN>_*.json` are the audit's repro projects
//! (`codex-jobs/inputs/fable-audit-wear/<NN>_*/wear.json`), copied byte for byte.
//!
//! Exit codes: 0 PASS, 3 FAIL, 4 USAGE, 5 INCONCLUSIVE.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

const PASS: i32 = 0;
const FAIL: i32 = 3;
const USAGE: i32 = 4;
const INCONCLUSIVE: i32 = 5;

fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wear_audit")
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Runs `scad-check check-wear --project-dir <fixture> --wear cases/<case>.json`.
fn check(case: &str) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-wear", "--project-dir"])
        .arg(project())
        .arg("--wear")
        .arg(format!("cases/{case}.json"))
        .output()
        .expect("run scad-check");
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn assert_exit(case: &str, expected: i32) -> Run {
    let run = check(case);
    assert_eq!(
        run.code,
        Some(expected),
        "{case}: expected exit {expected}\nstdout:\n{}\nstderr:\n{}",
        run.stdout,
        run.stderr
    );
    run
}

fn line_starting<'a>(run: &'a Run, prefix: &str) -> &'a str {
    run.stdout
        .lines()
        .find(|l| l.starts_with(prefix))
        .unwrap_or_else(|| panic!("no line starting {prefix:?} in:\n{}", run.stdout))
}

// ---------------------------------------------------------------------------------------------
// Item 1 (F1 + F12): pressure and speed are checked on their own, not only through PV.
// ---------------------------------------------------------------------------------------------

/// Test (a): case 00 (60 N on 100 mm2 at 1 m/s, PV 0.6) still FAILs and names the PV limit 0.5.
#[test]
fn case_00_igus_pv_over_limit_still_fails_naming_limit_0_5() {
    let run = assert_exit("audit_00_accept_igus_fail", FAIL);
    let fail = line_starting(&run, "FAIL wear b");
    assert!(fail.contains("PV"), "{fail}");
    assert!(fail.contains("0.5"), "{fail}");
    let url = "https://www.igus.eu/info/plain-bearings-iglidur-gv0-material-data";
    assert!(
        run.stdout.contains(url),
        "the row keeps its URL: {}",
        run.stdout
    );
}

/// Case 03: p = 500000 N / 100 mm2 = 5000 MPa at 0.0001 m/s (PV 0.5) is over the cited 75 MPa: FAIL.
#[test]
fn case_03_igus_pressure_5000_mpa_is_fail() {
    let run = assert_exit("audit_03_igus_pressure_5000MPa", FAIL);
    let fail = line_starting(&run, "FAIL wear b");
    assert!(
        fail.contains("75"),
        "FAIL line names the 75 MPa limit: {fail}"
    );
}

/// Case 04: 50 m/s is over the strictest cited igus speed 0.7 m/s: FAIL.
#[test]
fn case_04_igus_speed_50_m_s_is_fail() {
    let run = assert_exit("audit_04_igus_speed_50ms", FAIL);
    let fail = line_starting(&run, "FAIL wear b");
    assert!(
        fail.contains("0.7"),
        "FAIL line names the 0.7 m/s limit: {fail}"
    );
}

/// Case 16: v = 0 with p = 1e9 MPa. A FAIL against the cited pressure limit wins over the
/// zero-speed INCONCLUSIVE reason.
#[test]
fn case_16_igus_zero_speed_over_pressure_is_fail_not_inconclusive() {
    let run = assert_exit("audit_16_zero_speed_igus", FAIL);
    let fail = line_starting(&run, "FAIL wear b");
    assert!(
        fail.contains("75"),
        "FAIL line names the 75 MPa limit: {fail}"
    );
}

/// Pressure bound: 75 MPa exactly (7500 N on 100 mm2 at 0.005 m/s, PV 0.375) is not over the max;
/// 76 MPa is FAIL. Neither declares a wear budget, so the in-limit one may PASS (item 2).
#[test]
fn igus_pressure_at_75_mpa_passes_and_76_mpa_fails() {
    assert_exit("igus_pressure_75MPa_no_budget", PASS);
    let run = assert_exit("igus_pressure_76MPa_no_budget", FAIL);
    let fail = line_starting(&run, "FAIL wear b");
    assert!(fail.contains("75"), "{fail}");
}

/// Speed bound: 0.7 m/s exactly (50 N on 100 mm2, PV 0.35) is not over the max; 0.71 m/s is FAIL.
#[test]
fn igus_speed_at_0_7_m_s_passes_and_0_71_m_s_fails() {
    assert_exit("igus_speed_at_0p7_no_budget", PASS);
    let run = assert_exit("igus_speed_0p71_no_budget", FAIL);
    let fail = line_starting(&run, "FAIL wear b");
    assert!(fail.contains("0.7"), "{fail}");
}

/// Zero speed with a pressure inside the limit: a static load is not a wear case, INCONCLUSIVE.
#[test]
fn igus_zero_speed_within_pressure_limit_is_inconclusive() {
    assert_exit("igus_zero_speed_no_budget", INCONCLUSIVE);
}

/// Precedence: a cited speed or pressure FAIL wins over missing lubrication data and an ambient
/// above the row's test temperature.
#[test]
fn cited_speed_or_pressure_fail_wins_over_lubrication_and_temperature_inconclusive() {
    let run = assert_exit("igus_greased_over_speed", FAIL);
    assert!(
        line_starting(&run, "FAIL wear b").contains("0.7"),
        "{}",
        run.stdout
    );
    let run = assert_exit("igus_hot_over_pressure", FAIL);
    assert!(
        line_starting(&run, "FAIL wear b").contains("75"),
        "{}",
        run.stdout
    );
}

/// Case 05: RTP at 1000 MPa and 0.0001 m/s (PV inside the window) is outside the tested
/// conditions [0.28, 1.40] MPa and [0.25, 0.50] m/s: INCONCLUSIVE, never PASS.
#[test]
fn case_05_rtp_pressure_1000_mpa_is_inconclusive() {
    assert_exit("audit_05_rtp_pressure_1000MPa", INCONCLUSIVE);
}

/// Case 06: RTP at 100 m/s and 0.001 MPa (PV 0.1, inside the window): INCONCLUSIVE.
#[test]
fn case_06_rtp_speed_100_m_s_is_inconclusive() {
    assert_exit("audit_06_rtp_speed_100ms", INCONCLUSIVE);
}

/// RTP speed just outside [0.25, 0.50] m/s at p = 0.5 MPa (PV 0.255 and 0.12, both inside the
/// PV window) is INCONCLUSIVE.
#[test]
fn rtp_speed_just_outside_tested_range_is_inconclusive() {
    assert_exit("rtp_speed_0p51ms", INCONCLUSIVE);
    assert_exit("rtp_speed_0p24ms", INCONCLUSIVE);
}

/// RTP pressure 0.2 MPa (20 N on 100 mm2) at 0.5 m/s, PV 0.1 inside the window, is below the
/// tested 0.28 MPa: INCONCLUSIVE.
#[test]
fn rtp_pressure_below_tested_range_is_inconclusive() {
    assert_exit("rtp_pressure_0p2MPa", INCONCLUSIVE);
}

/// Negative case: RTP at p = 0.5 MPa and v = 0.5 m/s or 0.25 m/s (the inclusive bounds of the
/// tested speed range, PV 0.25 and 0.125) is inside every tested condition and still PASSes.
#[test]
fn rtp_inside_tested_pressure_and_speed_still_passes() {
    assert_exit("rtp_in_range_0p5ms", PASS);
    assert_exit("rtp_in_range_0p25ms", PASS);
}

/// Test (b): case 13's rpm path converts to pi*10*300/60000 = 0.15708 m/s, below the tested 0.25 m/s,
/// so it is INCONCLUSIVE with a reason that names that speed.
#[test]
fn case_13_rtp_rpm_speed_below_tested_range_is_inconclusive_naming_the_speed() {
    let run = assert_exit("audit_13_rtp_rpm", INCONCLUSIVE);
    let line = line_starting(&run, "INCONCLUSIVE wear b");
    assert!(line.contains("0.157"), "reason names 0.157 m/s: {line}");
    assert!(
        line.contains("0.25"),
        "reason names the 0.25 m/s bound: {line}"
    );
}

/// Case 09 uses the higher K of the two PV rows bracketing 0.26 MPa*m/s, so 2.83 mm exceeds budget.
#[test]
fn case_09_between_rows_uses_conservative_k_and_fails() {
    let run = assert_exit("audit_09_rtp_nearest_nonconservative", FAIL);
    let fail = line_starting(&run, "FAIL wear b");
    assert!(fail.contains("2.82672"), "{fail}");
    assert!(fail.contains("conservative bracket"), "{fail}");
    assert!(fail.contains("K=302"), "{fail}");
}

#[test]
fn case_11_unknown_field_is_usage_and_names_the_field() {
    let run = assert_exit("audit_11_unknown_fields", USAGE);
    assert!(run.stderr.contains("load_kN"), "{}", run.stderr);
}

#[test]
fn case_12_below_pv_window_reports_window_without_false_limit() {
    let run = assert_exit("audit_12_rtp_below_window", INCONCLUSIVE);
    let line = line_starting(&run, "INCONCLUSIVE wear b");
    assert!(
        line.contains("tested window [0.07, 0.35] MPa*m/s"),
        "{line}"
    );
    assert!(line.contains("lies outside"), "{line}");
    assert!(!line.contains("at_most"), "{line}");
}

// ---------------------------------------------------------------------------------------------
// Item 2 (F2): a pv_limit row never evaluates a wear-depth budget.
// ---------------------------------------------------------------------------------------------

/// Case 02 (igus at 1 m/s, 1e6 h, zero wear allowance) is FAIL on speed after item 1.
#[test]
fn case_02_igus_wear_budget_at_1_m_s_is_fail_on_speed() {
    let run = assert_exit("audit_02_igus_ignores_wear_budget", FAIL);
    let fail = line_starting(&run, "FAIL wear b");
    assert!(fail.contains("0.7"), "{fail}");
}

/// 50 N on 100 mm2 at 0.5 m/s with life_h and max_wear_mm: PV, p and v are within the cited limits,
/// but no depth can be computed, so INCONCLUSIVE with the task's reason.
#[test]
fn igus_within_limits_with_wear_budget_is_inconclusive_for_depth() {
    let run = assert_exit("igus_50N_100mm2_0p5ms_budget", INCONCLUSIVE);
    let line = line_starting(&run, "INCONCLUSIVE wear b");
    let reason = "PV within the cited limit; no wear-rate data for depth";
    assert!(line.contains(reason), "{line}");
}

/// The same item without life_h and max_wear_mm is valid for a pv_limit row and PASSes on PV, p and v.
#[test]
fn igus_within_limits_without_wear_budget_passes() {
    let run = assert_exit("igus_50N_100mm2_0p5ms_no_budget", PASS);
    assert!(run.stdout.starts_with("PASS wear b"), "{}", run.stdout);
}

/// Negative cases: half a budget is still a USAGE error, and items that do not select a pv_limit row
/// (an RTP wear_factor row, an uncited material) still need both life_h and max_wear_mm.
#[test]
fn half_a_budget_or_no_budget_off_a_pv_limit_row_is_usage() {
    assert_exit("igus_life_h_only", USAGE);
    assert_exit("igus_max_wear_only", USAGE);
    assert_exit("rtp_no_budget", USAGE);
    assert_exit("unknown_material_no_budget", USAGE);
}

// ---------------------------------------------------------------------------------------------
// Item 3 (F3): empty input is a USAGE error that prints its reason.
// ---------------------------------------------------------------------------------------------

/// Case 01: `{"items":[]}` checked nothing: USAGE with a printed reason, not PASS.
#[test]
fn case_01_empty_items_object_is_usage_with_reason() {
    let run = assert_exit("audit_01_empty_items", USAGE);
    assert!(!run.stderr.trim().is_empty(), "USAGE prints its reason");
    assert!(!run.stdout.contains("PASS"), "{}", run.stdout);
}

/// Case 17: a top-level `[]` checked nothing: USAGE with a printed reason, not PASS.
#[test]
fn case_17_top_level_empty_array_is_usage_with_reason() {
    let run = assert_exit("audit_17_top_level_array_empty", USAGE);
    assert!(!run.stderr.trim().is_empty(), "USAGE prints its reason");
    assert!(!run.stdout.contains("PASS"), "{}", run.stdout);
}

/// Every USAGE outcome of check-wear prints its reason (today exit 4 is silent): a missing
/// declaration file and a declaration that is not JSON.
#[test]
fn wear_usage_errors_print_their_reason() {
    for case in ["does_not_exist", "not_json"] {
        let run = assert_exit(case, USAGE);
        assert!(
            !run.stderr.trim().is_empty(),
            "{case}: exit 4 with no message\nstdout:\n{}",
            run.stdout
        );
    }
}
