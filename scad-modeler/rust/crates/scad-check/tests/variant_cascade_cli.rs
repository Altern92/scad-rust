//! Acceptance tests for v2.0 item 14 (docs/roadmap-v2.md): `scad-check variants` runs the cheap
//! validate gates first and runs no expensive gate for a variant a cheap gate rejected.
//!
//! "Given a variant rejected by a cheap check, then no expensive check runs for it, and the log
//! shows why."
//!
//! Cost classes (task text): cheap = render, dimensions, collisions, connectivity, topology,
//! features; expensive = fea, assembly_sequence, wear, mechanics, metal.
//!
//! The fixture `tests/fixtures/variant_cascade/` is a copy of `examples/minimal_fit/` (see its
//! README): `peg_shift = 1` makes the declared peg/hole contact overlap (collisions FAIL),
//! `oval = 1.1` with an `EXPECTED_HOLE` makes `features` INCONCLUSIVE, and `wear.json` makes the
//! expensive `wear` gate run. "An expensive check ran" is proved from the variant's records (the
//! checkers' own records `check-wear` / `assembly-insertion`), never from timing.
//!
//! Tests that render need OpenSCAD (`OPENSCAD` or `openscad` on PATH); without it they print SKIP
//! and return, unless `SCAD_TEST_REQUIRE_TOOLS=1`.
//!
//! Exit codes: 0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// Expensive gates the fixture actually runs: `assembly_sequence` (two positioned parts) and
/// `wear` (wear.json is present).
const EXPENSIVE_THAT_RUN: [&str; 2] = ["assembly_sequence", "wear"];
/// Records written by the expensive checkers themselves (not the validate line records).
const EXPENSIVE_CHECKER_RECORDS: [&str; 2] = ["check-wear", "assembly-insertion"];
const SKIP_PHRASE: &str = "skipped expensive checks: ";

fn fixture_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/variant_cascade")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn openscad() -> Option<std::ffi::OsString> {
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let banner = Command::new(&openscad)
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
            .contains("OpenSCAD")
        });
    if banner {
        return Some(openscad);
    }
    if env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() == Ok("1") {
        panic!("SCAD_TEST_REQUIRE_TOOLS=1 but the OpenSCAD version banner was not found");
    }
    eprintln!("SKIP variant cascade test: OpenSCAD version banner unavailable");
    None
}

struct Fixture {
    root: PathBuf,
    project: PathBuf,
    openscad: std::ffi::OsString,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct Run {
    output: Output,
    report: Value,
}

impl Run {
    fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.output.stdout).into_owned()
    }

    fn context(&self) -> String {
        format!(
            "exit={:?}\nstdout:\n{}\nstderr:\n{}\nreport:\n{}",
            self.output.status.code(),
            self.stdout(),
            String::from_utf8_lossy(&self.output.stderr),
            serde_json::to_string_pretty(&self.report).unwrap_or_default()
        )
    }

    /// The variant whose override `name` equals `value`.
    fn variant(&self, name: &str, value: &Value) -> &Value {
        self.report["variants"]
            .as_array()
            .unwrap_or_else(|| panic!("report has no variants array\n{}", self.context()))
            .iter()
            .find(|variant| variant["overrides"][name] == *value)
            .unwrap_or_else(|| panic!("no variant with {name}={value}\n{}", self.context()))
    }
}

impl Fixture {
    fn new() -> Option<Self> {
        let openscad = openscad()?;
        let root = env::temp_dir().join(format!(
            "scad-variant-cascade-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        let project = root.join("project");
        copy_dir(&fixture_source(), &project);
        Some(Self {
            root,
            project,
            openscad,
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .current_dir(&self.project)
            .env("OPENSCAD", &self.openscad)
            .env("SCAD_RECEIPT_KEY", self.root.join("receipt.key"))
            .env("OPENSCADPATH", self.root.join("openscad-libs"))
            .env("SCAD_MODELER_SKILL_ROOT", &self.root)
            .env("SCAD_MODELER_LOG_DIR", self.root.join("log"))
            .env("SCAD_PYTHON", self.root.join("missing-python"))
            .env("SCAD_NO_CACHE", "1")
            .env("SCAD_CHECK_TODAY", "2026-12-13") // waiver expiry is compared with this date
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_GEOMETRY_STATS")
            .env_remove("BACKEND");
        command
    }

    /// `scad-check variants --project <p> --grid <grid> --out <report> [extra...]`.
    fn variants(&self, params: Value, extra: &[&str]) -> Run {
        let count = params
            .as_object()
            .unwrap()
            .values()
            .map(|values| values.as_array().unwrap().len())
            .product::<usize>();
        let grid = self.root.join("grid.json");
        fs::write(
            &grid,
            json!({"params": params, "max_variants": count}).to_string(),
        )
        .unwrap();
        let report = self.root.join("report.json");
        let _ = fs::remove_file(&report);
        let output = self
            .command()
            .args(["variants", "--project"])
            .arg(&self.project)
            .arg("--grid")
            .arg(grid)
            .arg("--out")
            .arg(&report)
            .args(extra)
            .output()
            .unwrap();
        let report = fs::read(report)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        Run { output, report }
    }

    /// `scad-check variants --project <p> --sample lhs --ranges <ranges> --seed <seed> --budget <n>`.
    fn sampled_variants(&self, ranges: Value, seed: u64, budget: usize) -> Run {
        let ranges_path = self.root.join("ranges.json");
        fs::write(&ranges_path, ranges.to_string()).unwrap();
        let report_path = self.root.join("lhs-report.json");
        let output = self
            .command()
            .args(["variants", "--project"])
            .arg(&self.project)
            .args(["--sample", "lhs", "--ranges"])
            .arg(ranges_path)
            .args(["--seed", &seed.to_string(), "--budget", &budget.to_string()])
            .arg("--out")
            .arg(&report_path)
            .output()
            .unwrap();
        let report = fs::read(report_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        Run { output, report }
    }

    /// Every file the run wrote under SCAD_MODELER_LOG_DIR, concatenated.
    fn log_text(&self) -> String {
        fn walk(dir: &Path, text: &mut String) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, text);
                } else if let Ok(content) = fs::read(&path) {
                    text.push_str(&String::from_utf8_lossy(&content));
                    text.push('\n');
                }
            }
        }
        let mut text = String::new();
        walk(&self.root.join("log"), &mut text);
        text
    }
}

fn records(variant: &Value) -> Vec<Value> {
    variant["records"].as_array().cloned().unwrap_or_default()
}

/// The validate line record of `check` (`id == "validate <check>"`).
fn line_record<'a>(records: &'a [Value], check: &str) -> Option<&'a Value> {
    let id = format!("validate {check}");
    records.iter().find(|record| record["id"] == id.as_str())
}

fn line_verdict(records: &[Value], check: &str) -> Option<String> {
    line_record(records, check).and_then(|record| record["verdict"].as_str().map(str::to_owned))
}

