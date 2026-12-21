#![allow(clippy::unwrap_used)]

#[cfg(unix)]
use std::{env, path::PathBuf, process::Command};

#[cfg(unix)]
fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

#[cfg(unix)]
fn openscad_available() -> bool {
    env::var_os("OPENSCAD").is_some_and(|path| !path.is_empty())
        || env::var_os("PATH")
            .is_some_and(|path| env::split_paths(&path).any(|dir| dir.join("openscad").is_file()))
}

#[test]
#[cfg(unix)]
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
#[cfg(unix)]
fn full_reference_loop_catches_every_defect_and_keeps_clean_controls() {
    if !openscad_available() {
        println!("SKIP full reference loop requires OpenSCAD");
        assert_ne!(env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(), Ok("1"));
        return;
    }
    let root = repository_root();
    let script = root.join("bench/reference/run.sh");
    let binary = env!("CARGO_BIN_EXE_scad-check");
    let version = Command::new(binary)
        .arg("--version")
        .output()
        .expect("read validator version");
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        format!("scad-check {}", env!("CARGO_PKG_VERSION"))
    );
    let out = Command::new("sh")
        .arg(script)
        .env("SCAD_CHECK_BIN", binary)
        .output()
        .expect("run full reference loop");
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for project in [
        "plate/ok",
        "enclosure/ok",
        "gear/ok",
        "fit_small/ok",
        "fit_large/ok",
    ] {
        assert!(
            stdout.contains(project),
            "full loop omitted {project}: {stdout}"
        );
    }
    for case in [
        "plate/corner_hole_breaks_edge",
        "plate/bolt_circle_wrong_pcd",
        "plate/plate_too_thin",
        "plate/empty_part_false_pass_control",
        "enclosure/lid_lip_interferes",
        "enclosure/standoff_misses_hole",
        "enclosure/connector_hits_lid",
        "enclosure/standoff_wall_thin",
        "gear/centre_distance_textbook",
        "gear/phase_wrong",
        "gear/ratio_wrong",
        "fit_small/clearance_below_zero",
        "fit_large/clearance_below_zero",
    ] {
        assert!(
            stdout.contains(case),
            "full loop omitted planted defect {case}: {stdout}"
        );
    }
    for fixture in [
        "p27_behavior",
        "p27_fasteners",
        "p27_features_dims",
        "p27_limits",
        "p27_motion",
        "p27_strength",
    ] {
        assert!(
            stdout.contains(&format!("incident {fixture}")),
            "confirmed false-PASS fixture {fixture} was not run: {stdout}"
        );
    }

    let weakened = Command::new("sh")
        .arg(root.join("bench/reference/run.sh"))
        .args(["--only", "fit_small/ok"])
        .env("SCAD_CHECK_BIN", binary)
        .env("SCAD_REFERENCE_WEAKENED_LIMIT", "1")
        .output()
        .expect("run full reference loop with weakened seed");
    assert!(
        !weakened.status.success(),
        "full loop accepted a broken variant:\n{}\n{}",
        String::from_utf8_lossy(&weakened.stdout),
        String::from_utf8_lossy(&weakened.stderr)
    );
}

#[cfg(unix)]
fn pipeline_benchmark_covers_confirmed_false_passes(readme: &str, benchmark: &str) -> bool {
    [
        "motion_pose_overflow",
        "motion_step_underflow",
        "motion_clearance_as_text",
        "motion_period_shortcut",
        "press_fit_swallowed",
        "limits_looser_duplicate",
        "bore_seat_on_step",
        "attachment_tilted_plain",
        "strength_snap_self_locking",
        "strength_nan_allowable",
    ]
    .iter()
    .all(|case| {
        readme.contains(&format!("`{case}`"))
            && benchmark
                .lines()
                .any(|line| line.starts_with(&format!("{case}|")))
    })
}

#[test]
#[cfg(unix)]
fn pipeline_benchmark_seeds_every_confirmed_false_pass() {
    let root = repository_root();
    let readme = std::fs::read_to_string(root.join("bench/README.md")).unwrap();
    let benchmark = std::fs::read_to_string(root.join("bench/pipeline_bench.sh")).unwrap();
    assert!(pipeline_benchmark_covers_confirmed_false_passes(
        &readme, &benchmark
    ));
    let without_seed = benchmark.replace(
        "motion_pose_overflow|H2: driver pose overflows to inf|mechanics",
        "removed_seed|H2: driver pose overflows to inf|mechanics",
    );
    assert!(!pipeline_benchmark_covers_confirmed_false_passes(
        &readme,
        &without_seed
    ));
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
    assert_eq!(4 + 1 + 4 + 2, 11); // plate through-holes
    assert_eq!(11 - 2, 9); // holes after the two corner breakouts
    assert!((6.0_f64 - 3.4 / 2.0 - 4.3).abs() < 1e-12); // corner ligament
    assert_eq!((30.0 - 28.0) / 2.0, 1.0); // wrong bolt-circle pitch radius offset
    assert_eq!(4.0_f64 - 1.0, 3.0); // thin plate reference thickness
    assert!((across_flats(5.0, fragments(2.5, 2.0, 0.3)) - 4.99122).abs() < 0.00002);
    assert_eq!(fragments(2.5, 2.0, 0.3), 53.0);
    assert_eq!(ring(1.6, 0.75, 1.25, 3.0), 14);
    assert_eq!(ring(1.6, 0.75, 1.25, 1.75), 6);
    assert_eq!(60.0 + 2.0 * 2.0 + 2.0 * 2.0, 68.0); // enclosure base width
    assert_eq!(0.0_f64.hypot(0.0), 0.0); // clean coaxial reference
    assert_eq!(0.5_f64.hypot(0.0), 0.5); // shifted standoff reference
    assert!((22.0_f64 - (2.0 + 5.0 + 1.6 + 10.0) - 3.4).abs() < 1e-12); // component-to-lid gap
    assert!(((-(-0.3_f64)) - 0.3).abs() < 1e-12); // planted lip penetration depth
    assert!((((64.6_f64 * 44.6) - (64.0 * 44.0)) * 1.5 - 97.74).abs() < 1e-10);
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
    assert_eq!((z1 + z2) / 2.0, 38.5); // textbook spacing is the planted wrong reference
    assert!((across_flats(5.0, 53.0) - 4.99122).abs() < 0.00002);

    let small_fit_clearance = (10.0 + 2.0 * 0.25) - 10.0;
    let large_fit_clearance = (20.0 + 2.0 * 0.25) - 20.0;
    assert_eq!(small_fit_clearance, 0.5);
    assert_eq!(large_fit_clearance, 0.5);
    let bad_fit_interference: f64 = 10.0 - (10.0 + 2.0 * -0.1);
    assert!((bad_fit_interference - 0.2).abs() < 1e-12);
}
