use crate::{
    bore_reachability, check_assumptions, check_plan, check_service_envelope, intake, validate,
};
use glob::glob;
use regex::Regex;
use scad_core::{Checked, Outcome, Verdict};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[],
};

#[derive(Clone, Debug)]
struct Rule {
    id: String,
    text: String,
    applies: String,
    kind: String,
    gate: Option<String>,
    success: Option<String>,
}
#[derive(Clone, Debug)]
struct ResultRow {
    id: String,
    status: String,
    text: String,
    tail: Option<String>,
}
#[derive(Clone, Debug)]
struct GateOutput {
    code: i32,
    verdict: Option<Verdict>,
    output: String,
    tail: String,
}

impl GateOutput {
    fn unverified(&self) -> bool {
        matches!(
            self.verdict,
            Some(Verdict::NotApplicable(_) | Verdict::Degraded(_) | Verdict::Inconclusive(_))
        )
    }
}

fn usage(msg: String) -> Outcome {
    Outcome::new(Verdict::Usage(msg.clone()), vec![]).with_stderr(vec![format!("ERROR: {msg}")])
}
fn lines_to_text(lines: &[String]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}
fn absolute(path: &Path) -> PathBuf {
    let raw = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for c in raw.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(_) => scad_core::num::produced(v).is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
fn string_field(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_owned)
}

fn read_manifest(path: &Path) -> Result<Vec<Rule>, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("cannot read/parse {}: {e}", path.display()))?;
    let yaml: serde_norway::Value = serde_norway::from_str(&text)
        .map_err(|e| format!("cannot read/parse {}: {e}", path.display()))?;
    let mut data = serde_json::to_value(yaml)
        .map_err(|e| format!("cannot read/parse {}: {e}", path.display()))?;
    let rules = data
        .get_mut("rules")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| format!("{} must contain a top-level 'rules' list.", path.display()))?;
    let mut parsed = Vec::new();
    let mut ids = Vec::new();
    for r in rules {
        let Some(obj) = r.as_object() else {
            return Err(format!(
                "{} must contain a top-level 'rules' list.",
                path.display()
            ));
        };
        let missing: [&str; 4] = ["id", "rule", "applies", "kind"];
        let missing: Vec<_> = missing
            .into_iter()
            .filter(|k| !obj.contains_key(*k))
            .collect();
        if !missing.is_empty() {
            return Err(format!("rule missing {missing:?}: {r}"));
        }
        let id = string_field(r, "id").unwrap_or_else(|| r["id"].to_string());
        ids.push(id.clone());
        parsed.push(Rule {
            id,
            text: string_field(r, "rule").unwrap_or_else(|| r["rule"].to_string()),
            applies: string_field(r, "applies").unwrap_or_else(|| r["applies"].to_string()),
            kind: string_field(r, "kind").unwrap_or_default(),
            gate: string_field(r, "gate"),
            success: string_field(r, "success_pattern"),
        });
    }
    let mut dup: Vec<_> = ids
        .iter()
        .filter(|id| ids.iter().filter(|other| *other == *id).count() > 1)
        .cloned()
        .collect();
    dup.sort();
    dup.dedup();
    if !dup.is_empty() {
        return Err(format!(
            "duplicate rule id(s) in {}: {}",
            path.display(),
            dup.join(", ")
        ));
    }
    Ok(parsed)
}

fn glob_paths(pattern: &str) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    let entries = glob(pattern).map_err(|e| e.to_string())?;
    paths.extend(entries.flatten());
    Ok(paths)
}

/// A detector path must stay below the project: not absolute and without a `..` part (a `..`
/// inside a file name such as `notes..txt` is not a part).
fn inside_project(path: &str) -> Result<(), String> {
    let path = path.trim();
    let candidate = Path::new(path);
    if candidate.is_absolute()
        || candidate.has_root()
        || path.starts_with('/')
        || path.starts_with('\\')
        || candidate.components().any(|part| {
            matches!(
                part,
                std::path::Component::ParentDir | std::path::Component::Prefix(_)
            )
        })
    {
        return Err(format!(
            "unusable detector path (it must be relative to the project and contain no '..' part): {path}"
        ));
    }
    Ok(())
}

