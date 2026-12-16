#![allow(clippy::expect_used, clippy::unwrap_used)]

use serde_json::Value;
use std::{fs, process::Command};

const SNAPSHOT: &str = include_str!("../../../../schema/cli-surface.json");

fn source_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn command_sources() -> Vec<(String, String)> {
    let root = source_root();
    let mut files = vec![(
        "main.rs".to_owned(),
        fs::read_to_string(root.join("main.rs")).unwrap(),
    )];
    let cmd = root.join("cmd");
    for entry in fs::read_dir(&cmd).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            files.push((
                format!("cmd/{}", path.file_name().unwrap().to_string_lossy()),
                fs::read_to_string(path).unwrap(),
            ));
        }
    }
    files
}

fn literal_exit_violations(sources: &[(String, String)]) -> Vec<String> {
    // Narrow, reviewed legacy exceptions: direct success values are version/list/help output;
    // direct 4s are parser/usage failures; 1/3/5 in meta.rs are selftest crash/fail/degraded
    // branches. The other numeric entries are existing special output/usage contracts in their
    // named command. Keep this table exact so a changed literal cannot silently pass.
    const ALLOWED: &[(&str, &str)] = &[
        ("cmd/materials.rs", "exit_code: 0,"),
        ("cmd/model.rs", "exit_code: 0,"),
        ("cmd/model.rs", "exit_code: 4,"),
        ("cmd/orient.rs", "exit_code: 4,"),
        ("cmd/variants.rs", "exit_code: 4,"),
        ("cmd/list.rs", "exit_code: 0,"),
        ("cmd/validate.rs", "exit_code: 5,"),
        ("cmd/validate.rs", "exit_code: 4,"),
        ("cmd/meta.rs", "exit_code: 0,"),
        ("cmd/meta.rs", "exit_code: 5,"),
        ("cmd/meta.rs", "exit_code: 3,"),
        ("cmd/meta.rs", "exit_code: 1,"),
        ("cmd/requirements.rs", "exit_code: 0,"),
        ("cmd/validation_log.rs", "exit_code: 0,"),
        ("cmd/validation_log.rs", "exit_code: 2,"),
        ("cmd/plan.rs", "exit_code: 0,"),
        ("cmd/plan.rs", "exit_code: 2,"),
        ("cmd/geometry.rs", "exit_code: 4,"),
        ("cmd/view.rs", "exit_code: 4,"),
        ("cmd/compare.rs", "exit_code: 4,"),
        ("cmd/repair.rs", "exit_code: 3,"),
        ("cmd/scan.rs", "exit_code: 0,"),
        ("cmd/scan.rs", "exit_code: 4,"),
        ("cmd/scan.rs", "exit_code: 5,"),
    ];
    // Non-literal legacy computations that are not expressed through ExitMap. These stay
    // explicit so a new computation or a changed branch fails the source contract.
    const COMPUTED_EXCEPTIONS: &[(&str, &str)] = &[
        ("main.rs", "exit_code: code,"),
        (
            "cmd/variants.rs",
            "exit_code: if pass > 0 { 0 } else { 3 },",
        ),
        ("cmd/repair.rs", "exit_code: if failed { 3 } else { 0 },"),
        ("cmd/repair.rs", "exit_code: code,"),
        ("cmd/compare.rs", "exit_code: out.exit_code,"),
        (
            "cmd/meta.rs",
            "exit_code: crate::mcp::serve(self.root.as_deref()),",
        ),
        ("cmd/meta.rs", "exit_code: if tier == 0 {"),
        (
            "cmd/meta.rs",
            "exit_code: if dimensions && positive && negative {",
        ),
        ("cmd/validation_log.rs", "exit_code: i32,"),
        (
            "cmd/validation_log.rs",
            "exit_code: VALIDATION_LOG_EXIT.usage,",
        ),
        (
            "cmd/validation_log.rs",
            "exit_code: exit_code.unwrap_or_default(),",
        ),
        ("cmd/scan.rs", "exit_code: match verdict {"),
        (
            "cmd/scan.rs",
            "exit_code: if verdict == Judged::Inconclusive {",
        ),
        ("cmd/project.rs", "exit_code: dependencies::EXIT_MAP.usage,"),
    ];
    let mut violations = Vec::new();
    for (file, source) in sources {
        for line in source.lines().map(str::trim) {
            let Some(expression) = line.strip_prefix("exit_code:") else {
                continue;
            };
            let expression = expression.trim().trim_end_matches(',').trim();
            let map_driven = expression.contains("EXIT_MAP")
                || expression.contains("exit_map")
                || expression.contains("code_for")
                || expression == "out.exit_code";
            let reviewed = ALLOWED.contains(&(file.as_str(), line))
                || COMPUTED_EXCEPTIONS.contains(&(file.as_str(), line));
            if !map_driven && !reviewed {
                violations.push(format!("{file}: {line}"));
            }
        }
    }
    violations
}

