//! P83: a FAIL line names the part, states the measured and the required value with units, and says how to fix it.
//! Representative checkers run on box meshes written here (no OpenSCAD needed).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{env, fs, path::PathBuf, process::Command};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = scad_core::unique_suffix();
        let path = env::temp_dir().join(format!("scad-hints-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn box_stl(&self, name: &str, lo: [f64; 3], hi: [f64; 3]) -> PathBuf {
        let corner = |i: usize| {
            [
                if i & 1 == 0 { lo[0] } else { hi[0] },
                if i & 2 == 0 { lo[1] } else { hi[1] },
                if i & 4 == 0 { lo[2] } else { hi[2] },
            ]
        };
        // corner index bits: x=1, y=2, z=4; every triangle wound counter-clockwise seen from outside
        let faces = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let mut text = format!("solid {name}\n");
        for [a, b, c, d] in faces {
            for tri in [[a, b, c], [a, c, d]] {
                text.push_str("facet normal 0 0 0\nouter loop\n");
                for i in tri {
                    let [x, y, z] = corner(i);
                    text.push_str(&format!("vertex {x} {y} {z}\n"));
                }
                text.push_str("endloop\nendfacet\n");
            }
        }
        text.push_str(&format!("endsolid {name}\n"));
        let path = self.0.join(format!("{name}.stl"));
        fs::write(&path, text).unwrap();
        path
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

fn run(args: &[&std::ffi::OsStr]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}

// a count of features (through-holes) is dimensionless and needs no unit
const UNITS: [&str; 9] = [
    " mm3",
    " mm^3",
    " mm2",
    " mm^2",
    " mm",
    " MPa",
    " deg",
    " g",
    " through-hole",
];
const REQUIRED: [&str; 9] = [
    "required", "allowed", "expected", "limit", "need", "declared", "tol", " < ", " > ",
];

/// The P83 rule for one FAIL line (plus the FAIL header above it, which may carry the part name).
fn hint_problems(output: &str, key: &str, part: &str) -> Vec<String> {
    let Some(index) = output.lines().position(|line| line.contains(key)) else {
        return vec![format!("no line contains {key:?}")];
    };
    let lines: Vec<_> = output.lines().collect();
    let line = lines[index];
    let header = lines[..=index]
        .iter()
        .rev()
        .find(|l| l.trim_start().starts_with("FAIL"))
        .copied()
        .unwrap_or("");
    let mut problems = Vec::new();
    if !line.contains(part) && !header.contains(part) {
        problems.push(format!("does not name the part {part:?}"));
    }
    let measured = UNITS.iter().any(|unit| {
        line.match_indices(unit).any(|(at, _)| {
            line[..at].ends_with(|c: char| c.is_ascii_digit())
                && line[at + unit.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric())
        })
    });
    if !measured {
        problems.push("has no number with a unit".into());
    }
    if !REQUIRED.iter().any(|word| line.contains(word)) {
        problems.push("does not state the required value".into());
    }
    if !lines[index..].iter().any(|l| l.contains("Hint")) {
        problems.push("gives no Hint".into());
    }
    problems
}

fn assert_hint(
    case: &str,
    (code, output): (i32, String),
    expected_code: i32,
    key: &str,
    part: &str,
) {
    assert_eq!(code, expected_code, "{case}: exit code\n{output}");
    let problems = hint_problems(&output, key, part);
    assert!(
        problems.is_empty(),
        "{case}: FAIL line {problems:?}\n{output}"
    );
}

#[test]
fn rule_rejects_lines_without_part_measurement_requirement_or_hint() {
    let good = "FAIL: wall.stl:\n  - THIN WALL: 1.0 mm < required 2.0 mm -- Hint: thicken it";
    assert!(hint_problems(good, "THIN WALL", "wall.stl").is_empty());
    for (bad, problem) in [
        (
            "FAIL:\n  - THIN WALL: 1.0 mm < required 2.0 mm -- Hint: x",
            "part",
        ),
        (
            "FAIL: w.stl:\n  - THIN WALL: too thin, required more -- Hint: x",
            "unit",
        ),
        ("FAIL: w.stl:\n  - THIN WALL: 1.0 mm -- Hint: x", "required"),
        (
            "FAIL: w.stl:\n  - THIN WALL: 1.0 mm < required 2.0 mm",
            "Hint",
        ),
        // the pre-P83 collision line: measured depth, but no allowed value
        (
            "  - UNINTENDED INTERFERENCE: w.stl <-> b.stl, penetration depth 5.000 mm -- Hint: move",
            "required",
        ),
    ] {
        let problems = hint_problems(bad, "THIN WALL", "w.stl")
            .into_iter()
            .chain(hint_problems(bad, "UNINTENDED", "w.stl"))
            .filter(|p| !p.starts_with("no line"))
            .collect::<Vec<_>>();
        assert!(
            problems.iter().any(|p| p.contains(problem)),
            "{bad:?} must be rejected for {problem}: {problems:?}"
        );
    }
}

#[test]
fn representative_fail_lines_name_part_measured_required_and_fix() {
    let s = Scratch::new();
    let a = s.box_stl("block", [0.0; 3], [10.0; 3]);
    let b = s.box_stl("plate", [5.0, 0.0, 0.0], [15.0, 10.0, 10.0]);
    assert_hint(
        "collisions",
        run(&["check-collisions".as_ref(), a.as_os_str(), b.as_os_str()]),
        3,
        "UNINTENDED INTERFERENCE",
        "block.stl",
    );

    let scad = s.file(
        "block.scad",
        "// EXPECTED_BBOX: [10, 10, 12]\n// EXPECTED_VOLUME: 1200\n// EXPECTED_THROUGH_HOLES: 1\ncube(10);\n",
    );
    let dims = run(&[
        "check-dimensions".as_ref(),
        "--stl".as_ref(),
        a.as_os_str(),
        "--scad".as_ref(),
        scad.as_os_str(),
    ]);
    assert_hint("bbox", dims.clone(), 3, "Z: expected", "block.stl");
    assert_hint("volume", dims, 3, "FAIL: volume", "block.stl");
    assert_hint(
        "topology",
        run(&[
            "check-topology".as_ref(),
            "--stl".as_ref(),
            a.as_os_str(),
            "--scad".as_ref(),
            scad.as_os_str(),
        ]),
        3,
        "FAIL: topology",
        "block.stl",
    );

    assert_hint(
        "printability",
        run(&[
            "check-printability".as_ref(),
            "--stl".as_ref(),
            a.as_os_str(),
            "--min-wall".as_ref(),
            "20".as_ref(),
        ]),
        3,
        "THIN WALL",
        "block.stl",
    );

    let bores = s.file(
        "bores.json",
        r#"[{"name": "shaft", "part": "block", "start": [-5, 5, 5], "end": [15, 5, 5], "step_mm": 0.5, "diameter": 4}]"#,
    );
    assert_hint(
        "bore reachability",
        run(&[
            "check-bore-reachability".as_ref(),
            "--bores".as_ref(),
            bores.as_os_str(),
            a.as_os_str(),
        ]),
        3,
        "BLOCKED",
        "block.stl",
    );

    let arm = s.box_stl("arm", [0.0, -1.0, 0.0], [20.0, 1.0, 2.0]);
    let wall = s.box_stl("wall", [-30.0, 23.0, 0.0], [30.0, 25.0, 2.0]);
    let joints = s.file(
        "joints.json",
        r#"{"static": ["wall"], "motion": [{"id": "swing", "range_deg": [0, 90], "step_deg": 5,
            "min_clearance_mm": 5, "drivers": [{"part": "arm", "type": "revolute", "axis": [0, 0, 1],
            "origin": [0, 0, 0], "ratio": 1}]}]}"#,
    );
    assert_hint(
        "motion sweep",
        run(&[
            "motion-sweep".as_ref(),
            "--joints".as_ref(),
            joints.as_os_str(),
            arm.as_os_str(),
            wall.as_os_str(),
        ]),
        3,
        "clearance below",
        "arm.stl",
    );
}
