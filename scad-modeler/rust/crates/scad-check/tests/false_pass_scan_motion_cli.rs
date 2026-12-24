//! Task 183: no PASS from unmatched scan points or a non-array motion declaration.
//! Exit codes come from `scad-modeler/schema/cli-surface.json`: scan-deviation and
//! motion-sweep both map pass 0, fail 3, usage 4, inconclusive 5.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use scad_mesh::{Mesh, write_stl};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("scad-183-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(output: &Output) -> String {
    format!(
        "status {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

// ---------------------------------------------------------------- scan-deviation

/// A flat 10 mm x 10 mm plate at z = 0, triangulated on a grid.
fn plate(divisions: usize) -> Mesh {
    let mut vertices = Vec::new();
    for y in 0..=divisions {
        for x in 0..=divisions {
            vertices.push([
                x as f64 * 10. / divisions as f64,
                y as f64 * 10. / divisions as f64,
                0.,
            ]);
        }
    }
    let row = divisions + 1;
    let mut faces = Vec::new();
    for y in 0..divisions {
        for x in 0..divisions {
            let a = u32::try_from(y * row + x).unwrap();
            let b = a + 1;
            let c = a + u32::try_from(row).unwrap();
            let d = c + 1;
            faces.extend([[a, b, d], [a, d, c]]);
        }
    }
    Mesh { vertices, faces }
}

/// Scan points that lie exactly on the plate (deviation 0, all matched, none flagged).
fn on_plate_points() -> Vec<[f64; 3]> {
    let mut points = Vec::new();
    for y in 0..20 {
        for x in 0..20 {
            points.push([(x as f64 + 0.5) * 0.5, (y as f64 + 0.5) * 0.5, 0.0]);
        }
    }
    points
}

fn run_scan(dir: &Path, points: &[[f64; 3]], max_match: &str, band: &str) -> Output {
    let nominal = dir.join("nominal.stl");
    let scan = dir.join("scan.xyz");
    let mut stl = Vec::new();
    write_stl(&mut stl, &plate(10)).unwrap();
    fs::write(&nominal, stl).unwrap();
    fs::write(
        &scan,
        points
            .iter()
            .map(|p| format!("{} {} {}", p[0], p[1], p[2]))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["scan-deviation", "--nominal"])
        .arg(&nominal)
        .arg("--scan")
        .arg(&scan)
        .args([
            "--max-match-mm",
            max_match,
            "--tolerance-band",
            band,
            "--out",
        ])
        .arg(dir.join("deviation.ply"))
        .args(["--json", "--result-json"])
        .arg(dir.join("result.json"))
        .output()
        .unwrap()
}

fn record_verdict(dir: &Path) -> serde_json::Value {
    let records: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("result.json")).unwrap()).unwrap();
    records["records"][0]["verdict"].clone()
}

/// Baseline: every point matched and inside the band gives PASS, exit 0. This shows the
/// fixture is clean, so the INCONCLUSIVE below comes from the one unmatched point.
#[test]
fn scan_deviation_all_points_matched_and_in_band_passes() {
    let dir = temp_dir("scan-clean");
    let output = run_scan(&dir, &on_plate_points(), "0.2", "0.05");
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["unmatched"], 0, "{data:#}");
    assert_eq!(record_verdict(&dir), "PASS");
    let _ = fs::remove_dir_all(&dir);
}

/// One point farther than --max-match-mm from the nominal (matched fraction stays far
/// above the old minimum) must not give PASS: INCONCLUSIVE, exit 5.
#[test]
fn scan_deviation_single_unmatched_point_is_inconclusive_not_pass() {
    let dir = temp_dir("scan-unmatched");
    let mut points = on_plate_points();
    points.push([5.0, 5.0, 5.0]);
    let output = run_scan(&dir, &points, "0.2", "0.05");
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["unmatched"], 1, "{data:#}\n{}", text(&output));
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
    assert_eq!(record_verdict(&dir), "INCONCLUSIVE");
    let _ = fs::remove_dir_all(&dir);
}

/// FAIL still wins over INCONCLUSIVE: a flagged point plus an unmatched point is FAIL, exit 3.
#[test]
fn scan_deviation_flagged_point_still_fails_with_unmatched_point() {
    let dir = temp_dir("scan-flagged-unmatched");
    let mut points = on_plate_points();
    points.push([5.0, 5.0, 5.0]);
    // 0.1 mm off the plate: within --max-match-mm 0.2, outside the 0.05 mm band.
    points.push([2.5, 2.5, 0.1]);
    let output = run_scan(&dir, &points, "0.2", "0.05");
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    assert_eq!(record_verdict(&dir), "FAIL");
    let _ = fs::remove_dir_all(&dir);
}

