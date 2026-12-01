use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn sandbox(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "scad-check-validation-log-{label}-{}-{nonce}",
        std::process::id()
    ));
    assert!(fs::create_dir_all(&path).is_ok());
    path
}

fn run(args: &[&str], cwd: &Path, home: &Path, log_dir: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command.args(args).current_dir(cwd).env("HOME", home);
    if let Some(path) = log_dir {
        command.env("SCAD_MODELER_LOG_DIR", path);
    } else {
        command.env_remove("SCAD_MODELER_LOG_DIR");
    }
    command
        .output()
        .expect("the scad-check test binary should run")
}

fn assert_silent_success(output: &Output) {
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

fn valid_iso8601_utc(value: &str) -> bool {
    value.len() == 25
        && value.as_bytes().get(4) == Some(&b'-')
        && value.as_bytes().get(7) == Some(&b'-')
        && value.as_bytes().get(10) == Some(&b'T')
        && value.as_bytes().get(13) == Some(&b':')
        && value.as_bytes().get(16) == Some(&b':')
        && value.ends_with("+00:00")
}

#[test]
fn validation_log_appends_python_schema_and_defaults_without_output() {
    let root = sandbox("append");
    let home = root.join("home");
    let project = root.join("project");
    let log_dir = root.join("log-dir");
    assert!(fs::create_dir_all(&home).is_ok());
    assert!(fs::create_dir_all(&project).is_ok());

    let explicit_project = project.to_string_lossy().into_owned();
    let first = run(
        &[
            "validation-log",
            "--checker",
            "collisions",
            "--exit",
            "2",
            "--command",
            "validate_scad.sh --all",
            "--summary",
            "DEGRADED: non-watertight mesh",
            "--project",
            &explicit_project,
        ],
        &project,
        &home,
        Some(&log_dir),
    );
    assert_silent_success(&first);

    let second = run(
        &[
            "validation-log",
            "--checker=check_plan",
            "--exit=0",
            "--command=check_plan.py --plan plan.md",
        ],
        &project,
        &home,
        Some(&log_dir),
    );
    assert_silent_success(&second);

    let log = fs::read_to_string(log_dir.join("validation_log.jsonl"));
    assert!(log.is_ok());
    let lines: Vec<&str> = log.as_deref().unwrap_or_default().lines().collect();
    assert_eq!(lines.len(), 2);
    let records: Vec<Value> = lines
        .iter()
        .map(|line| serde_json::from_str(line).expect("each appended line is JSON"))
        .collect();
    let first = records.first().and_then(Value::as_object);
    assert!(first.is_some());
    let Some(first) = first else { return };
    let expected_keys = [
        "ts",
        "project",
        "checker",
        "exit_code",
        "command",
        "summary",
    ];
    assert_eq!(
        first.keys().map(String::as_str).collect::<Vec<_>>(),
        expected_keys
    );
    assert!(
        first
            .get("ts")
            .and_then(Value::as_str)
            .is_some_and(valid_iso8601_utc)
    );
    assert_eq!(
        first.get("project").and_then(Value::as_str),
        Some(explicit_project.as_str())
    );
    assert_eq!(
        first.get("checker").and_then(Value::as_str),
        Some("collisions")
    );
    assert_eq!(first.get("exit_code").and_then(Value::as_i64), Some(2));
    assert_eq!(
        first.get("command").and_then(Value::as_str),
        Some("validate_scad.sh --all")
    );
    assert_eq!(
        first.get("summary").and_then(Value::as_str),
        Some("DEGRADED: non-watertight mesh")
    );

    let second = records.get(1).and_then(Value::as_object);
    assert!(second.is_some());
    let Some(second) = second else { return };
    assert_eq!(
        second.get("checker").and_then(Value::as_str),
        Some("check_plan")
    );
    assert_eq!(second.get("exit_code").and_then(Value::as_i64), Some(0));
    let canonical_project = project.canonicalize().expect("project cwd resolves");
    assert_eq!(
        second.get("project").and_then(Value::as_str),
        Some(canonical_project.to_string_lossy().as_ref())
    );
    assert_eq!(second.get("summary").and_then(Value::as_str), Some(""));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn ephemeral_project_is_suppressed_without_explicit_log_directory() {
    let root = sandbox("suppression");
    let home = root.join("home");
    let project = root.join("project/tests/fixtures/case");
    assert!(fs::create_dir_all(&home).is_ok());
    assert!(fs::create_dir_all(&project).is_ok());

    let project_arg = project.to_string_lossy().into_owned();
    let output = run(
        &[
            "validation-log",
            "--checker",
            "check_plan",
            "--exit",
            "0",
            "--command",
            "fixture",
            "--project",
            &project_arg,
        ],
        &project,
        &home,
        None,
    );
    assert_silent_success(&output);
    assert!(
        !home
            .join(".claude/scad_modeler/validation_log/validation_log.jsonl")
            .exists()
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn write_failure_is_silent_and_does_not_change_success_status() {
    let root = sandbox("write-failure");
    let home = root.join("home");
    let project = root.join("project");
    let blocked_log_dir = root.join("log-dir-is-a-file");
    assert!(fs::create_dir_all(&home).is_ok());
    assert!(fs::create_dir_all(&project).is_ok());
    assert!(fs::write(&blocked_log_dir, "not a directory").is_ok());

    let output = run(
        &[
            "validation-log",
            "--checker",
            "check_plan",
            "--exit",
            "1",
            "--command",
            "fixture",
            "--project",
            project.to_str().unwrap_or_default(),
        ],
        &project,
        &home,
        Some(&blocked_log_dir),
    );
    assert_silent_success(&output);

    let _ = fs::remove_dir_all(root);
}
