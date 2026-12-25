use regex::Regex;
use scad_core::{Checked, Outcome, Verdict};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const REQUIRED: &[&str] = &[
    "id",
    "date",
    "title",
    "where",
    "symptom",
    "root_cause",
    "fix",
    "promoted_to_rule",
];
pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 1,
    degraded: None,
    usage: 2,
    extra: &[("exit-1", 1), ("exit-2", 2)],
};

struct Database {
    shipped: PathBuf,
    local: Option<PathBuf>,
}

impl Database {
    fn resolve(file: Option<&Path>) -> Self {
        if let Some(file) = file.filter(|path| !path.as_os_str().is_empty()) {
            return Self {
                shipped: file.to_path_buf(),
                local: None,
            };
        }
        let runtime_skill = std::env::current_exe()
            .ok()
            .and_then(|binary| binary.parent()?.parent().map(Path::to_path_buf))
            .filter(|root| {
                root.parent()
                    .is_some_and(|parent| parent.join("INCIDENTS.json").is_file())
            });
        let skill = std::env::var_os("SCAD_MODELER_SKILL_ROOT")
            .map(PathBuf::from)
            .or(runtime_skill)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .ancestors()
                    .nth(3)
                    .map(Path::to_path_buf)
                    .unwrap_or_default()
            });
        let shipped = skill.parent().unwrap_or(&skill).join("INCIDENTS.json");
        let plugin = skill
            .ancestors()
            .any(|path| path.ends_with("plugins/cache"));
        let local = plugin.then(local_path).flatten();
        Self { shipped, local }
    }

    fn load(&self) -> Result<Value, String> {
        let mut doc = read_doc(&self.shipped)?;
        if let Some(path) = self.local.as_ref().filter(|path| path.is_file()) {
            let mut merged = entries(&read_doc(path)?);
            merged.extend(entries(&doc));
            if let Some(object) = doc.as_object_mut() {
                object.insert("entries".into(), Value::Array(merged));
            }
        }
        Ok(doc)
    }
}

fn local_path() -> Option<PathBuf> {
    let configured = |name| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    configured("SCAD_INCIDENTS_LOCAL").or_else(|| {
        let data = configured("XDG_DATA_HOME")
            .or_else(|| configured("HOME").map(|home| home.join(".local/share")))?;
        Some(data.join("scad-modeler/INCIDENTS.local.json"))
    })
}

fn date_re() -> Regex {
    Regex::new(r"^20[0-9]{2}-[0-9]{2}-[0-9]{2}$")
        .unwrap_or_else(|_| Regex::new("a^").unwrap_or_else(|_| unreachable!()))
}
fn id_re() -> Regex {
    Regex::new(r"^INC-20[0-9]{2}-[0-9]{2}-[0-9]{2}-[0-9]{2,}$")
        .unwrap_or_else(|_| Regex::new("a^").unwrap_or_else(|_| unreachable!()))
}