fn map_mismatches(snapshot: &Value, rendered: &str) -> Vec<String> {
    let mut actual = std::collections::BTreeMap::new();
    for line in rendered.lines() {
        let Some((name, values)) = line.split_once(' ') else {
            continue;
        };
        if !values.contains("pass=") {
            continue;
        }
        let fields: serde_json::Map<String, Value> = values
            .split_whitespace()
            .filter_map(|field| {
                let (key, value) = field.split_once('=')?;
                let value = if value == "None" {
                    Value::Null
                } else if let Some(inner) = value
                    .strip_prefix("Some(")
                    .and_then(|v| v.strip_suffix(')'))
                {
                    serde_json::from_str(inner).ok()?
                } else {
                    serde_json::from_str(value).ok()?
                };
                Some((key.to_owned(), value))
            })
            .collect();
        actual.insert(name, Value::Object(fields));
    }
    let mut mismatches = Vec::new();
    for (name, entry) in snapshot["commands"].as_object().unwrap() {
        let Some(expected) = entry["exit_map"].as_object() else {
            continue;
        };
        let Some(got) = actual.get(name.as_str()) else {
            mismatches.push(format!("missing runtime map for {name}"));
            continue;
        };
        for field in ["pass", "fail", "degraded", "usage"] {
            if got.get(field) != expected.get(field) {
                mismatches.push(format!(
                    "{name}.{field}: runtime {:?}, snapshot {:?}",
                    got.get(field),
                    expected.get(field)
                ));
            }
        }
        let extra_inconclusive = got.get("inconclusive");
        if let Some(expected_code) = expected.get("inconclusive") {
            if extra_inconclusive != Some(expected_code) {
                mismatches.push(format!("{name}.inconclusive differs"));
            }
        } else if extra_inconclusive.is_some() {
            mismatches.push(format!("{name} has unrecorded inconclusive map"));
        }
    }
    mismatches
}

#[test]
fn every_command_exit_map_matches_the_snapshot_and_source_has_only_reviewed_exceptions() {
    let snapshot: Value = serde_json::from_str(SNAPSHOT).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["list", "--exit-map"])
        .output()
        .expect("run list --exit-map");
    assert!(output.status.success());
    let rendered = String::from_utf8(output.stdout).unwrap();
    assert_eq!(map_mismatches(&snapshot, &rendered), Vec::<String>::new());

    let sources = command_sources();
    for (file, source) in &sources {
        if file != "main.rs" {
            assert!(
                !source.contains("std::process::exit"),
                "exit call in {file}"
            );
        }
    }
    assert_eq!(literal_exit_violations(&sources), Vec::<String>::new());

    // Mutation checks: a changed contract field or an unreviewed literal is reported.
    let mut changed = snapshot.clone();
    changed["commands"]["doctor"]["exit_map"]["fail"] = 99.into();
    assert!(!map_mismatches(&changed, &rendered).is_empty());
    let mut mutated = sources.clone();
    let (_, source) = mutated
        .iter_mut()
        .find(|(file, _)| file == "cmd/model.rs")
        .unwrap();
    *source = source.replacen("exit_code: 4,", "exit_code: 99,", 1);
    assert!(!literal_exit_violations(&mutated).is_empty());
}
