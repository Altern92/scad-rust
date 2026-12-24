#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Acceptance tests for F-05 (a limit that was not judged never gives PASS) and F-06 (beam shear of a hollow
//! section uses its real peak factor, not 1.5 V/A). Exit codes from `check-strength`'s exit map in
//! `schema/cli-surface.json` and `strength.rs`: 0 pass, 2 not checked ("none"), 3 fail, 5 inconclusive.
//!
//! Shared hand values (PETG Basic from `references/materials.json`: X-Y 43 MPa, Z 36 MPa; default safety 2):
//! - default shear rule = 0.6 x min(43, 36) / 2 = 10.8 MPa; `shear_mpa` S gives an allowable of S / 2.
//! - M3 x 0.5 thread, RP-1228 shear area A = pi d_m L / 3 with d_m = 3 - 0.649519 x 0.5 = 2.67524 mm:
//!   L 4 mm -> A = 11.2057 mm2, L 6 mm -> A = 16.809 mm2 (the smaller of H28 and RP-1228 governs).

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

type P3 = [f64; 3];

fn scratch(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "scad-strength-unjudged-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn skill_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn run_strength(dir: &Path, cases: &str) -> (Option<i32>, String) {
    fs::write(dir.join("loads.json"), format!("{{\"cases\":[{cases}]}}")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-strength", "--project-dir"])
        .arg(dir)
        .env("SCAD_MODELER_SKILL_ROOT", skill_root())
        .env("SCAD_RECEIPT_KEY", dir.join("throwaway-receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", dir.join("log"))
        .output()
        .expect("run scad-check check-strength");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code(), text)
}

#[test]
fn spring_without_max_shear_is_not_checked_even_when_another_limit_holds() {
    let dir = scratch("spring-no-max-shear");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"spring","type":"spring","wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"G_mpa":79300,"free_length_mm":30,"installed_length_mm":25,"working_length_mm":15,"min_force_N":1}"#,
    );
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("no max_shear_mpa"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn spring_with_max_shear_still_passes_when_within_limit() {
    let dir = scratch("spring-judged-pass");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"spring","type":"spring","wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"G_mpa":79300,"free_length_mm":30,"installed_length_mm":25,"working_length_mm":15,"max_shear_mpa":900}"#,
    );
    assert_eq!(code, Some(0), "{text}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn snap_without_max_strain_is_not_checked_even_when_another_limit_holds() {
    let dir = scratch("snap-no-max-strain");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"snap","type":"snap","length_mm":15,"thickness_mm":1.5,"width_mm":5,"deflection_mm":1.2,"E_mpa":2000,"max_mate_force_N":100000}"#,
    );
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("no max_strain"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn snap_without_max_strain_is_not_checked_and_other_case_fail_wins() {
    let dir = scratch("snap-no-max-strain");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"snap","type":"snap","length_mm":15,"thickness_mm":1.5,"width_mm":5,"deflection_mm":1.2,"E_mpa":2000,"max_mate_force_N":100000},{"name":"bad-pullout","type":"screw_pullout","thread_d_mm":3,"pitch_mm":0.5,"engagement_mm":4,"force_N":200,"shear_mpa":10}"#,
    );
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("no max_strain"), "{text}");
    assert!(text.contains("FAIL screw_pullout bad-pullout"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn snap_with_max_strain_still_passes_when_within_limit() {
    let dir = scratch("snap-judged-pass");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"snap","type":"snap","length_mm":15,"thickness_mm":1.5,"width_mm":5,"deflection_mm":1.2,"E_mpa":2000,"max_strain":0.02}"#,
    );
    assert_eq!(code, Some(0), "{text}");
    let _ = fs::remove_dir_all(dir);
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// One facet, wound so that its normal points along `outward`.
fn facet(text: &mut String, a: P3, b: P3, c: P3, outward: P3) {
    let normal = cross(sub(b, a), sub(c, a));
    let (b, c) = if dot(normal, outward) < 0.0 {
        (c, b)
    } else {
        (b, c)
    };
    let normal = cross(sub(b, a), sub(c, a));
    text.push_str(&format!(
        "facet normal {} {} {}\nouter loop\n",
        normal[0], normal[1], normal[2]
    ));
    for v in [a, b, c] {
        text.push_str(&format!("vertex {} {} {}\n", v[0], v[1], v[2]));
    }
    text.push_str("endloop\nendfacet\n");
}

fn quad(text: &mut String, q: [P3; 4], outward: P3) {
    facet(text, q[0], q[1], q[2], outward);
    facet(text, q[0], q[2], q[3], outward);
}

/// A closed axis-aligned box, as OpenSCAD's `cube` meshes it (two triangles per face).
fn box_stl(lo: P3, hi: P3) -> String {
    let mut text = String::from("solid box\n");
    for axis in 0..3 {
        let (i, j) = ((axis + 1) % 3, (axis + 2) % 3);
        for (value, sign) in [(lo[axis], -1.0), (hi[axis], 1.0)] {
            let corner = |u: f64, v: f64| {
                let mut p = [0.0; 3];
                p[axis] = value;
                p[i] = u;
                p[j] = v;
                p
            };
            let mut outward = [0.0; 3];
            outward[axis] = sign;
            quad(
                &mut text,
                [
                    corner(lo[i], lo[j]),
                    corner(hi[i], lo[j]),
                    corner(hi[i], hi[j]),
                    corner(lo[i], hi[j]),
                ],
                outward,
            );
        }
    }
    text.push_str("endsolid box\n");
    text
}

/// A closed tube along +x from x = 0 to `length`, faceted like OpenSCAD's `cylinder($fn = segments)`.
fn tube_stl(outer_r: f64, inner_r: f64, length: f64, segments: usize) -> String {
    let mut text = String::from("solid tube\n");
    let at = |r: f64, x: f64, angle: f64| [x, r * angle.cos(), r * angle.sin()];
    for k in 0..segments {
        let a0 = std::f64::consts::TAU * k as f64 / segments as f64;
        let a1 = std::f64::consts::TAU * (k + 1) as f64 / segments as f64;
        let mid = 0.5 * (a0 + a1);
        let radial = [0.0, mid.cos(), mid.sin()];
        quad(
            &mut text,
            [
                at(outer_r, 0.0, a0),
                at(outer_r, length, a0),
                at(outer_r, length, a1),
                at(outer_r, 0.0, a1),
            ],
            radial,
        );
        quad(
            &mut text,
            [
                at(inner_r, 0.0, a0),
                at(inner_r, length, a0),
                at(inner_r, length, a1),
                at(inner_r, 0.0, a1),
            ],
            [0.0, -radial[1], -radial[2]],
        );
        for (x, sign) in [(0.0, -1.0), (length, 1.0)] {
            quad(
                &mut text,
                [
                    at(outer_r, x, a0),
                    at(outer_r, x, a1),
                    at(inner_r, x, a1),
                    at(inner_r, x, a0),
                ],
                [sign, 0.0, 0.0],
            );
        }
    }
    text.push_str("endsolid tube\n");
    text
}

fn positioned(dir: &Path, name: &str, stl: &str) {
    let build = dir.join("build/positioned");
    fs::create_dir_all(&build).unwrap();
    fs::write(build.join(format!("{name}.stl")), stl).unwrap();
}

/// The repro stub `translate([0,-5,-5]) cube([2,10,10])`: a 10 x 10 mm section, 2 mm from support to load.
fn stub_project(label: &str) -> PathBuf {
    let dir = scratch(label);
    positioned(&dir, "stub", &box_stl([0.0, -5.0, -5.0], [2.0, 5.0, 5.0]));
    dir
}

fn pullout(name: &str, engagement: u32, force: u32, shear_mpa: Option<f64>) -> String {
    let shear = shear_mpa.map_or_else(String::new, |s| format!(",\"shear_mpa\":{s}"));
    format!(
        "{{\"name\":\"{name}\",\"type\":\"screw_pullout\",\"thread_d_mm\":3,\"pitch_mm\":0.5,\"engagement_mm\":{engagement},\"force_N\":{force}{shear}}}"
    )
}

// ---------------------------------------------------------------- F-05 (a): nothing judged is not checked

/// M3 x 6, 50 N, no `shear_mpa`: tau = 50 / 16.809 = 2.97 MPa, under the default rule 10.8. Pull-out has no
/// other limit, so nothing was judged: "not checked", exit 2 (DECISIONS). The old code exits 0.
#[test]
fn pullout_without_shear_mpa_under_the_default_rule_is_not_checked_exit_2() {
    let dir = scratch("pullout-not-checked");
    let (code, text) = run_strength(&dir, &pullout("po", 6, 50, None));
    assert_eq!(code, Some(2), "{text}");
    assert!(!text.contains("OK   screw_pullout po"), "{text}");
    assert!(
        text.contains("STRENGTH: 0 insert(s), 1 load case(s), 0 failure(s)"),
        "{text}"
    );
    let _ = fs::remove_dir_all(dir);
}

/// Negative control: the same M3 x 6, 50 N case with `shear_mpa` 10 (allow 10 / 2 = 5.0) was judged:
/// 2.97 < 5.0, OK, exit 0 (the `pull_ok` line of `tests/fixtures/strength_formulas`).
#[test]
fn pullout_with_shear_mpa_under_its_limit_still_passes() {
    let dir = scratch("pullout-judged-pass");
    let (code, text) = run_strength(&dir, &pullout("po", 6, 50, Some(10.0)));
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("OK   screw_pullout po: tau 2.97 MPa (allow 5.0"),
        "{text}"
    );
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------- F-05 (b): over the default rule is INCONCLUSIVE

/// M3 x 4, 200 N, no `shear_mpa`: tau = 200 / 11.2057 = 17.85 MPa > default rule 10.8. INCONCLUSIVE, exit 5;
/// the old code exits 0 with a WARN line.
#[test]
fn pullout_over_the_default_shear_rule_is_inconclusive_exit_5() {
    let dir = scratch("pullout-over-default");
    let (code, text) = run_strength(&dir, &pullout("po", 4, 200, None));
    assert_eq!(code, Some(5), "{text}");
    assert!(text.contains("screw_pullout po: tau 17.85 MPa"), "{text}");
    assert!(!text.contains("OK   screw_pullout po"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// M3 x 4, 1 000 000 N, no `shear_mpa`: tau = 1e6 / 11.2057 = 89 240 MPa, more than 8000 x the default rule.
/// The repro exited 0; it must be INCONCLUSIVE, exit 5 (DECISIONS).
#[test]
fn pullout_with_a_meganewton_and_no_shear_mpa_is_inconclusive_exit_5() {
    let dir = scratch("pullout-meganewton");
    let (code, text) = run_strength(&dir, &pullout("po", 4, 1_000_000, None));
    assert_eq!(code, Some(5), "{text}");
    assert!(!text.contains("OK   screw_pullout po"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// Negative control: the same 200 N case with `shear_mpa` 21.6 (allow 10.8) is judged: 17.85 > 10.8, FAIL, exit 3.
#[test]
fn pullout_with_shear_mpa_over_its_limit_still_fails_exit_3() {
    let dir = scratch("pullout-judged-fail");
    let (code, text) = run_strength(&dir, &pullout("po", 4, 200, Some(21.6)));
    assert_eq!(code, Some(3), "{text}");
    assert!(
        text.contains("FAIL screw_pullout po: tau 17.85 MPa (allow 10.8)"),
        "{text}"
    );
    let _ = fs::remove_dir_all(dir);
}

/// Beam stub 10 x 10 mm, 1500 N, no `shear_mpa`: tau = 1.5 x 1500 / 100 = 22.5 MPa > default rule 10.8, so
/// INCONCLUSIVE, exit 5 (old: "WARN only", exit 0). Bending at the root is 6 x 1500 x 2 / (10 x 10^2) = 18.0 MPa,
/// under the X-Y allowable 43 / 2 = 21.5, so the shear rule alone decides.
#[test]
fn beam_over_the_default_shear_rule_is_inconclusive_exit_5() {
    let dir = stub_project("beam-over-default");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"stub","part":"stub","support":[0,0,0],"at":[2,0,0],"force_N":[0,0,-1500]}"#,
    );
    assert_eq!(code, Some(5), "{text}");
    assert!(!text.contains("OK   load stub"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// Negative control: the stub with 100 N and no `shear_mpa` has bending judged (root 6 x 100 x 2 / 1000 = 1.2 MPa
/// against 21.5) and shear 1.5 x 100 / 100 = 1.5 MPa under the default rule: it keeps exit 0 (F-05 (a) covers
/// only `screw_pullout`).
#[test]
fn beam_under_the_default_shear_rule_keeps_pass() {
    let dir = stub_project("beam-under-default");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"stub","part":"stub","support":[0,0,0],"at":[2,0,0],"force_N":[0,0,-100]}"#,
    );
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("OK   load stub on stub:"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------- F-05: verdict order FAIL > INCONCLUSIVE > not checked > PASS

/// INCONCLUSIVE (M3 x 4, 200 N, no shear_mpa) with a FAIL (M3 x 6, 300 N, shear_mpa 10: 300 / 16.809 = 17.85 >
/// 5.0): FAIL wins, exit 3, one failure counted.
#[test]
fn fail_outranks_inconclusive_in_one_strength_run() {
    let dir = scratch("order-fail-inconclusive");
    let cases = format!(
        "{},{}",
        pullout("inc", 4, 200, None),
        pullout("bad", 6, 300, Some(10.0))
    );
    let (code, text) = run_strength(&dir, &cases);
    assert_eq!(code, Some(3), "{text}");
    assert!(
        text.contains("FAIL screw_pullout bad: tau 17.85 MPa (allow 5.0"),
        "{text}"
    );
    assert!(
        text.contains("STRENGTH: 0 insert(s), 2 load case(s), 1 failure(s)"),
        "{text}"
    );
    let _ = fs::remove_dir_all(dir);
}

/// INCONCLUSIVE (200 N on M3 x 4) with not checked (50 N on M3 x 6, no shear_mpa): exit 5.
#[test]
fn inconclusive_outranks_not_checked_in_one_strength_run() {
    let dir = scratch("order-inconclusive-unchecked");
    let cases = format!(
        "{},{}",
        pullout("inc", 4, 200, None),
        pullout("unj", 6, 50, None)
    );
    let (code, text) = run_strength(&dir, &cases);
    assert_eq!(code, Some(5), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// Not checked (50 N on M3 x 6, no shear_mpa) with a PASS (the same case with shear_mpa 10): exit 2, never 0.
#[test]
fn not_checked_outranks_pass_in_one_strength_run() {
    let dir = scratch("order-unchecked-pass");
    let cases = format!(
        "{},{}",
        pullout("unj", 6, 50, None),
        pullout("ok", 6, 50, Some(10.0))
    );
    let (code, text) = run_strength(&dir, &cases);
    assert_eq!(code, Some(2), "{text}");
    assert!(
        text.contains("OK   screw_pullout ok: tau 2.97 MPa (allow 5.0"),
        "{text}"
    );
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------- F-05: spring and snap stay as they are (DECISIONS)

/// A spring without `max_shear_mpa` remains not checked even when another limit holds: exit 2.
#[test]
fn spring_without_max_shear_keeps_todays_verdict() {
    let dir = scratch("spring-unchanged");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"sp","type":"spring","ends":"ground","wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"G_mpa":79300,"free_length_mm":40,"installed_length_mm":30,"working_length_mm":10.5}"#,
    );
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("no max_shear_mpa"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

fn spring_with_ends(label: &str, ends: &str) -> (Option<i32>, String) {
    let dir = scratch(label);
    let result = run_strength(
        &dir,
        &format!(
            r#"{{"name":"sp","type":"spring"{ends},"wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"G_mpa":79300,"free_length_mm":40,"installed_length_mm":30,"working_length_mm":10.5,"max_shear_mpa":5000}}"#
        ),
    );
    let _ = fs::remove_dir_all(dir);
    result
}

/// Working length 10.5 mm lies between ground-end solid (10 x 1 = 10 mm) and plain/closed (11 mm).
/// 2.x passed it with no field; now the longer value binds (exit 3) unless the spring is declared ground.
#[test]
fn spring_ends_decide_coil_bind_exit_codes() {
    let (code, text) = spring_with_ends("ends-none", "");
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("ends not declared"), "{text}");
    let (code, text) = spring_with_ends("ends-plain", r#","ends":"plain""#);
    assert_eq!(code, Some(3), "{text}");
    let (code, text) = spring_with_ends("ends-ground", r#","ends":"ground""#);
    assert_eq!(code, Some(0), "{text}");
    let (code, text) = spring_with_ends("ends-bad", r#","ends":"squared""#);
    assert_eq!(code, Some(4), "{text}");
}

/// A snap without `max_strain` remains not checked: exit 2.
#[test]
fn snap_without_max_strain_keeps_todays_verdict() {
    let dir = scratch("snap-unchanged");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"sn","type":"snap","length_mm":10,"thickness_mm":2,"width_mm":5,"deflection_mm":2,"E_mpa":2000}"#,
    );
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("no max_strain"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------- F-09 item 2: bending judged at the support

/// Stub 10 x 10 x 2 mm, `shear_mpa` 100, PETG X-Y allow 43 / 2 = 21.5 MPa. Root bending = 6 F L / (b h^2)
/// = 6 x F x 2 / 1000 = 0.012 F. F 1850 N: 22.2 MPa at the support (FAIL, exit 3); the old first station
/// 0.1 mm in gave 0.0114 F = 21.09 MPa (exit 0). Control F 1700 N: 20.4 MPa at the root, still exit 0.
#[test]
fn bending_is_judged_at_the_support_not_a_station_in_from_it() {
    let dir = stub_project("beam-root");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"stub","part":"stub","support":[0,0,0],"at":[2,0,0],"force_N":[0,0,-1850],"shear_mpa":100}"#,
    );
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("stress 22.2 MPa at the support"), "{text}");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"stub","part":"stub","support":[0,0,0],"at":[2,0,0],"force_N":[0,0,-1700],"shear_mpa":100}"#,
    );
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("OK   load stub on stub: 20.4 MPa"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------- F-06: hollow-section shear factor

/// Tube OD 20, ID 18, 6 mm long along x, 358 N transverse, `shear_mpa` 20 (allow 10.0).
/// A = pi / 4 (20^2 - 18^2) = 59.69 mm2 (the 180-gon is 0.02 % smaller). Thin-walled round tube at the neutral axis:
/// tau = (4 V / 3 A)(R^2 + R r + r^2)/(R^2 + r^2) = (4/3)(100 + 90 + 81)/(100 + 81) x 358 / 59.69
///     = 1.996 x 5.998 = 11.97 MPa; a stated factor 2.0 gives 11.995. Both print "12.0" and both exceed 10.0: FAIL,
/// exit 3. The old 1.5 V/A gives 9.0 MPa and exit 0.
/// Bending stays under its limit: M = 358 x 6 = 2148 N mm, I = pi / 64 (20^4 - 18^4) = 2701 mm4,
/// sigma = 2148 x 10 / 2701 = 7.95 MPa < 21.5.
#[test]
fn tube_shear_uses_the_hollow_section_factor_and_fails_exit_3() {
    let dir = scratch("tube-shear");
    positioned(&dir, "tube", &tube_stl(10.0, 9.0, 6.0, 180));
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"tube","part":"tube","support":[0,0,0],"at":[6,0,0],"force_N":[0,0,-358],"shear_mpa":20}"#,
    );
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("FAIL load tube on tube:"), "{text}");
    assert!(text.contains("shear 12.0 MPa (allow 10.0)"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// Negative control: a solid rectangle keeps 1.5 V/A. Stub 10 x 10, 1500 N, `shear_mpa` 50 (allow 25.0):
/// tau = 1.5 x 1500 / 100 = 22.5 MPa < 25.0, bending 18.0 < 21.5 (see above): OK, exit 0.
#[test]
fn solid_rectangle_shear_stays_one_and_a_half_v_over_a() {
    let dir = stub_project("solid-shear");
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"stub","part":"stub","support":[0,0,0],"at":[2,0,0],"force_N":[0,0,-1500],"shear_mpa":50}"#,
    );
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("OK   load stub on stub:"), "{text}");
    assert!(text.contains("shear 22.5 MPa (allow 25.0)"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// A closed prism along +x from x = 0 to `length` over a (y, z) outline, with an optional hole of as many corners.
fn prism_stl(outline: &[[f64; 2]], hole: &[[f64; 2]], length: f64) -> String {
    let mut text = String::from("solid prism\n");
    let at = |x: f64, [y, z]: [f64; 2]| [x, y, z];
    for (ring, sign) in [(outline, 1.0), (hole, -1.0)] {
        for (k, &a) in ring.iter().enumerate() {
            let b = ring[(k + 1) % ring.len()];
            quad(
                &mut text,
                [at(0.0, a), at(length, a), at(length, b), at(0.0, b)],
                [0.0, sign * (b[1] - a[1]), sign * (a[0] - b[0])],
            );
        }
    }
    for (x, sign) in [(0.0, -1.0), (length, 1.0)] {
        for (k, &a) in hole.iter().enumerate() {
            let next = (k + 1) % hole.len();
            quad(
                &mut text,
                [
                    at(x, outline[k]),
                    at(x, outline[next]),
                    at(x, hole[next]),
                    at(x, a),
                ],
                [sign, 0.0, 0.0],
            );
        }
    }
    text.push_str("endsolid prism\n");
    text
}

/// 20 x 20 box with an 18 wide, 10 high hole, 2 mm long, 1000 N along the height, `shear_mpa` 20 (allow 10.0).
/// A = 400 - 180 = 220 mm2, I = (20^4 - 18 x 10^3) / 12 = 11833 mm4, Q = 20 x 5 x 7.5 + 2 x 5 x 2.5 = 775 mm3,
/// b = 2 x 1 = 2 mm: tau = 1000 x 775 / (11833 x 2) = 32.7 MPa > 10.0, FAIL, exit 3. The fixed factor 2.0 V/A gave
/// 9.1 MPa and exit 0. Bending: 2000 x 10 / 11833 = 1.7 MPa.
#[test]
fn box_with_thin_webs_is_judged_by_its_web_shear_and_fails_exit_3() {
    let square = [[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]];
    let hole = [[-9.0, -5.0], [9.0, -5.0], [9.0, 5.0], [-9.0, 5.0]];
    let dir = scratch("box-shear");
    positioned(&dir, "box", &prism_stl(&square, &hole, 2.0));
    let case = |force: u32| {
        format!(
            r#"{{"name":"box","part":"box","support":[0,0,0],"at":[2,0,0],"force_N":[0,0,-{force}],"shear_mpa":20}}"#
        )
    };
    let (code, text) = run_strength(&dir, &case(1000));
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("shear 32.7 MPa (allow 10.0)"), "{text}");
    // Control: 300 N gives 9.8 MPa, under the limit.
    let (code, text) = run_strength(&dir, &case(300));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("shear 9.8 MPa (allow 10.0)"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// Two triangles joined by a neck of 0.0001 mm at the neutral axis: Q / b has no usable value there, so the case
/// is INCONCLUSIVE, exit 5, although 1.5 V/A = 1.5 x 10 / 100 = 0.15 MPa is far under the limit (old code: exit 0).
#[test]
fn section_without_a_usable_shear_width_is_inconclusive_exit_5() {
    let neck = 0.000_05;
    let outline = [
        [-5.0, -10.0],
        [5.0, -10.0],
        [neck, 0.0],
        [5.0, 10.0],
        [-5.0, 10.0],
        [-neck, 0.0],
    ];
    let dir = scratch("neck-shear");
    let mut stl = prism_stl(&outline, &[], 2.0);
    let mut caps = String::new();
    for (x, sign) in [(0.0, -1.0), (2.0, 1.0)] {
        let p = |i: usize| [x, outline[i][0], outline[i][1]];
        for [a, b, c] in [[0, 1, 2], [0, 2, 5], [5, 2, 3], [5, 3, 4]] {
            facet(&mut caps, p(a), p(b), p(c), [sign, 0.0, 0.0]);
        }
    }
    stl = stl.replace("endsolid prism\n", &format!("{caps}endsolid prism\n"));
    positioned(&dir, "neck", &stl);
    let (code, text) = run_strength(
        &dir,
        r#"{"name":"neck","part":"neck","support":[0,0,5],"at":[2,0,5],"force_N":[0,0,-10],"shear_mpa":20}"#,
    );
    assert_eq!(code, Some(5), "{text}");
    assert!(text.contains("could not be computed"), "{text}");
    let _ = fs::remove_dir_all(dir);
}