fn read_doc(path: &Path) -> Result<Value, String> {
    if !path.is_file() {
        return Err(format!(
            "ERROR: INCIDENTS.json not found at {}",
            path.display()
        ));
    }
    let text = fs::read_to_string(path)
        .map_err(|e| format!("ERROR: invalid JSON in {}: {e}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("ERROR: invalid JSON in {}: {e}", path.display()))
}

fn py_repr(value: Option<&Value>) -> String {
    match value {
        None => "None".into(),
        Some(Value::Null) => "None".into(),
        Some(Value::Bool(v)) => if *v { "True" } else { "False" }.into(),
        Some(Value::String(s)) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
        Some(v) => v.to_string(),
    }
}

pub fn validate_doc(doc: &Value) -> Vec<String> {
    let Some(obj) = doc.as_object() else {
        return vec!["root must be a JSON object".into()];
    };
    let mut errors = Vec::new();
    if obj.get("schema_version") != Some(&Value::from(1)) {
        errors.push(format!(
            "schema_version must be 1, got {}",
            py_repr(obj.get("schema_version"))
        ));
    }
    let Some(entries) = obj
        .get("entries")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    else {
        errors.push("entries must be a non-empty list".into());
        return errors;
    };
    let dates = date_re();
    let ids = id_re();
    let mut seen = std::collections::BTreeSet::new();
    for (idx, entry) in entries.iter().enumerate() {
        let Some(e) = entry.as_object() else {
            errors.push(format!("entries[{idx}] is not an object"));
            continue;
        };
        let id = e.get("id").and_then(Value::as_str).unwrap_or("");
        let id_repr = e
            .get("id")
            .map(|v| py_repr(Some(v)))
            .unwrap_or_else(|| "''".into());
        for field in REQUIRED {
            if !e.get(*field).is_some_and(Value::is_string) {
                errors.push(format!(
                    "entries[{idx}] ({}): missing or non-string '{field}'",
                    e.get("id").map_or_else(
                        || "?".into(),
                        |v| if let Some(s) = v.as_str() {
                            s.to_owned()
                        } else {
                            v.to_string()
                        }
                    )
                ));
            }
        }
        let date = e.get("date").and_then(Value::as_str).unwrap_or("");
        let title = e.get("title").and_then(Value::as_str).unwrap_or("");
        if !ids.is_match(id) {
            errors.push(format!(
                "entries[{idx}]: invalid id {} (expected INC-YYYY-MM-DD-NN)",
                id_repr
            ));
        }
        if !seen.insert(id.to_owned()) {
            errors.push(format!(
                "entries[{idx}]: duplicate id {}",
                py_repr(e.get("id"))
            ));
        }
        if !dates.is_match(date) {
            errors.push(format!(
                "entries[{idx}] ({id}): invalid date {} (expected YYYY-MM-DD)",
                py_repr(e.get("date"))
            ));
        }
        if !date.is_empty() && id.starts_with("INC-") && !id.starts_with(&format!("INC-{date}-")) {
            errors.push(format!(
                "entries[{idx}] ({id}): id date prefix does not match date {}",
                py_repr(e.get("date"))
            ));
        }
        if title.trim().is_empty() {
            errors.push(format!("entries[{idx}] ({id}): empty title"));
        }
        if !["where", "symptom", "root_cause", "fix", "details"]
            .iter()
            .any(|k| {
                e.get(*k)
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
            })
        {
            errors.push(format!(
                "entries[{idx}] ({id}): entry has no content fields populated"
            ));
        }
    }
    errors
}

fn entries(doc: &Value) -> Vec<Value> {
    doc.get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
fn load(file: Option<&Path>) -> Result<Value, String> {
    Database::resolve(file).load()
}
fn emit_error(message: String, code: i32) -> Outcome {
    Outcome::new(Verdict::Inconclusive(format!("exit-{code}")), vec![]).with_stderr(vec![message])
}

pub fn check(file: Option<&Path>) -> Outcome {
    let database = Database::resolve(file);
    let path = &database.shipped;
    let doc = match read_doc(path) {
        Ok(d) => d,
        Err(e) => return emit_error(e, 1),
    };
    let errors = validate_doc(&doc);
    if !errors.is_empty() {
        return Outcome::new(Verdict::Fail, vec![])
            .with_stderr(errors.into_iter().map(|e| format!("FAIL: {e}")).collect());
    }
    let mut checked_entries = entries(&doc).len();
    let n = doc
        .get("entries")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let mut lines = vec![format!(
        "OK: {n} incidents validated in {} (schema_version=1)",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("INCIDENTS.json")
    )];
    if let Some(path) = database.local.filter(|path| path.is_file()) {
        let local = match read_doc(&path) {
            Ok(doc) => doc,
            Err(error) => return Outcome::new(Verdict::Fail, lines).with_stderr(vec![error]),
        };
        let errors = validate_doc(&local);
        if !errors.is_empty() {
            return Outcome::new(Verdict::Fail, lines).with_stderr(
                errors
                    .into_iter()
                    .map(|e| format!("FAIL: {}: {e}", path.display()))
                    .collect(),
            );
        }
        checked_entries = checked_entries.saturating_add(entries(&local).len());
        lines.push(format!(
            "OK: local incidents validated in {}",
            path.display()
        ));
    }
    Outcome::new(
        Checked::new(checked_entries).map_or(Verdict::Done, Verdict::Passed),
        lines,
    )
}

pub fn list(file: Option<&Path>, date: Option<&str>) -> Outcome {
    let doc = match load(file) {
        Ok(d) => d,
        Err(e) => return emit_error(e, 1),
    };
    let all = entries(&doc);
    let selected: Vec<_> = all
        .iter()
        .filter(|e| date.is_none_or(|d| e.get("date").and_then(Value::as_str) == Some(d)))
        .collect();
    let mut lines = selected
        .iter()
        .map(|e| {
            format!(
                "{} | {} | {}",
                e.get("id").and_then(Value::as_str).unwrap_or(""),
                e.get("date").and_then(Value::as_str).unwrap_or(""),
                e.get("title").and_then(Value::as_str).unwrap_or("")
            )
        })
        .collect::<Vec<_>>();
    lines.push(format!("Total: {} incident(s)", selected.len()));
    Outcome::new(Verdict::Done, lines)
}

pub fn search(file: Option<&Path>, query: &str, json_output: bool) -> Outcome {
    let doc = match load(file) {
        Ok(d) => d,
        Err(e) => return emit_error(e, 1),
    };
    let q = query.to_lowercase();
    let hits: Vec<_> = entries(&doc)
        .into_iter()
        .filter(|e| {
            [
                "id",
                "date",
                "title",
                "where",
                "symptom",
                "root_cause",
                "fix",
                "promoted_to_rule",
                "details",
            ]
            .iter()
            .map(|k| {
                e.get(*k).map_or_else(String::new, |v| {
                    if let Some(s) = v.as_str() {
                        s.to_owned()
                    } else {
                        v.to_string()
                    }
                })
            })
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
            .contains(&q)
        })
        .collect();
    if json_output {
        let output = serde_json::to_string_pretty(&hits).unwrap_or_else(|_| "[]".into());
        return Outcome::new(Verdict::Done, vec![output]);
    }
    let mut lines = Vec::new();
    for e in &hits {
        lines.push(format!(
            "=== {} ({}) -- {} ===",
            e.get("id").and_then(Value::as_str).unwrap_or(""),
            e.get("date").and_then(Value::as_str).unwrap_or(""),
            e.get("title").and_then(Value::as_str).unwrap_or("")
        ));
        for (key, label) in [
            ("where", "where:            "),
            ("symptom", "symptom:          "),
            ("root_cause", "root_cause:       "),
            ("fix", "fix:              "),
            ("promoted_to_rule", "promoted_to_rule: "),
        ] {
            if let Some(s) = e.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                lines.push(format!("  {label}{s}"));
            }
        }
    }
    lines.push(format!("Matches: {}", hits.len()));
    Outcome::new(Verdict::Done, lines)
}

pub fn show(file: Option<&Path>, id: &str) -> Outcome {
    let doc = match load(file) {
        Ok(d) => d,
        Err(e) => return emit_error(e, 1),
    };
    if let Some(entry) = entries(&doc)
        .into_iter()
        .find(|e| e.get("id").and_then(Value::as_str) == Some(id))
    {
        return Outcome::new(
            Verdict::Done,
            vec![serde_json::to_string_pretty(&entry).unwrap_or_else(|_| "{}".into())],
        );
    }
    emit_error(
        format!(
            "ERROR: incident {} not found",
            py_repr(Some(&Value::String(id.into())))
        ),
        1,
    )
}

fn local_date() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    let days = secs.div_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    y += i64::from(month <= 2);
    format!("{y:04}-{month:02}-{day:02}")
}

pub struct NewIncident<'a> {
    pub title: &'a str,
    pub where_: &'a str,
    pub symptom: &'a str,
    pub root_cause: &'a str,
    pub fix: &'a str,
    pub promoted_to_rule: Option<&'a str>,
    pub details: Option<&'a str>,
    pub date: Option<&'a str>,
}

