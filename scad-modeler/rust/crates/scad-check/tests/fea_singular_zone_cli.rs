#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Acceptance tests for F-04 (the excluded zone near supports and loads must not hide a higher stress and still
//! give PASS) and F-08 (without `tg_c` the thermal guard looks at the higher of the two temperatures).
//! `check-fea` exit map (`schema/cli-surface.json`): 0 pass, 3 fail, 4 usage, 5 degraded/inconclusive.
//!
//! F-04 cantilever (`tests/fixtures/fea_real/cantilever.stl`, 100 x 10 x 10 mm, clamp x = 0, tip load at x = 100),
//! PETG Basic yield min(X-Y 43, Z 36) = 36 MPa, safety 1, `model_form_factor` 1.0, `h_mm` [8, 4, 2]:
//! - root stress sigma = 6 F L / (b h^2) = 6 x 65.2 x 100 / (10 x 10^2) = 39.1 MPa > 36: SF 0.92, must not pass.
//! - default excluded distance = 2 x h_mm[0] = 16 mm; at x = 16 the stress is (100 - 16) / 100 x 39.1 = 32.9 MPa,
//!   under 36, which is what the old code judged (SF 1.09, exit 0).
//! - with `singular_mm` 30 the stress at x = 30 is 0.70 x 39.1 = 27.4 MPa, also under 36.
//! - with 1 N the root stress is 6 x 1 x 100 / 1000 = 0.6 MPa: ample margin (SF 60), stays PASS.

use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

fn scratch(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "scad-fea-zone-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn fixture_cantilever(dir: &Path) {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/fea_real/cantilever.stl");
    fs::copy(fixture, dir.join("cantilever.stl")).unwrap();
}

fn require_tools_unset(what: &str) {
    assert!(
        std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but {what} is missing"
    );
}

/// Gmsh, if it answers `--version`; otherwise the test is skipped (and fails under SCAD_TEST_REQUIRE_TOOLS=1).
fn gmsh(test: &str) -> Option<OsString> {
    let gmsh = std::env::var_os("GMSH").unwrap_or_else(|| "gmsh".into());
    let ready = Command::new(&gmsh)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if ready {
        return Some(gmsh);
    }
    require_tools_unset("Gmsh");
    eprintln!("SKIP {test}: Gmsh is missing");
    None
}

fn ccx(test: &str) -> Option<OsString> {
    let ccx = std::env::var_os("CCX").unwrap_or_else(|| "ccx".into());
    let ready = Command::new(&ccx).arg("-v").output().is_ok_and(|o| {
        String::from_utf8_lossy(&o.stdout).contains("Version")
            || String::from_utf8_lossy(&o.stderr).contains("Version")
    });
    if ready {
        return Some(ccx);
    }
    require_tools_unset("CalculiX");
    eprintln!("SKIP {test}: CalculiX is missing");
    None
}

fn run_fea(dir: &Path, gmsh: &OsStr, ccx: Option<&OsStr>) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command
        .args(["check-fea", "--project-dir"])
        .arg(dir)
        .env("GMSH", gmsh);
    if let Some(ccx) = ccx {
        command.env("CCX", ccx);
    }
    let output = command.output().expect("run scad-check check-fea");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code(), text)
}

/// The e2 repro case. `extra` is spliced in before "fixed" (for `singular_mm` or `solver`).
fn write_cantilever_case(dir: &Path, force_z: f64, extra: &str) {
    fs::write(
        dir.join("fea.json"),
        format!(
            r#"{{"cases":[{{"name":"cantilever","part":"cantilever.stl","E_mpa":2000,"nu":0.35,"material":"PETG Basic","safety":1,
 "model_form_factor":1.0,"h_mm":[8, 4, 2],{extra}"fixed":[{{"plane":"x","at":0,"dof":"xyz"}}],"loads":[{{"plane":"x","at":100,"force_N":[0,0,{force_z}]}}]}}]}}"#
        ),
    )
    .unwrap();
}

/// A mesh series that does not converge on this Gmsh build proves nothing about the zone; skip it like
/// `fea_gmsh.rs` does (and fail under SCAD_TEST_REQUIRE_TOOLS=1).
fn unconverged(test: &str, text: &str) -> bool {
    let bad = text.contains("NOT CONVERGED")
        || text.contains("mesh levels do not refine enough")
        || text.contains("Richardson mesh sequence is oscillatory")
        || text.contains("Richardson mesh sequence is divergent");
    if bad {
        require_tools_unset("a converging mesh series");
        eprintln!("SKIP {test}: this Gmsh mesh series did not converge: {text}");
    }
    bad
}