fn evaluate_applies(expr: &str, project: &Path) -> Result<bool, String> {
    if expr == "always" {
        return Ok(true);
    }
    if let Some(list) = expr.strip_prefix("file_exists:") {
        list.split(',').try_for_each(inside_project)?;
        return Ok(list.split(',').any(|p| project.join(p.trim()).is_file()));
    }
    if let Some(rest) = expr.strip_prefix("glob_min:") {
        let Some((n, pattern)) = rest.split_once(':') else {
            return Err("invalid glob_min detector".into());
        };
        let n = n.parse::<usize>().map_err(|e| e.to_string())?;
        inside_project(pattern)?;
        return Ok(glob_paths(&project.join(pattern.trim()).to_string_lossy())?.len() >= n);
    }
    if let Some(list) = expr.strip_prefix("glob_exists:") {
        list.split(',').try_for_each(inside_project)?;
        for p in list.split(',') {
            if !glob_paths(&project.join(p.trim()).to_string_lossy())?.is_empty() {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    if let Some(rest) = expr.strip_prefix("json_true:") {
        inside_project(rest.split_once('#').map_or(rest, |(path, _)| path))?;
        let Some((path, dotted)) = rest.split_once('#') else {
            return Ok(false);
        };
        let full = project.join(path);
        if !full.is_file() {
            return Ok(false);
        }
        let Ok(text) = fs::read_to_string(full) else {
            return Ok(false);
        };
        let Ok(mut v) = serde_json::from_str::<Value>(&text) else {
            return Ok(false);
        };
        for key in dotted.split('.') {
            let Some(next) = v.as_object().and_then(|o| o.get(key)) else {
                return Ok(false);
            };
            v = next.clone();
        }
        return Ok(truthy(&v));
    }
    Err(format!("unrecognized 'applies' detector: {expr}"))
}

fn outcome_gate(outcome: Outcome, map: scad_core::ExitMap) -> GateOutput {
    let code = map.code_for(&outcome.verdict);
    let output = format!(
        "{}{}",
        lines_to_text(&outcome.lines),
        lines_to_text(&outcome.stderr_lines)
    );
    let tail = output
        .trim()
        .lines()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    GateOutput {
        code,
        verdict: Some(outcome.verdict),
        output,
        tail,
    }
}

fn native_gate(command: &str, project: &Path) -> Option<GateOutput> {
    if matches!(
        command,
        "bash {skill_dir}/scripts/validate_scad.sh --all" | "scad-check validate --all"
    ) {
        Some(outcome_gate(
            validate::run(project, None),
            validate::EXIT_MAP,
        ))
    } else if matches!(
        command,
        "scad-check check-bore-reachability --bores {project_dir}/bores.json {project_dir}/build/*.stl"
    ) {
        Some(outcome_gate(
            validate::check_bores_from_receipt(project),
            bore_reachability::EXIT_MAP,
        ))
    } else if matches!(command, "scad-check check-intake") {
        Some(outcome_gate(intake::run(None, project), intake::EXIT_MAP))
    } else if matches!(
        command,
        "scad-check check-plan --plan {project_dir}/plan.md"
    ) {
        Some(outcome_gate(
            check_plan::run(&project.join("plan.md"), None),
            check_plan::EXIT_MAP,
        ))
    } else if matches!(
        command,
        "scad-check check-assumptions --calc {project_dir}/calculations.md"
    ) {
        Some(outcome_gate(
            check_assumptions::run(&project.join("calculations.md")),
            check_assumptions::EXIT_MAP,
        ))
    } else if matches!(
        command,
        "scad-check check-service-envelope --envelope {project_dir}/service_envelope.md"
    ) {
        Some(outcome_gate(
            check_service_envelope::run(&project.join("service_envelope.md")),
            check_service_envelope::EXIT_MAP,
        ))
    } else {
        None
    }
}

fn run_gate(
    command_template: &str,
    project: &Path,
    skill: &Path,
    allow_shell: bool,
    cache: &mut BTreeMap<String, GateOutput>,
) -> GateOutput {
    let command = command_template
        .replace("{project_dir}", &project.to_string_lossy())
        .replace("{skill_dir}", &skill.to_string_lossy());
    if let Some(cached) = cache.get(&command) {
        return cached.clone();
    }
    let result = if let Some(native) = native_gate(command_template, project) {
        native
    } else if !allow_shell {
        let output = format!(
            "MISSING: shell gate refused (manifest is not the skill's own; pass --allow-shell-gates to run it): {command}"
        );
        GateOutput {
            code: 127,
            verdict: None,
            tail: output.clone(),
            output,
        }
    } else {
        // Project-defined shell gates are explicit extensions to the built-in checks.
        match Command::new("/bin/bash")
            .args(["-c", &command])
            .current_dir(project)
            .output()
        {
            Ok(o) => {
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                );
                let tail = text
                    .trim()
                    .lines()
                    .rev()
                    .take(8)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join("\n");
                GateOutput {
                    code: o.status.code().unwrap_or(1),
                    verdict: None,
                    output: text,
                    tail,
                }
            }
            Err(e) => {
                let output = format!("MISSING: cannot run Bash gate {command}: {e}");
                GateOutput {
                    code: 127,
                    verdict: None,
                    tail: output.clone(),
                    output,
                }
            }
        }
    };
    cache.insert(command, result.clone());
    result
}

fn is_gate_verdict_line(line: &str) -> bool {
    line.starts_with("CHECK_RESULT ")
}

fn actual_verdict(output: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(r"(?m)^CHECK_RESULT {}=(\w+)", regex::escape(name))).ok()?;
    re.captures_iter(
        output
            .lines()
            .filter(|line| is_gate_verdict_line(line))
            .collect::<Vec<_>>()
            .join("\n")
            .as_str(),
    )
    .next()
    .and_then(|c| c.get(1))
    .map(|m| m.as_str().to_owned())
}

fn run_rules(
    rules: Vec<Rule>,
    project: &Path,
    manifest: &Path,
    skill: &Path,
    allow_shell: bool,
) -> Outcome {
    let mut results = Vec::<ResultRow>::new();
    let mut any_auto_fail = false;
    let mut cache = BTreeMap::new();
    let check_re = Regex::new(r"CHECK_RESULT ([a-z_]+)=").ok();
    for r in rules {
        let applies = match evaluate_applies(&r.applies, project) {
            Ok(v) => v,
            Err(e) => return usage(format!("rule {} has an {e}", r.id)),
        };
        if !applies {
            results.push(ResultRow {
                id: r.id,
                status: "N/A".into(),
                text: r.text,
                tail: None,
            });
            continue;
        }
        if r.kind == "manual" {
            results.push(ResultRow {
                id: r.id,
                status: "MANUAL".into(),
                text: r.text,
                tail: None,
            });
            continue;
        }
        let Some(gate) = r.gate.as_deref().filter(|g| !g.is_empty() && *g != "null") else {
            return usage(format!(
                "rule {} is kind=auto but has no gate command.",
                r.id
            ));
        };
        let gate_output = run_gate(gate, project, skill, allow_shell, &mut cache);
        if gate_output.code == 127 && gate_output.output.starts_with("MISSING:") {
            any_auto_fail = true;
            results.push(ResultRow {
                id: r.id,
                status: "MISSING".into(),
                text: r.text,
                tail: Some(gate_output.tail),
            });
        } else if (r.id == "R-11"
            && gate == "scad-check check-assumptions --calc {project_dir}/calculations.md"
            && matches!(
                gate_output.verdict,
                Some(Verdict::NotApplicable(ref reason)
                    ) if reason == "no-assumptions-table" || reason == "no-critical-items"
            ))
            || (r.id == "R-16"
                && gate_output
                    .output
                    .lines()
                    .any(|line| actual_verdict(line, "param_context").as_deref() == Some("SKIP")))
        {
            results.push(ResultRow {
                id: r.id,
                status: "N/A".into(),
                text: r.text,
                tail: None,
            });
        } else if let Some(pattern) = r.success.as_deref().filter(|s| !s.is_empty()) {
            let re = match Regex::new(pattern) {
                Ok(r) => r,
                Err(e) => return usage(format!("rule {} has invalid success_pattern: {e}", r.id)),
            };
            let verdict_lines = gate_output
                .output
                .lines()
                .filter(|line| is_gate_verdict_line(line))
                .collect::<Vec<_>>()
                .join("\n");
            let check = check_re
                .as_ref()
                .and_then(|x| x.captures(pattern))
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_owned());
            let actual = check
                .as_deref()
                .and_then(|name| actual_verdict(&verdict_lines, name));
            let (status, fail) = if re.is_match(&verdict_lines) {
                ("PASS", false)
            } else if actual.as_deref() == Some("INCONCLUSIVE")
                || (actual.is_none() && gate_output.unverified())
            {
                ("INCONC", true)
            } else if actual.as_deref() == Some("ADVISORY") {
                ("ADVISORY", false)
            } else {
                ("FAIL", true)
            };
            if fail {
                any_auto_fail = true
            }
            results.push(ResultRow {
                id: r.id,
                status: status.into(),
                text: r.text,
                tail: Some(gate_output.tail),
            });
        } else {
            let unverified = gate_output.unverified();
            let passed = gate_output.code == 0 && !unverified;
            if !passed {
                any_auto_fail = true
            }
            results.push(ResultRow {
                id: r.id,
                status: if passed {
                    "PASS"
                } else if unverified {
                    "INCONC"
                } else {
                    "FAIL"
                }
                .into(),
                text: r.text,
                tail: Some(gate_output.tail),
            });
        }
    }
    let manual_ids: Vec<_> = results
        .iter()
        .filter(|r| r.status == "MANUAL")
        .map(|r| r.id.clone())
        .collect();
    let exercised: Vec<_> = results
        .iter()
        .filter(|r| ["PASS", "FAIL", "INCONC", "ADVISORY"].contains(&r.status.as_str()))
        .map(|r| r.id.clone())
        .collect();
    let never: Vec<_> = results
        .iter()
        .filter(|r| r.status == "N/A")
        .map(|r| r.id.clone())
        .collect();
    let auto_never: Vec<_> = never
        .iter()
        .filter(|id| !manual_ids.contains(id))
        .cloned()
        .collect();
    let mut lines = vec![
        format!("Rules manifest: {}", manifest.display()),
        format!("Project: {}", project.display()),
        "-".repeat(70),
    ];
    for r in &results {
        lines.push(format!("[{:<6}] {}: {}", r.status, r.id, r.text));
        if ["FAIL", "INCONC", "ADVISORY", "MISSING"].contains(&r.status.as_str())
            && let Some(t) = r.tail.as_deref().filter(|t| !t.is_empty())
        {
            for line in t.lines() {
                if is_gate_verdict_line(line.trim_start()) {
                    lines.push(format!("           | {line}"));
                } else {
                    lines.push(format!("           {line}"));
                }
            }
        }
    }
    lines.push("-".repeat(70));
    if !never.is_empty() {
        lines.push(format!(
            "COVER: {} rule(s) exercised, {} whose antecedent never fired: {}",
            exercised.len(),
            never.len(),
            never.join(", ")
        ));
        lines.push("  An antecedent that never fires is a verification gap, not a pass -- these rules have verified nothing here. If one has never fired on ANY project, delete it or fix what it gates: a rule that cannot fire is indistinguishable from one that does not work.".into());
        lines.push(String::new());
    }
    if !manual_ids.is_empty() {
        lines.push(format!("MANUAL rules requiring explicit self-assessment in the §8 report (done / skipped / not applicable, with a one-line reason each): {}",manual_ids.join(", ")));
        lines.push("This is not optional -- a manual rule left unaddressed in the report is indistinguishable from one nobody checked.".into());
    }
    if !auto_never.is_empty() && auto_never.len() > exercised.len() {
        lines.push(format!("PERVASIVE: {} automated rule(s) never fired against {} that did. Whatever the outcome below, it says the APPLICABLE rules were satisfied, NOT that the design was comprehensively checked. State this qualification verbatim in the §8 report rather than quoting a single line from this output.",auto_never.len(),exercised.len()));
        lines.push("  Fixing it is usually one declaration away: each never-fired rule names the file it gates. See templates/.".into());
        lines.push(String::new());
    }
    let verdict = if any_auto_fail {
        lines.push("FAIL: at least one automated rule did not pass (INCONC = the check ran and could not determine an answer; FAIL = fix the model). Run scad-check validate --all, then scad-check check-rules.".into());
        Verdict::Fail
    } else if !never.is_empty() {
        lines.push(format!("OK: every applicable automated rule passed -- but only {} of {} automated rules had their antecedent fire (COVER above). Cite this FULL output (not a paraphrase) in the §8 report, including the manual-rule self-assessment, so the reader sees how much of the rule surface was actually exercised.",exercised.len(),exercised.len()+never.len()));
        Checked::new(exercised.len()).map_or(Verdict::Done, Verdict::Passed)
    } else {
        lines.push("OK: every applicable automated rule passed. Cite this FULL output (not a paraphrase) in the §8 report, including the manual-rule self-assessment above.".into());
        Checked::new(exercised.len()).map_or(Verdict::Done, Verdict::Passed)
    };
    Outcome::new(verdict, lines)
}

