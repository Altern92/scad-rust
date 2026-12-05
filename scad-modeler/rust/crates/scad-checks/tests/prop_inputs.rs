//! H2 property tests for the JSON readers behind `limits.lock`, `joints.json` and
//! the motion sweep: no panic (a panic is exit 1), and no PASS on non-finite input.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use proptest::prelude::*;
use scad_checks::{check_joint_graph, check_limits, collisions, motion_sweep};
use scad_core::Verdict;
use std::fs;
use std::path::{Path, PathBuf};

struct TempProject(PathBuf);
impl TempProject {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "scad-prop-{label}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(path.join("parts")).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }
}
impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A JSON number literal and whether it reads as a finite f64. `1e999` is how a
/// non-finite value reaches a JSON file (serde_json reads it as infinity).
fn number() -> impl Strategy<Value = (String, bool)> {
    prop_oneof![
        (-720.0f64..720.0).prop_map(|x| (format!("{x:?}"), true)),
        Just(("0".to_owned(), true)),
        Just(("5e-324".to_owned(), true)),
        Just(("1e-300".to_owned(), true)),
        Just(("1e300".to_owned(), true)),
        Just(("-1e300".to_owned(), true)),
        Just(("1e308".to_owned(), true)),
        Just(("1e999".to_owned(), false)),
        Just(("-1e999".to_owned(), false)),
    ]
}

/// Arbitrary JSON text over the keys the joints/lock readers look at.
fn json_text() -> impl Strategy<Value = String> {
    let key = prop::sample::select(vec![
        "contacts",
        "motion",
        "static",
        "pair",
        "drivers",
        "part",
        "parts",
        "id",
        "range_deg",
        "step_deg",
        "min_clearance_mm",
        "axis",
        "origin",
        "ratio",
        "type",
        "stops",
        "ends",
        "within_deg",
        "limits",
        "schema",
        "quote",
        "expected_interference_mm",
    ]);
    let leaf = prop_oneof![
        Just("null".to_owned()),
        Just("true".to_owned()),
        number().prop_map(|(n, _)| n),
        prop::sample::select(vec![
            "\"a\"",
            "\"b\"",
            "\"low\"",
            "\"prismatic\"",
            "\"max\"",
            "\"\""
        ])
        .prop_map(str::to_owned),
    ];
    leaf.prop_recursive(4, 32, 6, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(|v| format!("[{}]", v.join(","))),
            prop::collection::vec((key.clone(), inner), 0..6).prop_map(|v| {
                let fields: Vec<_> = v.iter().map(|(k, x)| format!("\"{k}\":{x}")).collect();
                format!("{{{}}}", fields.join(","))
            }),
        ]
    })
}

fn not_pass(verdict: &Verdict) -> bool {
    *verdict != Verdict::Pass
}

const BEHAVIOR: &str = r#"{"joints":[{"a":"arm","b":"base","max_gap":MAXGAP,"why":"measured"}],"clearance":{"default":0.0},"ground":{"tol":0.5}}"#;
const JOINTS: &str = r#"{"motion":[{"id":"swing","range_deg":[0,RANGEHI],"step_deg":STEP,"drivers":[]}],"contacts":[{"pair":["arm","base"]}]}"#;

fn seeded_limits(label: &str) -> TempProject {
    let p = TempProject::new(label);
    p.write("behavior.json", &BEHAVIOR.replace("MAXGAP", "0.3"));
    p.write(
        "joints.json",
        &JOINTS.replace("RANGEHI", "90").replace("STEP", "2"),
    );
    p.write(
        "parts/a.scad",
        "// EXPECTED_BBOX_TOL: 0.01\n// NO_JOINT: single\n",
    );
    p
}

/// Cube of side 1 at `x`, as a binary STL.
fn cube(path: &Path, x: f64) {
    let v = |a: f64, b: f64, c: f64| [a + x, b, c];
    let mesh = scad_mesh::Mesh {
        vertices: vec![
            v(0., 0., 0.),
            v(1., 0., 0.),
            v(1., 1., 0.),
            v(0., 1., 0.),
            v(0., 0., 1.),
            v(1., 0., 1.),
            v(1., 1., 1.),
            v(0., 1., 1.),
        ],
        faces: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
        ],
    };
    let mut file = fs::File::create(path).unwrap();
    scad_mesh::write_stl(&mut file, &mesh).unwrap();
}

