use jsonschema::error::{TypeKind, ValidationError, ValidationErrorKind};
use jsonschema::{Validator, validator_for};
use scad_core::{Checked, Outcome, Verdict};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const DEFAULT_PATHS: [&str; 2] = ["design_manifest.json", "requirements.json"];
const MISSING_MANIFEST_MESSAGE: &str = "No design_manifest.json or requirements.json found -- Stage 0 Intake has not produced its output yet. Nothing downstream should proceed until it does (references/intake_and_analysis.md).";
const UNKNOWN_MESSAGE: &str = "  Hint: ask the user or measure, then update the parameter's status in the manifest -- intake_and_analysis.md is explicit: 'unknown' must be asked back or measured, never invented. This is not the same as 'estimated', which is a resolved decision to proceed without a measurement and is allowed to pass.";
const FIX_MESSAGE: &str =
    "  Hint: fix the manifest -- do not weaken the schema to make an incomplete spec pass.";

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

fn schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "OpenSCADDesignSpec",
        "type": "object",
        "required": ["goal", "envelope", "interfaces", "motion", "parameters", "dependencies"],
        "properties": {
            "goal": { "type": "string" },
            "envelope": {
                "type": "object",
                "properties": {
                    "max_bounds_xyz_mm": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 3,
                        "maxItems": 3
                    },
                    "is_strict": { "type": "boolean" }
                },
                "required": ["max_bounds_xyz_mm", "is_strict"]
            },
            "parameters": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "value", "unit", "status"],
                    "properties": {
                        "name": { "type": "string" },
                        "value": { "type": "number" },
                        "unit": { "type": "string", "enum": ["mm", "deg", "rpm", "N"] },
                        "status": { "type": "string", "enum": ["confirmed", "estimated", "unknown"] },
                        "tolerance_mm": { "type": "number" }
                    }
                }
            },
            "interfaces": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["mate_type", "mating_part", "clearance_mm"],
                    "properties": {
                        "mate_type": { "type": "string", "enum": ["bore", "boss", "slot", "fastener_clearance", "thread_insert"] },
                        "mating_part": { "type": "string" },
                        "clearance_mm": { "type": "number" }
                    }
                }
            },
            "motion": {
                "type": "object",
                "properties": {
                    "has_kinematics": { "type": "boolean" },
                    "dof_type": { "type": "string", "enum": ["none", "rotational", "linear", "planar", "gear_mesh"] },
                    "range": { "type": "array", "items": { "type": "number" } },
                    "continuous": { "type": "boolean" }
                },
                "required": ["has_kinematics"]
            },
            "dependencies": {
                "type": "object",
                "additionalProperties": { "type": "array", "items": { "type": "string" } }
            }
        }
    })
}

fn manifest_path(explicit: Option<&Path>, cwd: &Path) -> Option<PathBuf> {
    if let Some(path) = explicit
        && !path.as_os_str().is_empty()
    {
        return Some(path.to_path_buf());
    }
    DEFAULT_PATHS
        .iter()
        .map(PathBuf::from)
        .find(|path| cwd.join(path).is_file())
}

fn read_path(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

fn python_string_repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut repr = String::with_capacity(value.len() + 2);
    repr.push(quote);
    for character in value.chars() {
        match character {
            '\\' => repr.push_str("\\\\"),
            '\n' => repr.push_str("\\n"),
            '\r' => repr.push_str("\\r"),
            '\t' => repr.push_str("\\t"),
            '\u{0008}' => repr.push_str("\\x08"),
            '\u{000c}' => repr.push_str("\\x0c"),
            c if c == quote => {
                repr.push('\\');
                repr.push(c);
            }
            c if c.is_control() => repr.push_str(&format!("\\x{:02x}", c as u32)),
            c => repr.push(c),
        }
    }
    repr.push(quote);
    repr
}