/// Shell gates (anything not a built-in native gate) run only from the skill's own manifest, or with
/// `allow_shell`: a manifest inside an untrusted project must not run commands (MCP never allows it).
pub fn run(project_dir: &Path, manifest_arg: Option<&Path>, allow_shell: bool) -> Outcome {
    let project = absolute(project_dir);
    let runtime_root = std::env::current_exe()
        .ok()
        .and_then(|binary| binary.parent()?.parent().map(Path::to_path_buf))
        .filter(|root| root.join("rules_manifest.yaml").is_file());
    let skill = std::env::var_os("SCAD_MODELER_SKILL_ROOT")
        .map(PathBuf::from)
        .or(runtime_root)
        .unwrap_or_else(|| absolute(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")));
    let manifest = manifest_arg
        .map(Path::to_path_buf)
        .unwrap_or_else(|| skill.join("rules_manifest.yaml"));
    let rules = match read_manifest(&manifest) {
        Ok(r) => r,
        Err(e) => return usage(e),
    };
    let allow_shell = allow_shell || manifest_arg.is_none();
    run_rules(rules, &project, &manifest, &skill, allow_shell)
}

#[cfg(test)]
mod tests {
    use super::run_rules;
    use super::{evaluate_applies, read_manifest};
    use regex::Regex;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    #[test]
    #[cfg(unix)]
    fn pass_count_is_the_number_of_automated_rules_judged() {
        use super::{Rule, run_rules};
        use scad_core::{Checked, Verdict};
        let p = Temp::new();
        let rules = ["one", "two"]
            .into_iter()
            .map(|id| Rule {
                id: id.into(),
                text: id.into(),
                applies: "always".into(),
                kind: "auto".into(),
                gate: Some("true".into()),
                success: None,
            })
            .collect();
        let out = run_rules(rules, p.path(), Path::new("manifest"), p.path(), true);
        assert_eq!(out.verdict, Verdict::Passed(Checked::new(2).unwrap()));
    }

    #[test]
    #[cfg(unix)]
    fn r16_skip_from_opt_in_check_is_not_applicable() {
        use super::{Rule, run_rules};
        use scad_core::Verdict;
        let p = Temp::new();
        let rule = Rule {
            id: "R-16".into(),
            text: "parameter context".into(),
            applies: "always".into(),
            kind: "auto".into(),
            gate: Some("printf 'CHECK_RESULT param_context=SKIP\\n'".into()),
            success: Some("CHECK_RESULT param_context=PASS".into()),
        };
        let out = run_rules(vec![rule], p.path(), Path::new("manifest"), p.path(), true);
        assert_eq!(out.verdict, Verdict::Done);
        assert!(
            out.lines
                .iter()
                .any(|line| line.starts_with("[N/A   ] R-16:"))
        );
    }

    #[test]
    #[cfg(unix)]
    fn r16_fail_from_opt_in_check_is_a_failure() {
        use super::{Rule, run_rules};
        use scad_core::Verdict;
        let p = Temp::new();
        let rule = Rule {
            id: "R-16".into(),
            text: "parameter context".into(),
            applies: "always".into(),
            kind: "auto".into(),
            gate: Some("printf 'CHECK_RESULT param_context=FAIL\\n'".into()),
            success: Some("CHECK_RESULT param_context=PASS".into()),
        };
        let out = run_rules(vec![rule], p.path(), Path::new("manifest"), p.path(), true);
        assert_eq!(out.verdict, Verdict::Fail);
    }
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let n = scad_core::unique_suffix();
            let p = std::env::temp_dir().join(format!(
                "scad-rules-{}-{n}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            assert!(fs::create_dir_all(&p).is_ok());
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn detectors_cover_file_glob_and_json_truth() {
        let p = Temp::new();
        assert!(fs::create_dir_all(p.path().join("parts")).is_ok());
        assert!(fs::write(p.path().join("parts/a.scad"), "cube(1);").is_ok());
        assert!(fs::write(p.path().join("joints.json"), r#"{"motion":[1]}"#).is_ok());
        assert!(evaluate_applies("file_exists:missing,joints.json", p.path()).unwrap_or(false));
        assert!(evaluate_applies("glob_min:1:parts/*.scad", p.path()).unwrap_or(false));
        assert!(evaluate_applies("json_true:joints.json#motion", p.path()).unwrap_or(false));
    }
    #[test]
    fn detector_paths_outside_the_project_are_errors() {
        let p = Temp::new();
        assert!(fs::write(p.path().join("notes..txt"), "x").is_ok());
        for bad in [
            "file_exists:/etc/passwd",
            "file_exists:a.txt,../x",
            "glob_min:1:../*.json",
            "glob_exists:parts/*.scad,/tmp/*.json",
            "json_true:../x.json#a",
            "json_true:/x.json#a",
            "json_true:/x.json",
        ] {
            assert!(evaluate_applies(bad, p.path()).is_err(), "{bad}");
        }
        // Negative control: a `..` inside a file name is not a `..` part.
        assert_eq!(
            evaluate_applies("file_exists:notes..txt", p.path()),
            Ok(true)
        );
    }
    #[test]
    fn duplicate_ids_are_usage_manifest_error() {
        let p = Temp::new();
        let m = p.path().join("m.yaml");
        assert!(fs::write(&m,"rules:\n  - {id: R-1, rule: a, applies: always, kind: manual}\n  - {id: R-1, rule: b, applies: always, kind: manual}\n").is_ok());
        let err = read_manifest(&m).err().unwrap_or_default();
        assert!(err.contains("duplicate rule id(s)"));
    }
    #[test]
    #[cfg(unix)] // These custom gates intentionally invoke Bash scripts.
    fn custom_gate_fails_when_the_script_is_missing() {
        let p = Temp::new();
        let rules = vec![super::Rule {
            id: "R-X".into(),
            text: "missing gate script".into(),
            applies: "always".into(),
            kind: "auto".into(),
            gate: Some("bash unsupported-checker.sh".into()),
            success: None,
        }];
        let skill = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let out = run_rules(rules, p.path(), Path::new("manifest.yaml"), &skill, true);
        assert!(
            out.lines
                .iter()
                .any(|line| line.starts_with("[FAIL  ] R-X"))
        );
        assert!(
            out.lines
                .iter()
                .any(|line| line.contains("unsupported-checker.sh"))
        );
    }

    #[test]
    #[cfg(unix)] // The test gates are generated as Bash scripts and run through bash.
    fn check_result_statuses_are_parsed_only_from_real_verdict_lines() {
        let p = Temp::new();
        let cases = [
            ("pass", "CHECK_RESULT sample=PASS", "PASS"),
            ("inconclusive", "CHECK_RESULT sample=INCONCLUSIVE", "INCONC"),
            ("advisory", "CHECK_RESULT sample=ADVISORY", "ADVISORY"),
            ("skip", "CHECK_RESULT sample=SKIP", "FAIL"),
            ("echo", "ECHO: \"CHECK_RESULT sample=PASS\"", "FAIL"),
        ];
        let mut rules = Vec::new();
        for (name, output, _) in cases {
            let path = p.path().join(format!("{name}.sh"));
            assert!(fs::write(&path, format!("#!/bin/bash\nprintf '%s\\n' '{output}'\n")).is_ok());
            rules.push(super::Rule {
                id: name.into(),
                text: name.into(),
                applies: "always".into(),
                kind: "auto".into(),
                gate: Some(format!(
                    "bash '{}'",
                    path.to_string_lossy().replace('\'', "'\\''")
                )),
                success: Some("CHECK_RESULT sample=PASS".into()),
            });
        }
        let out = run_rules(rules, p.path(), Path::new("manifest"), p.path(), true);
        assert_eq!(out.verdict, scad_core::Verdict::Fail);
        assert!(
            out.lines
                .iter()
                .any(|line| { line.trim_start() == "| CHECK_RESULT sample=INCONCLUSIVE" })
        );
        assert!(
            !out.lines
                .iter()
                .any(|line| { super::is_gate_verdict_line(line.trim_start()) })
        );
        for (name, _, status) in cases {
            assert!(
                out.lines
                    .iter()
                    .any(|line| line.starts_with(&format!("[{status:<6}] {name}:"))),
                "{name}: {status}: {out:?}"
            );
        }
    }

    #[test]
    fn r11_noncritical_rows_pass() {
        let p = Temp::new();
        fs::write(
            p.path().join("calculations.md"),
            "| Criticality | Status |\n|---|---|\n| Ordinary | Open |\n| Low | Open |\n",
        )
        .unwrap();
        let out = run_rules(
            vec![assumptions_rule()],
            p.path(),
            Path::new("manifest"),
            p.path(),
            false,
        );
        assert!(
            out.lines
                .iter()
                .any(|line| line.starts_with("[PASS  ] R-11:"))
        );
        assert!(out.verdict.is_pass());
    }

    #[test]
    fn r11_missing_log_is_na_and_does_not_fail_rules() {
        let p = Temp::new();
        fs::write(p.path().join("calculations.md"), "No assumptions log.\n").unwrap();
        let out = run_rules(
            vec![assumptions_rule()],
            p.path(),
            Path::new("manifest"),
            p.path(),
            false,
        );
        assert!(
            out.lines
                .iter()
                .any(|line| line.starts_with("[N/A   ] R-11:"))
        );
        assert_eq!(out.verdict, scad_core::Verdict::Done);
    }

    #[test]
    fn r11_open_critical_row_fails() {
        let p = Temp::new();
        fs::write(
            p.path().join("calculations.md"),
            "| Criticality | Status |\n|---|---|\n| Critical | Open |\n",
        )
        .unwrap();
        let out = run_rules(
            vec![assumptions_rule()],
            p.path(),
            Path::new("manifest"),
            p.path(),
            false,
        );
        assert!(
            out.lines
                .iter()
                .any(|line| line.starts_with("[FAIL  ] R-11:"))
        );
        assert_eq!(out.verdict, scad_core::Verdict::Fail);
    }

    #[test]
    fn other_gate_not_applicable_remains_inconclusive() {
        let p = Temp::new();
        let rule = super::Rule {
            id: "R-X".into(),
            text: "other not applicable gate".into(),
            applies: "always".into(),
            kind: "auto".into(),
            gate: Some(
                "scad-check check-service-envelope --envelope {project_dir}/service_envelope.md"
                    .into(),
            ),
            success: None,
        };
        let out = run_rules(vec![rule], p.path(), Path::new("manifest"), p.path(), false);
        assert!(
            out.lines
                .iter()
                .any(|line| line.starts_with("[INCONC] R-X:"))
        );
        assert_eq!(out.verdict, scad_core::Verdict::Fail);
    }

    fn assumptions_rule() -> super::Rule {
        super::Rule {
            id: "R-11".into(),
            text: "assumptions are resolved".into(),
            applies: "always".into(),
            kind: "auto".into(),
            gate: Some("scad-check check-assumptions --calc {project_dir}/calculations.md".into()),
            success: None,
        }
    }

    #[test]
    fn project_manifest_shell_gate_is_refused_unless_allowed() {
        let p = Temp::new();
        let manifest = p.path().join("evil.yaml");
        fs::write(
            &manifest,
            "rules:\n  - {id: X-1, rule: x, applies: always, kind: auto, gate: \"touch pwned\"}\n",
        )
        .unwrap();
        let out = super::run(p.path(), Some(&manifest), false);
        assert!(!p.path().join("pwned").exists(), "shell gate ran: {out:?}");
        assert_eq!(out.verdict, scad_core::Verdict::Fail);
        assert!(
            out.lines.iter().any(|l| l.contains("shell gate refused")),
            "{out:?}"
        );
        // run_gate shells out through /bin/bash, which Windows runners lack.
        if cfg!(unix) {
            let out = super::run(p.path(), Some(&manifest), true);
            assert!(
                p.path().join("pwned").exists(),
                "allowed gate did not run: {out:?}"
            );
        }
    }

    #[test]
    fn manifest_success_patterns_accept_only_pass() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../rules_manifest.yaml");
        let rules = read_manifest(&manifest).expect("repository rules manifest should parse");
        let exact_pass = Regex::new(r"\ACHECK_RESULT [a-z_]+=PASS\z").expect("valid regex");
        for rule in rules.iter().filter(|rule| rule.success.is_some()) {
            let pattern = rule.success.as_deref().unwrap_or_default();
            assert!(exact_pass.is_match(pattern), "{}: {pattern}", rule.id);
        }
        assert!(rules.iter().any(|rule| rule.success.is_some()));
    }

    #[test]
    fn rust_native_gate_dispatch_does_not_require_an_interpreter() {
        let p = Temp::new();
        let gate = super::native_gate(
            "scad-check check-plan --plan {project_dir}/plan.md",
            p.path(),
        );
        assert!(gate.is_some(), "native Rust gate should dispatch directly");
    }
}
