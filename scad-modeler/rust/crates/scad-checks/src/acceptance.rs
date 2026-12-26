use regex::Regex;
use scad_core::{Checked, Outcome, Verdict, num};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const SPEC: &str = "acceptance.json";
const LOCK: &str = "acceptance.lock";
pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[("no-spec", 2), ("no-checks", 2)],
};

fn sha256(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn load_spec(dir: &Path) -> Result<Map<String, Value>, String> {
    let text = fs::read_to_string(dir.join(SPEC)).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let parts = value
        .get("parts")
        .and_then(Value::as_object)
        .filter(|p| !p.is_empty());
    parts.cloned().ok_or_else(|| format!("{SPEC} needs {{\"parts\": {{\"<part>\": {{\"bbox\": [x, y, z], \"through_holes\": N}}}}}}"))
}

/// Approved numbers: bbox is three positive sizes, through_holes a whole count (no silent 0).
fn spec_numbers(parts: &Map<String, Value>) -> Result<(), String> {
    for (name, want) in parts {
        if let Some(bbox) = want.get("bbox") {
            for size in num::finite_array::<3>(bbox, "bbox").map_err(|e| format!("{name}: {e}"))? {
                num::positive(size, "bbox").map_err(|e| format!("{name}: {e}"))?;
            }
        }
        if let Some(holes) = want.get("through_holes")
            && holes.as_u64().is_none()
        {
            return Err(format!(
                "{name}: through_holes must be a whole number >= 0 (got {holes})"
            ));
        }
    }
    Ok(())
}

fn fmt(value: &Value) -> String {
    if let Some(n) = num::produced(value) {
        let mut s = n.to_string();
        if s.ends_with(".0") {
            s.truncate(s.len() - 2);
        }
        s
    } else if let Some(s) = value.as_str() {
        s.to_owned()
    } else {
        value.to_string()
    }
}

fn bbox_re() -> Regex {
    Regex::new(r"(?m)^\s*//\s*EXPECTED_BBOX\s*:\s*\[([^\]]*)\]")
        .unwrap_or_else(|_| Regex::new("a^").unwrap_or_else(|_| unreachable!()))
}
fn holes_re() -> Regex {
    Regex::new(r"(?m)^\s*//\s*EXPECTED_THROUGH_HOLES\s*:\s*(\d+)")
        .unwrap_or_else(|_| Regex::new("a^").unwrap_or_else(|_| unreachable!()))
}

fn approval_quote(lock: &Value) -> Option<&str> {
    lock.get("quote")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|quote| !quote.is_empty())
}

fn status(dir: &Path) -> Outcome {
    let report = |verdict, checksum, approval| {
        Outcome::new(
            verdict,
            vec![
                format!("SPEC_CHECKSUM {checksum}"),
                format!("HUMAN_APPROVAL {approval}"),
            ],
        )
    };
    let hash = match sha256(&dir.join(SPEC)) {
        Ok(hash) => hash,
        Err(_) if !dir.join(SPEC).exists() => {
            return report(
                Verdict::NotApplicable("no-spec".into()),
                "MISSING",
                "NOT_APPLICABLE",
            );
        }
        Err(_) => return report(Verdict::Fail, "UNREADABLE", "UNVERIFIED"),
    };
    let lock = match fs::read(dir.join(LOCK)) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).ok(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return report(Verdict::Done, "UNRECORDED", "WAITING");
        }
        Err(_) => None,
    };
    let Some(lock) = lock else {
        return report(Verdict::Fail, "UNVERIFIED", "UNVERIFIED");
    };
    if lock["sha256"].as_str() != Some(&hash) {
        return report(Verdict::Done, "CHANGED", "WAITING");
    }
    let approval = if approval_quote(&lock).is_some() {
        "APPROVED"
    } else {
        "WAITING"
    };
    report(Verdict::Done, "MATCH", approval)
}