pub fn add(file: Option<&Path>, input: NewIncident<'_>) -> Outcome {
    let database = Database::resolve(file);
    let mut doc = match database.load() {
        Ok(d) => d,
        Err(e) => return emit_error(e, 1),
    };
    let date = input.date.filter(|s| !s.is_empty()).unwrap_or("");
    let date = if date.is_empty() {
        local_date()
    } else {
        date.to_owned()
    };
    if !date_re().is_match(&date) {
        return Outcome::new(Verdict::Inconclusive("exit-2".into()), vec![]).with_stderr(vec![
            format!(
                "ERROR: invalid --date {} (expected YYYY-MM-DD)",
                py_repr(Some(&Value::String(date)))
            ),
        ]);
    }
    let mut seq = 1_u64;
    for e in entries(&doc) {
        if e.get("date").and_then(Value::as_str) == Some(&date)
            && let Some(id) = e
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| id.starts_with(&format!("INC-{date}-")))
            && let Some(last) = id.rsplit('-').next().and_then(|s| s.parse::<u64>().ok())
        {
            let Some(next) = last.checked_add(1) else {
                return emit_error("ERROR: incident sequence overflow".into(), 1);
            };
            seq = seq.max(next);
        }
    }
    let id = format!("INC-{date}-{seq:02}");
    let mut entry = Map::new();
    for (k, v) in [
        ("id", id.clone()),
        ("date", date),
        ("title", input.title.trim().to_owned()),
        ("where", input.where_.trim().to_owned()),
        ("symptom", input.symptom.trim().to_owned()),
        ("root_cause", input.root_cause.trim().to_owned()),
        ("fix", input.fix.trim().to_owned()),
        (
            "promoted_to_rule",
            input
                .promoted_to_rule
                .filter(|value| !value.is_empty())
                .unwrap_or("not yet")
                .trim()
                .to_owned(),
        ),
    ] {
        entry.insert(k.into(), Value::String(v));
    }
    if let Some(d) = input.details.filter(|s| !s.is_empty()) {
        entry.insert("details".into(), Value::String(d.trim().into()));
    }
    let Some(entries_value) = doc.get_mut("entries").and_then(Value::as_array_mut) else {
        return emit_error("ERROR: entries must be a non-empty list".into(), 1);
    };
    entries_value.insert(0, Value::Object(entry.clone()));
    let errors = validate_doc(&doc);
    if !errors.is_empty() {
        return Outcome::new(Verdict::Fail, vec![])
            .with_stderr(errors.into_iter().map(|e| format!("ERROR: {e}")).collect());
    }
    let path = if let Some(path) = database.local {
        let mut local = if path.is_file() {
            match read_doc(&path) {
                Ok(doc) => doc,
                Err(error) => return emit_error(error, 1),
            }
        } else {
            serde_json::json!({"schema_version": 1, "entries": []})
        };
        let Some(local_entries) = local.get_mut("entries").and_then(Value::as_array_mut) else {
            return emit_error("ERROR: local entries must be a list".into(), 1);
        };
        local_entries.insert(0, Value::Object(entry));
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            && let Err(error) = fs::create_dir_all(parent)
        {
            return emit_error(format!("ERROR: {error}"), 1);
        }
        doc = local;
        path
    } else {
        database.shipped
    };
    let serialized = match serde_json::to_string_pretty(&doc) {
        Ok(s) => s,
        Err(e) => return emit_error(format!("ERROR: {e}"), 1),
    };
    if let Err(e) = fs::write(&path, format!("{serialized}\n")) {
        return emit_error(format!("ERROR: {e}"), 1);
    }
    Outcome::new(
        Verdict::Done,
        vec![format!(
            "ADDED {id}: {} -> {}",
            input.title.trim(),
            path.display()
        )],
    )
}