fn has_record_with_check(records: &[Value], check: &str) -> bool {
    records.iter().any(|record| record["check"] == check)
}

fn skipped(records: &[Value]) -> Vec<String> {
    records
        .iter()
        .filter(|record| record["verdict"] == "SKIPPED")
        .map(|record| record["check"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// (id, check, verdict) of every record, for comparing a cascade run with a --no-cascade run.
fn record_set(records: &[Value]) -> BTreeSet<(String, String, String)> {
    records
        .iter()
        .map(|record| {
            (
                record["id"].as_str().unwrap_or_default().to_owned(),
                record["check"].as_str().unwrap_or_default().to_owned(),
                record["verdict"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// The `<list>` of "skipped expensive checks: <list>; rejected by ..." in `text`.
fn skip_list(text: &str) -> Option<&str> {
    let start = text.find(SKIP_PHRASE)? + SKIP_PHRASE.len();
    let rest = &text[start..];
    let end = rest.find("; rejected by ")?;
    Some(&rest[..end])
}

fn assert_expensive_checks_ran(run: &Run, variant: &Value) {
    let records = records(variant);
    assert!(
        skipped(&records).is_empty(),
        "no check may be SKIPPED: {:?}\n{}",
        skipped(&records),
        run.context()
    );
    for check in EXPENSIVE_THAT_RUN {
        let verdict = line_verdict(&records, check);
        assert!(
            verdict.as_deref().is_some_and(|v| v != "SKIPPED"),
            "{check} must have run (line record verdict {verdict:?})\n{}",
            run.context()
        );
    }
    assert!(
        has_record_with_check(&records, "check-wear"),
        "the wear checker's own records must be present\n{}",
        run.context()
    );
    assert!(
        !variant.to_string().contains(SKIP_PHRASE),
        "a variant that ran everything must not say it skipped checks\n{}",
        run.context()
    );
}

// ---------------------------------------------------------------------------------------------
// (a) A colliding variant in a grid: its expensive checks never run, they are SKIPPED, and the
//     record and the log say why.
// ---------------------------------------------------------------------------------------------

#[test]
fn colliding_variant_runs_no_expensive_check_and_the_record_and_log_say_why() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let run = fixture.variants(json!({"peg_shift": [0, 1]}), &[]);
    let colliding = run.variant("peg_shift", &json!(1));
    let records = records(colliding);

    // Precondition: the defect is a cheap collisions FAIL.
    assert_eq!(
        line_verdict(&records, "collisions").as_deref(),
        Some("FAIL"),
        "fixture precondition: peg_shift=1 must make collisions FAIL\n{}",
        run.context()
    );
    assert_eq!(colliding["bucket"], "REJECTED", "{}", run.context());
    assert!(
        has_record_with_check(&records, "contact_geometry"),
        "unclassed contact_geometry must still run after a cheap FAIL\n{}",
        run.context()
    );
    assert!(
        has_record_with_check(&records, "fits"),
        "unclassed fits must still run after a cheap FAIL\n{}",
        run.context()
    );
    assert_eq!(
        run.stdout().matches("VARIANT_REJECTED ").count(),
        1,
        "a rejected variant must emit one rejection entry\n{}",
        run.context()
    );

    // No expensive checker ran: none of their own records exist.
    for check in EXPENSIVE_CHECKER_RECORDS {
        assert!(
            !has_record_with_check(&records, check),
            "{check} records prove the expensive checker ran for a rejected variant\n{}",
            run.context()
        );
    }
    // The skipped gates are reported as SKIPPED: not PASS, not omitted, not the old SKIP label.
    for check in EXPENSIVE_THAT_RUN {
        assert_eq!(
            line_verdict(&records, check).as_deref(),
            Some("SKIPPED"),
            "{check} must be reported as SKIPPED\n{}",
            run.context()
        );
    }
    for check in ["fea", "assembly_sequence", "wear", "mechanics", "metal"] {
        assert_ne!(
            line_verdict(&records, check).as_deref(),
            Some("PASS"),
            "a skipped expensive check {check} must never read PASS\n{}",
            run.context()
        );
    }

    // The per-variant record says which checks were skipped and why.
    let text = colliding.to_string();
    let list = skip_list(&text).unwrap_or_else(|| {
        panic!(
            "variant record lacks \"skipped expensive checks: <list>; rejected by <check>: <reason>\"\n{}",
            run.context()
        )
    });
    for check in EXPENSIVE_THAT_RUN {
        assert!(list.contains(check), "list {list:?} must name {check}");
    }
    assert!(
        text.contains("; rejected by collisions: "),
        "the record must name collisions as the rejecting check\n{}",
        run.context()
    );

    // The log line says the same.
    let log = format!("{}\n{}", run.stdout(), fixture.log_text());
    let logged = skip_list(&log).unwrap_or_else(|| {
        panic!(
            "no log line \"skipped expensive checks: ...; rejected by collisions: ...\" in stdout or the validation log\n{}\nlog:\n{log}",
            run.context()
        )
    });
    for check in EXPENSIVE_THAT_RUN {
        assert!(
            logged.contains(check),
            "logged list {logged:?} must name {check}"
        );
    }
    assert!(log.contains("; rejected by collisions: "), "log:\n{log}");

    // Negative case in the same grid: the clean variant ran every expensive check.
    let clean = run.variant("peg_shift", &json!(0));
    assert_expensive_checks_ran(&run, clean);
}

#[test]
fn dimensions_rejected_variant_logs_the_first_cheap_failure_once() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let peg = fixture.project.join("parts/peg.scad");
    let source = fs::read_to_string(&peg).unwrap();
    fs::write(
        peg,
        source.replace(
            "// NO_BBOX: cascade fixture; only the fit, the collision and the hole are checked",
            "// EXPECTED_BBOX: [999, 999, 999]",
        ),
    )
    .unwrap();

    let run = fixture.variants(json!({"peg_shift": [0]}), &[]);
    let variant = run.variant("peg_shift", &json!(0));
    let records = records(variant);
    assert_eq!(
        line_verdict(&records, "dimensions").as_deref(),
        Some("FAIL"),
        "fixture precondition: the deliberately wrong bbox must fail dimensions\n{}",
        run.context()
    );
    assert_eq!(variant["bucket"], "REJECTED", "{}", run.context());
    let stdout = run.stdout();
    assert_eq!(
        stdout.matches("VARIANT_REJECTED ").count(),
        1,
        "a dimensions-rejected variant must emit one rejection entry\n{}",
        run.context()
    );
    assert!(
        stdout.contains("rejected by dimensions:"),
        "the rejection must name the first cheap FAIL\n{}",
        run.context()
    );
}

// ---------------------------------------------------------------------------------------------
// (b) A passing variant still runs every check: the cascade changes nothing for it.
// ---------------------------------------------------------------------------------------------

#[test]
fn passing_variant_runs_every_check_exactly_as_with_no_cascade() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let cascade = fixture.variants(json!({"peg_shift": [0]}), &[]);
    let audit = fixture.variants(json!({"peg_shift": [0]}), &["--no-cascade"]);
    assert_eq!(audit.output.status.code(), Some(0), "{}", audit.context());
    assert_eq!(
        cascade.output.status.code(),
        Some(0),
        "{}",
        cascade.context()
    );

    let with = cascade.variant("peg_shift", &json!(0));
    let without = audit.variant("peg_shift", &json!(0));
    // Clean baseline: the unseeded fixture passes.
    assert_eq!(with["bucket"], "PASS", "{}", cascade.context());
    assert_eq!(without["bucket"], "PASS", "{}", audit.context());
    assert_expensive_checks_ran(&cascade, with);
    assert_eq!(
        record_set(&records(with)),
        record_set(&records(without)),
        "a passing variant must produce the same records with and without the cascade"
    );
}

// ---------------------------------------------------------------------------------------------
// (c) A cheap INCONCLUSIVE does not reject: the expensive checks still run, and the variant is
//     not PASS.
// ---------------------------------------------------------------------------------------------

#[test]
fn cheap_inconclusive_still_runs_the_expensive_checks_and_is_never_pass() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    // Declare the hole so `features` measures it; an oval section can only be INCONCLUSIVE.
    let hole = fixture.project.join("parts/hole.scad");
    let source = fs::read_to_string(&hole).unwrap();
    fs::write(
        hole,
        format!("// EXPECTED_HOLE: [0, 0, 5, Z, 10.5]\n{source}"),
    )
    .unwrap();

    let cascade = fixture.variants(json!({"oval": [1.1]}), &[]);
    let variant = cascade.variant("oval", &json!(1.1));
    let records = records(variant);

    // Precondition: a cheap gate is INCONCLUSIVE and none is FAIL.
    assert_eq!(
        line_verdict(&records, "features").as_deref(),
        Some("INCONCLUSIVE"),
        "fixture precondition: oval=1.1 must make features INCONCLUSIVE\n{}",
        cascade.context()
    );
    for check in [
        "render",
        "dimensions",
        "collisions",
        "connectivity",
        "topology",
        "features",
    ] {
        assert_ne!(
            line_verdict(&records, check).as_deref(),
            Some("FAIL"),
            "fixture precondition: cheap check {check} must not FAIL\n{}",
            cascade.context()
        );
    }

    assert_expensive_checks_ran(&cascade, variant);
    assert!(
        !variant.to_string().contains("rejected by "),
        "an INCONCLUSIVE cheap check must not reject the variant\n{}",
        cascade.context()
    );
    assert_ne!(
        variant["bucket"],
        "PASS",
        "a variant with an INCONCLUSIVE check is never PASS\n{}",
        cascade.context()
    );
    let persisted = read_json(&fixture.project.join("build/variants/report.json"));
    let ranked = persisted["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == variant["id"])
        .unwrap();
    assert_ne!(ranked["bucket"], "PASS", "{}", cascade.context());
    assert_eq!(persisted["summary"]["pass"], 0, "{}", cascade.context());

    let audit = fixture.variants(json!({"oval": [1.1]}), &["--no-cascade"]);
    assert_eq!(
        record_set(&records),
        record_set(&self::records(audit.variant("oval", &json!(1.1)))),
        "a cheap INCONCLUSIVE must run the same checks as --no-cascade\n{}",
        audit.context()
    );
}

#[test]
fn inconclusive_variant_is_not_approvable_and_refusal_preserves_lock() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let hole = fixture.project.join("parts/hole.scad");
    let source = fs::read_to_string(&hole).unwrap();
    fs::write(
        hole,
        format!("// EXPECTED_HOLE: [0, 0, 5, Z, 10.5]\n{source}"),
    )
    .unwrap();

    let run = fixture.variants(json!({"oval": [1.01]}), &[]);
    let variant = run.variant("oval", &json!(1.01));
    assert!(
        records(variant)
            .iter()
            .any(|record| record["verdict"] == "INCONCLUSIVE"),
        "the candidate must contain an INCONCLUSIVE check record\n{}",
        run.context()
    );
    assert!(
        records(variant)
            .iter()
            .all(|record| record["verdict"] != "FAIL"),
        "the inconclusive candidate must not contain a FAIL record\n{}",
        run.context()
    );
    assert_eq!(variant["bucket"], "PROVISIONAL", "{}", run.context());

    let report = read_json(&fixture.project.join("build/variants/report.json"));
    let ranked = report["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == variant["id"])
        .unwrap();
    assert_eq!(ranked["bucket"], "PROVISIONAL", "{}", run.context());
    assert_eq!(report["summary"]["pass"], 0, "{}", run.context());

    let lock = fixture.project.join("requirements.lock");
    let lock_bytes = b"preserve this lock exactly";
    fs::write(&lock, lock_bytes).unwrap();
    let refused = approval(
        &fixture,
        "2026-12-13",
        &[
            "approve",
            "--variant",
            variant["id"].as_str().unwrap(),
            "--quote",
            "reviewed this inconclusive variant",
        ],
    );
    assert_eq!(refused.status.code(), Some(5), "{}", text(&refused));
    assert_eq!(fs::read(lock).unwrap(), lock_bytes);
    assert!(!fixture.project.join("approved.json").exists());
}

// ---------------------------------------------------------------------------------------------
// (e) --no-cascade runs everything, even for a variant a cheap check rejects.
// ---------------------------------------------------------------------------------------------

#[test]
fn no_cascade_runs_every_expensive_check_for_a_rejected_variant() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let run = fixture.variants(json!({"peg_shift": [1]}), &["--no-cascade"]);
    assert_ne!(
        run.output.status.code(),
        Some(4),
        "--no-cascade must be accepted\n{}",
        run.context()
    );
    let variant = run.variant("peg_shift", &json!(1));
    let records = records(variant);
    assert_eq!(
        line_verdict(&records, "collisions").as_deref(),
        Some("FAIL"),
        "fixture precondition\n{}",
        run.context()
    );
    assert_eq!(variant["bucket"], "REJECTED", "{}", run.context());
    assert_expensive_checks_ran(&run, variant);
    assert_eq!(
        line_verdict(&records, "wear").as_deref(),
        Some("PASS"),
        "{}",
        run.context()
    );
    let log = format!("{}\n{}", run.stdout(), fixture.log_text());
    assert!(
        !log.contains(SKIP_PHRASE),
        "--no-cascade must not log skipped checks\n{log}"
    );
}

// ---------------------------------------------------------------------------------------------
// The cascade is off by default for plain `validate`.
// ---------------------------------------------------------------------------------------------

#[test]
fn plain_validate_runs_expensive_checks_after_a_collision() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let params = fixture.project.join("params.scad");
    let text = fs::read_to_string(&params)
        .unwrap()
        .replace("peg_shift = 0;", "peg_shift = 1;");
    assert!(text.contains("peg_shift = 1;"));
    fs::write(params, text).unwrap();
    let output = fixture
        .command()
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("CHECK_RESULT collisions=FAIL"),
        "fixture precondition:\n{stdout}"
    );
    assert!(stdout.contains("CHECK_RESULT wear=PASS"), "{stdout}");
    assert!(!stdout.contains("=SKIPPED"), "{stdout}");
    assert!(!stdout.contains(SKIP_PHRASE), "{stdout}");
    // validate keeps its own exit map (fail: 1, cli-surface.json), unlike the generic 3.
    assert_eq!(output.status.code(), Some(1), "{stdout}");
}

// ---------------------------------------------------------------------------------------------
// (d) A SKIPPED expensive check makes a requirement on it UNVERIFIED in coverage, never PASS,
//     and the release gate never treats it as passed. Uses a stub OpenSCAD and a signed receipt.
// ---------------------------------------------------------------------------------------------

#[cfg(unix)]
mod coverage {
    use super::*;

    const WEAR_REQ: &str =
        r#"{"id":"REQ-W","require":"bearing wear within limits","select":{"check":"wear"}}"#;

    struct Project {
        root: PathBuf,
        dir: PathBuf,
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    impl Project {
        fn new() -> Self {
            use std::os::unix::fs::PermissionsExt;
            let root = env::temp_dir().join(format!(
                "scad-cascade-coverage-{}-{}",
                std::process::id(),
                scad_core::unique_suffix()
            ));
            let dir = root.join("project");
            fs::create_dir_all(dir.join("parts")).unwrap();
            fs::write(dir.join("parts/board.scad"), "cube(1);\n").unwrap();
            fs::write(dir.join("parts/lid.scad"), "cube(1);\n").unwrap();
            fs::copy(fixture_source().join("wear.json"), dir.join("wear.json")).unwrap();
            let corners = [
                (0, 0, 0),
                (1, 0, 0),
                (1, 1, 0),
                (0, 1, 0),
                (0, 0, 1),
                (1, 0, 1),
                (1, 1, 1),
                (0, 1, 1),
            ];
            let faces = [
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ];
            let mut stl = String::from("solid cube\n");
            for face in faces {
                stl.push_str("facet normal 0 0 1\nouter loop\n");
                for index in face {
                    let (x, y, z) = corners[index];
                    stl.push_str(&format!("vertex {x} {y} {z}\n"));
                }
                stl.push_str("endloop\nendfacet\n");
            }
            stl.push_str("endsolid cube\n");
            fs::write(root.join("mesh.stl"), stl).unwrap();
            let fake = root.join("openscad-stub");
            fs::write(&fake, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version cascade-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncp \"$FAKE_MESH\" \"$out\"\n").unwrap();
            let mut permissions = fs::metadata(&fake).unwrap().permissions();
            permissions.set_mode(0o700);
            fs::set_permissions(&fake, permissions).unwrap();
            Self { root, dir }
        }

        fn run(&self, args: &[&str]) -> Output {
            Command::new(env!("CARGO_BIN_EXE_scad-check"))
                .current_dir(&self.dir)
                .env("SCAD_RECEIPT_KEY", self.root.join("receipt.key"))
                .env("SCAD_MODELER_LOG_DIR", self.root.join("log"))
                .env("SCAD_PYTHON", self.root.join("missing-python"))
                .env("OPENSCAD", self.root.join("openscad-stub"))
                .env("FAKE_MESH", self.root.join("mesh.stl"))
                .env("SCAD_NO_CACHE", "1")
                .env_remove("BUILD_DIR")
                .env_remove("SCAD_GEOMETRY_STATS")
                .env_remove("BACKEND")
                .args(args)
                .output()
                .unwrap()
        }

        fn receipt_path(&self) -> PathBuf {
            self.dir.join("build/.validation_state.json")
        }

        fn spec(&self) -> String {
            let path = self.root.join("tests.json");
            fs::write(
                &path,
                format!(
                    r#"{{"schema":1,"requirements":[{WEAR_REQ}],"profiles":{{"print":{{"requirements":"all"}}}}}}"#
                ),
            )
            .unwrap();
            path.to_string_lossy().into_owned()
        }

        /// Edit the receipt and re-sign it with the test key.
        fn resign(&self, edit: impl FnOnce(&mut Value)) {
            let path = self.receipt_path();
            let mut receipt: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            receipt.as_object_mut().unwrap().remove("hmac");
            edit(&mut receipt);
            fs::write(&path, receipt.to_string()).unwrap();
            let out = self.run(&["receipt-sign", "sign", path.to_str().unwrap()]);
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        /// Make the receipt look like a cascade run that skipped `wear`: its line record and
        /// check status read SKIPPED and the wear checker's own records are absent.
        fn skip_wear(receipt: &mut Value) {
            receipt["checks"]["wear"]["status"] = "SKIPPED".into();
            let records = receipt["records"].as_array_mut().unwrap();
            records.retain(|record| record["check"] != "check-wear");
            let line = records
                .iter_mut()
                .find(|record| record["id"] == "validate wear")
                .expect("receipt has a validate wear record");
            line["verdict"] = "SKIPPED".into();
        }
    }

    fn stdout(out: &Output) -> String {
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn says_complete(out: &Output) -> bool {
        stdout(out)
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| word == "COMPLETE")
    }

    #[test]
    fn skipped_expensive_check_makes_its_requirement_unverified_never_pass() {
        let p = Project::new();
        let validation = p.run(&["validate", "--all"]);
        assert!(p.receipt_path().is_file(), "{}", stdout(&validation));
        let spec = p.spec();

        // Negative case: with wear actually run and passing, the requirement is PASS.
        let baseline = p.run(&["coverage", &spec]);
        assert_eq!(
            baseline.status.code(),
            Some(0),
            "baseline: wear ran and passed\n{}",
            stdout(&baseline)
        );
        assert!(
            stdout(&baseline).contains("REQUIREMENT REQ-W PASS"),
            "{}",
            stdout(&baseline)
        );

        // SKIPPED: UNVERIFIED (exit 2), not PASS and not INCONCLUSIVE.
        p.resign(Project::skip_wear);
        let out = p.run(&["coverage", &spec]);
        assert!(
            stdout(&out).contains("REQUIREMENT REQ-W UNVERIFIED"),
            "{}",
            stdout(&out)
        );
        assert!(!stdout(&out).contains("REQUIREMENT REQ-W PASS"));
        assert!(!stdout(&out).contains("REQUIREMENT REQ-W INCONCLUSIVE"));
        assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
        assert!(!says_complete(&out), "{}", stdout(&out));

        // The release gate never treats a skipped check as passed.
        let gate = p.run(&["release-gate", &spec, "--profile", "print"]);
        assert_ne!(gate.status.code(), Some(0), "{}", stdout(&gate));
        assert!(!says_complete(&gate), "{}", stdout(&gate));
    }

    #[test]
    fn fail_keeps_precedence_over_a_skipped_check() {
        let p = Project::new();
        let validation = p.run(&["validate", "--all"]);
        assert!(p.receipt_path().is_file(), "{}", stdout(&validation));
        let spec = p.spec();
        p.resign(|receipt| {
            Project::skip_wear(receipt);
            receipt["records"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"wear b","check":"check-wear","verdict":"FAIL",
                    "evidence_class":"MEASURED"}));
        });
        let out = p.run(&["coverage", &spec]);
        assert_eq!(out.status.code(), Some(3), "{}", stdout(&out));
        assert!(
            stdout(&out).contains("REQUIREMENT REQ-W FAIL"),
            "{}",
            stdout(&out)
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Contract files: the schema's record verdict, the CLI surface and the references.
// ---------------------------------------------------------------------------------------------

#[test]
fn result_schema_record_verdict_has_skipped_and_other_verdict_enums_do_not() {
    let schema: Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json")).unwrap();
    let values = |enumeration: &Value| -> Vec<String> {
        enumeration
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    };
    let record = values(&schema["$defs"]["record"]["properties"]["verdict"]["enum"]);
    assert!(
        record.contains(&"SKIPPED".to_owned()),
        "record verdict enum: {record:?}"
    );
    assert!(
        record.contains(&"NOT_APPLICABLE".to_owned()),
        "SKIPPED is added next to NOT_APPLICABLE, not instead of it: {record:?}"
    );
    let requirement = values(&schema["$defs"]["requirement"]["properties"]["verdict"]["enum"]);
    assert!(
        !requirement.contains(&"SKIPPED".to_owned()),
        "{requirement:?}"
    );
    let top = values(&schema["properties"]["verdict"]["enum"]);
    assert!(!top.contains(&"SKIPPED".to_owned()), "{top:?}");
}

#[test]
fn cli_surface_lists_no_cascade_for_variants() {
    let surface: Value =
        serde_json::from_str(include_str!("../../../../schema/cli-surface.json")).unwrap();
    let flags = &surface["commands"]["variants"]["flags"];
    assert!(
        flags.get("no-cascade").is_some(),
        "commands.variants.flags must list no-cascade: {flags}"
    );
    let help = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["variants", "--help"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("--no-cascade"),
        "{}",
        String::from_utf8_lossy(&help.stdout)
    );
}

#[test]
fn references_document_the_cost_classes_and_no_cascade() {
    let references = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../references");
    let text = fs::read_dir(&references)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "md"))
        .map(|entry| fs::read_to_string(entry.path()).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("--no-cascade"),
        "a reference must document the cascade and --no-cascade"
    );
}

// ---------------------------------------------------------------------------------------------
// R1/R18: a variant that validates PASS is still not PASS when the requirements gate blocks it.
// ---------------------------------------------------------------------------------------------

#[test]
fn passing_variant_is_not_pass_when_the_requirements_gate_blocks_it() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let baseline = fixture.variants(json!({"peg_shift": [0]}), &[]);
    let base = baseline.variant("peg_shift", &json!(0));
    assert_eq!(
        base["bucket"],
        "PASS",
        "precondition\n{}",
        baseline.context()
    );
    assert!(
        base.get("coverage").is_none(),
        "no requirements file, no coverage"
    );

    // Covered by a real fits record, but the evidence minimum is above what it provides.
    fs::write(
        fixture.project.join("scad_tests.json"),
        json!({"schema":1,"requirements":[
            {"id":"REQ-FIT","require":"the peg fits the hole","select":{"check":"fits"},"min_evidence":"PROVEN"}
        ]})
        .to_string(),
    )
    .unwrap();
    let strict = fixture.variants(json!({"peg_shift": [0]}), &[]);
    let variant = strict.variant("peg_shift", &json!(0));
    assert_eq!(
        variant["coverage"][0]["verdict"],
        "PASS",
        "{}",
        strict.context()
    );
    assert_ne!(variant["bucket"], "PASS", "{}", strict.context());

    // A requirement no record of this variant matches stays UNVERIFIED and blocks PASS.
    fs::write(
        fixture.project.join("scad_tests.json"),
        json!({"schema":1,"requirements":[
            {"id":"REQ-FEA","require":"stress is checked","select":{"check":"fea"}}
        ]})
        .to_string(),
    )
    .unwrap();
    let missing = fixture.variants(json!({"peg_shift": [0]}), &[]);
    let variant = missing.variant("peg_shift", &json!(0));
    assert_eq!(
        variant["coverage"][0]["verdict"],
        "UNVERIFIED",
        "{}",
        missing.context()
    );
    assert!(
        variant["coverage"][0]["records"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_ne!(variant["bucket"], "PASS", "{}", missing.context());
}

/// Runs `scad-check approval <args>` in the project with today's date injected.
fn approval(fixture: &Fixture, today: &str, args: &[&str]) -> Output {
    fixture
        .command()
        .env("SCAD_CHECK_TODAY", today)
        .arg("approval")
        .args(args)
        .output()
        .unwrap()
}

fn approval_with_result(
    fixture: &Fixture,
    today: &str,
    args: &[&str],
    label: &str,
) -> (Output, Value) {
    let path = fixture.root.join(format!("{label}-result.json"));
    let output = fixture
        .command()
        .env("SCAD_CHECK_TODAY", today)
        .arg("approval")
        .args(args)
        .arg("--result-json")
        .arg(&path)
        .output()
        .unwrap();
    let record = read_json(&path);
    (output, record)
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "exit={:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// AC-R2.1-R2.4, R3.1, R3.2, R22.1-R22.3: the real approve -> verify cycle on a rendered project.
#[test]
fn variant_approval_round_trip_waivers_tamper_and_refusals() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    const TODAY: &str = "2026-12-13";
    const QUOTE: &str = "reviewed the fit requirement and the waived stress check";
    let lock = fixture.project.join("requirements.lock");
    let approved = fixture.project.join("approved.json");
    let openscad_libs = fixture.root.join("openscad-libs");
    fs::create_dir_all(&openscad_libs).unwrap();
    let library = openscad_libs.join("freshness_lib.scad");
    fs::write(&library, "module freshness_marker() {}\n").unwrap();
    let peg = fixture.project.join("parts/peg.scad");
    let peg_source = fs::read_to_string(&peg).unwrap();
    fs::write(
        &peg,
        format!("use <freshness_lib.scad>\n{peg_source}\nfreshness_marker();\n"),
    )
    .unwrap();
    let references = fixture.root.join("references");
    fs::create_dir_all(&references).unwrap();
    fs::write(references.join("inserts.json"), "{}\n").unwrap();
    let materials = references.join("materials.json");
    fs::write(&materials, r#"{"PLA Basic":{"hdt_c":57}}"#).unwrap();
    fs::write(
        fixture.project.join("loads.json"),
        json!({"cases":[{"name":"housing","type":"thermal","material":"PLA Basic","env_temp_c":25}]})
            .to_string(),
    )
    .unwrap();
    fs::write(
        fixture.project.join("scad_tests.json"),
        json!({"schema":1,"requirements":[
            {"id":"REQ-FIT","require":"the peg fits the hole","select":{"check":"fits"}},
            {"id":"REQ-MATERIAL","require":"the case remains below material HDT","select":{"check":"strength"}},
            {"id":"REQ-FEA","require":"stress is checked","select":{"check":"fea"}}
        ]})
        .to_string(),
    )
    .unwrap();
    // waivers.json is a validation input: every waiver edit needs a fresh receipt and a renewed
    // requirement approval before a variant can be approved.
    let waiver = |expiry: &str| {
        fs::write(
            fixture.project.join("waivers.json"),
            json!([{"id":"W-FEA","requirement":"REQ-FEA","reason":"no FEA mesh for this fixture",
                    "approver":"owner","expiry":expiry}])
            .to_string(),
        )
        .unwrap();
        let receipt = fixture
            .command()
            .args(["validate", "--all"])
            .output()
            .unwrap();
        assert!(
            matches!(receipt.status.code(), Some(0 | 2 | 5)),
            "{}",
            text(&receipt)
        );
        let approval_status = fixture
            .command()
            .args(["approval", "status"])
            .output()
            .unwrap();
        let requirement_approval = approval(&fixture, TODAY, &["approve", "--quote", QUOTE]);
        assert_eq!(
            requirement_approval.status.code(),
            Some(0),
            "{}\nstatus: {}",
            text(&requirement_approval),
            text(&approval_status)
        );
    };
    let explore = |extra: &[&str]| fixture.variants(json!({"peg_shift": [0]}), extra);

    // Expired-only waiver: the variant is not PASS, approval is refused and nothing is written.
    waiver("2026-01-01");
    let expired = explore(&[]);
    let variant = expired.variant("peg_shift", &json!(0)).clone();
    assert_ne!(variant["bucket"], "PASS", "{}", expired.context());
    let lock_before = fs::read(&lock).unwrap();
    let refused = approval(
        &fixture,
        TODAY,
        &[
            "approve",
            "--variant",
            variant["id"].as_str().unwrap(),
            "--quote",
            QUOTE,
        ],
    );
    assert_ne!(refused.status.code(), Some(0), "{}", text(&refused));
    assert!(
        text(&refused).contains("W-FEA"),
        "expired waiver not named: {}",
        text(&refused)
    );
    assert_eq!(
        fs::read(&lock).unwrap(),
        lock_before,
        "refusal changed requirements.lock"
    );
    assert!(!approved.exists(), "refusal wrote approved.json");

    // Unexpired waiver: PASS, approval records the waiver and keeps the requirement approval.
    waiver("2027-06-30");
    const LHS_SEED: u64 = 8_741;
    const LHS_BUDGET: usize = 1;
    let run = fixture.sampled_variants(
        json!({"params":{"peg_shift":[0]},"max_variants":1}),
        LHS_SEED,
        LHS_BUDGET,
    );
    assert_eq!(run.output.status.code(), Some(0), "{}", run.context());
    assert_eq!(run.report["sampler"], "lhs", "{}", run.context());
    assert_eq!(run.report["seed"], LHS_SEED, "{}", run.context());
    assert_eq!(run.report["budget"], LHS_BUDGET, "{}", run.context());
    let variant = run.variant("peg_shift", &json!(0)).clone();
    assert_eq!(variant["bucket"], "PASS", "{}", run.context());
    let id = variant["id"].as_str().unwrap().to_owned();
    // The waiver expires between exploration and approval: the rerun passes, the gate does not.
    let late = approval(
        &fixture,
        "2027-07-01",
        &["approve", "--variant", &id, "--quote", QUOTE],
    );
    assert_eq!(late.status.code(), Some(2), "{}", text(&late));
    assert!(
        text(&late).contains("requirement REQ-FEA gate is")
            && text(&late).contains("W-FEA expired"),
        "{}",
        text(&late)
    );
    assert!(!approved.exists(), "a gate refusal wrote approved.json");
    let before: Value = read_json(&lock);
    let (ok, approved_result) = approval_with_result(
        &fixture,
        TODAY,
        &["approve", "--variant", &id, "--quote", QUOTE],
        "approved-variant",
    );
    assert_eq!(ok.status.code(), Some(0), "{}", text(&ok));
    assert_eq!(approved_result["exit_code"], 0);
    assert_eq!(approved_result["verdict"], "DONE");
    let approved_document = read_json(&approved);
    assert!(
        approved_document["freshness"]
            .as_array()
            .is_some_and(|entries| {
                !entries.is_empty()
                    && entries.iter().all(|entry| {
                        entry["identity"].is_string()
                            && entry["used_by"].as_array().is_some()
                            && (entry["version"].is_string() || entry["sha256"].is_string())
                    })
            }),
        "approval must carry complete freshness entries: {approved_document}"
    );
    assert!(
        !approved_document["freshness"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry["identity"]
                    .as_str()
                    .is_some_and(|identity| identity.contains("material data ["))
            }),
        "a source label without a file was treated as a dependency: {approved_document}"
    );
    assert!(
        approved_document["freshness"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry["kind"] == "material_source"
                    && entry["identity"] == materials.canonicalize().unwrap().display().to_string()
                    && entry["used_by"].as_array().is_some_and(|ids| {
                        ids.iter().any(|id| id == "loads.json cases[housing]")
                            && ids.iter().any(|id| id == "REQ-MATERIAL")
                    })
            }),
        "used materials file was not collected from strength's run record: {approved_document}"
    );
    for (kind, identity) in [("checker", "scad-check"), ("tool", "OpenSCAD")] {
        assert!(
            approved_document["freshness"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| {
                    entry["kind"] == kind
                        && entry["identity"] == identity
                        && entry["version"].is_string()
                }),
            "approval is missing {identity} version freshness: {approved_document}"
        );
    }
    let after = read_json(&lock);
    for (key, value) in before.as_object().unwrap() {
        if key != "variant_approval" {
            assert_eq!(
                &after[key], value,
                "requirement approval field {key} changed"
            );
        }
    }
    let status = approval(&fixture, TODAY, &["status"]);
    assert_eq!(status.status.code(), Some(0), "{}", text(&status));
    let block = &after["variant_approval"];
    assert_eq!(block["variant"], id.as_str());
    assert_eq!(block["parameters"]["peg_shift"], json!(0));
    assert_eq!(block["sampler"], "lhs");
    assert_eq!(block["seed"], LHS_SEED);
    assert_eq!(block["budget"], LHS_BUDGET);
    for key in ["exploration", "model_hash"] {
        assert!(!block[key].is_null(), "lock lacks {key}: {block}");
    }
    assert!(
        block["verdicts"]
            .as_object()
            .is_some_and(|v| !v.is_empty() && v.values().all(|x| x.is_string())),
        "lock lacks per-record verdicts: {block}"
    );
    let coverage = block["coverage"].as_array().unwrap();
    let row = |rid: &str| {
        coverage
            .iter()
            .find(|row| row["id"] == rid)
            .unwrap()
            .clone()
    };
    assert_eq!(row("REQ-FIT")["verdict"], "PASS", "{block}");
    assert!(
        !row("REQ-FIT")["margins"].as_array().unwrap().is_empty(),
        "{block}"
    );
    assert_eq!(row("REQ-FEA")["verdict"], "WAIVED", "{block}");
    assert_eq!(
        block["waivers"],
        json!([{"id":"W-FEA","requirement":"REQ-FEA","reason":"no FEA mesh for this fixture",
                "approver":"owner","expiry":"2027-06-30"}]),
        "{block}"
    );
    for key in ["pass", "rejected", "provisional", "total"] {
        assert!(
            block["exploration"][key].is_u64(),
            "exploration lacks {key}: {block}"
        );
    }
    assert_eq!(block["waivers"][0]["expiry"], "2027-06-30", "{block}");

    // Round trip: verify needs no build output.
    fs::remove_dir_all(fixture.project.join("build")).unwrap();
    let (verified, verified_result) =
        approval_with_result(&fixture, TODAY, &["verify"], "verified-variant");
    assert_eq!(verified.status.code(), Some(0), "{}", text(&verified));
    assert_eq!(verified_result["exit_code"], 0);
    assert_eq!(verified_result["verdict"], "PASS");
    let unchanged_bytes = fs::read(&approved).unwrap();
    let library_entry = approved_document["freshness"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["identity"] == library.canonicalize().unwrap().display().to_string())
        .unwrap_or_else(|| {
            panic!("external OpenSCAD library missing from manifest: {approved_document}")
        });
    assert_eq!(library_entry["kind"], "openscad_library");
    assert!(
        library_entry["used_by"]
            .as_array()
            .is_some_and(|ids| !ids.is_empty())
    );

    // The profile is an approval input and is checked before verification reruns the model.
    let (profile_stale, refused_result) = approval_with_result(
        &fixture,
        TODAY,
        &["verify", "--profile", "print"],
        "refused-variant",
    );
    assert_eq!(
        profile_stale.status.code(),
        Some(3),
        "{}",
        text(&profile_stale)
    );
    assert_eq!(refused_result["exit_code"], 3);
    assert_eq!(refused_result["verdict"], "FAIL");
    assert!(
        text(&profile_stale).contains("requirements profile changed"),
        "{}",
        text(&profile_stale)
    );
    let saved_library = fs::read(&library).unwrap();
    fs::write(&library, b"module freshness_marker() { sphere(1); }\n").unwrap();
    let library_stale = approval(&fixture, TODAY, &["verify"]);
    assert_eq!(
        library_stale.status.code(),
        Some(3),
        "{}",
        text(&library_stale)
    );
    assert!(
        text(&library_stale).contains("freshness_lib.scad changed"),
        "{}",
        text(&library_stale)
    );
    assert!(
        text(&library_stale).contains("used by"),
        "{}",
        text(&library_stale)
    );
    let stale_status = approval(&fixture, TODAY, &["status"]);
    assert_eq!(
        stale_status.status.code(),
        Some(2),
        "{}",
        text(&stale_status)
    );
    assert!(
        text(&stale_status).contains("STALE") && text(&stale_status).contains("freshness_lib.scad"),
        "{}",
        text(&stale_status)
    );
    assert_eq!(
        fs::read(&approved).unwrap(),
        unchanged_bytes,
        "stale status rewrote the historical approval"
    );
    fs::write(&library, saved_library).unwrap();
    let current_again = approval(&fixture, TODAY, &["verify"]);
    assert_eq!(
        current_again.status.code(),
        Some(0),
        "{}",
        text(&current_again)
    );

    // This real strength record used the external materials.json during approval.
    let saved_materials = fs::read(&materials).unwrap();
    fs::write(&materials, r#"{"PLA Basic":{"hdt_c":58}}"#).unwrap();
    let material_stale = approval(&fixture, TODAY, &["verify"]);
    assert_eq!(
        material_stale.status.code(),
        Some(3),
        "{}",
        text(&material_stale)
    );
    assert!(
        text(&material_stale).contains("materials.json changed"),
        "{}",
        text(&material_stale)
    );
    assert!(
        text(&material_stale).contains("loads.json cases[housing]")
            && text(&material_stale).contains("REQ-MATERIAL"),
        "{}",
        text(&material_stale)
    );
    fs::write(&materials, saved_materials).unwrap();

    // The freshness manifest is covered by the same signature as the approval record.
    let approved_before_manifest_tamper = fs::read(&approved).unwrap();
    let mut tampered: Value = serde_json::from_slice(&approved_before_manifest_tamper).unwrap();
    tampered["freshness"][0]["version"] = json!("tampered");
    fs::write(&approved, tampered.to_string()).unwrap();
    let rejected = approval(&fixture, TODAY, &["verify"]);
    assert_eq!(rejected.status.code(), Some(3), "{}", text(&rejected));
    assert!(
        text(&rejected).contains("signature is invalid"),
        "{}",
        text(&rejected)
    );
    fs::write(&approved, approved_before_manifest_tamper.clone()).unwrap();

    // A correctly signed pre-2.2 approval remains verifiable without a freshness field.
    let mut legacy: Value = serde_json::from_slice(&fs::read(&approved).unwrap()).unwrap();
    legacy.as_object_mut().unwrap().remove("freshness");
    fs::write(&approved, legacy.to_string()).unwrap();
    let signed = fixture
        .command()
        .args(["receipt-sign", "sign", "approved.json"])
        .output()
        .unwrap();
    assert_eq!(signed.status.code(), Some(0), "{}", text(&signed));
    let legacy_verified = approval(&fixture, TODAY, &["verify"]);
    assert_eq!(
        legacy_verified.status.code(),
        Some(0),
        "{}",
        text(&legacy_verified)
    );
    let legacy_status = approval(&fixture, TODAY, &["status"]);
    assert_eq!(
        legacy_status.status.code(),
        Some(2),
        "{}",
        text(&legacy_status)
    );
    assert!(
        text(&legacy_status).contains("no freshness manifest (approved before 2.2)"),
        "{}",
        text(&legacy_status)
    );
    fs::write(&approved, approved_before_manifest_tamper).unwrap();

    // Tampered parameter: verify fails and names the field.
    let original = fs::read(&approved).unwrap();
    let mut bad_signature: Value = serde_json::from_slice(&original).unwrap();
    bad_signature["hmac"] = json!("0".repeat(64));
    fs::write(&approved, bad_signature.to_string()).unwrap();
    let bad_signature = approval(&fixture, TODAY, &["verify"]);
    assert_eq!(
        bad_signature.status.code(),
        Some(3),
        "{}",
        text(&bad_signature)
    );
    assert!(
        text(&bad_signature).contains("field signature is invalid"),
        "{}",
        text(&bad_signature)
    );
    fs::write(&approved, &original).unwrap();

    let mut tampered: Value = serde_json::from_slice(&original).unwrap();
    tampered["parameters"]["peg_shift"] = json!(1);
    fs::write(&approved, tampered.to_string()).unwrap();
    let bad = approval(&fixture, TODAY, &["verify"]);
    assert_eq!(bad.status.code(), Some(3), "{}", text(&bad));
    assert!(
        text(&bad).contains("parameters.peg_shift"),
        "{}",
        text(&bad)
    );
    fs::write(&approved, &original).unwrap();

    // A valid signed approval must still fail when its model files change.
    let part = fixture.project.join("parts/peg.scad");
    let original_part = fs::read(&part).unwrap();
    let changed_part = String::from_utf8_lossy(&original_part)
        .replace("translate([shift, 0, 0])", "translate([shift + 1, 0, 0])");
    assert_ne!(changed_part.as_bytes(), original_part);
    fs::write(&part, changed_part).unwrap();
    let changed_model = approval(&fixture, TODAY, &["verify"]);
    assert_eq!(
        changed_model.status.code(),
        Some(3),
        "{}",
        text(&changed_model)
    );
    assert!(
        text(&changed_model).contains("field model_hash changed"),
        "{}",
        text(&changed_model)
    );
    fs::write(&part, original_part).unwrap();

    // Missing tool at approval time: the rerun cannot pass, nothing is rewritten.
    let explored = explore(&[]);
    assert_eq!(explored.variant("peg_shift", &json!(0))["bucket"], "PASS");
    let lock_before = fs::read(&lock).unwrap();
    let no_tool = fixture
        .command()
        .env("SCAD_CHECK_TODAY", TODAY)
        .env("OPENSCAD", fixture.root.join("missing-openscad"))
        .args(["approval", "approve", "--variant", &id, "--quote", QUOTE])
        .output()
        .unwrap();
    assert_ne!(no_tool.status.code(), Some(0), "{}", text(&no_tool));
    assert_eq!(fs::read(&lock).unwrap(), lock_before);
    assert_eq!(fs::read(&approved).unwrap(), original);

    // FAIL is never waived: a rejected variant stays refused even with a waiver for its requirement.
    fs::write(
        fixture.project.join("waivers.json"),
        json!([{"id":"W-FIT","requirement":"REQ-FIT","reason":"try to waive a real failure",
                "approver":"owner","expiry":"2027-06-30"}])
        .to_string(),
    )
    .unwrap();
    let failing = fixture.variants(json!({"peg_shift": [1]}), &[]);
    let rejected = failing.variant("peg_shift", &json!(1)).clone();
    assert_eq!(rejected["bucket"], "REJECTED", "{}", failing.context());
    let fail = approval(
        &fixture,
        TODAY,
        &[
            "approve",
            "--variant",
            rejected["id"].as_str().unwrap(),
            "--quote",
            QUOTE,
        ],
    );
    assert_eq!(fail.status.code(), Some(3), "{}", text(&fail));
    assert_eq!(fs::read(&approved).unwrap(), original);

    // An all-waived requirements gate is Done, but the validated variant still passes approval.
    fs::write(
        fixture.project.join("waivers.json"),
        json!([
            {"id":"W-FIT","requirement":"REQ-FIT","reason":"fit waived for this case","approver":"owner","expiry":"2027-06-30"},
            {"id":"W-MATERIAL","requirement":"REQ-MATERIAL","reason":"material waived for this case","approver":"owner","expiry":"2027-06-30"},
            {"id":"W-FEA","requirement":"REQ-FEA","reason":"FEA waived for this case","approver":"owner","expiry":"2027-06-30"}
        ])
        .to_string(),
    )
    .unwrap();
    let receipt = fixture
        .command()
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert!(
        matches!(receipt.status.code(), Some(0 | 2 | 5)),
        "{}",
        text(&receipt)
    );
    let requirement_approval = approval(&fixture, TODAY, &["approve", "--quote", QUOTE]);
    assert_eq!(
        requirement_approval.status.code(),
        Some(0),
        "{}",
        text(&requirement_approval)
    );
    let all_waived = explore(&[]);
    let waived_variant = all_waived.variant("peg_shift", &json!(0));
    assert_eq!(waived_variant["bucket"], "PASS", "{}", all_waived.context());
    let waived_id = waived_variant["id"].as_str().unwrap();
    let waived_approval = approval(
        &fixture,
        TODAY,
        &["approve", "--variant", waived_id, "--quote", QUOTE],
    );
    assert_eq!(
        waived_approval.status.code(),
        Some(0),
        "{}",
        text(&waived_approval)
    );
}

/// AC-R6.1: approval reruns preserve the concrete FAIL exit class.
#[test]
fn h4_approve_variant_rerun_fail_exit_class() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    const TODAY: &str = "2026-12-13";
    const QUOTE: &str = "reviewed the rerun verdict and its exit class";
    let hole = fixture.project.join("parts/hole.scad");
    let source = fs::read_to_string(&hole).unwrap();
    fs::write(
        hole,
        format!("// EXPECTED_HOLE: [0, 0, 5, Z, 10.5]\n{source}"),
    )
    .unwrap();

    let run = fixture.variants(json!({"peg_shift": [0]}), &[]);
    let variant = run.variant("peg_shift", &json!(0)).clone();
    assert_eq!(variant["bucket"], "PASS", "{}", run.context());
    let id = variant["id"].as_str().unwrap().to_owned();

    // The persisted report is the approval command's candidate list. Changing only its
    // proposed override simulates approval of a candidate whose fresh rerun now fails;
    // build/ is excluded from model_hash by design.
    let report_path = fixture.project.join("build/variants/report.json");
    let mut report = read_json(&report_path);
    let row = report["variants"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["id"] == id)
        .unwrap();
    row["overrides"]["peg_shift"] = json!(1);
    fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();

    let output = approval(
        &fixture,
        TODAY,
        &["approve", "--variant", &id, "--quote", QUOTE],
    );
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    assert!(
        text(&output).contains("rerun verdict is Fail"),
        "{}",
        text(&output)
    );
    assert!(
        !fixture.project.join("approved.json").exists(),
        "a refused rerun wrote approved.json"
    );
}
