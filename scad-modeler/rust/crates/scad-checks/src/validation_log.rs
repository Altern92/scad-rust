use scad_core::{Outcome, Verdict};
use serde_json::{Map, Value};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const EXIT_LABELS: &[(i32, &str)] = &[(0, "OK"), (2, "DEGRADED"), (3, "FAIL"), (4, "USAGE_ERROR")];
const EPHEMERAL_PREFIXES: &[&str] = &[
    "/tmp/",
    "/private/tmp/",
    "/var/folders/",
    "/private/var/folders/",
];

/// Return the shared human-readable label for a checker exit code.
#[must_use]
pub fn label_for_exit(code: i32) -> String {
    EXIT_LABELS
        .iter()
        .find_map(|(candidate, label)| (*candidate == code).then_some((*label).to_owned()))
        .unwrap_or_else(|| format!("exit={code}"))
}

/// Append one validation event, best-effort, and always return PASS.
///
/// Logging must never alter the exit status of the validation run that called
/// it. When `SCAD_MODELER_LOG_DIR` is unset, scratch and fixture projects are
/// deliberately excluded so tests do not pollute the user's history.
pub fn run(
    checker: &str,
    exit_code: i32,
    command: &str,
    summary: &str,
    project: Option<&str>,
) -> Outcome {
    log_run(checker, exit_code, command, summary, project);
    Outcome::new(Verdict::Pass, Vec::new())
}

/// Library-facing logging function for checkers that append their own result.
pub fn log_run(checker: &str, exit_code: i32, command: &str, summary: &str, project: Option<&str>) {
    if let Some(project_path) = project_path(project) {
        let explicit_dir = env::var_os("SCAD_MODELER_LOG_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        if explicit_dir.is_none() && is_test_or_ephemeral(&project_path) {
            return;
        }
        if let Some(log_dir) = explicit_dir.or_else(default_log_dir) {
            append_record(
                &log_dir,
                checker,
                exit_code,
                command,
                summary,
                &project_path,
            );
        }
    }
}

fn project_path(project: Option<&str>) -> Option<String> {
    match project.filter(|value| !value.is_empty()) {
        Some(value) => Some(value.to_owned()),
        None => env::current_dir()
            .ok()?
            .canonicalize()
            .ok()
            .or_else(|| env::current_dir().ok())
            .map(|path| path.to_string_lossy().into_owned()),
    }
}

fn default_log_dir() -> Option<PathBuf> {
    if let Some(root) = env::var_os("SCAD_DEV_ROOT").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(root).join("cache/state/validation_log"));
    }
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".claude")
                .join("scad_modeler")
                .join("validation_log")
        })
}

fn normalized_absolute(path: &Path) -> Option<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir().ok()?.join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Some(normalized)
}

fn is_test_or_ephemeral(project: &str) -> bool {
    let input = Path::new(project);
    let real = fs::canonicalize(input)
        .ok()
        .or_else(|| normalized_absolute(input));
    if let Some(root) = env::var_os("SCAD_DEV_ROOT").filter(|value| !value.is_empty()) {
        let scratch = PathBuf::from(root).join("tmp");
        if real.as_ref().is_some_and(|path| path.starts_with(scratch)) {
            return true;
        }
    }
    let real_text = real.as_ref().map(|path| path.to_string_lossy());
    if EPHEMERAL_PREFIXES.iter().any(|prefix| {
        real_text
            .as_ref()
            .is_some_and(|path| path.starts_with(prefix))
            || project.starts_with(prefix)
    }) {
        return true;
    }
    let normalized = project.replace('\\', "/");
    normalized.contains("/tests/fixtures/") || normalized.contains("/tests/genkit/")
}

fn append_record(
    log_dir: &Path,
    checker: &str,
    exit_code: i32,
    command: &str,
    summary: &str,
    project: &str,
) {
    let Some(timestamp) = utc_timestamp() else {
        return;
    };
    let mut record = Map::new();
    record.insert("ts".to_owned(), Value::String(timestamp));
    record.insert("project".to_owned(), Value::String(project.to_owned()));
    record.insert("checker".to_owned(), Value::String(checker.to_owned()));
    record.insert("exit_code".to_owned(), Value::from(exit_code));
    record.insert("command".to_owned(), Value::String(command.to_owned()));
    record.insert("summary".to_owned(), Value::String(summary.to_owned()));
    let Ok(mut line) = serde_json::to_vec(&Value::Object(record)) else {
        return;
    };
    line.push(b'\n');

    let _ = fs::create_dir_all(log_dir);
    let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir.join("validation_log.jsonl"))
    else {
        return;
    };
    let _ = file.write_all(&line);
}

fn utc_timestamp() -> Option<String> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let days = i64::try_from(seconds / 86_400).ok()?;
    let day_seconds = seconds % 86_400;

    // Civil date from Unix days, using the Gregorian 400-year cycle.
    let z = days.checked_add(719_468)?;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    let year = year + if month <= 2 { 1 } else { 0 };
    let hour = day_seconds / 3_600;
    let minute = (day_seconds % 3_600) / 60;
    let second = day_seconds % 60;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}+00:00"
    ))
}

#[cfg(test)]
mod tests {
    use super::{is_test_or_ephemeral, label_for_exit, utc_timestamp};

    #[test]
    fn exit_labels_match_python_mapping() {
        assert_eq!(label_for_exit(0), "OK");
        assert_eq!(label_for_exit(2), "DEGRADED");
        assert_eq!(label_for_exit(3), "FAIL");
        assert_eq!(label_for_exit(4), "USAGE_ERROR");
        assert_eq!(label_for_exit(17), "exit=17");
    }

    #[test]
    fn timestamp_is_utc_iso8601_with_second_precision() {
        let timestamp = utc_timestamp().unwrap_or_default();
        assert_eq!(timestamp.len(), 25);
        assert!(timestamp.ends_with("+00:00"));
        assert_eq!(timestamp.as_bytes().get(10), Some(&b'T'));
    }

    #[test]
    fn fixture_projects_are_suppressed_without_explicit_log_dir() {
        assert!(is_test_or_ephemeral("/tmp/example-project"));
        assert!(is_test_or_ephemeral(
            "/workspace/project/tests/fixtures/case"
        ));
        assert!(is_test_or_ephemeral("C:\\repo\\tests\\genkit\\fixture"));
        assert!(!is_test_or_ephemeral("/workspace/project"));
    }
}
