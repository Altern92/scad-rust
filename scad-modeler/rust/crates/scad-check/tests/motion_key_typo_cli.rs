//! Task 222b (F-08): a misspelled motion key in joints.json is an error, not a skip.
//! Exit codes come from `scad-modeler/schema/cli-surface.json`: motion-sweep maps pass 0,
//! fail 3, usage 4; validate maps pass 0, fail 1.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "scad-222b-{tag}-{}-{}-{n}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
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

fn combined(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn binary(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command
        .current_dir(dir)
        .env("SCAD_RECEIPT_KEY", dir.join("receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", dir.join("log"))
        .env("SCAD_PYTHON", dir.join("missing-python"))
        .env_remove("BUILD_DIR")
        .env_remove("SCAD_GEOMETRY_STATS")
        .env_remove("BACKEND");
    command
}

/// A motion that pushes part `a` 30 mm along +x, straight through part `b`.
const PUSH_THROUGH: &str = r#"[{"id":"push","range_deg":[0,30],"drivers":[{"part":"a","type":"prismatic","axis":[1,0,0]}]}]"#;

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

/// Box `a` at the origin, box `b` (the wall) 5 mm along +x; the push motion drives a into b.
fn run_motion(tag: &str, joints: &str) -> Output {
    let dir = temp_dir(tag);
    fs::write(dir.join("a.stl"), box_stl([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])).unwrap();
    fs::write(dir.join("b.stl"), box_stl([5.0, 0.0, 0.0], [6.0, 1.0, 1.0])).unwrap();
    fs::write(dir.join("joints.json"), joints).unwrap();
    let output = binary(&dir)
        .env("OPENSCAD", dir.join("no-openscad-here"))
        .args(["motion-sweep", "--joints", "joints.json", "a.stl", "b.stl"])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    output
}

/// "Motion" and "motion_cases" (and "MOTIONS") with no "motion" are usage errors (exit 4)
/// that name the misspelled key and the expected spelling. Today they print
/// "nothing to sweep" and exit 0.
#[test]
fn motion_sweep_misspelled_motion_key_is_usage_naming_key_and_spelling() {
    for key in ["Motion", "motion_cases", "MOTIONS"] {
        let output = run_motion(
            &format!("typo-{key}"),
            &format!(r#"{{"contacts":[],"{key}":{PUSH_THROUGH}}}"#),
        );
        assert_eq!(
            output.status.code(),
            Some(4),
            "key {key}\n{}",
            text(&output)
        );
        let report = combined(&output);
        assert!(
            report.contains(&format!("\"{key}\"")),
            "key {key}: message does not name the key\n{report}"
        );
        assert!(
            report.contains("\"motion\""),
            "key {key}: message does not name the expected spelling\n{report}"
        );
        assert!(
            !report.contains("nothing to sweep"),
            "key {key}: still reports nothing to sweep\n{report}"
        );
    }
}

/// Negative control: no motion key at all stays as today ("nothing to sweep", exit 0), and so
/// do other unknown keys and comment keys beginning with "_" or "$", even ones that contain
/// the word motion after the prefix.
#[test]
fn motion_sweep_absent_motion_and_comment_keys_keep_todays_exit() {
    for joints in [
        r#"{"contacts":[]}"#.to_owned(),
        r#"{"contacts":[],"notes":"no moving parts"}"#.to_owned(),
        format!(r#"{{"contacts":[],"_motion":{PUSH_THROUGH}}}"#),
        format!(r#"{{"contacts":[],"$motion":{PUSH_THROUGH}}}"#),
        format!(
            r#"{{"contacts":[],"_comment":"motion is not declared","kinematics":{PUSH_THROUGH}}}"#
        ),
    ] {
        let output = run_motion("absent", &joints);
        assert_eq!(output.status.code(), Some(0), "{joints}\n{}", text(&output));
        assert!(
            combined(&output).contains("nothing to sweep"),
            "{joints}\n{}",
            text(&output)
        );
    }
}

/// Negative control: a correctly spelled "motion" keeps today's verdict. The push-through
/// motion collides (FAIL, exit 3); an empty list passes (exit 0) even when a "Motion" key
/// sits next to it, because the rule only applies when "motion" is absent.
#[test]
fn motion_sweep_correct_motion_key_keeps_todays_verdict() {
    let colliding = run_motion(
        "correct-collides",
        &format!(r#"{{"contacts":[],"motion":{PUSH_THROUGH}}}"#),
    );
    assert_eq!(colliding.status.code(), Some(3), "{}", text(&colliding));
    let empty = run_motion("correct-empty", r#"{"contacts":[],"motion":[]}"#);
    assert_eq!(empty.status.code(), Some(0), "{}", text(&empty));
    let both = run_motion(
        "correct-with-extra",
        &format!(r#"{{"contacts":[],"motion":[],"Motion":{PUSH_THROUGH}}}"#),
    );
    assert_eq!(both.status.code(), Some(0), "{}", text(&both));
}

// ---------------------------------------------------------------- validate --all

#[cfg(unix)]
fn openscad_available() -> bool {
    let exe = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let banner = Command::new(exe)
        .arg("--version")
        .output()
        .is_ok_and(|output| combined(&output).contains("OpenSCAD"));
    assert!(
        banner || std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
    );
    banner
}

/// The peg pushed 10 mm along +x, through the hole's 2 mm wall.
#[cfg(unix)]
const PEG_THROUGH_WALL: &str = r#"[{"id":"push","range_deg":[0,10],"step_deg":2,"drivers":[{"part":"peg","type":"prismatic","axis":[1,0,0]}]}]"#;

#[cfg(unix)]
const FIXTURE_FILES: [&str; 6] = [
    "params.scad",
    "assembly.scad",
    "joints.json",
    "behavior.json",
    "parts/peg.scad",
    "parts/hole.scad",
];

/// Copies `tests/fixtures/motion_key_typo` (a copy of examples/minimal_fit), adds
/// `extra_key: motion` to joints.json when given, and runs `validate --all`.
#[cfg(unix)]
fn run_validate(tag: &str, extra: Option<(&str, &str)>, keep_assembly: bool) -> Output {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion_key_typo");
    let dir = temp_dir(tag);
    fs::create_dir_all(dir.join("parts")).unwrap();
    for path in FIXTURE_FILES {
        fs::copy(fixture.join(path), dir.join(path)).unwrap();
    }
    if !keep_assembly {
        fs::remove_file(dir.join("assembly.scad")).unwrap();
    }
    if let Some((key, motion)) = extra {
        let mut joints: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("joints.json")).unwrap()).unwrap();
        joints
            .as_object_mut()
            .unwrap()
            .insert(key.to_owned(), serde_json::from_str(motion).unwrap());
        fs::write(
            dir.join("joints.json"),
            serde_json::to_vec(&joints).unwrap(),
        )
        .unwrap();
    }
    let openscad = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let output = binary(&dir)
        .env("OPENSCAD", openscad)
        .env("SCAD_NO_CACHE", "1")
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    output
}

/// The task's main case: joints.json with "motions" and no "motion". Today validate prints
/// mechanics=SKIP "no motion declared" and exits 0; it must report mechanics=FAIL naming the
/// key and the expected spelling, and exit 1 (validate's fail).
#[cfg(unix)]
#[test]
fn validate_misspelled_motions_key_fails_mechanics_with_exit_one() {
    if !openscad_available() {
        return;
    }
    let output = run_validate(
        "validate-motions",
        Some(("motions", PEG_THROUGH_WALL)),
        true,
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("CHECK_RESULT mechanics=FAIL"),
        "{}",
        text(&output)
    );
    assert!(
        !stdout.contains("CHECK_RESULT mechanics=SKIP"),
        "{}",
        text(&output)
    );
    let report = combined(&output);
    assert!(!report.contains("no motion declared"), "{}", text(&output));
    assert!(
        report.contains("\"motions\"") && report.contains("\"motion\""),
        "mechanics detail must name the key and the expected spelling\n{}",
        text(&output)
    );
}

/// The second "no motion declared" branch (no assembly.scad) must give the same FAIL.
#[cfg(unix)]
#[test]
fn validate_misspelled_motions_key_without_assembly_fails_mechanics() {
    if !openscad_available() {
        return;
    }
    let output = run_validate(
        "validate-motions-no-assembly",
        Some(("motions", PEG_THROUGH_WALL)),
        false,
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("CHECK_RESULT mechanics=FAIL"),
        "{}",
        text(&output)
    );
    let report = combined(&output);
    assert!(!report.contains("no motion declared"), "{}", text(&output));
    assert!(
        report.contains("\"motions\"") && report.contains("\"motion\""),
        "{}",
        text(&output)
    );
}

/// Negative control: the unmodified fixture (no motion key at all) stays as today:
/// exit 0, mechanics=SKIP "no motion declared". So does a "_motions" comment key.
#[cfg(unix)]
#[test]
fn validate_without_motion_key_still_skips_mechanics_and_passes() {
    if !openscad_available() {
        return;
    }
    for (tag, extra) in [
        ("validate-absent", None),
        ("validate-comment", Some(("_motions", PEG_THROUGH_WALL))),
    ] {
        let output = run_validate(tag, extra, true);
        assert_eq!(output.status.code(), Some(0), "{tag}\n{}", text(&output));
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("CHECK_RESULT mechanics=SKIP"),
            "{tag}\n{}",
            text(&output)
        );
        assert!(
            combined(&output).contains("no motion declared"),
            "{tag}\n{}",
            text(&output)
        );
    }
}

/// Negative control: a correctly spelled "motion" that drives the peg through the wall is
/// swept as today, and the sweep catches the collision: mechanics=FAIL, exit 1, with no
/// misspelled-key message.
#[cfg(unix)]
#[test]
fn validate_correct_motion_key_keeps_todays_sweep_verdict() {
    if !openscad_available() {
        return;
    }
    let output = run_validate("validate-correct", Some(("motion", PEG_THROUGH_WALL)), true);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("CHECK_RESULT mechanics=FAIL"),
        "{}",
        text(&output)
    );
    let report = combined(&output);
    assert!(!report.contains("no motion declared"), "{}", text(&output));
    assert!(!report.contains("expected \"motion\""), "{}", text(&output));
}
