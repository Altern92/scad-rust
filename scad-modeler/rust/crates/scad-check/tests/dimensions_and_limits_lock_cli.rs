//! Audit 06, F-02 and the lock part of F-05 (task 215c).
//! Item 1: `check-dimensions` gives the tessellation allowance only to a source that may have a curve.
//! Item 2: `check-limits` locks the `$fn`/`$fa`/`$fs` values `check-dimensions` uses (last wins, any
//! indentation); a lock written by the old schema reports a value the old parser missed as "relock" (exit 2).
//! Item 3: `stackup.json` gaps, scrap rate, method and link tolerances are in the `check-limits` inventory.
//! Meshes are written here (no OpenSCAD); stackup inputs are built here (the approved 0.05 mm gap of the
//! audit's `worst.json`, never the edited `-5` file).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let stamp = scad_core::unique_suffix();
        let path =
            env::temp_dir().join(format!("scad-215c-{label}-{}-{stamp}", std::process::id()));
        fs::create_dir_all(path.join("parts")).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str], dir: &Path) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}

type Tri = [[f64; 3]; 3];

fn write_stl(path: &Path, tris: &[Tri]) {
    let mut text = String::from("solid t\n");
    for tri in tris {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for [x, y, z] in tri {
            text.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        text.push_str("endloop\nendfacet\n");
    }
    text.push_str("endsolid t\n");
    fs::write(path, text).unwrap();
}

fn box_tris(size: [f64; 3]) -> Vec<Tri> {
    let corner = |i: usize| {
        [
            if i & 1 == 0 { 0.0 } else { size[0] },
            if i & 2 == 0 { 0.0 } else { size[1] },
            if i & 4 == 0 { 0.0 } else { size[2] },
        ]
    };
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let mut out = Vec::new();
    for [a, b, c, d] in faces {
        out.push([corner(a), corner(b), corner(c)]);
        out.push([corner(a), corner(c), corner(d)]);
    }
    out
}

/// A faceted prism the way OpenSCAD meshes a cylinder (`r_in` = None) or a
/// `rotate_extrude` of a square (a tube): `n` vertices at 360*i/n degrees, starting at 0.
fn ring_tris(n: usize, r_out: f64, r_in: Option<f64>, h: f64) -> Vec<Tri> {
    let p = |r: f64, i: usize, z: f64| {
        let a = 2.0 * std::f64::consts::PI * (i % n) as f64 / n as f64;
        [r * a.cos(), r * a.sin(), z]
    };
    let mut out = Vec::new();
    for i in 0..n {
        let j = i + 1;
        // outer wall
        out.push([p(r_out, i, 0.0), p(r_out, j, 0.0), p(r_out, j, h)]);
        out.push([p(r_out, i, 0.0), p(r_out, j, h), p(r_out, i, h)]);
        match r_in {
            Some(r) => {
                out.push([p(r, i, 0.0), p(r, j, h), p(r, j, 0.0)]);
                out.push([p(r, i, 0.0), p(r, i, h), p(r, j, h)]);
                out.push([p(r_out, i, h), p(r_out, j, h), p(r, j, h)]);
                out.push([p(r_out, i, h), p(r, j, h), p(r, i, h)]);
                out.push([p(r_out, i, 0.0), p(r, j, 0.0), p(r_out, j, 0.0)]);
                out.push([p(r_out, i, 0.0), p(r, i, 0.0), p(r, j, 0.0)]);
            }
            None => {
                out.push([[0.0, 0.0, h], p(r_out, i, h), p(r_out, j, h)]);
                out.push([[0.0, 0.0, 0.0], p(r_out, j, 0.0), p(r_out, i, 0.0)]);
            }
        }
    }
    out
}

const HEAD: &str = "// EXPECTED_BBOX: [100, 100, 100]\n// NO_THROUGH_HOLES_CHECK: solid block\n";

/// `check-dimensions` on a mesh of `tris` against `parts/part.scad` = HEAD + `body`.
fn dims(s: &Scratch, tris: &[Tri], body: &str) -> (i32, String) {
    let stl = s.path().join("part.stl");
    write_stl(&stl, tris);
    s.file("parts/part.scad", &format!("{HEAD}{body}"));
    run(
        &[
            "check-dimensions",
            "--stl",
            stl.to_str().unwrap(),
            "--scad",
            s.path().join("parts/part.scad").to_str().unwrap(),
        ],
        s.path(),
    )
}

// ---------- Item 1: tessellation allowance only for a source that may have a curve ----------

#[test]
fn plain_box_half_a_millimetre_short_fails_check_dimensions() {
    let s = Scratch::new("shortbox");
    let (code, text) = dims(
        &s,
        &box_tris([100.0, 100.0, 99.5]),
        "cube([100,100,99.5]);\n",
    );
    assert_eq!(code, 3, "{text}");
    assert!(text.contains("FAIL"), "{text}");
}

#[test]
fn plain_box_of_the_declared_size_still_passes_check_dimensions() {
    let s = Scratch::new("okbox");
    let (code, text) = dims(&s, &box_tris([100.0; 3]), "cube([100,100,100]);\n");
    assert_eq!(code, 0, "{text}");
}

#[test]
fn missing_dimension_declaration_keeps_legacy_success_output() {
    let s = Scratch::new("missingdims");
    let stl = s.path().join("part.stl");
    let result_json = s.path().join("result.json");
    write_stl(&stl, &box_tris([20.0; 3]));
    s.file("parts/part.scad", "cube([20,20,20]);\n");
    let (code, text) = run(
        &[
            "check-dimensions",
            "--stl",
            stl.to_str().unwrap(),
            "--scad",
            s.path().join("parts/part.scad").to_str().unwrap(),
            "--result-json",
            result_json.to_str().unwrap(),
        ],
        s.path(),
    );
    assert_eq!(code, 0, "{text}");
    let envelope = fs::read_to_string(result_json).unwrap();
    let envelope: serde_json::Value = serde_json::from_str(&envelope).unwrap();
    assert_eq!(envelope["verdict"], "PASS");
}

#[test]
fn unused_module_fn_5_no_longer_widens_a_plain_box_to_19_mm() {
    let s = Scratch::new("boxfn");
    let (code, text) = dims(
        &s,
        &box_tris([100.0, 100.0, 82.0]),
        "module unused() { $fn = 5; }\ncube([100,100,82]);\n",
    );
    assert_eq!(code, 3, "{text}");
}

#[test]
fn source_with_a_sphere_keeps_the_tessellation_allowance() {
    let s = Scratch::new("sphere");
    let (code, text) = dims(
        &s,
        &box_tris([100.0, 100.0, 99.5]),
        "cube([100,100,99.5]);\ntranslate([50,50,50]) sphere(r=1);\n",
    );
    assert_eq!(code, 0, "{text}");
}

#[test]
fn faceted_cylinder_keeps_todays_pass() {
    let s = Scratch::new("cyl");
    // OpenSCAD defaults ($fa=12, $fs=2) give 30 fragments for r=50.
    let (code, text) = dims(
        &s,
        &ring_tris(30, 50.0, None, 100.0),
        "translate([0,0,0]) cylinder(d=100, h=100);\n",
    );
    assert_eq!(code, 0, "{text}");
}

#[test]
fn rotate_extrude_tube_from_a_square_does_not_fail() {
    let s = Scratch::new("tube");
    let stl = s.path().join("part.stl");
    write_stl(&stl, &ring_tris(30, 50.0, Some(40.0), 20.0));
    s.file(
        "parts/part.scad",
        "// EXPECTED_BBOX: [100, 100, 20]\n// NO_THROUGH_HOLES_CHECK: tube\nrotate_extrude() translate([40,0]) square([10,20]);\n",
    );
    let (code, text) = run(
        &[
            "check-dimensions",
            "--stl",
            stl.to_str().unwrap(),
            "--scad",
            s.path().join("parts/part.scad").to_str().unwrap(),
        ],
        s.path(),
    );
    assert_eq!(code, 0, "{text}");
}

#[test]
fn offset_r_keeps_the_allowance_and_offset_delta_does_not() {
    let s = Scratch::new("offset");
    let short = box_tris([100.0, 100.0, 99.5]);
    let (code, text) = dims(&s, &short, "linear_extrude(99.5) offset(r=1) square(98);\n");
    assert_eq!(code, 0, "offset(r=...) is curved: {text}");
    let (code, text) = dims(
        &s,
        &short,
        "linear_extrude(99.5) offset(delta=1) square(98);\n",
    );
    assert_eq!(code, 3, "offset(delta=...) of a square is straight: {text}");
}

#[test]
fn curve_in_an_included_file_keeps_the_allowance() {
    let s = Scratch::new("inccurve");
    s.file("parts/knob.scad", "sphere(r=1);\n");
    let (code, text) = dims(
        &s,
        &box_tris([100.0, 100.0, 99.5]),
        "include <knob.scad>\ncube([100,100,99.5]);\n",
    );
    assert_eq!(code, 0, "{text}");
}

#[test]
fn straight_box_in_an_included_file_fails_when_short() {
    let s = Scratch::new("incbox");
    s.file("parts/body.scad", "cube([100,100,99.5]);\n");
    let (code, text) = dims(&s, &box_tris([100.0, 100.0, 99.5]), "include <body.scad>\n");
    assert_eq!(code, 3, "{text}");
}

#[test]
fn unresolved_include_or_import_keeps_the_allowance() {
    let short = box_tris([100.0, 100.0, 99.5]);
    for body in [
        "include <missing_lib.scad>\ncube([100,100,99.5]);\n",
        "import(\"other.stl\");\n",
    ] {
        let s = Scratch::new("unknown");
        let (code, text) = dims(&s, &short, body);
        assert_eq!(code, 0, "{body}: {text}");
    }
}

// ---------- Item 2: one parser for $fn/$fa/$fs in check-limits ----------

const BOX_HEAD: &str = "// EXPECTED_BBOX: [100, 100, 100]\n// NO_THROUGH_HOLES_CHECK: solid block\n// NO_RETENTION: single part\n";

fn write_box(s: &Scratch, lines: &[&str]) {
    let mut text = BOX_HEAD.to_owned();
    for l in lines {
        text.push_str(l);
        text.push('\n');
    }
    s.file("parts/box.scad", &text);
}

fn approve(s: &Scratch) {
    let (code, text) = run(
        &[
            "check-limits",
            "approve",
            "--quote",
            "user approved these limits",
            "--project-dir",
            s.path().to_str().unwrap(),
        ],
        s.path(),
    );
    assert_eq!(code, 0, "approve: {text}");
}

fn check(s: &Scratch) -> (i32, String) {
    run(
        &[
            "check-limits",
            "check",
            "--project-dir",
            s.path().to_str().unwrap(),
        ],
        s.path(),
    )
}

#[test]
fn empty_limits_lock_is_not_a_pass() {
    let s = Scratch::new("empty-lock");
    s.file("limits.lock", r#"{"schema":3,"limits":{}}"#);
    let (code, text) = check(&s);
    assert_eq!(code, 2, "an empty lock judges no limits: {text}");
    assert!(text.contains("LIMITS: 0 locked"), "{text}");
}

fn lock(s: &Scratch) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(s.path().join("limits.lock")).unwrap()).unwrap()
}