/// The line that names `singular_mm`, which must also print the excluded distance.
fn singular_line(text: &str) -> &str {
    text.lines()
        .find(|line| line.contains("singular_mm"))
        .unwrap_or_else(|| panic!("no line names singular_mm: {text}"))
}

// ---------------------------------------------------------------- F-04, internal solver

/// e2: default zone 16 mm hides the 39.1 MPa root (judged 32.9 < 36). Must be INCONCLUSIVE (exit 5) with a
/// message naming `singular_mm` and the excluded distance 16; the old code printed `OK` and exited 0.
#[test]
fn e2_cantilever_default_zone_hiding_the_root_stress_is_inconclusive() {
    let test = "e2_cantilever_default_zone_hiding_the_root_stress_is_inconclusive";
    let Some(gmsh) = gmsh(test) else { return };
    let dir = scratch("e2-default");
    fixture_cantilever(&dir);
    write_cantilever_case(&dir, -65.2, "");
    let (code, text) = run_fea(&dir, &gmsh, None);
    assert_ne!(code, Some(0), "{text}");
    if unconverged(test, &text) {
        let _ = fs::remove_dir_all(dir);
        return;
    }
    assert_eq!(code, Some(5), "{text}");
    assert!(!text.contains("OK   fea cantilever:"), "{text}");
    assert!(text.contains("fea cantilever:"), "{text}");
    assert!(singular_line(&text).contains("16"), "{text}");
    assert!(
        text.contains("FEA: 1 case(s), 0 failure(s), 1 not checked"),
        "{text}"
    );
    let _ = fs::remove_dir_all(dir);
}