fn python_value_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(string) => python_string_repr(string),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(python_value_repr)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(properties) => format!(
            "{{{}}}",
            properties
                .iter()
                .map(|(key, value)| format!(
                    "{}: {}",
                    python_string_repr(key),
                    python_value_repr(value)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn type_name(kind: &TypeKind) -> String {
    match kind {
        TypeKind::Single(json_type) => json_type.to_string(),
        TypeKind::Multiple(json_types) => json_types
            .iter()
            .map(|json_type| json_type.to_string())
            .map(|name| python_string_repr(&name))
            .collect::<Vec<_>>()
            .join(" or "),
    }
}

fn validation_message(error: &ValidationError<'_>) -> String {
    let instance = error.instance();
    match error.kind() {
        ValidationErrorKind::Required { property } => {
            format!("{} is a required property", python_value_repr(property))
        }
        ValidationErrorKind::Type { kind } => format!(
            "{} is not of type {}",
            python_value_repr(instance.as_ref()),
            python_string_repr(&type_name(kind))
        ),
        ValidationErrorKind::MinItems { limit: _ } => {
            format!("{} is too short", python_value_repr(instance.as_ref()))
        }
        ValidationErrorKind::MaxItems { limit: _ } => {
            format!("{} is too long", python_value_repr(instance.as_ref()))
        }
        ValidationErrorKind::Enum { options } => format!(
            "{} is not one of {}",
            python_value_repr(instance.as_ref()),
            python_value_repr(options)
        ),
        _ => error.to_string(),
    }
}

fn validation_path(error: &ValidationError<'_>) -> String {
    let pointer = error.instance_path().to_string();
    if pointer.is_empty() {
        "(root)".to_owned()
    } else {
        pointer
            .trim_start_matches('/')
            .replace("~1", "/")
            .replace("~0", "~")
    }
}

fn schema_validator() -> Result<Validator, String> {
    validator_for(&schema()).map_err(|error| error.to_string())
}

/// Validate the Stage 0 design manifest, preserving check_intake.py's exit classes.
pub fn run(explicit: Option<&Path>, cwd: &Path) -> Outcome {
    let Some(path) = manifest_path(explicit, cwd) else {
        return Outcome::new(
            Verdict::Degraded("manifest not found".to_owned()),
            Vec::new(),
        )
        .with_stderr(vec![MISSING_MANIFEST_MESSAGE.to_owned()]);
    };
    let read_path = read_path(&path, cwd);
    let content = match fs::read_to_string(&read_path) {
        Ok(content) => content,
        Err(error) => {
            return Outcome::new(Verdict::Usage("manifest read error".to_owned()), Vec::new())
                .with_stderr(vec![format!(
                    "ERROR: cannot read/parse {}: {error}",
                    path.display()
                )]);
        }
    };
    let data: Value = match serde_json::from_str(&content) {
        Ok(data) => data,
        Err(error) => {
            return Outcome::new(Verdict::Usage("malformed manifest".to_owned()), Vec::new())
                .with_stderr(vec![format!(
                    "ERROR: cannot read/parse {}: {error}",
                    path.display()
                )]);
        }
    };
    let validator = match schema_validator() {
        Ok(validator) => validator,
        Err(error) => {
            return Outcome::new(
                Verdict::Usage("invalid intake schema".to_owned()),
                Vec::new(),
            )
            .with_stderr(vec![format!(
                "ERROR: invalid OpenSCADDesignSpec schema: {error}"
            )]);
        }
    };
    if let Err(error) = validator.validate(&data) {
        return Outcome::new(
            Verdict::Fail,
            vec![
                format!(
                    "FAIL: {} does not match the OpenSCADDesignSpec schema.",
                    path.display()
                ),
                format!(
                    "  at {}: {}",
                    validation_path(&error),
                    validation_message(&error)
                ),
                FIX_MESSAGE.to_owned(),
            ],
        );
    }

    let parameters = data
        .get("parameters")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let names_for_status = |status: &str| -> Vec<String> {
        parameters
            .iter()
            .filter(|parameter| parameter.get("status").and_then(Value::as_str) == Some(status))
            .map(|parameter| {
                parameter
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned()
            })
            .collect()
    };
    let unknowns = names_for_status("unknown");
    if !unknowns.is_empty() {
        let unknown_repr = format!(
            "[{}]",
            unknowns
                .iter()
                .map(|name| python_string_repr(name))
                .collect::<Vec<_>>()
                .join(", ")
        );
        return Outcome::new(
            Verdict::Fail,
            vec![
                format!(
                    "FAIL: {} parameter(s) still 'unknown': {unknown_repr}",
                    unknowns.len()
                ),
                UNKNOWN_MESSAGE.to_owned(),
            ],
        );
    }

    let estimated = names_for_status("estimated");
    let mut lines = vec![format!(
        "OK: {} is schema-valid, no unresolved 'unknown' parameters.",
        path.display()
    )];
    if !estimated.is_empty() {
        let estimated_repr = format!(
            "[{}]",
            estimated
                .iter()
                .map(|name| python_string_repr(name))
                .collect::<Vec<_>>()
                .join(", ")
        );
        lines.push(format!(
            "  NOTE: {} parameter(s) still 'estimated', carry into params.scad as named variables and into the §8 report as still estimated: {estimated_repr}",
            estimated.len()
        ));
    }
    Outcome::new(
        Checked::new(parameters.len().saturating_add(1)).map_or(Verdict::Done, Verdict::Passed),
        lines,
    )
}

#[cfg(test)]
mod tests {
    use super::run;
    use scad_core::{Checked, ExitMap, Verdict};
    use serde_json::{Value, json};
    use std::fs;
    use std::path::PathBuf;

    const MAP: ExitMap = ExitMap {
        pass: 0,
        fail: 3,
        degraded: Some(2),
        usage: 4,
        extra: &[],
    };

    fn temp_dir(label: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("scad-check-intake-{label}-{}", std::process::id()));
        assert!(fs::create_dir_all(&path).is_ok());
        path
    }

    fn valid_manifest() -> Value {
        json!({
            "goal": "test",
            "envelope": { "max_bounds_xyz_mm": [1, 2, 3], "is_strict": true },
            "interfaces": [],
            "motion": { "has_kinematics": false },
            "parameters": [{ "name": "roughness", "value": 0.4, "unit": "mm", "status": "estimated" }],
            "dependencies": {}
        })
    }

    #[test]
    fn pass_preserves_estimated_parameter_report() {
        let dir = temp_dir("pass");
        let path = dir.join("manifest.json");
        assert!(fs::write(&path, valid_manifest().to_string()).is_ok());
        let manifest = PathBuf::from("manifest.json");
        let outcome = run(Some(&manifest), &dir);
        assert_eq!(
            outcome.verdict,
            Checked::new(2).map_or(Verdict::Done, Verdict::Passed)
        );
        assert_eq!(MAP.code_for(&outcome.verdict), 0);
        assert!(outcome.lines[1].contains("still 'estimated'"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_parameter_is_a_failure() {
        let dir = temp_dir("unknown");
        let path = dir.join("manifest.json");
        let mut data = valid_manifest();
        data["parameters"][0]["status"] = json!("unknown");
        assert!(fs::write(&path, data.to_string()).is_ok());
        let manifest = PathBuf::from("manifest.json");
        let outcome = run(Some(&manifest), &dir);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert_eq!(MAP.code_for(&outcome.verdict), 3);
        assert!(outcome.lines[0].contains("['roughness']"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_manifest_is_degraded_with_exit_two() {
        let dir = temp_dir("missing");
        let outcome = run(None, &dir);
        assert_eq!(
            outcome.verdict,
            Verdict::Degraded("manifest not found".to_owned())
        );
        assert_eq!(MAP.code_for(&outcome.verdict), 2);
        assert!(outcome.stderr_lines[0].contains("No design_manifest.json or requirements.json"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn malformed_json_uses_usage_exit() {
        let dir = temp_dir("malformed");
        let path = dir.join("manifest.json");
        assert!(fs::write(&path, "{bad json").is_ok());
        let manifest = PathBuf::from("manifest.json");
        let outcome = run(Some(&manifest), &dir);
        assert_eq!(
            outcome.verdict,
            Verdict::Usage("malformed manifest".to_owned())
        );
        assert_eq!(MAP.code_for(&outcome.verdict), 4);
        assert!(outcome.stderr_lines[0].starts_with("ERROR: cannot read/parse manifest.json:"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn schema_validation_failure_is_exit_three() {
        let dir = temp_dir("schema");
        let path = dir.join("manifest.json");
        assert!(fs::write(&path, r#"{"goal":"test"}"#).is_ok());
        let manifest = PathBuf::from("manifest.json");
        let outcome = run(Some(&manifest), &dir);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert_eq!(MAP.code_for(&outcome.verdict), 3);
        assert!(outcome.lines[0].contains("OpenSCADDesignSpec schema"));
        assert_eq!(
            outcome.lines[1],
            "  at (root): 'envelope' is a required property"
        );
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn default_lookup_uses_requirements_when_design_manifest_is_absent() {
        let dir = temp_dir("default-requirements");
        assert!(fs::write(dir.join("requirements.json"), valid_manifest().to_string()).is_ok());
        let outcome = run(None, &dir);
        assert!(outcome.verdict.is_pass());
        assert!(outcome.lines[0].starts_with("OK: requirements.json"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn explicit_missing_manifest_uses_usage_exit() {
        let dir = temp_dir("explicit-missing");
        let manifest = PathBuf::from("absent.json");
        let outcome = run(Some(&manifest), &dir);
        assert_eq!(
            outcome.verdict,
            Verdict::Usage("manifest read error".to_owned())
        );
        assert_eq!(MAP.code_for(&outcome.verdict), 4);
        assert!(outcome.stderr_lines[0].starts_with("ERROR: cannot read/parse absent.json:"));
        let _ = fs::remove_dir_all(dir);
    }
}