/// What `check-limits approve` wrote before this change (schema 2, column-0 `$fn` only).
fn write_schema2_lock(s: &Scratch, fn_: f64) {
    let lock = serde_json::json!({
        "schema": 2,
        "limits": {
            "parts/box.scad $fn": [fn_, "min"],
            "parts/box.scad NO_RETENTION": [1.0, "flag"],
            "parts/box.scad NO_THROUGH_HOLES_CHECK": [1.0, "flag"],
        },
        "quote": "user approved these limits",
        "when": "2026-12-01T00:00:00Z",
    });
    s.file(
        "limits.lock",
        &format!("{}\n", serde_json::to_string_pretty(&lock).unwrap()),
    );
}

fn limits_line(text: &str) -> String {
    text.lines()
        .find(|l| l.starts_with("LIMITS:"))
        .unwrap_or("")
        .to_owned()
}

#[test]
fn approval_raises_the_limits_lock_schema() {
    let s = Scratch::new("schema");
    write_box(&s, &["$fn = 64;", "cube([100,100,100]);"]);
    approve(&s);
    let schema = lock(&s)["schema"].as_i64().unwrap();
    assert!(schema > 2, "schema {schema}");
}

#[test]
fn lock_holds_only_resolution_values_found_in_the_file() {
    let s = Scratch::new("found");
    write_box(&s, &["$fn = 64;", "cube([100,100,100]);"]);
    approve(&s);
    let limits = lock(&s)["limits"].as_object().unwrap().clone();
    assert!(limits.contains_key("parts/box.scad $fn"), "{limits:?}");
    assert!(
        !limits
            .keys()
            .any(|k| k.ends_with("$fa") || k.ends_with("$fs")),
        "parser defaults must not be locked: {limits:?}"
    );
}

