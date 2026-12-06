#![allow(clippy::expect_used, clippy::unwrap_used)]

use serde_json::{Map, Value, json};
use std::process::Command;

const SNAPSHOT: &str = include_str!("../../../../schema/cli-surface.json");
const BREAKING: &str = "breaking CLI change: needs a major version";
const ADDITIVE: &str = "additive change: update cli-surface.json and bump the minor version";

fn invoke(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .expect("run scad-check");
    assert!(
        output.status.success(),
        "scad-check {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("CLI output is UTF-8")
}

fn surface() -> Value {
    let help = invoke(&["--help"]);
    let mut commands = Vec::new();
    let mut in_commands = false;
    for line in help.lines() {
        if line == "Commands:" {
            in_commands = true;
            continue;
        }
        if line == "Options:" {
            break;
        }
        if in_commands
            && !line.trim().is_empty()
            && let Some(name) = line.split_whitespace().next()
        {
            commands.push(name.to_owned());
        }
    }
    assert!(!commands.is_empty(), "could not parse commands from --help");
    let mut entries = Map::new();
    for name in commands {
        let output = match name.as_str() {
            "check-plan" => include_str!("../help/check_plan.txt").to_owned(),
            "validation-log" => include_str!("../help/validation_log.txt").to_owned(),
            "stl-extent" => String::new(),
            "help" => String::new(),
            _ => invoke(&[&name, "--help"]),
        };
        let mut flags = Map::new();
        let mut options = false;
        for line in output.lines() {
            if line == "Options:" {
                options = true;
                continue;
            }
            if options && line.starts_with("  ") {
                let Some(long) = line.split(',').map(str::trim).find(|p| p.starts_with("--"))
                else {
                    continue;
                };
                let flag = long
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .trim_start_matches("--");
                // clap prints `--flag <VALUE>  [default: ..]`: the value token follows the flag.
                let takes_value = long
                    .split_whitespace()
                    .nth(1)
                    .is_some_and(|token| token.starts_with('<'));
                flags.insert(flag.to_owned(), json!(takes_value));
            }
        }
        entries.insert(
            name.clone(),
            json!({"flags": flags, "exit_map": Value::Null}),
        );
    }
    let exit_lines = invoke(&["list", "--exit-map"]);
    for line in exit_lines.lines().filter(|l| l.contains(" pass=")) {
        let (name, rest) = line.split_once(' ').unwrap();
        let mut map = Map::new();
        for item in rest.split_whitespace() {
            let (key, value) = item.split_once('=').unwrap();
            let parsed = if value == "None" {
                Value::Null
            } else if let Some(inner) = value
                .strip_prefix("Some(")
                .and_then(|v| v.strip_suffix(')'))
            {
                json!(inner.parse::<i32>().unwrap())
            } else {
                json!(value.parse::<i32>().unwrap())
            };
            map.insert(key.to_owned(), parsed);
        }
        if let Some(entry) = entries.get_mut(name) {
            entry["exit_map"] = Value::Object(map);
        }
    }
    json!({"schema_version":"1.0", "commands": entries})
}

fn compare(actual: &Value, expected: &Value) -> Result<(), String> {
    let a = actual["commands"].as_object().unwrap();
    let e = expected["commands"].as_object().unwrap();
    for (name, old) in e {
        let Some(new) = a.get(name) else {
            return Err(BREAKING.into());
        };
        let old_flags = old["flags"].as_object().unwrap();
        let new_flags = new["flags"].as_object().unwrap();
        for (flag, value) in old_flags {
            if new_flags.get(flag) != Some(value) {
                return Err(BREAKING.into());
            }
        }
        if new["exit_map"] != old["exit_map"] {
            return Err(BREAKING.into());
        }
    }
    for (name, new) in a {
        if !e.contains_key(name) {
            return Err(ADDITIVE.into());
        }
        for flag in new["flags"].as_object().unwrap().keys() {
            if !e[name]["flags"].as_object().unwrap().contains_key(flag) {
                return Err(ADDITIVE.into());
            }
        }
    }
    Ok(())
}

#[test]
fn cli_surface_matches_semver_snapshot() {
    let actual = surface();
    if std::env::var_os("UPDATE_CLI_SURFACE").is_some() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../schema/cli-surface.json");
        std::fs::write(path, serde_json::to_string_pretty(&actual).unwrap() + "\n").unwrap();
        return;
    }
    let expected: Value = serde_json::from_str(SNAPSHOT).expect("valid CLI snapshot");
    compare(&actual, &expected).unwrap_or_else(|message| panic!("{message}"));
}

#[test]
fn snapshot_comparison_identifies_breaking_and_additive_changes() {
    let snapshot: Value = serde_json::from_str(SNAPSHOT).expect("valid CLI snapshot");
    let mut breaking = snapshot.clone();
    breaking["commands"]
        .as_object_mut()
        .unwrap()
        .remove("version");
    assert_eq!(compare(&breaking, &snapshot).unwrap_err(), BREAKING);
    let mut renamed_flag = snapshot.clone();
    let flags = renamed_flag["commands"]["doctor"]["flags"]
        .as_object_mut()
        .unwrap();
    flags.remove("json");
    flags.insert("json-output".into(), json!(false));
    assert_eq!(compare(&renamed_flag, &snapshot).unwrap_err(), BREAKING);
    let mut changed_exit = snapshot.clone();
    changed_exit["commands"]["doctor"]["exit_map"]["fail"] = json!(9);
    assert_eq!(compare(&changed_exit, &snapshot).unwrap_err(), BREAKING);
    assert_eq!(
        snapshot["commands"]["validate"]["flags"]["project-dir"],
        json!(true),
        "value-taking flags must be recorded as such"
    );
    let mut value_to_switch = snapshot.clone();
    value_to_switch["commands"]["validate"]["flags"]["project-dir"] = json!(false);
    assert_eq!(compare(&value_to_switch, &snapshot).unwrap_err(), BREAKING);
    let mut additive = snapshot.clone();
    additive["commands"]["new-command"] = json!({"flags":{},"exit_map":null});
    assert_eq!(compare(&additive, &snapshot).unwrap_err(), ADDITIVE);
}
