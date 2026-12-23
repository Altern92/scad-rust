#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Acceptance tests for F-01, F-02, F-03 and F-07 (check-metal-strength). Exit map from
//! scad-modeler/schema/cli-surface.json: pass 0, fail 3, usage 4.
//!
//! Shared hand values (KSI = 6.894757 MPa):
//! - Fillet throat t = 0.707 x 5 = 3.535 mm; one 100 mm line: A = 353.5 mm2, F/A = 20000 / 353.5 = 56.58 MPa.
//! - Allowable 0.30 x class x KSI: 60 -> 124.1, 70 -> 144.8, 100 -> 206.8, 110 -> 227.5, 120 -> 248.2 MPa.
//! - Fatigue case F (Sut 600, machined, d 20, reliability 99): ka = 4.51 x 600^-0.265 = 0.8278,
//!   kb = 1.24 x 20^-0.107 = 0.8999, ke = 0.814, Se = 0.5 x 600 x ka x kb x ke = 181.9 MPa.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(tag: &str, cases: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "scad-metal-f0x-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("metal_loads.json"),
        format!("{{\"cases\":[{cases}]}}"),
    )
    .unwrap();
    dir
}

fn run(dir: &Path) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-metal-strength", "--project-dir"])
        .arg(dir)
        .output()
        .expect("run scad-check");
    let _ = std::fs::remove_dir_all(dir);
    out
}