fn motion_project(label: &str) -> (TempProject, Vec<PathBuf>) {
    let p = TempProject::new(label);
    let stls = vec![p.path().join("a.stl"), p.path().join("b.stl")];
    cube(&stls[0], 0.0);
    cube(&stls[1], 20.0);
    (p, stls)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// An approved lock with entries overwritten or added: no panic. A locked value
    /// that is not a finite number (`1e999`, a string, null) is never a PASS.
    /// Unchanged entries keep the approved value, so PASS stays reachable.
    #[test]
    fn limits_lock_entries(
        schema in prop_oneof![Just(None), number().prop_map(|(n, _)| Some(n))],
        entries in prop::collection::vec((
            any::<prop::sample::Index>(),
            prop_oneof![
                3 => Just(None),
                1 => number().prop_map(Some),
                1 => Just(Some(("\"0.3\"".to_owned(), false))),
                1 => Just(Some(("null".to_owned(), false))),
            ],
            prop::sample::select(vec!["max", "min", "eq", "flag", "x"]),
        ), 0..4),
    ) {
        let p = seeded_limits("lock");
        prop_assert_eq!(check_limits::approve(p.path(), "user approved").verdict, Verdict::Pass);
        let path = p.path().join("limits.lock");
        let mut lock: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        if let Some(schema) = &schema {
            lock["schema"] = serde_json::Value::String(format!("@{schema}@"));
        }
        let limits = lock["limits"].as_object_mut().unwrap();
        let mut keys: Vec<String> = limits.keys().cloned().collect();
        keys.push("unknown".into());
        // A later entry can overwrite an earlier one: judge the values that end up in the lock.
        let mut finite_by_key = std::collections::BTreeMap::new();
        for (index, value, dir) in &entries {
            let Some((text, finite)) = value else { continue };
            finite_by_key.insert(index.get(&keys).clone(), *finite);
            let value = match text.as_str() {
                "null" => serde_json::Value::Null,
                "\"0.3\"" => serde_json::json!("0.3"),
                _ => serde_json::json!(format!("@{text}@")),
            };
            let entry = serde_json::json!([value, dir]);
            limits.insert(index.get(&keys).clone(), entry);
        }
        // Placeholders become raw literals, so `1e999` reaches the reader as written.
        let text = serde_json::to_string(&lock).unwrap().replace("\"@", "").replace("@\"", "");
        p.write("limits.lock", &text);
        let outcome = check_limits::check(p.path(), false);
        if finite_by_key.values().any(|finite| !finite) {
            prop_assert!(not_pass(&outcome.verdict), "PASS with a non-finite lock entry {text}: {outcome:?}");
        }
    }

    /// An approved project whose declarations later turn non-finite is never a PASS.
    #[test]
    fn limits_declarations_turned_non_finite(
        which in 0usize..3,
        bad in prop::sample::select(vec!["1e999", "-1e999"]),
    ) {
        let p = seeded_limits("decl");
        prop_assert_eq!(check_limits::approve(p.path(), "user approved").verdict, Verdict::Pass);
        match which {
            0 => p.write("behavior.json", &BEHAVIOR.replace("MAXGAP", bad)),
            1 => p.write("joints.json", &JOINTS.replace("RANGEHI", "90").replace("STEP", bad)),
            _ => p.write("joints.json", &JOINTS.replace("RANGEHI", bad).replace("STEP", "2")),
        }
        let outcome = check_limits::check(p.path(), false);
        prop_assert!(not_pass(&outcome.verdict), "PASS after a declaration became {bad}: {outcome:?}");
    }

    /// Arbitrary `joints.json` text (or raw bytes) through every reader: no panic.
    #[test]
    fn joints_json_readers_never_panic(
        text in prop_oneof![
            json_text(),
            prop::collection::vec(any::<u8>(), 0..64)
                .prop_map(|b| String::from_utf8_lossy(&b).into_owned()),
        ],
    ) {
        let (p, stls) = motion_project("joints");
        p.write("joints.json", &text);
        p.write("limits.lock", &text);
        p.write("parts/a.scad", "cube(1);\n");
        p.write("parts/b.scad", "cube(1);\n");
        let joints = p.path().join("joints.json");
        let _ = check_joint_graph::run(p.path(), None);
        let _ = check_limits::check(p.path(), false);
        let _ = collisions::run(&stls, 0.0, Some(&joints), false, 0.1, 0.5);
        let _ = motion_sweep::run(&joints, &stls, None, None);
    }

    /// Motion sweep over two separated cubes. Steps include zero, negative,
    /// subnormal and tiny values (the open H1 edge) and huge angles. Non-finite
    /// input never yields PASS, and every run terminates.
    #[test]
    fn motion_sweep_fields(
        lo in number(),
        hi in number(),
        step in prop_oneof![
            (1.0f64..90.0).prop_map(|x| (format!("{x:?}"), true)),
            prop::sample::select(vec!["0", "-5", "5e-324", "1e-300", "1e-12", "1e300"])
                .prop_map(|s| (s.to_owned(), true)),
            Just(("1e999".to_owned(), false)),
        ],
        ratio in prop_oneof![
            Just(("1".to_owned(), true)),
            Just(("-2".to_owned(), true)),
            Just(("1e10".to_owned(), true)),
            Just(("1e300".to_owned(), true)),
            Just(("1e999".to_owned(), false)),
        ],
        prismatic in any::<bool>(),
        clearance in prop_oneof![Just(("0".to_owned(), true)), Just(("1e999".to_owned(), false))],
        step_override in prop_oneof![
            Just(None),
            prop::sample::select(vec![5.0, 0.0, -1.0, 5e-324, 1e-300, f64::NAN, f64::INFINITY])
                .prop_map(Some),
        ],
    ) {
        // shortcut: finite steps below 1 deg are only sampled on spans the step cap rejects
        // or on zero spans; a 1e-4 deg step over 90 deg is valid and runs ~1e6 samples.
        let span_ok = |l: &str, h: &str| l == h || l.contains('e') || h.contains('e');
        prop_assume!(step.0.parse::<f64>().map_or(true, |s| s >= 1.0 || span_ok(&lo.0, &hi.0)));
        let (p, stls) = motion_project("sweep");
        let kind = if prismatic { "prismatic" } else { "revolute" };
        let joints = format!(
            r#"{{"static":["b"],"motion":[{{"id":"m","range_deg":[{},{}],"step_deg":{},"min_clearance_mm":{},"drivers":[{{"part":"a","type":"{kind}","axis":[0,0,1],"origin":[0,0,0],"ratio":{}}}]}}]}}"#,
            lo.0, hi.0, step.0, clearance.0, ratio.0
        );
        p.write("joints.json", &joints);
        let outcome = motion_sweep::run(&p.path().join("joints.json"), &stls, step_override, None);
        let finite = lo.1 && hi.1 && step.1 && ratio.1 && clearance.1
            && step_override.is_none_or(f64::is_finite);
        // Finite inputs whose pose `ratio * t` overflows at a range end are non-finite too.
        let r: f64 = ratio.0.parse().unwrap_or(f64::NAN);
        let overflows = [&lo.0, &hi.0].iter().any(|t| {
            let t: f64 = t.parse().unwrap_or(f64::NAN);
            !(if prismatic { r * t } else { r * t.to_radians() }).is_finite()
        });
        if !finite || overflows {
            prop_assert!(not_pass(&outcome.verdict), "PASS on non-finite input {joints} override {step_override:?}: {outcome:?}");
        }
    }
}

/// Regression (found by `motion_sweep_fields`): finite inputs whose driver pose
/// overflows (`ratio * t` = inf, so the rotation is NaN) were swept and PASSed.
#[test]
fn overflowing_driver_pose_is_not_a_pass() {
    for kind in ["prismatic", "revolute"] {
        let (p, stls) = motion_project("overflow");
        p.write(
            "joints.json",
            &format!(
                r#"{{"static":["b"],"motion":[{{"id":"m","range_deg":[1e308,1e308],"drivers":[{{"part":"a","type":"{kind}","axis":[0,0,1],"ratio":1e10}}]}}]}}"#
            ),
        );
        let outcome = motion_sweep::run(&p.path().join("joints.json"), &stls, None, None);
        assert!(
            matches!(outcome.verdict, Verdict::Usage(_)),
            "{kind}: {outcome:?}"
        );
    }
}
