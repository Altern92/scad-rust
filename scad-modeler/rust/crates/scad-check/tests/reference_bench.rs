#![allow(clippy::unwrap_used)]

use std::{env, path::PathBuf, process::Command};

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn openscad_available() -> bool {
    env::var_os("OPENSCAD").is_some_and(|path| !path.is_empty())
        || env::var_os("PATH")
            .is_some_and(|path| env::split_paths(&path).any(|dir| dir.join("openscad").is_file()))
}

#[test]
fn reference_loop_gate_accepts_control_and_rejects_weakened_seed() {
    if !openscad_available() {
        println!("SKIP reference benchmark requires OpenSCAD");
        assert_ne!(env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(), Ok("1"));
        return;
    }
    let root = repository_root();
    let script = root.join("bench/reference/run.sh");
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let summary = env::temp_dir().join(format!("scad-reference-summary-{}.md", std::process::id()));
    let _ = std::fs::remove_file(&summary);
    let normal = Command::new("sh")
        .arg(&script)
        .args(["--only", "fit_small/ok"])
        .env("SCAD_CHECK_BIN", binary)
        .env("GITHUB_STEP_SUMMARY", &summary)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&normal.stdout);
    assert!(
        normal.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&normal.stderr)
    );
    // AC-R23.2: the run records approval rate (1 clean of 2 variants) and median wall time.
    assert!(
        stdout.contains("approval rate 50.0%; median variant wall time "),
        "{stdout}"
    );
    let recorded = std::fs::read_to_string(&summary).unwrap();
    let _ = std::fs::remove_file(&summary);
    assert!(
        recorded.contains("- Approval rate: 50.0% (1/2 variants)"),
        "{recorded}"
    );
    assert!(
        recorded.contains("- Median variant wall time: "),
        "{recorded}"
    );
    let mutated = Command::new("sh")
        .arg(&script)
        .args(["--only", "fit_small/ok"])
        .env("SCAD_CHECK_BIN", binary)
        .env("SCAD_REFERENCE_WEAKENED_LIMIT", "1")
        .output()
        .unwrap();
    assert!(
        !mutated.status.success(),
        "weakened seeded violation was accepted:\n{}\n{}",
        String::from_utf8_lossy(&mutated.stdout),
        String::from_utf8_lossy(&mutated.stderr)
    );
}

#[test]
fn reference_value_port_matches_hand_calculated_geometry() {
    // Values are analytic references, not results from scad-check.
    fn across_flats(diameter: f64, sides: f64) -> f64 {
        diameter * (std::f64::consts::PI / sides).cos()
    }
    fn fragments(radius: f64, fa: f64, fs: f64) -> f64 {
        (360.0_f64 / fa)
            .min(radius * 2.0 * std::f64::consts::PI / fs)
            .max(5.0)
            .ceil()
    }
    fn involute(angle: f64) -> f64 {
        angle.tan() - angle
    }
    fn ring(radial: f64, r: f64, hole_r: f64, outer_r: f64) -> usize {
        let mut solid = 0;
        for k in 0..6 {
            let a = 2.0 * std::f64::consts::PI * f64::from(k) / 6.0;
            let c = a.cos();
            for (dx, dy) in [(r * c, r * a.sin()), (r * c, 0.0), (0.0, r * c)] {
                let d = (radial + dx).hypot(dy);
                solid += usize::from(hole_r <= d && d <= outer_r);
            }
        }
        solid
    }

    let plate_bore_across_flats = 12.0 * (std::f64::consts::PI / 64.0).cos();
    assert!((plate_bore_across_flats - 11.98555).abs() < 0.00001);
    assert!((across_flats(5.0, fragments(2.5, 2.0, 0.3)) - 4.99122).abs() < 0.00002);
    assert_eq!(fragments(2.5, 2.0, 0.3), 53.0);
    assert_eq!(ring(1.6, 0.75, 1.25, 3.0), 14);
    assert_eq!(ring(1.6, 0.75, 1.25, 1.75), 6);
    assert!((15.0 * 45.0_f64.to_radians().cos() - 10.60660).abs() < 0.00001);

    let alpha = 20.0_f64.to_radians();
    let (z1, z2) = (11.0, 66.0);
    let zmin = 2.0 / alpha.sin().powi(2);
    let x1 = (1.0 - z1 / zmin).max(0.0);
    let x2 = (1.0 - z2 / zmin).max(0.0);
    let target = involute(alpha) + 2.0 * alpha.tan() * (x1 + x2) / (z1 + z2);
    let mut working_angle = alpha;
    for _ in 0..50 {
        working_angle -= (involute(working_angle) - target) / working_angle.tan().powi(2);
    }
    let centre_distance = (z1 + z2) / 2.0 * alpha.cos() / working_angle.cos();
    assert!((centre_distance - 38.8453).abs() < 0.0001);

    let small_fit_clearance = (10.0 + 2.0 * 0.25) - 10.0;
    let large_fit_clearance = (20.0 + 2.0 * 0.25) - 20.0;
    assert_eq!(small_fit_clearance, 0.5);
    assert_eq!(large_fit_clearance, 0.5);
    let bad_fit_interference: f64 = 10.0 - (10.0 + 2.0 * -0.1);
    assert!((bad_fit_interference - 0.2).abs() < 1e-12);
}