#[test]
fn indented_fn_5_added_after_approval_fails_check_limits() {
    let s = Scratch::new("indented");
    write_box(&s, &["$fn = 64;", "cube([100,100,100]);"]);
    approve(&s);
    write_box(&s, &["$fn = 64;", " $fn = 5;", "cube([100,100,82]);"]);
    let (code, text) = check(&s);
    assert_eq!(code, 3, "{text}");
    assert!(
        text.lines()
            .any(|l| l.starts_with("FAIL") && l.contains("$fn")),
        "{text}"
    );
}

#[test]
fn unchanged_project_passes_its_new_lock() {
    let s = Scratch::new("unchanged");
    write_box(&s, &["$fn = 64;", "  $fs = 0.5;", "cube([100,100,100]);"]);
    approve(&s);
    let (code, text) = check(&s);
    assert_eq!(code, 0, "{text}");
}

#[test]
fn old_lock_of_an_unchanged_project_stays_valid() {
    let s = Scratch::new("oldok");
    write_box(&s, &["$fn = 64;", "cube([100,100,100]);"]);
    write_schema2_lock(&s, 64.0);
    let (code, text) = check(&s);
    assert_eq!(code, 0, "{text}");
}

#[test]
fn old_lock_with_an_unseen_looser_fn_is_not_checked_and_asks_for_relock() {
    let s = Scratch::new("oldrelock");
    write_box(&s, &["$fn = 64;", " $fn = 5;", "cube([100,100,82]);"]);
    write_schema2_lock(&s, 64.0);
    let (code, text) = check(&s);
    assert_eq!(code, 2, "{text}");
    assert!(
        text.lines()
            .any(|l| l.contains("$fn") && l.to_lowercase().contains("approve")),
        "the message names the key and says to approve again: {text}"
    );
}