fn check(tag: &str, cases: &str) -> (Option<i32>, String, String) {
    let out = run(&project(tag, cases));
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Number printed after `key ` in the report, up to the next space, comma or parenthesis.
fn field(stdout: &str, key: &str) -> f64 {
    let pat = format!("{key} ");
    let start = stdout
        .find(&pat)
        .unwrap_or_else(|| panic!("no '{key}' in:\n{stdout}"))
        + pat.len();
    let rest = &stdout[start..];
    let end = rest.find([' ', ',', ')', ';']).unwrap_or(rest.len());
    rest[..end]
        .parse()
        .unwrap_or_else(|e| panic!("'{key}' not a number ({e}) in:\n{stdout}"))
}

fn near(stdout: &str, key: &str, want: f64, tol: f64) {
    let got = field(stdout, key);
    assert!(
        (got - want).abs() <= tol,
        "{key}: got {got}, hand value {want}\n{stdout}"
    );
}

fn weld(name: &str, lines: &str, force_z: f64, electrode: &str, at: &str) -> String {
    format!(
        r#"{{"name":"{name}","type":"weld","joint":"fillet","h_mm":5,"lines":{lines},"force_N":[0,0,{force_z}],"electrode":"{electrode}","at":{at}}}"#
    )
}

const ONE_LINE: &str = "[[[0,0],[100,0]]]";
const ANGLED: &str = "[[[0,0],[60,80]]]";

// ---------------------------------------------------------------- F-01

#[test]
fn f01_e7018_gives_the_e70_allowable() {
    // 0.30 x 70 x 6.894757 = 144.79 MPa for both names; old code read E7018 as 7018 ksi (14516.2).
    for e in ["E70", "E7018"] {
        let (code, out, _) = check("f01-same", &weld("w", ONE_LINE, 20000., e, "[50,0]"));
        // Centred load: tau = F/A = 56.6 MPa <= 144.8.
        assert_eq!(code, Some(0), "{e}\n{out}");
        near(&out, "allow", 144.8, 0.05);
    }
}

#[test]
fn f01_e7018_overloaded_weld_fails() {
    // 2 000 000 N / 353.5 mm2 = 5657.7 MPa > 144.8 MPa (E7018 = 70 ksi): FAIL, exit 3.
    let (code, out, _) = check(
        "f01-fail",
        &weld("e7018", ONE_LINE, 2_000_000., "E7018", "[50,0]"),
    );
    assert_eq!(code, Some(3), "{out}");
    near(&out, "tau", 5657.7, 0.2);
    near(&out, "allow", 144.8, 0.05);
}

#[test]
fn f01_aws_names_map_to_their_strength_class() {
    // Digits before the last two: E6010 -> 60, E11018 -> 110; E100/E110/E120 stay as they are.
    // 0.30 x 60 x 6.894757 = 124.1; 0.30 x 110 x 6.894757 = 227.5;
    // 0.30 x 100 x 6.894757 = 206.8; 0.30 x 120 x 6.894757 = 248.2.
    for (e, allow) in [
        ("E6010", 124.1),
        ("E11018", 227.5),
        ("E100", 206.8),
        ("E110", 227.5),
        ("E120", 248.2),
    ] {
        let (code, out, _) = check("f01-class", &weld("w", ONE_LINE, 20000., e, "[50,0]"));
        assert_eq!(code, Some(0), "{e}\n{out}");
        near(&out, "allow", allow, 0.05);
    }
}

#[test]
fn f01_unknown_electrode_class_is_usage() {
    // Accepted classes are 60..120 in steps of 10; anything else (E1, a three-digit name other than
    // E100/E110/E120, class 10 from E1018, classes 50 and 130) is a usage error, exit 4.
    for e in ["E1", "E7", "E50", "E701", "E1018", "E13018", "E130"] {
        let (code, out, err) = check("f01-usage", &weld("w", ONE_LINE, 20000., e, "[50,0]"));
        assert_eq!(code, Some(4), "{e}\n{out}{err}");
    }
}

// ---------------------------------------------------------------- F-02

#[test]
fn f02_single_line_load_at_end_carries_bending() {
    // e = 50 mm from the centroid along a 100 mm line:
    // tau = F/A x (1 + 6e/L) = 56.58 x (1 + 300/100) = 226.3 MPa > 144.8: FAIL, exit 3.
    let (code, out, _) = check(
        "f02-end",
        &weld("e70-end", ONE_LINE, 20000., "E70", "[100,0]"),
    );
    assert_eq!(code, Some(3), "{out}");
    near(&out, "tau", 226.3, 0.15);
}

#[test]
fn f02_load_position_changes_the_single_line_result() {
    // e = 25 mm: tau = 56.58 x (1 + 150/100) = 141.4 MPa <= 144.8, PASS (old code: 56.6).
    let (code, out, _) = check(
        "f02-quarter",
        &weld("e70-q", ONE_LINE, 20000., "E70", "[75,0]"),
    );
    assert_eq!(code, Some(0), "{out}");
    near(&out, "tau", 141.4, 0.15);
    // e = 4950 mm: tau = 56.58 x (1 + 6 x 4950/100) = 56.58 x 298 = 16860 MPa: FAIL.
    let (code, out, _) = check(
        "f02-far",
        &weld("e70-far", ONE_LINE, 20000., "E70", "[5000,0]"),
    );
    assert_eq!(code, Some(3), "{out}");
    near(&out, "tau", 16860., 1.0);
}

#[test]
fn f02_centred_single_line_stays_direct_shear() {
    // Negative control: e = 0, tau = F/A = 56.6 MPa <= 144.8, PASS.
    let (code, out, _) = check(
        "f02-centre",
        &weld("e70", ONE_LINE, 20000., "E70", "[50,0]"),
    );
    assert_eq!(code, Some(0), "{out}");
    near(&out, "tau", 56.6, 0.05);
}

#[test]
fn f02_collinear_lines_carry_bending() {
    // Lines (0,0)-(40,0) and (60,0)-(100,0), load at (100,0): A = 3.535 x 80 = 282.8 mm2,
    // F/A = 70.72 MPa. Centroid x = 50; Iy/t = 2 x 40 x (30^2 + 40^2/12) = 82667 mm3;
    // bending at x = 100: F e r / (t Iy) = 20000 x 50 x 50 / (3.535 x 82667) = 171.10 MPa;
    // tau = 70.72 + 171.10 = 241.8 MPa > 144.8: FAIL (old code: 70.7, PASS).
    let (code, out, _) = check(
        "f02-collinear",
        &weld(
            "collinear",
            "[[[0,0],[40,0]],[[60,0],[100,0]]]",
            20000.,
            "E70",
            "[100,0]",
        ),
    );
    assert_eq!(code, Some(3), "{out}");
    near(&out, "tau", 241.8, 0.2);
}

#[test]
fn f02_two_line_control_stays() {
    // tau = F/t x (1/200 + 50 x 50 / 166667) = 28.29 + 84.85 = 113.2 MPa <= 144.8, PASS.
    let (code, out, _) = check(
        "f02-two",
        &weld(
            "two-lines",
            "[[[0,0],[100,0]],[[0,50],[100,50]]]",
            20000.,
            "E70",
            "[100,25]",
        ),
    );
    assert_eq!(code, Some(0), "{out}");
    near(&out, "tau", 113.2, 0.05);
}

#[test]
fn f02_moment_about_the_line_axis_fails_with_a_message() {
    // Load 10 mm across the line (0,0)-(100,0): a moment about the line's own axis, which a line
    // cannot resist in this model: FAIL (exit 3, not usage) and the message names the moment.
    let (code, out, _) = check(
        "f02-across",
        &weld("across", ONE_LINE, 20000., "E70", "[50,10]"),
    );
    assert_eq!(code, Some(3), "{out}");
    assert!(out.contains("FAIL"), "{out}");
    assert!(out.to_lowercase().contains("moment"), "{out}");
}

#[test]
fn f02_rounding_size_lever_arm_is_not_a_moment() {
    // Offset 1e-9 mm across a 100 mm line is rounding, not a lever arm: tau = F/A = 56.6, PASS.
    let (code, out, _) = check(
        "f02-round",
        &weld("round", ONE_LINE, 20000., "E70", "[50,1e-9]"),
    );
    assert_eq!(code, Some(0), "{out}");
    near(&out, "tau", 56.6, 0.05);
}

#[test]
fn f02_typed_decimals_on_an_angled_line_are_not_a_moment() {
    // Line (0,0)-(100,10), load a third of the way along, typed to 4 decimals: 3e-5 mm off the line.
    // L = 100.499, e = L/6 from the centre: tau = 20000/(100.499 x 3.5355) x (1 + 6/6) = 112.6 MPa, PASS.
    let line = "[[[0,0],[100,10]]]";
    let (code, out, _) = check(
        "f02-typed",
        &weld("typed", line, 20000., "E70", "[33.3333,3.3333]"),
    );
    assert_eq!(code, Some(0), "{out}");
    near(&out, "tau", 112.6, 0.15);
    // 0.1 mm off the line is a real lever arm: FAIL, and the word is printed once.
    let (code, out, _) = check(
        "f02-off",
        &weld("off", line, 20000., "E70", "[33.3333,3.4333]"),
    );
    assert_eq!(code, Some(3), "{out}");
    let row = out.lines().find(|l| l.contains("weld off")).unwrap();
    assert_eq!(row.matches("FAIL").count(), 1, "{out}");
}

#[test]
fn f02_angled_line_carries_bending_along_its_length() {
    // Line (0,0)-(60,80), L = 100, centroid (30,40); load at (60,80) is e = 50 along the line:
    // tau = 56.58 x (1 + 6 x 50/100) = 226.3 MPa: FAIL.
    let (code, out, _) = check(
        "f02-ang-end",
        &weld("ang-end", ANGLED, 20000., "E70", "[60,80]"),
    );
    assert_eq!(code, Some(3), "{out}");
    near(&out, "tau", 226.3, 0.15);
    // Centred (30,40): tau = F/A = 56.6 MPa, PASS (rounding of the centroid is no lever arm).
    let (code, out, _) = check(
        "f02-ang-mid",
        &weld("ang-mid", ANGLED, 20000., "E70", "[30,40]"),
    );
    assert_eq!(code, Some(0), "{out}");
    near(&out, "tau", 56.6, 0.05);
}

#[test]
fn f02_angled_line_moment_about_its_axis_fails() {
    // (22,46) = centroid (30,40) + 10 x unit normal (-0.8, 0.6): 10 mm across the line.
    let (code, out, _) = check(
        "f02-ang-across",
        &weld("ang-across", ANGLED, 20000., "E70", "[22,46]"),
    );
    assert_eq!(code, Some(3), "{out}");
    assert!(out.to_lowercase().contains("moment"), "{out}");
}

// ---------------------------------------------------------------- F-03

const F: &str = r#""type":"fatigue","material":"steel","Sut_mpa":600,"Sy_mpa":500,"safety":1.5,"loading":"bending","surface":"machined","d_mm":20,"reliability":99,"kt":1,"kts":1,"criterion":"goodman","sigma_a_mpa":60"#;

fn fatigue(name: &str, extra: &str) -> String {
    format!(r#"{{"name":"{name}",{F},{extra}}}"#)
}

#[test]
fn f03_shear_mean_counts_through_sigma_m_zero() {
    // sigma_m' = sqrt(3) x 150 = 259.8 MPa for sigma_m -0.001, 0 and 0.001 (normal part clamped at 0):
    // n goodman = 1 / (60/181.9 + 259.8/600) = 1 / (0.3298 + 0.4330) = 1.31 < 1.5: FAIL, exit 3.
    // Old code: -0.001 gave n 3.03 and exit 0.
    for sm in ["-0.001", "0", "0.001"] {
        let (code, out, _) = check(
            "f03-eps",
            &fatigue("mean", &format!(r#""sigma_m_mpa":{sm},"tau_m_mpa":150"#)),
        );
        assert_eq!(code, Some(3), "sigma_m {sm}\n{out}");
        near(&out, "n goodman", 1.31, 0.005);
    }
}

#[test]
fn f03_compressive_normal_dropped_but_shear_kept_and_yield_uses_full_magnitude() {
    // sigma_m -100, tau_m 150: Goodman mean = hypot(max(-100,0), 259.8) = 259.8 -> n goodman 1.31.
    // Yield keeps the full magnitude: hypot(100, 259.8) = 278.4; n yield = 500/(60 + 278.4) = 1.48.
    let (code, out, _) = check(
        "f03-comp-shear",
        &fatigue("comp", r#""sigma_m_mpa":-100,"tau_m_mpa":150"#),
    );
    assert_eq!(code, Some(3), "{out}");
    near(&out, "n goodman", 1.31, 0.005);
    near(&out, "yield", 1.48, 0.005);
}

#[test]
fn f03_pure_compressive_mean_still_dropped() {
    // Negative control: sigma_m -100, no shear: n goodman = Se/sa = 181.9/60 = 3.03;
    // n yield = 500/(60 + 100) = 3.125 (an exact tie, printed 3.12 or 3.13): PASS, exit 0.
    let (code, out, _) = check("f03-comp", &fatigue("comp0", r#""sigma_m_mpa":-100"#));
    assert_eq!(code, Some(0), "{out}");
    near(&out, "n goodman", 3.03, 0.005);
    near(&out, "yield", 3.125, 0.006);
    // Yield still sees a large compressive mean: 500/(60 + 300) = 1.39 < 1.5: FAIL on yield.
    let (code, out, _) = check("f03-comp-y", &fatigue("compy", r#""sigma_m_mpa":-300"#));
    assert_eq!(code, Some(3), "{out}");
    assert!(out.contains("n yield"), "{out}");
    near(&out, "yield", 1.39, 0.005);
}

// ---------------------------------------------------------------- F-07

#[test]
fn f07_kt_below_one_is_usage() {
    let (code, out, err) = check(
        "f07-kt",
        &fatigue("kt", r#""sigma_m_mpa":200,"kt":0.5,"q":1"#).replace(r#""kt":1,"#, ""),
    );
    assert_eq!(code, Some(4), "{out}{err}");
}

#[test]
fn f07_q_above_one_is_usage() {
    let (code, out, err) = check(
        "f07-q",
        &fatigue("q", r#""sigma_m_mpa":200,"kt":2,"q":1.5"#).replace(r#""kt":1,"#, ""),
    );
    assert_eq!(code, Some(4), "{out}{err}");
}

#[test]
fn f07_kts_below_one_or_qs_above_one_is_usage() {
    for extra in [
        r#""sigma_m_mpa":0,"tau_m_mpa":150,"kts":0.5,"qs":1"#,
        r#""sigma_m_mpa":0,"tau_m_mpa":150,"kts":2,"qs":1.5"#,
    ] {
        let (code, out, err) = check("f07-kts", &fatigue("kts", extra).replace(r#""kts":1,"#, ""));
        assert_eq!(code, Some(4), "{extra}\n{out}{err}");
    }
}

#[test]
fn f07_valid_stress_concentration_is_judged_not_usage() {
    // Negative control, kt 1: n = 1 / (60/181.9 + 200/600) = 1 / 0.6632 = 1.51 >= 1.5;
    // yield 500/260 = 1.92: PASS, exit 0.
    let (code, out, _) = check("f07-kt1", &fatigue("kt1", r#""sigma_m_mpa":200"#));
    assert_eq!(code, Some(0), "{out}");
    near(&out, "n goodman", 1.51, 0.005);
    // kt 2, q 0.5 (in range): Kf = 1.5, sa = 90, sm = 300; n = 1 / (90/181.9 + 300/600) = 1.01 < 1.5:
    // judged FAIL (exit 3), not usage.
    let (code, out, _) = check(
        "f07-kt2",
        &fatigue("kt2", r#""sigma_m_mpa":200,"kt":2,"q":0.5"#).replace(r#""kt":1,"#, ""),
    );
    assert_eq!(code, Some(3), "{out}");
    near(&out, "Kf", 1.5, 0.0005);
}

const BOLT: &str = r#""type":"bolted_joint","d_mm":10,"pitch_mm":1.5,"safety":1.5,"property_class":"9.8","Se_mpa":140,"grip_mm":30,"threaded_in_grip_mm":10,"bolt_E_mpa":207000,"member_E_mpa":207000,"load_N":10000,"preload":"reusable""#;

fn bolt(load_min: &str) -> String {
    format!(r#"{{"name":"b",{BOLT},"load_min_N":{load_min}}}"#)
}

#[test]
fn f07_load_min_above_load_is_usage() {
    // load_min_N 12000 > load_N 10000: usage error, exit 4.
    let (code, out, err) = check("f07-pmin", &bolt("12000"));
    assert_eq!(code, Some(4), "{out}{err}");
}

#[test]
fn f07_load_min_signs_are_not_compared_by_magnitude() {
    // Negative controls (plain pmin > load, signed): At 57.99 mm2, C 0.200, Fi 28270 N,
    // si = 28270/57.99 = 487.5 MPa, Sut 900 (class 9.8), Se 140.
    // load_min_N 10000 (= load_N): sa = 0, sm - si = 0.2 x 20000/115.98 = 34.5;
    //   nf = 140 x 412.5 / (140 x 34.5) = 11.96; n0, nL, np as without load_min (3.53, 4.71, 1.25): PASS.
    // load_min_N -2000: sa = 0.2 x 12000/115.98 = 20.7, sm - si = 13.8;
    //   nf = 57750 / (900 x 20.7 + 140 x 13.8) = 2.81: PASS.
    // load_min_N -12000 (|min| > load but negative): sa = 37.9, sm - si = -3.4;
    //   nf = 57750 / (900 x 37.9 - 140 x 3.4) = 1.72 >= 1.5: PASS.
    for pmin in ["10000", "-2000", "-12000"] {
        let (code, out, err) = check("f07-pmin-ok", &bolt(pmin));
        assert_eq!(code, Some(0), "load_min_N {pmin}\n{out}{err}");
    }
}