#[allow(clippy::cast_possible_truncation)]
fn check(dir: &Path) -> Outcome {
    let spec_path = dir.join(SPEC);
    let lock_path = dir.join(LOCK);
    if !spec_path.is_file() {
        return Outcome::new(
            Verdict::NotApplicable("no-spec".into()),
            vec![format!("SKIP: acceptance, no {SPEC}")],
        );
    }
    let parts = match load_spec(dir) {
        Ok(p) => p,
        Err(e) => {
            return Outcome::new(
                Verdict::Fail,
                vec![format!("FAIL: acceptance, {SPEC} unreadable: {e}")],
            );
        }
    };
    if let Err(e) = spec_numbers(&parts) {
        return Outcome::new(Verdict::Usage("spec".into()), vec![])
            .with_stderr(vec![format!("ERROR: {SPEC}: {e}")]);
    }
    if !lock_path.is_file() {
        return Outcome::new(
            Verdict::Fail,
            vec![format!(
                "FAIL: acceptance, {SPEC} is not approved (no {LOCK}). Show it to the user; after their yes run: acceptance.py approve --quote \"<their words>\""
            )],
        );
    }
    let lock_text = match fs::read_to_string(&lock_path) {
        Ok(s) => s,
        Err(e) => {
            return Outcome::new(
                Verdict::Fail,
                vec![format!("FAIL: acceptance, {LOCK} unreadable: {e}")],
            );
        }
    };
    let lock: Value = match serde_json::from_str(&lock_text) {
        Ok(v) => v,
        Err(e) => {
            return Outcome::new(
                Verdict::Fail,
                vec![format!("FAIL: acceptance, {LOCK} unreadable: {e}")],
            );
        }
    };
    let hash = match sha256(&spec_path) {
        Ok(h) => h,
        Err(e) => {
            return Outcome::new(
                Verdict::Fail,
                vec![format!("FAIL: acceptance, {SPEC} unreadable: {e}")],
            );
        }
    };
    let quote = approval_quote(&lock).unwrap_or("");
    if lock.get("sha256").and_then(Value::as_str) != Some(&hash) {
        return Outcome::new(
            Verdict::Fail,
            vec![format!(
                "FAIL: acceptance, {SPEC} changed after approval ({}, \"{}\"). Show the user the change and re-approve -- never edit the spec to match a part.",
                lock.get("when").and_then(Value::as_str).unwrap_or("?"),
                quote
            )],
        );
    }
    if quote.is_empty() {
        return Outcome::new(
            Verdict::Fail,
            vec![format!(
                "FAIL: acceptance, {SPEC} checksum matches but human approval is still waiting. Run acceptance approve --quote with the user's own words after they approve."
            )],
        );
    }
    let bbox_re = bbox_re();
    let holes_re = holes_re();
    let mut errors = Vec::new();
    let mut checked = 0usize;
    for (name, want) in &parts {
        let part = dir.join("parts").join(format!("{name}.scad"));
        if !part.is_file() {
            errors.push(format!(
                "{name}: approved in {SPEC} but parts/{name}.scad does not exist"
            ));
            continue;
        }
        let src = fs::read_to_string(&part).unwrap_or_else(|_| {
            String::from_utf8_lossy(&fs::read(&part).unwrap_or_default()).into_owned()
        });
        if let Some(want_bbox) = want.get("bbox") {
            checked += 1;
            let captures = bbox_re.captures(&src);
            let got = captures.as_ref().and_then(|c| c.get(1)).and_then(|m| {
                m.as_str()
                    .split(',')
                    .map(|s| s.trim().parse::<f64>().ok())
                    .collect::<Option<Vec<_>>>()
            });
            let expected = want_bbox.as_array();
            let equal = got.as_ref().is_some_and(|g| g.len() == 3)
                && expected.is_some_and(|e| {
                    e.len() == 3
                        && got.as_ref().is_some_and(|g| {
                            g.iter().zip(e).all(|(a, b)| {
                                num::finite(b, "bbox").is_ok_and(|x| (a - x).abs() <= 1e-9)
                            })
                        })
                });
            if !equal {
                let got_text = got
                    .as_ref()
                    .filter(|g| !g.is_empty())
                    .map(|g| {
                        format!(
                            "[{}]",
                            g.iter()
                                .map(|x| fmt(&Value::from(*x)))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })
                    .unwrap_or_else(|| "not declared".into());
                let expected_text = expected
                    .map(|a| a.iter().map(fmt).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default();
                errors.push(format!(
                    "{name}: EXPECTED_BBOX is {got_text}, approved [{expected_text}]"
                ));
            }
        }
        if let Some(want_holes) = want.get("through_holes") {
            checked += 1;
            let got = holes_re
                .captures(&src)
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<i64>().ok());
            let expected = want_holes.as_i64().unwrap_or(0); // validated by spec_numbers
            if got != Some(expected) {
                errors.push(format!(
                    "{name}: EXPECTED_THROUGH_HOLES is {}, approved {}",
                    got.map_or_else(|| "not declared".into(), |n| n.to_string()),
                    fmt(want_holes)
                ));
            }
        }
    }
    if !errors.is_empty() {
        let mut lines: Vec<String> = errors
            .into_iter()
            .map(|e| format!("FAIL: acceptance, {e}"))
            .collect();
        lines.push("  -> fix the PART to meet the approved numbers, or ask the user to change acceptance.json.".into());
        return Outcome::new(Verdict::Fail, lines);
    }
    let verdict = Checked::new(checked)
        .map_or_else(|| Verdict::NotApplicable("no-checks".into()), Verdict::Pass);
    let lines = if verdict.is_pass() {
        vec![format!(
            "PASS: acceptance, {} part(s) match the approved spec (\"{}\")",
            parts.len(),
            quote
        )]
    } else {
        vec!["NOT CHECKED: acceptance has no declared values to compare".into()]
    };
    Outcome::new(verdict, lines)
}

fn format_utc_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    let days = seconds.div_euclid(86_400);
    let sod = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    )
}

