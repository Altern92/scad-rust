//! Narrows the testable gaps of AC-R35.1, R50.1, R54.3 and R55.1 (see EVIDENCE.md "partial" notes);
//! all four stay partial: not every reader, null environment fields without a reason,
//! not every FAIL kind, not every command.
//! Every test builds its inputs here from box meshes and JSON text; none needs OpenSCAD.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use std::{env, ffi::OsStr, fs, path::PathBuf, process::Command};

const SCHEMA: &str = include_str!("../../../../schema/result.schema.json");

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = scad_core::unique_suffix();
        let path = env::temp_dir().join(format!("scad-acv3-{}-{stamp}", std::process::id()));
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

struct Run {
    code: i32,
    text: String,
    result: Option<Value>,
}

fn run(args: &[&OsStr], result_path: Option<&PathBuf>) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command.args(args);
    if let Some(path) = result_path {
        command.arg("--result-json").arg(path);
    }
    let out = command.output().unwrap();
    Run {
        code: out.status.code().unwrap_or(-1),
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        result: result_path
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok()),
    }
}

fn schema_valid(doc: &Value) -> bool {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    jsonschema::validator_for(&schema).is_ok_and(|v| v.is_valid(doc))
}

// ---------------------------------------------------------------- AC-R35.1

/// Each case is one reader fed one bad value; every one must exit 4 (usage), never 0, 3 or a crash.
fn assert_usage(case: &str, args: &[&OsStr]) {
    let r = run(args, None);
    assert_eq!(r.code, 4, "{case}: expected exit 4\n{}", r.text);
    assert!(!r.text.contains("panicked"), "{case}: panicked\n{}", r.text);
}

