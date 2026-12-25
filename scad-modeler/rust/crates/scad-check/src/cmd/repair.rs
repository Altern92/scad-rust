//! Propose fit repairs in a disposable copy of a project.
use crate::output::CliOutput;
use clap::Args;
use serde_json::{Value, json};
#[cfg(test)]
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Args)]
pub(crate) struct Repair {
    project: PathBuf,
    #[arg(long, default_value_t = 2, value_parser = parse_tries)]
    max_tries: usize,
}
fn parse_tries(s: &str) -> Result<usize, String> {
    let n: usize = s.parse().map_err(|_| "expected 1 or 2".to_owned())?;
    if (1..=2).contains(&n) {
        Ok(n)
    } else {
        Err("expected 1 or 2".into())
    }
}

#[derive(Clone, Debug)]
struct Run {
    records: Vec<Value>,
    checks: Vec<(String, String)>,
}
fn validate(dir: &Path) -> Run {
    let out = scad_checks::validate::run(dir, None);
    let checks = out
        .lines
        .iter()
        .filter_map(|line| line.strip_prefix("CHECK_RESULT "))
        .filter_map(|s| s.split_once('=').map(|(a, b)| (a.to_owned(), b.to_owned())))
        .collect();
    let records = out
        .json
        .as_ref()
        .and_then(|v| v.get("records"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Run { records, checks }
}

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> std::io::Result<Self> {
        let p = std::env::temp_dir().join(format!(
            "scad-repair-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p)?;
        Ok(Self(p))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let dst = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &dst)?
        } else if e.file_type()?.is_file() {
            fs::copy(e.path(), dst)?;
        }
    }
    Ok(())
}
fn protected(root: &Path, p: &str) -> bool {
    let lock = root.join("limits.lock");
    if fs::read_to_string(lock).is_ok_and(|s| s.contains(p)) {
        return true;
    }
    fn locked(v: &Value, parameter: &str) -> bool {
        match v {
            Value::Object(object) => {
                (object.get("locked").and_then(Value::as_bool) == Some(true)
                    && serde_json::to_string(v).is_ok_and(|s| s.contains(parameter)))
                    || object.values().any(|child| locked(child, parameter))
            }
            Value::Array(values) => values.iter().any(|child| locked(child, parameter)),
            _ => false,
        }
    }
    fn walk(dir: &Path, parameter: &str) -> bool {
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        entries.flatten().any(|entry| {
            let path = entry.path();
            if entry.file_type().is_ok_and(|ty| ty.is_dir()) {
                return walk(&path, parameter);
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            (name.contains("requirement") || name == "tests.json")
                && fs::read(path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .is_some_and(|value| locked(&value, parameter))
        })
    }
    walk(root, p)
}
fn guarded_files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&path, root, out)
            } else {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if (name == "limits.lock" || name.contains("requirement") || name == "tests.json")
                    && let Ok(bytes) = fs::read(&path)
                    && let Ok(rel) = path.strip_prefix(root)
                {
                    out.push((rel.to_path_buf(), bytes))
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
#[cfg(test)]
fn project_hashes(root: &Path) -> Vec<(PathBuf, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(PathBuf, String)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&path, root, out)
            } else if let Ok(bytes) = fs::read(&path)
                && let Ok(relative) = path.strip_prefix(root)
            {
                out.push((
                    relative.to_path_buf(),
                    format!("{:x}", Sha256::digest(bytes)),
                ))
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
fn literal_span(src: &str, name: &str) -> Option<(usize, usize)> {
    for (start, line) in src
        .match_indices('\n')
        .map(|(i, _)| (i + 1, &src[i + 1..]))
        .chain(std::iter::once((0, src)))
    {
        let t = line.trim_start();
        if t.starts_with("//") {
            continue;
        }
        let lead = line.len() - t.len();
        if let Some(rest) = t
            .strip_prefix(name)
            .filter(|r| r.starts_with(char::is_whitespace))
        {
            let r = rest.trim_start();
            if let Some(r) = r.strip_prefix('=') {
                let r = r.trim_start();
                let n = r
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                    .count();
                if n > 0 && r[n..].trim_start().starts_with(';') {
                    let eq = t.find('=')? + 1;
                    let ws = t[eq..].len() - t[eq..].trim_start().len();
                    let a = start + lead + eq + ws;
                    return Some((a, a + n));
                }
            }
        }
    }
    None
}
fn rank(v: &str) -> usize {
    match v {
        "PASS" => 0,
        "ADVISORY" => 1,
        "SKIP" => 2,
        "INCONCLUSIVE" => 3,
        "FAIL" => 4,
        _ => 3,
    }
}
fn worse(before: &[(String, String)], after: &[(String, String)]) -> Option<String> {
    for (name, old) in before {
        let new = after
            .iter()
            .find(|x| x.0 == *name)
            .map(|x| x.1.as_str())
            .unwrap_or("SKIP");
        if rank(new) > rank(old) {
            return Some(name.clone());
        }
    }
    after
        .iter()
        .find(|(n, v)| *v == "FAIL" && !before.iter().any(|(b, _)| b == n))
        .map(|x| x.0.clone())
}
fn new_fail_record(before: &[Value], after: &[Value]) -> Option<String> {
    after
        .iter()
        .find(|r| r["verdict"] == "FAIL" && !before.iter().any(|old| old["id"] == r["id"]))
        .and_then(|r| r.get("check").and_then(Value::as_str))
        .map(str::to_owned)
}
fn fit_failures(records: &[Value]) -> Vec<&Value> {
    records
        .iter()
        .filter(|r| {
            r.get("check").and_then(Value::as_str) == Some("fits")
                && r.get("verdict").and_then(Value::as_str) == Some("FAIL")
                && r.get("parametric")
                    .and_then(|p| p.get("parameter"))
                    .is_some()
        })
        .collect()
}
fn candidate(p: &Value) -> Option<(String, f64, f64, f64, f64)> {
    let para = p.get("parametric")?;
    let name = para.get("parameter")?.as_str()?.to_owned();
    let from = scad_core::num::produced(para.get("value")?)?;
    let a = para.get("allowed")?;
    let lo = scad_core::num::produced(a.get("lo")?)?;
    let hi = scad_core::num::produced(a.get("hi")?)?;
    if hi <= lo {
        return None;
    }
    Some((name, from, inward(from, lo, hi), lo, hi))
}

/// The point of [lo, hi] nearest to `from`, moved inward by 10 % of the width (never on the boundary).
fn inward(from: f64, lo: f64, hi: f64) -> f64 {
    let width = hi - lo;
    if from < lo || (from <= hi && from - lo < hi - from) {
        lo + width * 0.1
    } else {
        hi - width * 0.1
    }
}

/// Next allowed range from two runs, each (value, allowed lo, allowed hi). check_fits centres the range at
/// value + (want - clearance) / gain, so d = centre - value changes with the value at the rate -measured/declared
/// gain: a straight line through the two d's finds where d = 0, and the declared gain cancels out.
fn secant(first: (f64, f64, f64), second: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
    let d = |(value, lo, hi): (f64, f64, f64)| (lo + hi) / 2.0 - value;
    let (d0, d1, dv) = (d(first), d(second), second.0 - first.0);
    if (d1 - d0).abs() < 1e-12 || dv.abs() < 1e-12 {
        return None;
    }
    let centre = second.0 - d1 * dv / (d1 - d0);
    let half = (second.2 - second.1) / 2.0 * (dv / (d1 - d0)).abs();
    let (lo, hi) = (centre - half, centre + half);
    (centre.is_finite() && half.is_finite() && half > 0.0)
        .then(|| (inward(second.0, lo, hi), lo, hi))
}

fn repair_with<F: Fn(&Path) -> Run>(project: &Path, max: usize, run: F) -> CliOutput {
    let scratch = match Temp::new() {
        Ok(x) => x,
        Err(e) => return failure(2, format!("ERROR: scratch directory: {e}")),
    };
    if let Err(e) = copy_tree(project, &scratch.0) {
        return failure(2, format!("ERROR: copy project: {e}"));
    }
    let original = run(&scratch.0);
    if original.checks.is_empty() {
        return failure(2, "ERROR: validate produced no CHECK_RESULT records".into());
    }
    let mut before = original;
    let mut repair_data = Vec::new();
    let fits = fit_failures(&before.records)
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    for fit in fits {
        let (param, from, to, lo, hi) = match candidate(&fit) {
            Some(v) => v,
            None => {
                repair_data.push(json!({"param":fit["parametric"]["parameter"],"accepted":false,"tries":0,"reason":"not repairable: no allowed range; declare \"gain\" or run with measured gain"}));
                continue;
            }
        };
        if protected(project, &param) {
            repair_data.push(json!({"param":param,"from":from,"to":null,"allowed":{"lo":lo,"hi":hi},"tries":0,"accepted":false,"reason":"not repairable: parameter is protected"}));
            continue;
        }
        let params = scratch.0.join("params.scad");
        let src = fs::read_to_string(&params).unwrap_or_default();
        if scad_checks::check_sensitivity::value_of(&param, &src, &[]).is_none()
            || literal_span(&src, &param).is_none()
        {
            repair_data.push(json!({"param":param,"tries":0,"accepted":false,"reason":"not repairable: parameter is not a plain numeric assignment in params.scad"}));
            continue;
        }
        let Some(span) = literal_span(&src, &param) else {
            continue;
        };
        let mut changed = src.clone();
        changed.replace_range(span.0..span.1, &format!("{to:.6}"));
        if fs::write(&params, &changed).is_err() {
            continue;
        }
        let guards = guarded_files(&scratch.0);
        let mut after = run(&scratch.0);
        let mut guards_unchanged = guards == guarded_files(&scratch.0);
        let is_still_failing = |records: &[Value]| {
            fit_failures(records).iter().any(|r| {
                r.get("id") == fit.get("id")
                    || r.get("parametric").and_then(|p| p.get("parameter"))
                        == Some(&Value::String(param.clone()))
            })
        };
        let mut final_to = to;
        let mut tries = 1;
        let mut worsened = worse(&before.checks, &after.checks)
            .or_else(|| new_fail_record(&before.records, &after.records));
        let mut still = is_still_failing(&after.records);
        if (worsened.is_some() || still || !guards_unchanged) && max > 1 {
            // Second try from two real renders (secant): a wrong declared gain cancels out, so it is never a retry
            // from the declared gain alone. Without a second failing fit record there is nothing to measure.
            if let Some(second) = fit_failures(&after.records)
                .into_iter()
                .find(|r| r.get("id") == fit.get("id") || r["parametric"]["parameter"] == param)
                && let Some((_, v1, _, lo1, hi1)) = candidate(second)
                && let Some((secant_to, _, _)) = secant((from, lo, hi), (v1, lo1, hi1))
                && (secant_to - final_to).abs() > f64::EPSILON
            {
                let mut secant = changed.clone();
                if let Some(range) = literal_span(&secant, &param) {
                    secant.replace_range(range.0..range.1, &format!("{secant_to:.6}"));
                    if fs::write(&params, &secant).is_ok() {
                        tries = 2;
                        after = run(&scratch.0);
                        guards_unchanged = guards == guarded_files(&scratch.0);
                        final_to = secant_to;
                        worsened = worse(&before.checks, &after.checks)
                            .or_else(|| new_fail_record(&before.records, &after.records));
                        still = is_still_failing(&after.records);
                        changed = secant;
                    }
                }
            }
        }
        let accepted = worsened.is_none() && !still && guards_unchanged;
        // A rejected proposal must not leak into the next fit's runs.
        if !accepted && fs::write(&params, &src).is_err() {
            return failure(2, "ERROR: could not restore the scratch params.scad".into());
        }
        let reason = if accepted {
            "accepted".to_owned()
        } else if let Some(c) = worsened {
            format!("rejected: {c} got worse")
        } else if !guards_unchanged {
            "rejected: limits.lock or requirement files changed".to_owned()
        } else {
            "rejected: target fit still fails".to_owned()
        };
        let diff = format!(
            "--- a/params.scad\n+++ b/params.scad\n@@\n-{}\n+{}",
            src.lines().find(|l| l.contains(&param)).unwrap_or(""),
            changed.lines().find(|l| l.contains(&param)).unwrap_or("")
        );
        let mut data = json!({"param":param,"from":from,"to":final_to,"allowed":{"lo":lo,"hi":hi},"tries":tries,"accepted":accepted,"reason":reason,"checks_before":before.checks,"checks_after":after.checks,"diff":diff});
        if accepted {
            before = after;
        }
        repair_data.push(data.take());
    }
    let mut lines = Vec::new();
    for item in &repair_data {
        if item["accepted"] == true {
            lines.push(format!("PROPOSED: {} {:.2} -> {:.2} (allowed {:.2}..{:.2}); validate after: all checks same or better",item["param"].as_str().unwrap_or("?"),scad_core::num::produced(&item["from"]).unwrap_or(0.),scad_core::num::produced(&item["to"]).unwrap_or(0.),scad_core::num::produced(&item["allowed"]["lo"]).unwrap_or(0.),scad_core::num::produced(&item["allowed"]["hi"]).unwrap_or(0.)));
        } else {
            lines.push(format!(
                "{}: {}",
                item["param"].as_str().unwrap_or("fit"),
                item["reason"].as_str().unwrap_or("rejected")
            ));
        }
        if let Some(diff) = item["diff"].as_str() {
            lines.push(diff.to_owned());
        }
    }
    let failed = repair_data.iter().any(|x| {
        x["accepted"] == false
            && !x["reason"]
                .as_str()
                .unwrap_or("")
                .starts_with("not repairable:")
    });
    let failed = failed
        || repair_data.iter().any(|x| {
            x["reason"]
                .as_str()
                .is_some_and(|s| s.starts_with("not repairable:"))
        });
    CliOutput {
        stdout: format!("{}\n", lines.join("\n")),
        exit_code: if failed { 3 } else { 0 },
        verdict: if failed {
            (&scad_core::Verdict::Fail).into()
        } else {
            (&scad_core::Checked::new(repair_data.len())
                .map_or(scad_core::Verdict::Done, scad_core::Verdict::Passed))
                .into()
        },
        data: Some(json!({"repair":repair_data})),
        ..Default::default()
    }
}
fn failure(code: i32, msg: String) -> CliOutput {
    CliOutput {
        stderr: format!("{msg}\n"),
        exit_code: code,
        ..Default::default()
    }
}
impl Repair {
    pub(crate) fn run(self) -> CliOutput {
        repair_with(&self.project, self.max_tries, validate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    #[test]
    fn inward_candidate_is_not_boundary() {
        let x = candidate(
            &json!({"parametric":{"parameter":"gap","value":0.0,"allowed":{"lo":0.25,"hi":0.4}}}),
        )
        .unwrap();
        assert!((x.2 - 0.265).abs() < 1e-9);
    }
    #[test]
    fn verdict_order_detects_new_failure() {
        assert_eq!(
            worse(
                &[("x".into(), "PASS".into())],
                &[("x".into(), "FAIL".into())]
            ),
            Some("x".into())
        );
    }
    fn record(allowed: bool) -> Value {
        let mut r = json!({"id":"fit:lid:base","check":"fits","verdict":"FAIL","parametric":{"parameter":"gap","value":0.2,"dependent_parts":["lid","base"]}});
        if allowed {
            r["parametric"]["allowed"] = json!({"lo":0.25,"hi":0.40});
        }
        r
    }
    fn project() -> Temp {
        let t = Temp::new().unwrap();
        fs::write(t.0.join("params.scad"), "gap = 0.20;\nother = 3;\n").unwrap();
        t
    }
    #[test]
    fn fake_validation_accepts_fit_and_changes_only_one_assignment() {
        let p = project();
        let hashes = fs::read(p.0.join("params.scad")).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let output = repair_with(&p.0, 1, move |dir| {
            c.fetch_add(1, Ordering::SeqCst);
            let value = scad_checks::check_sensitivity::value_of(
                "gap",
                &fs::read_to_string(dir.join("params.scad")).unwrap(),
                &[],
            )
            .unwrap();
            Run {
                records: if value < 0.25 {
                    vec![record(true)]
                } else {
                    vec![]
                },
                checks: vec![
                    (
                        "fits".into(),
                        if value < 0.25 { "FAIL" } else { "PASS" }.into(),
                    ),
                    ("limits".into(), "PASS".into()),
                ],
            }
        });
        assert_eq!(output.exit_code, 0);
        assert_eq!(
            output.verdict,
            (&scad_core::Verdict::Passed(scad_core::Checked::new(1).unwrap())).into()
        );
        assert_eq!(output.verdict.checked(), Some(1));
        assert_eq!(output.data.unwrap()["repair"][0]["accepted"], true);
        assert!(output.stdout.contains("--- a/params.scad"));
        assert!(output.stdout.contains("+gap = 0.265000;"));
        let contents = fs::read_to_string(p.0.join("params.scad")).unwrap();
        assert!(contents.contains("gap = 0.20;"));
        assert!(contents.contains("other = 3;"));
        assert_eq!(hashes, fs::read(p.0.join("params.scad")).unwrap());
    }
    #[test]
    fn wrong_declared_gain_is_corrected_by_a_secant_from_two_renders() {
        // True clearance is 2 * gap (hole d + 2 * gap) but the fit declares gain 1, as check_fits reports it:
        // allowed = gap + (want - clearance) / 1 +- tol. The first proposal misses; the second must not.
        let p = Temp::new().unwrap();
        fs::write(p.0.join("params.scad"), "gap = 0.02;\n").unwrap();
        let output = repair_with(&p.0, 2, |dir| {
            let gap = scad_checks::check_sensitivity::value_of(
                "gap",
                &fs::read_to_string(dir.join("params.scad")).unwrap(),
                &[],
            )
            .unwrap();
            let (want, tol, clearance) = (0.2, 0.05, 2.0 * gap);
            let fail = (clearance - want).abs() > tol;
            let centre = gap + (want - clearance);
            Run {
                records: if fail {
                    vec![
                        json!({"id":"fit:peg:hole","check":"fits","verdict":"FAIL","parametric":{"parameter":"gap","value":gap,"allowed":{"lo":centre - tol,"hi":centre + tol}}}),
                    ]
                } else {
                    vec![]
                },
                checks: vec![("fits".into(), if fail { "FAIL" } else { "PASS" }.into())],
            }
        });
        let repair = &output.data.unwrap()["repair"][0];
        assert_eq!(repair["accepted"], true, "{}", output.stdout);
        assert_eq!(repair["tries"], 2);
        let to = scad_core::num::produced(&repair["to"]).unwrap();
        assert!((0.075..=0.125).contains(&to), "{to}");
        assert_eq!(output.exit_code, 0);
    }
    #[test]
    fn secant_needs_two_distinct_measurements() {
        assert!(secant((0.1, 0.0, 0.2), (0.1, 0.0, 0.2)).is_none());
        // Same distance to the range at two values: no information about the gain.
        assert!(secant((0.1, 0.2, 0.3), (0.2, 0.3, 0.4)).is_none());
    }
    #[test]
    fn fake_validation_rejects_worse_check_by_name() {
        let p = project();
        let output = repair_with(&p.0, 1, |dir| {
            let v = scad_checks::check_sensitivity::value_of(
                "gap",
                &fs::read_to_string(dir.join("params.scad")).unwrap(),
                &[],
            )
            .unwrap();
            Run {
                records: vec![record(true)],
                checks: vec![
                    ("fits".into(), if v < 0.25 { "FAIL" } else { "PASS" }.into()),
                    (
                        "dimensions".into(),
                        if v < 0.25 { "PASS" } else { "FAIL" }.into(),
                    ),
                ],
            }
        });
        assert_eq!(output.exit_code, 3);
        assert!(output.stdout.contains("rejected: dimensions got worse"));
    }
    #[test]
    fn rejected_proposal_is_undone_before_the_next_fit_is_tried() {
        let p = project();
        let output = repair_with(&p.0, 1, |dir| {
            let src = fs::read_to_string(dir.join("params.scad")).unwrap();
            let gap = scad_checks::check_sensitivity::value_of("gap", &src, &[]).unwrap();
            let other = scad_checks::check_sensitivity::value_of("other", &src, &[]).unwrap();
            let mut records = vec![record(true)];
            if other < 4.0 {
                records.push(json!({"id":"fit:pin:hole","check":"fits","verdict":"FAIL","parametric":{"parameter":"other","value":other,"allowed":{"lo":4.0,"hi":6.0}}}));
            }
            Run {
                records,
                checks: vec![
                    ("fits".into(), "FAIL".into()),
                    // gap >= 0.25 breaks dimensions, so the gap proposal is rejected.
                    (
                        "dimensions".into(),
                        if gap < 0.25 { "PASS" } else { "FAIL" }.into(),
                    ),
                ],
            }
        });
        let data = output.data.unwrap();
        assert_eq!(data["repair"][0]["param"], "gap");
        assert_eq!(data["repair"][0]["accepted"], false);
        assert_eq!(data["repair"][1]["param"], "other");
        assert_eq!(data["repair"][1]["accepted"], true, "{data:#}");
    }
    #[test]
    fn protected_parameter_is_not_validated() {
        let p = project();
        fs::write(p.0.join("limits.lock"), "{\"parameter\":\"gap\"}").unwrap();
        let n = Arc::new(AtomicUsize::new(0));
        let c = n.clone();
        let out = repair_with(&p.0, 1, move |_| {
            c.fetch_add(1, Ordering::SeqCst);
            Run {
                records: vec![record(true)],
                checks: vec![("fits".into(), "FAIL".into())],
            }
        });
        assert_eq!(n.load(Ordering::SeqCst), 1);
        assert!(
            out.stdout
                .contains("not repairable: parameter is protected")
        );
    }
    #[test]
    fn locked_requirement_protects_parameter() {
        let p = project();
        fs::write(
            p.0.join("requirements.json"),
            r#"{"requirements":[{"locked":true,"parameter":"gap"}]}"#,
        )
        .unwrap();
        assert!(protected(&p.0, "gap"));
    }
    #[test]
    fn missing_allowed_range_reports_gain_hint() {
        let p = project();
        let out = repair_with(&p.0, 1, |_| Run {
            records: vec![record(false)],
            checks: vec![("fits".into(), "FAIL".into())],
        });
        assert!(
            out.stdout
                .contains("declare \"gain\" or run with measured gain")
        );
    }
    #[test]
    fn project_files_are_unchanged_after_repair() {
        let p = project();
        let before = project_hashes(&p.0);
        let _ = repair_with(&p.0, 1, |dir| {
            let v = scad_checks::check_sensitivity::value_of(
                "gap",
                &fs::read_to_string(dir.join("params.scad")).unwrap(),
                &[],
            )
            .unwrap();
            Run {
                records: if v < 0.25 { vec![record(true)] } else { vec![] },
                checks: vec![("fits".into(), if v < 0.25 { "FAIL" } else { "PASS" }.into())],
            }
        });
        assert_eq!(project_hashes(&p.0), before);
    }
}
