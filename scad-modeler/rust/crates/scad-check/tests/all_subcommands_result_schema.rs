use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

const SCHEMA: &str = include_str!("../../../../schema/result.schema.json");

fn help_commands(help: &str) -> Vec<String> {
    let mut in_commands = false;
    help.lines()
        .filter_map(|line| {
            if line == "Commands:" {
                in_commands = true;
                return None;
            }
            if line == "Options:" {
                in_commands = false;
            }
            if !in_commands {
                return None;
            }
            line.split_whitespace().next().map(str::to_owned)
        })
        .collect()
}

#[allow(clippy::expect_used)]
fn schema_valid_bytes(bytes: &[u8]) -> bool {
    let Ok(doc) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let schema: Value = serde_json::from_str(SCHEMA).expect("valid embedded result schema");
    jsonschema::validator_for(&schema).is_ok_and(|validator| validator.is_valid(&doc))
}

fn schema_valid(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| schema_valid_bytes(&bytes))
}

fn validate_result(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    if schema_valid_bytes(&bytes) {
        Ok(())
    } else {
        Err("result is not a schema-valid envelope".to_owned())
    }
}

#[allow(clippy::expect_used)]
fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .expect("run scad-check")
}

#[test]
fn every_subcommand_in_help_writes_a_schema_valid_envelope() {
    let help = invoke(&["--help"]);
    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).expect("help is UTF-8");
    let commands = help_commands(&help);
    assert!(
        !commands.is_empty(),
        "could not parse subcommands from --help"
    );
    assert!(commands.contains(&"check-service-envelope".to_owned()));
    assert!(commands.contains(&"help".to_owned()));

    let root = std::env::temp_dir().join(format!("scad-result-schema-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create result directory");
    for (index, command) in commands.iter().enumerate() {
        let result_path = root.join(format!("{index}.json"));
        let result_arg = result_path.to_string_lossy().into_owned();
        // The unknown option deliberately selects the usage-error path for commands that
        // require arguments. stl-extent treats it as an input path and still returns a result.
        let _output = invoke(&[
            command,
            "--result-json",
            &result_arg,
            "--schema-test-invalid",
        ]);
        let validation = validate_result(&result_path);
        assert!(validation.is_ok(), "{command}: {validation:?}");
        let doc: Value = serde_json::from_slice(&std::fs::read(&result_path).unwrap()).unwrap();
        assert_eq!(doc["schema_version"], "1.0", "{command}");
        assert_eq!(doc["command"], command.as_str(), "{command}");
        assert_eq!(doc["records"], serde_json::json!([]), "{command}");
    }

    // This is the negative case: a command that omitted --result-json has no envelope,
    // so the exact assertion used above rejects it.
    let no_envelope = root.join("no-envelope.json");
    assert!(validate_result(&no_envelope).is_err());
    assert!(!schema_valid(&root.join("missing.json")));
    assert!(!schema_valid_bytes(b""));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn result_json_before_the_subcommand_captures_usage_errors_too() {
    let root = std::env::temp_dir().join(format!("scad-result-prefix-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create result directory");
    let result_path = root.join("result.json");
    let result_arg = result_path.to_string_lossy().into_owned();
    let output = invoke(&[
        "--result-json",
        &result_arg,
        "check-plan",
        "--schema-test-invalid",
    ]);
    assert_ne!(output.status.code(), Some(0));
    assert!(schema_valid(&result_path));
    let doc: Value = serde_json::from_slice(&std::fs::read(&result_path).unwrap()).unwrap();
    assert_eq!(doc["command"], "check-plan");
    assert_eq!(doc["records"], serde_json::json!([]));
    let _ = std::fs::remove_dir_all(root);
}