#[test]
fn old_lock_with_an_unseen_tighter_fn_passes() {
    let s = Scratch::new("oldtight");
    write_box(&s, &["$fn = 64;", " $fn = 128;", "cube([100,100,100]);"]);
    write_schema2_lock(&s, 64.0);
    let (code, text) = check(&s);
    assert_eq!(code, 0, "{text}");
}

#[test]
fn old_lock_with_a_seen_loosened_fn_still_fails() {
    let s = Scratch::new("oldseen");
    write_box(&s, &["$fn = 5;", "cube([100,100,100]);"]);
    write_schema2_lock(&s, 64.0);
    let (code, text) = check(&s);
    assert_eq!(code, 3, "{text}");
}

// ---------- Item 3: stackup.json in the check-limits inventory ----------

/// The audit's approved chain (`worst.json`): min gap 0.05 mm, both links +-0.1 mm.
/// `chain_extra` and `housing` replace the optional chain fields and the housing band.
fn write_stackup(s: &Scratch, chain_extra: &str, housing: &str) {
    s.file(
        "stackup.json",
        &format!(
            r#"{{"chains":[{{"name":"lid"{chain_extra},"links":[
 {{"name":"housing","sign":1,"nominal_mm":20.3,{housing}}},
 {{"name":"spacer","sign":-1,"nominal_mm":20.0,"tol_mm":0.1}}]}}]}}"#
        ),
    );
}