#[cfg(test)]
mod tests {
    use super::{NewIncident, add, check, list, search, show};
    use scad_core::{Checked, Verdict};
    use std::fs;

    #[test]
    fn missing_file_reports_usage_error() {
        let file = std::env::temp_dir().join("scad-missing-incidents/no-such-file.json");
        let output = check(Some(&file));
        assert_eq!(output.verdict, Verdict::Inconclusive("exit-1".into()));
        assert!(output.stderr_lines[0].contains("INCIDENTS.json not found"));
    }

    #[test]
    fn query_and_add_round_trip_uses_only_a_temporary_database() {
        let nonce = scad_core::unique_suffix();
        let dir =
            std::env::temp_dir().join(format!("scad-incidents-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("temp dir: {e}"));
        let file = dir.join("INCIDENTS.json");
        fs::write(&file, r#"{"schema_version":1,"entries":[{"id":"INC-2026-11-02-01","date":"2026-11-02","title":"fixture title","where":"check_features.py","symptom":"bad result","root_cause":"edge case","fix":"handle it","promoted_to_rule":"Rule 1"}]}"#).unwrap_or_else(|e| panic!("database write: {e}"));
        assert_eq!(
            check(Some(&file)).verdict,
            Checked::new(1).map_or(Verdict::Done, Verdict::Passed)
        );
        assert_eq!(
            list(Some(&file), Some("2026-11-02")).lines,
            vec![
                "INC-2026-11-02-01 | 2026-11-02 | fixture title",
                "Total: 1 incident(s)"
            ]
        );
        assert!(
            search(Some(&file), "CHECK_FEATURES.PY", false).lines[0].contains("INC-2026-11-02-01")
        );
        assert!(
            show(Some(&file), "INC-2026-11-02-01").lines[0].contains("\"date\": \"2026-11-02\"")
        );
        assert_eq!(
            add(
                Some(&file),
                NewIncident {
                    title: "next title",
                    where_: "tmp",
                    symptom: "symptom",
                    root_cause: "cause",
                    fix: "fixed",
                    promoted_to_rule: None,
                    details: None,
                    date: Some("2026-11-02")
                }
            )
            .verdict,
            Verdict::Done
        );
        assert!(fs::read_to_string(&file).is_ok_and(|s| s.contains("INC-2026-11-02-02")));
        assert_eq!(
            check(Some(&file)).verdict,
            Checked::new(2).map_or(Verdict::Done, Verdict::Passed)
        );
        let _ = fs::remove_dir_all(dir);
    }
}