/// --max-match-mm equal to the tolerance band makes FAIL unreachable: usage, exit 4.
#[test]
fn scan_deviation_max_match_equal_to_band_is_usage() {
    let dir = temp_dir("scan-max-eq-band");
    let output = run_scan(&dir, &on_plate_points(), "0.05", "0.05");
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    let _ = fs::remove_dir_all(&dir);
}

/// --max-match-mm below the tolerance band is also usage, exit 4.
#[test]
fn scan_deviation_max_match_below_band_is_usage() {
    let dir = temp_dir("scan-max-lt-band");
    let output = run_scan(&dir, &on_plate_points(), "0.04", "0.05");
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- motion-sweep

fn box_stl(min: [f64; 3], max: [f64; 3]) -> String {
    let v = |i: usize| {
        [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ]
    };
    let faces = [
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    let mut text = String::from("solid box\n");
    for face in faces {
        text.push_str(" facet normal 0 0 0\n  outer loop\n");
        for i in face {
            let p = v(i);
            writeln!(text, "   vertex {} {} {}", p[0], p[1], p[2]).unwrap();
        }
        text.push_str("  endloop\n endfacet\n");
    }
    text.push_str("endsolid box\n");
    text
}

fn run_motion(tag: &str, joints: &str) -> Output {
    let dir = temp_dir(tag);
    fs::write(dir.join("a.stl"), box_stl([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])).unwrap();
    fs::write(dir.join("b.stl"), box_stl([5.0, 0.0, 0.0], [6.0, 1.0, 1.0])).unwrap();
    fs::write(dir.join("joints.json"), joints).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    output
}

/// The task's case: `"motion": {"a":1}` is present but not an array -> usage, exit 4, no PASS.
#[test]
fn motion_sweep_object_motion_is_usage_not_pass() {
    let output = run_motion("motion-object", r#"{"contacts":[],"motion":{"a":1}}"#);
    assert_ne!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
}

/// The same not-an-array rule covers a string, a number and `true`.
#[test]
fn motion_sweep_scalar_motion_values_are_usage_not_pass() {
    for (tag, motion) in [
        ("motion-string", r#""slide""#),
        ("motion-number", "1"),
        ("motion-true", "true"),
    ] {
        let output = run_motion(tag, &format!(r#"{{"contacts":[],"motion":{motion}}}"#));
        assert_eq!(
            output.status.code(),
            Some(4),
            "motion = {motion}\n{}",
            text(&output)
        );
    }
}

/// Negative case: an empty array stays as today ("nothing to sweep", PASS, exit 0), so the
/// usage above comes from the non-array shape and not from the fixture.
#[test]
fn motion_sweep_empty_motion_array_still_passes() {
    let output = run_motion("motion-empty-array", r#"{"contacts":[],"motion":[]}"#);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}

#[test]
fn motion_sweep_unknown_driver_type_is_usage_and_exact_prismatic_fails_on_collision() {
    let bad = run_motion(
        "motion-driver-type",
        r#"{"contacts":[],"motion":[{"id":"push","range_deg":[0,30],"drivers":[{"part":"a","type":"slider","axis":[1,0,0]}]}]}"#,
    );
    assert_eq!(bad.status.code(), Some(4), "{}", text(&bad));
    let accepted_words = format!(
        "{}{}",
        String::from_utf8_lossy(&bad.stdout),
        String::from_utf8_lossy(&bad.stderr)
    );
    assert!(
        accepted_words.contains("revolute") && accepted_words.contains("prismatic"),
        "{accepted_words}"
    );
    let valid = run_motion(
        "motion-prismatic-control",
        r#"{"contacts":[],"motion":[{"id":"push","range_deg":[0,30],"drivers":[{"part":"a","type":"prismatic","axis":[1,0,0]}]}]}"#,
    );
    assert_eq!(valid.status.code(), Some(3), "{}", text(&valid));
}

#[test]
fn motion_sweep_checks_combined_xy_corners_and_keeps_single_axis_control_pass() {
    let dir = temp_dir("motion-xy-corner");
    fs::write(dir.join("a.stl"), box_stl([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])).unwrap();
    fs::write(dir.join("b.stl"), box_stl([5.0, 5.0, 0.0], [6.0, 6.0, 1.0])).unwrap();
    let two_axes = r#"{"static":["b"],"motion":[{"id":"x","range_deg":[0,5],"drivers":[{"part":"a","type":"prismatic","axis":[1,0,0]}]},{"id":"y","range_deg":[0,5],"drivers":[{"part":"a","type":"prismatic","axis":[0,1,0]}]}]}"#;
    fs::write(dir.join("joints.json"), two_axes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        report.contains("a.stl <-> b.stl interfere with the motions combined at")
            && report.contains("Combined motion check: 256 position(s)"),
        "{report}"
    );
    // A post inside the workspace, which no corner of the ranges reaches.
    fs::write(dir.join("a.stl"), box_stl([0.0; 3], [10.0; 3])).unwrap();
    fs::write(
        dir.join("b.stl"),
        box_stl([42.0, 42.0, 0.0], [48.0, 48.0, 10.0]),
    )
    .unwrap();
    fs::write(dir.join("joints.json"), two_axes.replace("[0,5]", "[0,50]")).unwrap();
    let inside = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    assert_eq!(inside.status.code(), Some(3), "{}", text(&inside));
    fs::write(dir.join("a.stl"), box_stl([0.0; 3], [1.0; 3])).unwrap();
    fs::write(dir.join("b.stl"), box_stl([5.0, 5.0, 0.0], [6.0, 6.0, 1.0])).unwrap();
    fs::write(dir.join("joints.json"), r#"{"static":["b"],"motion":[{"id":"x","range_deg":[0,5],"drivers":[{"part":"a","type":"prismatic","axis":[1,0,0]}]}]}"#).unwrap();
    let control = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    assert_eq!(control.status.code(), Some(0), "{}", text(&control));
    fs::write(
        dir.join("b.stl"),
        box_stl([100.0, 100.0, 0.0], [101.0, 101.0, 1.0]),
    )
    .unwrap();
    fs::write(dir.join("joints.json"), two_axes).unwrap();
    let clear_corners = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    assert_eq!(
        clear_corners.status.code(),
        Some(0),
        "{}",
        text(&clear_corners)
    );
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&clear_corners.stdout),
        String::from_utf8_lossy(&clear_corners.stderr)
    );
    assert!(
        report.contains("Combined motion check: 256 position(s)"),
        "{report}"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn motion_sweep_checks_group_members_when_one_has_an_extra_driver() {
    let dir = temp_dir("motion-group-relative");
    fs::write(dir.join("a.stl"), box_stl([0.0, 3.8, 0.0], [0.5, 4.3, 1.0])).unwrap();
    fs::write(dir.join("b.stl"), box_stl([0.0, 0.0, 0.0], [4.0, 0.3, 1.0])).unwrap();
    let grouped = r#"{"static":[],"motion":[{"id":"slide-spin","range_deg":[0,90],"drivers":[{"parts":["a","b"],"type":"prismatic","axis":[1,0,0]},{"part":"b","type":"revolute","axis":[0,0,1]}]}]}"#;
    fs::write(dir.join("joints.json"), grouped).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));

    // Both members of the group with no extra driver still move together and
    // retain the established no-relative-motion result.
    let together = r#"{"static":[],"motion":[{"id":"slide","range_deg":[0,0],"drivers":[{"parts":["a","b"],"type":"prismatic","axis":[1,0,0]}]}]}"#;
    fs::write(dir.join("joints.json"), together).unwrap();
    let control = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    assert_eq!(control.status.code(), Some(0), "{}", text(&control));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn motion_sweep_rejects_malformed_motion_declarations() {
    for (tag, joints) in [
        ("number", "7"),
        ("null", r#"{"motion":null}"#),
        ("typo", r#"{"motions":[]}"#),
    ] {
        let output = run_motion(tag, joints);
        assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    }
    let absent = run_motion("absent", "{}");
    assert_eq!(absent.status.code(), Some(0), "{}", text(&absent));
}

/// Runs motion-sweep on box parts named a.stl, b.stl, ... and returns (exit code, report).
fn sweep_boxes(tag: &str, boxes: &[([f64; 3], [f64; 3])], joints: &str) -> (Option<i32>, String) {
    let dir = temp_dir(tag);
    let names: Vec<String> = ('a'..='z')
        .take(boxes.len())
        .map(|name| format!("{name}.stl"))
        .collect();
    for (name, (lo, hi)) in names.iter().zip(boxes) {
        fs::write(dir.join(name), box_stl(*lo, *hi)).unwrap();
    }
    fs::write(dir.join("joints.json"), joints).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .current_dir(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json"])
        .args(&names)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(dir);
    (output.status.code(), text(&output))
}

const XY_50: &str = r#""motion":[{"id":"x","range_deg":[0,50],"drivers":[{"part":"a","type":"prismatic","axis":[1,0,0]}]},{"id":"y","range_deg":[0,50],"drivers":[{"part":"a","type":"prismatic","axis":[0,1,0]}]}]"#;

/// The grid steps 3.33 mm; a 1 mm cube at (1.5, 1.5) fits between its positions, so 2.x said PASS (exit 0).
#[test]
fn combined_motion_finds_a_post_between_the_grid_positions() {
    let cube = ([0.0; 3], [1.0; 3]);
    let post = ([1.5, 1.5, 0.0], [2.5, 2.5, 1.0]);
    let joints = format!("{{\"static\":[\"b\"],{XY_50}}}");
    let (code, report) = sweep_boxes("motion-xy-missed", &[cube, post], &joints);
    assert_eq!(code, Some(3), "{report}");
    assert!(
        report.contains("FAIL: a.stl <-> b.stl interfere with the motions combined at"),
        "{report}"
    );
    // Control: the same post 0.5 mm above the plane of motion never touches.
    let above = ([1.5, 1.5, 1.5], [2.5, 2.5, 2.5]);
    let (code, report) = sweep_boxes("motion-xy-above", &[cube, above], &joints);
    assert_eq!(code, Some(0), "{report}");
    assert!(
        report.contains("proven clear at every combination of the motions: a.stl <-> b.stl"),
        "{report}"
    );
}

/// 0.0001 mm at the end of the range is not measurably a clash, and too little to prove clear. 2.x said PASS.
#[test]
fn combined_motion_with_an_unprovable_gap_is_inconclusive() {
    let (code, report) = sweep_boxes(
        "motion-xy-gap",
        &[
            ([0.0; 3], [1.0; 3]),
            ([51.0001, 20.0, 0.0], [52.0, 21.0, 1.0]),
        ],
        &format!("{{\"static\":[\"b\"],{XY_50}}}"),
    );
    assert_eq!(code, Some(5), "{report}");
    assert!(
        report.contains("INCONCLUSIVE: a.stl <-> b.stl not proven clear after")
            && report.contains("x ")
            && report.contains("narrow the ranges"),
        "{report}"
    );
}

/// An arm that slides 0..30 mm and turns 0..90 degrees on the slide.
#[test]
fn combined_rotary_and_linear_motion_is_proven_or_fails() {
    let arm = ([0.0, -0.5, 0.0], [20.0, 0.5, 1.0]);
    let joints = r#"{"static":["b"],"motion":[{"id":"slide","range_deg":[0,30],"drivers":[{"part":"a","type":"prismatic","axis":[1,0,0]}]},{"id":"turn","range_deg":[0,90],"drivers":[{"part":"a","type":"revolute","axis":[0,0,1]}]}]}"#;
    let (code, report) = sweep_boxes(
        "motion-arm-clear",
        &[arm, ([0.0, 21.5, 0.0], [50.0, 22.0, 1.0])],
        joints,
    );
    assert_eq!(code, Some(0), "{report}");
    let (code, report) = sweep_boxes(
        "motion-arm-clash",
        &[arm, ([40.0, 10.0, 0.0], [41.0, 11.0, 1.0])],
        joints,
    );
    assert_eq!(code, Some(3), "{report}");
}

/// Nine motions: the proof covers all of them, the grid for a declared contact only the first eight.
#[test]
fn combined_motion_beyond_eight_motions_holds_only_declared_contacts_back() {
    let motions: Vec<String> = (0..9)
        .map(|n| {
            format!(
                r#"{{"id":"m{n}","range_deg":[0,1],"drivers":[{{"part":"a","type":"prismatic","axis":[1,0,0]}}]}}"#
            )
        })
        .collect();
    let motion = motions.join(",");
    let slider = ([0.0; 3], [1.0; 3]);
    let far = ([30.0, 0.0, 0.0], [31.0, 1.0, 1.0]);
    let rail = ([-5.0, 0.0, -1.0], [20.0, 1.0, 0.0]);
    let (code, report) = sweep_boxes(
        "motion-nine-clear",
        &[slider, far],
        &format!(r#"{{"static":["b"],"motion":[{motion}]}}"#),
    );
    assert_eq!(code, Some(0), "{report}");
    let contact = r#""contacts":[{"pair":["a","b"],"joint_type":"slide"}]"#;
    let (code, report) = sweep_boxes(
        "motion-nine-contact",
        &[slider, rail],
        &format!(r#"{{"static":["b"],{contact},"motion":[{motion}]}}"#),
    );
    assert_eq!(code, Some(5), "{report}");
    assert!(report.contains("held still: m8"), "{report}");
    // Control: two motions on the same rail are sampled, said so, and keep their PASS.
    let (code, report) = sweep_boxes(
        "motion-two-contact",
        &[slider, rail],
        &format!(
            r#"{{"static":["b"],{contact},"motion":[{}]}}"#,
            motions[..2].join(",")
        ),
    );
    assert_eq!(code, Some(0), "{report}");
    assert!(
        report.contains("sampled only (declared contact") && report.contains("a.stl <-> b.stl"),
        "{report}"
    );
}