const WORST: &str = r#","method":"worst","min_gap_mm":0.05"#;
const TOL: &str = r#""tol_mm":0.1"#;

fn assert_stackup_fail(s: &Scratch, key: &str) {
    let (code, text) = check(s);
    assert_eq!(code, 3, "{key}: {text}");
    assert!(
        text.lines()
            .any(|l| l.starts_with("FAIL") && l.contains("stackup.json") && l.contains(key)),
        "{key}: {text}"
    );
}

fn assert_pass(s: &Scratch, what: &str) {
    let (code, text) = check(s);
    assert_eq!(code, 0, "{what}: {text}");
}

#[test]
fn stackup_min_gap_loosened_to_minus_5_fails_check_limits() {
    let s = Scratch::new("mingap");
    write_stackup(&s, WORST, TOL);
    approve(&s);
    assert_pass(&s, "unchanged");
    write_stackup(&s, r#","method":"worst","min_gap_mm":-5"#, TOL);
    assert_stackup_fail(&s, "min_gap_mm");
}

#[test]
fn stackup_min_gap_tightened_passes() {
    let s = Scratch::new("mingaptight");
    write_stackup(&s, WORST, TOL);
    approve(&s);
    write_stackup(&s, r#","method":"worst","min_gap_mm":0.1"#, TOL);
    assert_pass(&s, "min_gap 0.05 -> 0.1");
}

#[test]
fn stackup_absent_min_gap_is_locked_at_zero() {
    let s = Scratch::new("mingapdefault");
    write_stackup(&s, r#","method":"worst""#, TOL);
    approve(&s);
    write_stackup(&s, r#","method":"worst","min_gap_mm":-1"#, TOL);
    assert_stackup_fail(&s, "min_gap_mm");
}

#[test]
fn stackup_max_gap_loosened_fails_and_tightened_passes() {
    let s = Scratch::new("maxgap");
    write_stackup(
        &s,
        r#","method":"worst","min_gap_mm":0.05,"max_gap_mm":0.6"#,
        TOL,
    );
    approve(&s);
    write_stackup(
        &s,
        r#","method":"worst","min_gap_mm":0.05,"max_gap_mm":0.5"#,
        TOL,
    );
    assert_pass(&s, "max_gap 0.6 -> 0.5");
    write_stackup(
        &s,
        r#","method":"worst","min_gap_mm":0.05,"max_gap_mm":5"#,
        TOL,
    );
    assert_stackup_fail(&s, "max_gap_mm");
}

#[test]
fn stackup_max_scrap_rate_loosened_fails_and_tightened_passes() {
    let s = Scratch::new("scrap");
    let mc = |rate: &str| {
        format!(r#","method":"monte_carlo","seed":1,"max_scrap_rate":{rate},"min_gap_mm":0.05"#)
    };
    write_stackup(&s, &mc("0.01"), TOL);
    approve(&s);
    write_stackup(&s, &mc("0.001"), TOL);
    assert_pass(&s, "scrap 0.01 -> 0.001");
    write_stackup(&s, &mc("0.5"), TOL);
    assert_stackup_fail(&s, "max_scrap_rate");
}

#[test]
fn stackup_method_worst_to_rss_fails() {
    let s = Scratch::new("method");
    write_stackup(&s, WORST, TOL);
    approve(&s);
    write_stackup(&s, r#","method":"rss","min_gap_mm":0.05"#, TOL);
    assert_stackup_fail(&s, "method");
}

#[test]
fn stackup_method_rss_to_worst_and_absent_to_explicit_worst_pass() {
    let s = Scratch::new("methodtight");
    write_stackup(&s, r#","method":"rss","min_gap_mm":0.05"#, TOL);
    approve(&s);
    write_stackup(&s, WORST, TOL);
    assert_pass(&s, "rss -> worst");

    let s = Scratch::new("methodabsent");
    write_stackup(&s, r#","min_gap_mm":0.05"#, TOL);
    approve(&s);
    write_stackup(&s, WORST, TOL);
    assert_pass(&s, "absent -> worst");
}

#[test]
fn stackup_unknown_method_is_a_mismatch() {
    let s = Scratch::new("methodunknown");
    write_stackup(&s, WORST, TOL);
    approve(&s);
    write_stackup(&s, r#","method":"magic","min_gap_mm":0.05"#, TOL);
    assert_stackup_fail(&s, "method");
}

#[test]
fn stackup_link_tolerance_loosened_fails() {
    let s = Scratch::new("tol");
    write_stackup(&s, WORST, TOL);
    approve(&s);
    write_stackup(&s, WORST, r#""tol_mm":0.3"#);
    assert_stackup_fail(&s, "housing");
}

#[test]
fn stackup_link_tolerance_is_locked_as_its_absolute_value() {
    let s = Scratch::new("tolabs");
    write_stackup(&s, WORST, TOL);
    approve(&s);
    write_stackup(&s, WORST, r#""tol_mm":-0.1"#);
    assert_pass(&s, "tol 0.1 -> -0.1");
    write_stackup(&s, WORST, r#""tol_mm":0.05"#);
    assert_pass(&s, "tol 0.1 -> 0.05");
    write_stackup(&s, WORST, r#""tol_mm":-0.3"#);
    assert_stackup_fail(&s, "housing");
}

#[test]
fn stackup_dev_mm_endpoints_are_locked_both_ways() {
    let s = Scratch::new("dev");
    write_stackup(&s, WORST, r#""dev_mm":[-0.1,0.1]"#);
    approve(&s);
    write_stackup(&s, WORST, r#""dev_mm":[-0.05,0.05]"#);
    assert_pass(&s, "dev narrowed");
    write_stackup(&s, WORST, r#""dev_mm":[-0.1,0.5]"#);
    assert_stackup_fail(&s, "housing");
    write_stackup(&s, WORST, r#""dev_mm":[-0.5,0.1]"#);
    assert_stackup_fail(&s, "housing");
}

#[test]
fn stackup_iso_class_must_stay_equal() {
    let s = Scratch::new("iso");
    write_stackup(&s, WORST, r#""iso":"H7""#);
    approve(&s);
    assert_pass(&s, "iso unchanged");
    write_stackup(&s, WORST, r#""iso":"H11""#);
    assert_stackup_fail(&s, "housing");
}

#[test]
fn old_lock_without_stackup_keys_stays_valid_and_reports_them_as_new() {
    let s = Scratch::new("oldstack");
    write_box(&s, &["$fn = 64;", "cube([100,100,100]);"]);
    write_stackup(&s, WORST, TOL);
    write_schema2_lock(&s, 64.0);
    let (code, text) = check(&s);
    assert_eq!(code, 0, "{text}");
    let line = limits_line(&text);
    assert!(!line.is_empty(), "{text}");
    assert!(
        !line.contains(" 0 new (unlocked)"),
        "stackup limits are new, unlocked entries under an old lock: {line}"
    );
}