#[allow(clippy::cast_possible_truncation)]
pub fn emit(dir: &Path) -> Outcome {
    let parts = match load_spec(dir) {
        Ok(p) => p,
        Err(e) => {
            return Outcome::new(Verdict::Usage("spec".into()), vec![])
                .with_stderr(vec![format!("ERROR: {e}")]);
        }
    };
    if let Err(e) = spec_numbers(&parts) {
        return Outcome::new(Verdict::Usage("spec".into()), vec![])
            .with_stderr(vec![format!("ERROR: {SPEC}: {e}")]);
    }
    let mut lines = Vec::new();
    for (name, want) in parts {
        lines.push(format!("parts/{name}.scad:"));
        if let Some(bbox) = want.get("bbox").and_then(Value::as_array) {
            lines.push(format!(
                "// EXPECTED_BBOX: [{}]",
                bbox.iter().map(fmt).collect::<Vec<_>>().join(", ")
            ));
        }
        if let Some(holes) = want.get("through_holes") {
            let n = holes.as_i64().unwrap_or(0); // validated by spec_numbers
            lines.push(format!("// EXPECTED_THROUGH_HOLES: {n}"));
        }
    }
    Outcome::new(Verdict::Done, lines)
}

pub fn approve(dir: &Path, quote: Option<&str>) -> Outcome {
    let spec = dir.join(SPEC);
    if !spec.is_file() {
        return Outcome::new(Verdict::Usage("no-spec".into()), vec![]).with_stderr(vec![format!(
            "ERROR: no {SPEC} in {}",
            dir.canonicalize()
                .unwrap_or_else(|_| dir.to_path_buf())
                .display()
        )]);
    }
    if let Err(e) = load_spec(dir).and_then(|parts| spec_numbers(&parts)) {
        return Outcome::new(Verdict::Usage("spec".into()), vec![])
            .with_stderr(vec![format!("ERROR: {e}")]);
    }
    let quote = quote.unwrap_or("").trim();
    if quote.is_empty() {
        return Outcome::new(Verdict::Usage("quote".into()), vec![]).with_stderr(vec![
            "ERROR: approve needs --quote \"<the user's own words>\"; the stop hook checks it"
                .into(),
        ]);
    }
    let hash = match sha256(&spec) {
        Ok(h) => h,
        Err(e) => {
            return Outcome::new(Verdict::Usage("read".into()), vec![])
                .with_stderr(vec![format!("ERROR: {e}")]);
        }
    };
    let when = format_utc_now();
    let body = format!(
        "{{\n \"sha256\": {},\n \"quote\": {},\n \"when\": {}\n}}\n",
        serde_json::to_string(&hash).unwrap_or_default(),
        serde_json::to_string(quote).unwrap_or_default(),
        serde_json::to_string(&when).unwrap_or_default()
    );
    let tmp = dir.join(format!("{LOCK}.tmp"));
    if let Err(e) = fs::write(&tmp, body) {
        return Outcome::new(Verdict::Usage("write".into()), vec![])
            .with_stderr(vec![format!("ERROR: {e}")]);
    }
    if let Err(e) = fs::rename(&tmp, dir.join(LOCK)) {
        return Outcome::new(Verdict::Usage("write".into()), vec![])
            .with_stderr(vec![format!("ERROR: {e}")]);
    }
    Outcome::new(
        Verdict::Done,
        vec![format!("approved {SPEC} ({}): \"{quote}\"", &hash[..12])],
    )
}

pub fn run(command: &str, dir: &Path, quote: Option<&str>) -> Outcome {
    match command {
        "check" => check(dir),
        "status" => status(dir),
        "emit" => emit(dir),
        "approve" => approve(dir, quote),
        _ => Outcome::new(Verdict::Usage("command".into()), vec![])
            .with_stderr(vec!["invalid command".into()]),
    }
}

#[cfg(test)]
mod tests {
    use super::{LOCK, SPEC, run, status};
    use scad_core::{Checked, Verdict};
    use std::fs;