#[test]
fn bores_reader_rejects_nan_inf_wrong_types_and_out_of_range_with_exit_4() {
    let s = Scratch::new();
    let part = s.box_stl("block", [0.0; 3], [10.0; 3]);
    let template = |field: &str| {
        format!(
            r#"[{{"name": "shaft", "part": "block", "start": [-5, 5, 5], "end": [15, 5, 5], {field}}}]"#
        )
    };
    let mut cases = Vec::new();
    for (label, field) in [
        ("diameter NaN", r#""diameter": NaN"#),
        ("diameter Infinity", r#""diameter": Infinity"#),
        ("diameter 1e999", r#""diameter": 1e999"#),
        ("diameter string", r#""diameter": "4""#),
        ("diameter bool", r#""diameter": true"#),
        ("diameter array", r#""diameter": [4]"#),
        ("diameter out of range", r#""diameter": 0.001"#),
        ("step_mm NaN", r#""step_mm": NaN"#),
        ("step_mm string", r#""step_mm": "0.5""#),
        ("step_mm bool", r#""step_mm": false"#),
        ("step_mm negative", r#""step_mm": -0.5"#),
        ("step_mm 1e999", r#""step_mm": 1e999"#),
    ] {
        cases.push((label.to_owned(), template(field)));
    }
    cases.push((
        "start coordinate string".into(),
        r#"[{"name":"s","part":"block","start":[-5,"5",5],"end":[15,5,5]}]"#.into(),
    ));
    cases.push((
        "start coordinate null".into(),
        r#"[{"name":"s","part":"block","start":[-5,null,5],"end":[15,5,5]}]"#.into(),
    ));
    cases.push((
        "end coordinate 1e999".into(),
        r#"[{"name":"s","part":"block","start":[-5,5,5],"end":[1e999,5,5]}]"#.into(),
    ));
    cases.push((
        "end coordinate NaN".into(),
        r#"[{"name":"s","part":"block","start":[-5,5,5],"end":[NaN,5,5]}]"#.into(),
    ));
    cases.push(("entry is a number".into(), "[3]".into()));
    for (label, body) in &cases {
        let bores = s.file("bores.json", body);
        assert_usage(
            label,
            &[
                "check-bore-reachability".as_ref(),
                "--bores".as_ref(),
                bores.as_os_str(),
                part.as_os_str(),
            ],
        );
    }
    // Negative: the same file with a valid diameter is not a usage error, so exit 4 above comes
    // from the bad value and not from the fixture.
    let good = s.file("good.json", &template(r#""diameter": 4"#));
    let r = run(
        &[
            "check-bore-reachability".as_ref(),
            "--bores".as_ref(),
            good.as_os_str(),
            part.as_os_str(),
        ],
        None,
    );
    assert_ne!(
        r.code, 4,
        "valid bore file must not be a usage error\n{}",
        r.text
    );
}

#[test]
fn emit_part_reader_rejects_nan_inf_and_wrong_types_with_exit_4() {
    let s = Scratch::new();
    for (label, params) in [
        ("w NaN", r#"{"w":NaN,"d":16,"t":4}"#),
        ("w Infinity", r#"{"w":Infinity,"d":16,"t":4}"#),
        ("w 1e999", r#"{"w":1e999,"d":16,"t":4}"#),
        ("w string", r#"{"w":"24","d":16,"t":4}"#),
        ("w bool", r#"{"w":true,"d":16,"t":4}"#),
        ("w null", r#"{"w":null,"d":16,"t":4}"#),
        ("w negative", r#"{"w":-24,"d":16,"t":4}"#),
    ] {
        let req = s.file(
            "req.json",
            &format!(
                r#"{{"version":1,"kind":"plate","params":{params},"source":{{"brief":"Valid test plate","date":"2026-12-03"}}}}"#
            ),
        );
        assert_usage(
            label,
            &["emit-part".as_ref(), req.as_os_str(), "--check".as_ref()],
        );
    }
    let good = s.file(
        "good.json",
        r#"{"version":1,"kind":"plate","params":{"w":24,"d":16,"t":4},"source":{"brief":"Valid test plate","date":"2026-12-03"}}"#,
    );
    let r = run(
        &["emit-part".as_ref(), good.as_os_str(), "--check".as_ref()],
        None,
    );
    assert_eq!(r.code, 0, "valid requirements must pass\n{}", r.text);
}

#[test]
fn wear_record_reader_rejects_nan_inf_and_wrong_types_with_exit_4() {
    let s = Scratch::new();
    let item = |load: &str| {
        format!(
            r#"{{"items":[{{"id":"bearing","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"rotating","process":"moulded","projected_area_mm2":100,"speed_m_s":0.5,"ambient_C":20,"load_N":{load}}}]}}"#
        )
    };
    let wear = |body: &str| {
        s.file("wear.json", body);
        run(
            &[
                "check-wear".as_ref(),
                "--project-dir".as_ref(),
                s.0.as_os_str(),
            ],
            None,
        )
    };
    for (label, load) in [
        ("negative", "-1"),
        ("NaN", "NaN"),
        ("Infinity", "Infinity"),
        ("1e999", "1e999"),
        ("string", r#""50""#),
        ("bool", "true"),
        ("array", "[50]"),
    ] {
        let r = wear(&item(load));
        assert_eq!(r.code, 4, "load_N {label}\n{}", r.text);
        assert!(!r.text.contains("panicked"), "load_N {label}\n{}", r.text);
    }
    let r = wear(&item("50"));
    assert_ne!(r.code, 4, "a valid load_N is not a usage error\n{}", r.text);
}

#[test]
fn cli_numeric_flags_reject_nan_inf_and_garbage_with_exit_4() {
    let s = Scratch::new();
    let a = s.box_stl("block", [0.0; 3], [10.0; 3]);
    for bad in ["nan", "NaN", "inf", "-inf", "abc", "1e999"] {
        assert_usage(
            &format!("--min-wall {bad}"),
            &[
                "check-printability".as_ref(),
                "--stl".as_ref(),
                a.as_os_str(),
                "--min-wall".as_ref(),
                bad.as_ref(),
            ],
        );
    }
    let ok = run(
        &[
            "check-printability".as_ref(),
            "--stl".as_ref(),
            a.as_os_str(),
            "--min-wall".as_ref(),
            "0.8".as_ref(),
        ],
        None,
    );
    assert_ne!(
        ok.code, 4,
        "a valid --min-wall is not a usage error\n{}",
        ok.text
    );
}

#[test]
fn joints_reader_rejects_nonfinite_and_wrong_typed_numbers_with_exit_4() {
    let s = Scratch::new();
    let arm = s.box_stl("arm", [0.0, -1.0, 0.0], [20.0, 1.0, 2.0]);
    let wall = s.box_stl("wall", [-30.0, 23.0, 0.0], [30.0, 25.0, 2.0]);
    let joints = |range: &str| {
        format!(
            r#"{{"static": ["wall"], "motion": [{{"id": "swing", "range_deg": {range}, "step_deg": 5,
            "min_clearance_mm": 5, "drivers": [{{"part": "arm", "type": "revolute", "axis": [0, 0, 1],
            "origin": [0, 0, 0], "ratio": 1}}]}}]}}"#
        )
    };
    let sweep = |range: &str| {
        let j = s.file("joints.json", &joints(range));
        run(
            &[
                "motion-sweep".as_ref(),
                "--joints".as_ref(),
                j.as_os_str(),
                arm.as_os_str(),
                wall.as_os_str(),
            ],
            None,
        )
    };
    for (label, range) in [
        ("1e999", "[0, 1e999]"),
        ("NaN", "[0, NaN]"),
        ("string", r#"[0, "90"]"#),
        ("bool", "[0, true]"),
        ("null", "[0, null]"),
        ("scalar", "90"),
    ] {
        let r = sweep(range);
        assert_eq!(r.code, 4, "range_deg {label}\n{}", r.text);
        assert!(
            !r.text.contains("panicked"),
            "range_deg {label}\n{}",
            r.text
        );
    }
    // Negative: a valid range reaches the sweep and finds the wall (FAIL), not a usage error.
    let r = sweep("[0, 90]");
    assert_eq!(r.code, 3, "valid range must sweep\n{}", r.text);
}

// ---------------------------------------------------------------- AC-R50.1 / R55.1

/// What AC-R50.1 requires of one record, as problems (empty = complete).
fn record_problems(record: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let text = |key: &str| record[key].as_str().is_some_and(|s| !s.is_empty());
    for key in [
        "id",
        "check",
        "checker_version",
        "verdict",
        "evidence_class",
    ] {
        if !text(key) {
            problems.push(format!("missing {key}"));
        }
    }
    let geometry = record["derived_from"]["geometry"].as_array();
    match geometry {
        None => problems.push("missing derived_from.geometry".into()),
        Some(list) if list.is_empty() => problems.push("empty geometry hash list".into()),
        Some(list) => {
            for g in list {
                let hash = g["sha256"].as_str().unwrap_or("");
                if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    problems.push("geometry sha256 is not 64 hex digits".into());
                }
            }
        }
    }
    for key in ["openscad", "libs_lock_sha256", "os", "arch"] {
        if record["environment"].get(key).is_none() {
            problems.push(format!("missing environment.{key}"));
        }
    }
    if let Some(m) = record["measured"].as_object() {
        for key in ["value", "unit", "uncertainty", "limit", "sense"] {
            if !m.contains_key(key) {
                problems.push(format!("measured lacks {key}"));
            }
        }
    }
    problems
}

/// Real runs on box meshes that end in FAIL (exit 3), each with a result envelope.
fn failing_runs(s: &Scratch) -> Vec<(&'static str, Vec<PathBuf>, Vec<String>)> {
    let a = s.box_stl("block", [0.0; 3], [10.0; 3]);
    let b = s.box_stl("plate", [5.0, 0.0, 0.0], [15.0, 10.0, 10.0]);
    let scad = s.file(
        "block.scad",
        "// EXPECTED_BBOX: [10, 10, 12]\n// EXPECTED_VOLUME: 1200\n// EXPECTED_THROUGH_HOLES: 1\ncube(10);\n",
    );
    let p = |x: &PathBuf| x.clone();
    vec![
        ("check-collisions", vec![p(&a), p(&b)], vec![]),
        (
            "check-dimensions",
            vec![],
            vec![
                "--stl".into(),
                a.to_string_lossy().into_owned(),
                "--scad".into(),
                scad.to_string_lossy().into_owned(),
            ],
        ),
        (
            "check-topology",
            vec![],
            vec![
                "--stl".into(),
                a.to_string_lossy().into_owned(),
                "--scad".into(),
                scad.to_string_lossy().into_owned(),
            ],
        ),
        (
            "check-printability",
            vec![],
            vec![
                "--stl".into(),
                a.to_string_lossy().into_owned(),
                "--min-wall".into(),
                "20".into(),
            ],
        ),
    ]
}

fn run_failing(s: &Scratch, index: usize, spec: &(&str, Vec<PathBuf>, Vec<String>)) -> Run {
    let (command, paths, flags) = spec;
    let result = s.0.join(format!("result-{index}.json"));
    let mut args: Vec<&OsStr> = vec![OsStr::new(command)];
    args.extend(flags.iter().map(|f| OsStr::new(f.as_str())));
    args.extend(paths.iter().map(|p| p.as_os_str()));
    run(&args, Some(&result))
}

#[test]
fn real_failing_runs_write_schema_valid_envelopes_with_the_p66_record_fields() {
    let s = Scratch::new();
    let mut with_measured = 0;
    for (index, spec) in failing_runs(&s).iter().enumerate() {
        let r = run_failing(&s, index, spec);
        let name = spec.0;
        assert_eq!(r.code, 3, "{name}\n{}", r.text);
        let doc = r
            .result
            .unwrap_or_else(|| panic!("{name}: no result file\n{}", r.text));
        assert!(
            schema_valid(&doc),
            "{name}: envelope fails the schema\n{doc:#}"
        );
        assert_eq!(doc["command"], name);
        assert_eq!(doc["exit_code"], 3, "{name}");
        assert_eq!(doc["verdict"], "FAIL", "{name}");
        let records = doc["records"].as_array().unwrap();
        for record in records {
            assert_eq!(
                record_problems(record),
                Vec::<String>::new(),
                "{name}: {record:#}"
            );
            if record["measured"].is_object() {
                with_measured += 1;
            }
        }
        if name == "check-dimensions" {
            assert!(
                records.iter().any(|r| r["measured"].is_object()),
                "{name}: a FAIL must carry a measured value and limit\n{doc:#}"
            );
        }
    }
    assert!(with_measured >= 1, "no real run produced a measured record");
}

#[test]
fn record_rule_rejects_records_missing_a_p66_field() {
    let s = Scratch::new();
    let specs = failing_runs(&s);
    let spec = specs.iter().find(|x| x.0 == "check-dimensions").unwrap();
    let r = run_failing(&s, 0, spec);
    let doc = r.result.unwrap();
    let record = doc["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["measured"].is_object())
        .unwrap()
        .clone();
    assert!(record_problems(&record).is_empty(), "{record:#}");
    type Mutation = fn(&mut Value);
    let mutations: [(&str, Mutation); 6] = [
        ("checker_version", |v: &mut Value| {
            v.as_object_mut().unwrap().remove("checker_version");
        }),
        ("evidence_class", |v: &mut Value| {
            v.as_object_mut().unwrap().remove("evidence_class");
        }),
        ("geometry hash", |v: &mut Value| {
            v["derived_from"]["geometry"][0]["sha256"] = json!("abc");
        }),
        ("geometry list", |v: &mut Value| {
            v["derived_from"]["geometry"] = json!([]);
        }),
        ("environment", |v: &mut Value| {
            v["environment"]
                .as_object_mut()
                .unwrap()
                .remove("libs_lock_sha256");
        }),
        ("measured limit", |v: &mut Value| {
            v["measured"].as_object_mut().unwrap().remove("limit");
        }),
    ];
    for (label, mutate) in mutations {
        let mut broken = record.clone();
        mutate(&mut broken);
        assert!(
            !record_problems(&broken).is_empty(),
            "{label}: the rule must reject it"
        );
    }
    // The schema also rejects an envelope whose record lost a required field.
    let mut doc = doc;
    doc["records"][0]
        .as_object_mut()
        .unwrap()
        .remove("checker_version");
    assert!(!schema_valid(&doc));
}

#[test]
fn other_commands_write_schema_valid_envelopes_on_their_real_paths() {
    let s = Scratch::new();
    let a = s.box_stl("block", [0.0; 3], [10.0; 3]);
    let bores = s.file(
        "bores.json",
        r#"[{"name": "shaft", "part": "block", "start": [-5, 5, 5], "end": [15, 5, 5], "step_mm": 0.5, "diameter": 4}]"#,
    );
    s.file("wear.json", r#"{"items":[]}"#);
    let cases: Vec<(&str, Vec<&OsStr>, i32)> = vec![
        ("version", vec!["version".as_ref()], 0),
        ("stl-extent", vec!["stl-extent".as_ref(), a.as_os_str()], 0),
        (
            "check-bore-reachability",
            vec![
                "check-bore-reachability".as_ref(),
                "--bores".as_ref(),
                bores.as_os_str(),
                a.as_os_str(),
            ],
            3,
        ),
        (
            "check-fits",
            vec![
                "check-fits".as_ref(),
                "--project-dir".as_ref(),
                s.0.as_os_str(),
            ],
            2,
        ),
    ];
    for (index, (name, args, expected)) in cases.iter().enumerate() {
        let result = s.0.join(format!("other-{index}.json"));
        let r = run(args, Some(&result));
        assert_eq!(r.code, *expected, "{name}\n{}", r.text);
        let doc = r
            .result
            .unwrap_or_else(|| panic!("{name}: no result file\n{}", r.text));
        assert!(schema_valid(&doc), "{name}: {doc:#}");
        assert_eq!(doc["command"], *name);
        assert_eq!(doc["exit_code"], *expected, "{name}");
    }
    // Negative: a wrong exit_code type and a missing command are rejected by the same validator.
    let good = json!({"schema_version":"1.3","command":"version","exit_code":0,"verdict":"PASS","records":[]});
    assert!(schema_valid(&good));
    let mut bad = good.clone();
    bad["exit_code"] = json!("0");
    assert!(!schema_valid(&bad));
    let mut bad = good;
    bad.as_object_mut().unwrap().remove("command");
    assert!(!schema_valid(&bad));
}

// ---------------------------------------------------------------- AC-R54.3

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

fn tube_stl(s: &Scratch, name: &str, outer: f64, inner: f64) -> PathBuf {
    let n = 96usize;
    let radii = [outer, inner];
    let mut vertices = Vec::new();
    for z in [0.0, 10.0] {
        for radius in radii {
            for i in 0..n {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                vertices.push([radius * a.cos(), radius * a.sin(), z]);
            }
        }
    }
    let mut faces = Vec::new();
    for ring in 0..2 {
        for i in 0..n {
            let j = (i + 1) % n;
            let idx = |level: usize, k: usize| u32::try_from(level * 2 * n + ring * n + k).unwrap();
            faces.extend([
                [idx(0, i), idx(0, j), idx(1, j)],
                [idx(0, i), idx(1, j), idx(1, i)],
            ]);
        }
    }
    let path = s.0.join(format!("{name}.stl"));
    scad_mesh::write_stl(
        &mut fs::File::create(&path).unwrap(),
        &scad_mesh::Mesh { vertices, faces },
    )
    .unwrap();
    path
}

#[test]
fn more_fail_kinds_name_part_measured_required_and_fix() {
    let s = Scratch::new();
    // check-fits: the declared clearance (0.2 mm diametral) does not match the meshes.
    let positioned = s.0.join("build/positioned");
    fs::create_dir_all(&positioned).unwrap();
    for (name, outer, inner) in [("hole", 20.0, 11.1), ("peg", 12.0, 11.0)] {
        let src = tube_stl(&s, name, outer, inner);
        fs::copy(&src, positioned.join(format!("{name}.stl"))).unwrap();
    }
    s.file(
        "joints.json",
        r#"{"contacts":[{"pair":["peg","hole"],"fit":{"peg":"peg","hole":"hole","clearance_mm":0.2,"axis":[0,0,1],"at":[0,0,5]}}]}"#,
    );
    let fits = run(
        &[
            "check-fits".as_ref(),
            "--project-dir".as_ref(),
            s.0.as_os_str(),
        ],
        None,
    );
    assert_eq!(fits.code, 3, "{}", fits.text);
    // Every FAIL block of this run must itself name the part, a number with a unit, the
    // required value and carry its own Hint.
    let blocks = fail_blocks(&fits.text);
    assert!(!blocks.is_empty(), "{}", fits.text);
    for block in &blocks {
        let problems = block_problems(block, &["peg", "hole"]);
        assert!(
            problems.is_empty(),
            "FAIL block {block:?}: {problems:?}\n{}",
            fits.text
        );
    }
}

/// FAIL blocks: a line whose first word is FAIL starts one; it runs to the next such line.
fn fail_blocks(output: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    for line in output.lines() {
        if line.trim_start().starts_with("FAIL") {
            blocks.push(line.to_owned());
        } else if let Some(last) = blocks.last_mut() {
            last.push('\n');
            last.push_str(line);
        }
    }
    blocks
}

/// What one FAIL block lacks: a part name, a number with a unit, a required value, its own Hint.
fn block_problems(block: &str, parts: &[&str]) -> Vec<String> {
    let mut problems = Vec::new();
    if !parts.iter().any(|p| block.contains(p)) {
        problems.push(format!("names none of {parts:?}"));
    }
    let measured = UNITS.iter().any(|unit| {
        block.match_indices(unit).any(|(at, _)| {
            block[..at].ends_with(|c: char| c.is_ascii_digit())
                && block[at + unit.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric())
        })
    });
    if !measured {
        problems.push("has no number with a unit".into());
    }
    if !REQUIRED.iter().any(|word| block.contains(word)) {
        problems.push("does not state the required value".into());
    }
    if !block.contains("Hint") {
        problems.push("gives no Hint".into());
    }
    problems
}

#[test]
fn fail_block_rule_rejects_a_fail_without_its_own_hint_or_measurement() {
    // The review's counter-example: a later Hint must not satisfy an earlier bare FAIL.
    let out = "FAIL: peg/hole fit\n  FAIL: other\n  Hint: fix it";
    let blocks = fail_blocks(out);
    assert_eq!(blocks.len(), 2);
    let first = block_problems(&blocks[0], &["peg"]);
    assert!(first.iter().any(|p| p.contains("Hint")), "{first:?}");
    assert!(first.iter().any(|p| p.contains("unit")), "{first:?}");
    assert!(first.iter().any(|p| p.contains("required")), "{first:?}");
    // Positive control: a complete block passes.
    let good = "FAIL: peg/hole: clearance 0.1 mm, required 0.2 mm -- Hint: widen the hole";
    assert!(block_problems(&fail_blocks(good)[0], &["peg"]).is_empty());
    // A different part name fails.
    assert!(!block_problems(&fail_blocks(good)[0], &["lid"]).is_empty());
}