/// An explicit `singular_mm` 30 keeps its meaning but gets the same check: judged 27.4 MPa < 36 while the
/// zone holds the 39.1 MPa root. INCONCLUSIVE, exit 5, the message names singular_mm and 30. Old code: exit 0.
#[test]
fn explicit_singular_mm_hiding_the_root_stress_is_inconclusive() {
    let test = "explicit_singular_mm_hiding_the_root_stress_is_inconclusive";
    let Some(gmsh) = gmsh(test) else { return };
    let dir = scratch("e2-explicit-30");
    fixture_cantilever(&dir);
    write_cantilever_case(&dir, -65.2, r#""singular_mm":30,"#);
    let (code, text) = run_fea(&dir, &gmsh, None);
    assert_ne!(code, Some(0), "{text}");
    if unconverged(test, &text) {
        let _ = fs::remove_dir_all(dir);
        return;
    }
    assert_eq!(code, Some(5), "{text}");
    assert!(!text.contains("OK   fea cantilever:"), "{text}");
    assert!(singular_line(&text).contains("30"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// Negative control (ample margin): the same cantilever with 1 N (root 0.6 MPa, SF 60) stays PASS, exit 0,
/// with the head line the fixtures grep.
#[test]
fn ample_margin_cantilever_with_default_zone_stays_pass() {
    let test = "ample_margin_cantilever_with_default_zone_stays_pass";
    let Some(gmsh) = gmsh(test) else { return };
    let dir = scratch("e2-ample");
    fixture_cantilever(&dir);
    write_cantilever_case(&dir, -1.0, "");
    let (code, text) = run_fea(&dir, &gmsh, None);
    if unconverged(test, &text) {
        let _ = fs::remove_dir_all(dir);
        return;
    }
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("OK   fea cantilever:"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// Negative control: `singular_mm` 2 judges the root (old: 38.77 MPa, SF 0.93 < 1) and stays FAIL, exit 3;
/// FAIL outranks INCONCLUSIVE.
#[test]
fn small_singular_mm_on_the_overloaded_cantilever_stays_fail() {
    let test = "small_singular_mm_on_the_overloaded_cantilever_stays_fail";
    let Some(gmsh) = gmsh(test) else { return };
    let dir = scratch("e2-explicit-2");
    fixture_cantilever(&dir);
    write_cantilever_case(&dir, -65.2, r#""singular_mm":2,"#);
    let (code, text) = run_fea(&dir, &gmsh, None);
    if unconverged(test, &text) {
        let _ = fs::remove_dir_all(dir);
        return;
    }
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("FAIL fea cantilever:"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------- F-04, CalculiX path (DECISIONS)

/// The e2 case on the CalculiX path (`fea/calculix.rs` drops the zone the same way): never PASS; when the series
/// converges, INCONCLUSIVE with a message naming singular_mm and 16.
#[test]
fn e2_cantilever_on_calculix_with_default_zone_is_not_pass() {
    let test = "e2_cantilever_on_calculix_with_default_zone_is_not_pass";
    let Some(gmsh) = gmsh(test) else { return };
    let Some(ccx) = ccx(test) else { return };
    let dir = scratch("e2-calculix");
    fixture_cantilever(&dir);
    write_cantilever_case(&dir, -65.2, r#""solver":"calculix","#);
    let (code, text) = run_fea(&dir, &gmsh, Some(ccx.as_os_str()));
    assert_ne!(code, Some(0), "{text}");
    assert!(!text.contains("OK   fea cantilever:"), "{text}");
    if unconverged(test, &text) {
        let _ = fs::remove_dir_all(dir);
        return;
    }
    assert_eq!(code, Some(5), "{text}");
    assert!(singular_line(&text).contains("16"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

/// Negative control on CalculiX: 1 N with the default zone stays PASS, exit 0.
#[test]
fn ample_margin_cantilever_on_calculix_stays_pass() {
    let test = "ample_margin_cantilever_on_calculix_stays_pass";
    let Some(gmsh) = gmsh(test) else { return };
    let Some(ccx) = ccx(test) else { return };
    let dir = scratch("e2-calculix-ample");
    fixture_cantilever(&dir);
    write_cantilever_case(&dir, -1.0, r#""solver":"calculix","#);
    let (code, text) = run_fea(&dir, &gmsh, Some(ccx.as_os_str()));
    if unconverged(test, &text) {
        let _ = fs::remove_dir_all(dir);
        return;
    }
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("OK   fea cantilever:"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------- F-08: thermal guard without tg_c

/// The t1 repro thermal bar. Gmsh and CalculiX point at paths that do not exist, so the run is the same on every
/// machine: the guard runs before meshing, and without it the case stops at "CalculiX is required".
fn run_thermal(label: &str, initial_c: f64, final_c: f64) -> (Option<i32>, String) {
    let dir = scratch(label);
    fixture_cantilever(&dir);
    fs::write(
        dir.join("fea.json"),
        format!(
            r#"{{"cases":[{{"name":"bar","type":"thermal","solver":"calculix","part":"cantilever.stl","E_mpa":2000,"nu":0.35,"yield_mpa":36,"safety":1,"model_form_factor":1.0,
 "h_mm":[8, 4, 2],"t_initial_c":{initial_c},"t_final_c":{final_c},"alpha_per_k":7e-5,
 "gap":{{"a":{{"plane":"x","at":0}},"b":{{"plane":"x","at":100}},"axis":"x","min_mm":99.0,"max_mm":101.0}},
 "fixed":[{{"plane":"x","at":0,"dof":"x"}},{{"box":[[-0.1,-0.1,-0.1],[0.1,0.1,10.1]],"dof":"y"}},{{"box":[[-0.1,-0.1,-0.1],[0.1,10.1,0.1]],"dof":"z"}}],"loads":[]}}]}}"#
        ),
    )
    .unwrap();
    let missing: OsString = dir.join("tool-does-not-exist").into_os_string();
    let (code, text) = run_fea(&dir, &missing, Some(missing.as_os_str()));
    let _ = fs::remove_dir_all(dir);
    (code, text)
}

const GUARD: &str = "INCONCLUSIVE thermal bar: linear CTE invalid near/above Tg";

/// Cooling 90 -> 20 C without `tg_c`: the higher temperature, 90 C, is above the 50 C default, so the guard is
/// raised (old code looked only at t_final_c = 20 and went on to "CalculiX is required").
#[test]
fn thermal_cooling_from_ninety_without_tg_raises_the_guard() {
    let (code, text) = run_thermal("cool-90-20", 90.0, 20.0);
    assert_eq!(code, Some(5), "{text}");
    assert!(text.contains(GUARD), "{text}");
    assert!(!text.contains("CalculiX is required"), "{text}");
}

/// Cooling 150 -> 20 C without `tg_c`: 150 > 50, guard raised.
#[test]
fn thermal_cooling_from_one_fifty_without_tg_raises_the_guard() {
    let (code, text) = run_thermal("cool-150-20", 150.0, 20.0);
    assert_eq!(code, Some(5), "{text}");
    assert!(text.contains(GUARD), "{text}");
}

/// Negative control: 40 -> 20 C without `tg_c` has its higher temperature 40 <= 50: no guard, the case goes on
/// to the (missing) solver and is never PASS.
#[test]
fn thermal_cooling_from_forty_without_tg_is_not_guarded() {
    let (code, text) = run_thermal("cool-40-20", 40.0, 20.0);
    assert_ne!(code, Some(0), "{text}");
    assert!(!text.contains(GUARD), "{text}");
}

/// Control: heating 20 -> 90 C was already guarded and stays so.
#[test]
fn thermal_heating_to_ninety_without_tg_stays_guarded() {
    let (code, text) = run_thermal("heat-20-90", 20.0, 90.0);
    assert_eq!(code, Some(5), "{text}");
    assert!(text.contains(GUARD), "{text}");
}