    fn fresh_dir(label: &str) -> std::path::PathBuf {
        let nonce = scad_core::unique_suffix();
        let dir = std::env::temp_dir().join(format!(
            "scad-acceptance-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(dir.join("parts")).unwrap_or_else(|e| panic!("temp dir: {e}"));
        dir
    }

    #[test]
    fn check_skips_absent_spec_then_checks_approved_values_and_hash() {
        let dir = fresh_dir("check");
        assert_eq!(
            run("check", &dir, None).verdict,
            Verdict::NotApplicable("no-spec".into())
        );
        fs::write(
            dir.join("acceptance.json"),
            r#"{"parts":{"plate":{"bbox":[20,10,5],"through_holes":0}}}"#,
        )
        .unwrap_or_else(|e| panic!("spec write: {e}"));
        fs::write(
            dir.join("parts/plate.scad"),
            "// EXPECTED_BBOX: [20, 10, 5]\n// EXPECTED_THROUGH_HOLES: 0\n",
        )
        .unwrap_or_else(|e| panic!("part write: {e}"));
        assert_eq!(run("check", &dir, None).verdict, Verdict::Fail);
        assert_eq!(
            run("approve", &dir, Some("approved by user")).verdict,
            Verdict::Done
        );
        assert_eq!(
            run("check", &dir, None).verdict,
            Verdict::Pass(Checked::new(2).unwrap())
        );
        fs::write(
            dir.join("parts/plate.scad"),
            "// EXPECTED_BBOX: [20, 10, 3]\n// EXPECTED_THROUGH_HOLES: 0\n",
        )
        .unwrap_or_else(|e| panic!("part rewrite: {e}"));
        assert_eq!(run("check", &dir, None).verdict, Verdict::Fail);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn status_distinguishes_missing_lock_from_unreadable_lock() {
        let dir = fresh_dir("status-lock-read-errors");
        fs::write(dir.join(SPEC), "{}").unwrap();
        assert_eq!(status(&dir).verdict, Verdict::Done);

        // A directory at the lock path exists, but cannot be read as a lock file.
        fs::create_dir(dir.join(LOCK)).unwrap();
        assert_eq!(status(&dir).verdict, Verdict::Fail);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn approved_parts_without_expected_values_are_not_checked() {
        let dir = fresh_dir("no-checks");
        fs::write(dir.join("acceptance.json"), r#"{"parts":{"plate":{}}}"#).unwrap();
        fs::write(dir.join("parts/plate.scad"), "cube([1, 1, 1]);\n").unwrap();
        assert_eq!(
            run("approve", &dir, Some("approved by user")).verdict,
            Verdict::Done
        );
        let outcome = run("check", &dir, None);
        assert_eq!(outcome.verdict, Verdict::NotApplicable("no-checks".into()));
        assert!(outcome.lines.iter().all(|line| !line.starts_with("PASS:")));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn matching_checksum_alone_does_not_confer_approval() {
        let dir = fresh_dir("status");
        let spec = dir.join("acceptance.json");
        let body = r#"{"parts":{"plate":{"bbox":[20,10,5],"through_holes":0}}}"#;
        fs::write(&spec, body).unwrap();
        let lock = dir.join("acceptance.lock");
        fs::write(
            &lock,
            serde_json::json!({"sha256": super::sha256(&spec).unwrap()}).to_string(),
        )
        .unwrap();
        assert_eq!(
            run("status", &dir, None).lines,
            ["SPEC_CHECKSUM MATCH", "HUMAN_APPROVAL WAITING"]
        );
        assert_eq!(run("check", &dir, None).verdict, Verdict::Fail);
        assert_eq!(
            run("approve", &dir, Some("approved by user")).verdict,
            Verdict::Done
        );
        assert_eq!(
            run("status", &dir, None).lines,
            ["SPEC_CHECKSUM MATCH", "HUMAN_APPROVAL APPROVED"]
        );
        fs::write(&spec, format!("{body}\n")).unwrap();
        assert_eq!(
            run("status", &dir, None).lines,
            ["SPEC_CHECKSUM CHANGED", "HUMAN_APPROVAL WAITING"]
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn emit_matches_approved_declarations() {
        let dir = fresh_dir("emit");
        fs::write(
            dir.join("acceptance.json"),
            r#"{"parts":{"plate":{"bbox":[20,10,5],"through_holes":0}}}"#,
        )
        .unwrap_or_else(|e| panic!("spec write: {e}"));
        let output = run("emit", &dir, None);
        assert_eq!(
            output.lines,
            vec![
                "parts/plate.scad:",
                "// EXPECTED_BBOX: [20, 10, 5]",
                "// EXPECTED_THROUGH_HOLES: 0"
            ]
        );
        let _ = fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
#[test]
fn unknown_acceptance_action_is_a_usage_error() {
    let result = run("unknown-fixture-action", Path::new("."), None);
    assert!(matches!(result.verdict, Verdict::Usage(_)));
}
