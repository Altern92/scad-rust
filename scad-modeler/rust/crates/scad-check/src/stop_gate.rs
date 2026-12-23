//! Claude Code Stop hook. This deliberately fails open: hook errors must never
//! prevent a session from ending.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const EDIT_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit"];

pub fn run() -> String {
    match run_inner() {
        Ok(Some(reason)) => format!(
            "{}\n",
            serde_json::json!({"decision":"block", "reason":reason})
        ),
        _ => String::new(),
    }
}

fn run_inner() -> Result<Option<String>, Box<dyn std::error::Error>> {
    if env::var("SCAD_STOP_GATE").ok().as_deref() == Some("0") {
        return Ok(None);
    }
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let hook: Value = serde_json::from_str(&input)?;
    if hook.get("stop_hook_active").and_then(Value::as_bool) == Some(true) {
        return Ok(None);
    }
    let cwd = hook
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or(env::current_dir()?);
    let transcript = hook
        .get("transcript_path")
        .and_then(Value::as_str)
        .ok_or("missing transcript_path")?;
    let records = read_records(Path::new(transcript))?;
    let edited = edited_paths(&records, &cwd);

    let forged: Vec<_> = tool_written_paths(&records, &cwd, true)
        .into_iter()
        .filter(|p| p.is_file() && !is_fixture(p))
        .collect();
    if !forged.is_empty() {
        return Ok(Some(format!(
            "SCAD stop gate: this session wrote a validation receipt itself:\n{}\nOnly validate_scad.sh writes build/.validation_state.json. Delete it and run validate_scad.sh --all.",
            forged
                .iter()
                .map(|p| format!("- {}", display_path(p)))
                .collect::<Vec<_>>()
                .join("\n")
        )));
    }

    // P28: signing or reading the machine key by hand weakens provenance for a
    // receipt. Only check this on a touched project, matching the pinned hook.
    if edited.iter().any(|p| project_root(p).is_some()) {
        let touched = signer_touched(&records);
        if !touched.is_empty() {
            return Ok(Some(format!(
                "SCAD stop gate: this session read the receipt key or ran the receipt signer by hand:\n{}\nOnly validate_scad.sh signs build/.validation_state.json. Delete the receipt and run validate_scad.sh --all.",
                touched
                    .iter()
                    .map(|t| format!("- {t}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            )));
        }
    }

    let unsigned = unsigned_receipts(&edited);
    if !unsigned.is_empty() {
        let mut lines = unsigned
            .iter()
            .map(|p| format!("- {}", display_path(p)))
            .collect::<Vec<_>>();
        for p in &edited {
            if p.is_file()
                && let Some(root) = project_root(p)
            {
                let state = root.join("build/.validation_state.json");
                if unsigned.contains(&state) {
                    lines.push(format!(
                        "  run: {}",
                        if p.extension().and_then(|x| x.to_str()) == Some("scad") {
                            command_for(p)
                        } else {
                            cmd_all(p)
                        }
                    ));
                }
            }
        }
        return Ok(Some(format!(
            "SCAD stop gate: this receipt is not signed by validate_scad.sh on this machine (made by hand, changed after the run, or from before 2026-11-29):\n{}\nRun it, then report its CHECK_RESULT and COVERAGE lines to the user.",
            lines.join("\n")
        )));
    }

    let bad_locks = unquoted_approvals(&records, &cwd, &edited);
    if !bad_locks.is_empty() {
        return Ok(Some(format!(
            "SCAD stop gate: acceptance.lock / limits.lock was approved with words that are in no user message of this session:\n{}\nOnly the user approves acceptance numbers and limits. Show them the numbers, wait for their answer, and run approve --quote with one whole message (or one whole line) they typed, at least {} characters.",
            bad_locks
                .iter()
                .map(|p| format!("- {}", display_path(p)))
                .collect::<Vec<_>>()
                .join("\n"),
            scad_core::MIN_QUOTE
        )));
    }

    let mut stale = Vec::new();
    for p in &edited {
        if (p.extension().and_then(|x| x.to_str()) == Some("scad") || is_native_step_part(p))
            && if p.is_file() {
                !validated(p)
            } else {
                removed_assembly_source(p)
            }
        {
            stale.push(p.clone());
        }
    }
    for p in stale_declarations(&edited) {
        if !stale.contains(&p) {
            stale.push(p);
        }
    }
    if stale.is_empty() {
        return Ok(None);
    }
    let lines = stale
        .iter()
        .map(|p| {
            let command = if p.extension().and_then(|x| x.to_str()) == Some("scad") {
                command_for(p)
            } else {
                cmd_all(p)
            };
            format!("- {}\n  run: {}", display_path(p), command)
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Some(format!(
        "SCAD stop gate: these model or declaration files changed after their last validate_scad.sh run (no matching sha256 in build/.validation_state.json):\n{lines}\nRun it, then report its CHECK_RESULT and COVERAGE lines to the user. If it cannot run (CHECK_RESULT env=FAIL), say so plainly and do not call the part done."
    )))
}

fn read_records(path: &Path) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let text = String::from_utf8_lossy(&fs::read(path)?).into_owned();
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}
fn norm(s: &str) -> String {
    let words = s
        .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    caseless::default_case_fold_str(&words)
}
fn canonical(path: PathBuf) -> PathBuf {
    fs::canonicalize(&path).unwrap_or(path)
}
fn is_fixture(path: &Path) -> bool {
    path.to_string_lossy()
        .replace('\\', "/")
        .contains("/tests/fixtures/")
}
fn is_native_step_part(path: &Path) -> bool {
    scad_checks::validate::is_step_source(path)
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|parent| parent == "parts")
}
fn resolve(cwd: &Path, path: &str) -> PathBuf {
    let expanded = if path == "~" {
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_default()
    } else if let Some(rest) = path.strip_prefix("~/") {
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(rest)
    } else {
        PathBuf::from(path)
    };
    canonical(if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    })
}
fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}
fn content_blocks(record: &Value) -> &[Value] {
    record
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
fn tool_written_paths(records: &[Value], cwd: &Path, receipt_only: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for record in records {
        for block in content_blocks(record) {
            if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                continue;
            }
            let name = field(block, "name");
            let input = block.get("input").unwrap_or(&Value::Null);
            let mut candidates = Vec::new();
            if EDIT_TOOLS.contains(&name) {
                candidates.push(field(input, "file_path").to_string());
            } else if name == "Bash" {
                let command = field(input, "command");
                if receipt_only {
                    let words = shell_tokens(command);
                    for (i, w) in words.iter().enumerate() {
                        if w == ">"
                            && let Some(target) = words
                                .get(i + 1)
                                .filter(|s| s.ends_with(".validation_state.json"))
                        {
                            candidates.push(target.clone());
                        }
                    }
                } else {
                    candidates.extend(bash_written_models(command));
                }
            }
            for path in candidates {
                let relevant = if receipt_only {
                    path.ends_with(".validation_state.json")
                } else {
                    path.ends_with(".scad")
                        || path.ends_with(".json")
                        || is_native_step_part(Path::new(&path))
                };
                if relevant {
                    let p = resolve(cwd, &path);
                    if !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}
fn edited_paths(records: &[Value], cwd: &Path) -> Vec<PathBuf> {
    tool_written_paths(records, cwd, false)
        .into_iter()
        .filter(|p| !is_fixture(p))
        .collect()
}
fn shell_tokens(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    let mut escape = false;
    for ch in command.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escape = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None
            } else {
                cur.push(ch)
            };
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            continue;
        }
        if ch.is_whitespace() || ";&|<>".contains(ch) {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            if ch == '>' {
                words.push(">".into());
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}
fn strip_heredoc_bodies(command: &str) -> String {
    let mut result = Vec::new();
    let mut terminator: Option<String> = None;
    for line in command.lines() {
        if let Some(marker) = &terminator {
            if line.trim().trim_start_matches('-') == marker {
                terminator = None;
            }
            continue;
        }
        result.push(line);
        if let Some(i) = line.find("<<") {
            let mut marker = line[i + 2..].trim_start();
            if let Some(rest) = marker.strip_prefix('-') {
                marker = rest.trim_start();
            }
            if let Some(rest) = marker.strip_prefix('\'') {
                marker = rest.split('\'').next().unwrap_or("");
            } else if let Some(rest) = marker.strip_prefix('"') {
                marker = rest.split('"').next().unwrap_or("");
            } else {
                marker = marker.split_whitespace().next().unwrap_or("");
            }
            if !marker.is_empty() {
                terminator = Some(marker.to_string());
            }
        }
    }
    result.join("\n")
}
fn strip_shell_comment(segment: &str) -> &str {
    let mut quote = None;
    let mut escape = false;
    let mut previous_space = true;
    for (i, ch) in segment.char_indices() {
        if escape {
            escape = false;
            previous_space = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escape = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            previous_space = ch.is_whitespace();
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            previous_space = false;
            continue;
        }
        if ch == '#' && previous_space {
            return &segment[..i];
        }
        previous_space = ch.is_whitespace();
    }
    segment
}
fn signer_touched(records: &[Value]) -> Vec<String> {
    const KEY_READERS: &[&str] = &[
        "cat", "head", "tail", "less", "more", "xxd", "od", "base64", "strings", "cp", "open", "dd",
    ];
    let mut out = Vec::new();
    for record in records {
        for block in content_blocks(record) {
            if field(block, "type") != "tool_use" {
                continue;
            }
            let name = field(block, "name");
            let input = block.get("input").unwrap_or(&Value::Null);
            if EDIT_TOOLS.contains(&name) || name == "Read" {
                let path = field(input, "file_path");
                if Path::new(path).file_name().and_then(|n| n.to_str()) == Some("receipt.key") {
                    out.push(format!("{name} {path}"));
                }
            } else if name == "Bash" {
                let command = strip_heredoc_bodies(field(input, "command"));
                for segment in command.split([';', '&', '|', '\n']) {
                    let words = shell_tokens(strip_shell_comment(segment));
                    if words.is_empty() {
                        continue;
                    }
                    let mut command_index = 0;
                    let mut after_env = false;
                    while let Some(word) = words.get(command_index) {
                        if word == "env" || word.ends_with("/env") {
                            after_env = true;
                        } else if after_env && matches!(word.as_str(), "-u" | "-C" | "-P") {
                            command_index += 1; // the option's value
                        } else if !(after_env && word.starts_with('-')
                            || word.contains('=') && !word.starts_with('='))
                        {
                            break;
                        }
                        command_index += 1;
                    }
                    if command_index >= words.len() {
                        continue;
                    }
                    let raw_prog = Path::new(&words[command_index])
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&words[command_index]);
                    let prog = raw_prog.strip_suffix(".exe").unwrap_or(raw_prog);
                    let args = &words[command_index + 1..];
                    let python = prog.strip_prefix("python").is_some_and(|suffix| {
                        suffix.chars().all(|c| c.is_ascii_digit() || c == '.')
                    });
                    let runs_python = python && args.iter().any(|w| w.contains("receipt_sign"));
                    let runs_script = prog == "receipt_sign.py";
                    // The native verify command is an allowed diagnostic; only manual signing is blocked.
                    let runs_native = (prog == "scad-check" || prog == "scad_check")
                        && args.iter().any(|w| w == "receipt-sign")
                        && args.iter().any(|w| w == "sign");
                    let reads_key = KEY_READERS.contains(&prog)
                        && args.iter().any(|w| w.ends_with("receipt.key"));
                    if runs_python || runs_script || runs_native || reads_key {
                        out.push(segment.trim().chars().take(120).collect());
                    }
                }
            }
        }
    }
    out
}
fn bash_written_models(command: &str) -> Vec<String> {
    let model = |path: &str| path.ends_with(".scad") || is_native_step_part(Path::new(path));
    let mut out = Vec::new();
    let words = shell_tokens(command);
    // Shell redirections, including compact `>file.scad` forms.
    for (i, w) in words.iter().enumerate() {
        if model(w) && (i > 0 && [">", ">>"].contains(&words[i - 1].as_str())) {
            out.push(w.clone());
        }
    }
    for segment in command.split([';', '&', '|', '\n']) {
        let w = shell_tokens(segment);
        if w.is_empty() {
            continue;
        }
        let prog = Path::new(&w[0])
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&w[0]);
        let args = &w[1..];
        if prog == "tee" {
            out.extend(args.iter().filter(|s| model(s)).cloned());
        } else if prog == "sed" && args.iter().any(|a| a.starts_with("-i")) {
            out.extend(
                args.iter()
                    .filter(|s| model(s) || s.ends_with(".json"))
                    .cloned(),
            );
        } else if ["cp", "mv", "install"].contains(&prog) {
            if let Some(a) = args.last().filter(|s| model(s) || s.ends_with(".json")) {
                out.push(a.clone());
            }
        } else if prog == "rm" {
            out.extend(
                args.iter()
                    .filter(|path| is_native_step_part(Path::new(path)))
                    .cloned(),
            );
        }
    }
    out
}
fn sha(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|b| format!("{:x}", Sha256::digest(b)))
}
fn project_root(path: &Path) -> Option<PathBuf> {
    let mut d = path.parent()?;
    loop {
        if d.join("build/.validation_state.json").is_file() {
            return Some(d.to_path_buf());
        }
        d = d.parent()?;
    }
}
fn receipt(root: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(root.join("build/.validation_state.json")).ok()?).ok()
}
fn unsigned_receipts(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for path in paths {
        if let Some(root) = project_root(path)
            && !roots.contains(&root)
        {
            roots.push(root);
        }
    }
    roots
        .into_iter()
        .filter_map(|root| {
            let state = root.join("build/.validation_state.json");
            if receipt(&root)
                .as_ref()
                .is_some_and(scad_checks::receipt_sign::verify)
            {
                None
            } else {
                Some(state)
            }
        })
        .collect()
}
fn validated(path: &Path) -> bool {
    let Some(hash) = sha(path) else { return false };
    let Some(dir) = project_root(path) else {
        return false;
    };
    let Some(record) = receipt(&dir) else {
        return false;
    };
    if record["mode"] == "--all" {
        if requires_assembly_validation(path, &dir, &record) {
            return !scad_checks::receipt_sign::assembly_refresh_required(&record)
                && recorded_digest(path, &dir, &record) == Some(hash.as_str());
        }
        return recorded_digest(path, &dir, &record["last_single"]) == Some(hash.as_str());
    }
    recorded_digest(path, &dir, &record) == Some(hash.as_str())
}
fn recorded_digest<'a>(path: &Path, root: &Path, record: &'a Value) -> Option<&'a str> {
    record["sources"]
        .as_object()?
        .iter()
        .find(|(name, _)| canonical(root.join(name)) == path)?
        .1
        .as_str()
}
fn requires_assembly_validation(path: &Path, root: &Path, record: &Value) -> bool {
    record["mode"] == "--all"
        && (recorded_digest(path, root, record).is_some()
            || path.strip_prefix(root).is_ok_and(|relative| {
                relative.starts_with("parts")
                    || matches!(
                        relative.to_str(),
                        Some("assembly.scad" | "params.scad" | "layout.scad")
                    )
            }))
}
fn removed_assembly_source(path: &Path) -> bool {
    project_root(path).is_some_and(|root| {
        receipt(&root).is_some_and(|record| {
            record["mode"] == "--all" && recorded_digest(path, &root, &record).is_some()
        })
    })
}
fn stale_declarations(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for p in paths {
        if let Some(r) = project_root(p)
            && !roots.contains(&r)
        {
            roots.push(r);
        }
    }
    let mut out = Vec::new();
    for root in roots {
        let Some(rec) = receipt(&root) else { continue };
        if rec.get("mode").and_then(Value::as_str) != Some("--all") {
            continue;
        }
        let decl = rec.get("declarations").and_then(Value::as_object);
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") || !p.is_file() {
                continue;
            }
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let bad = if let Some(d) = decl {
                d.get(&name).and_then(Value::as_str) != sha(&p).as_deref()
            } else {
                paths.contains(&canonical(p.clone()))
            };
            if bad {
                out.push(canonical(p));
            }
        }
    }
    out
}
fn human_texts(record: &Value) -> Vec<String> {
    let msg = record.get("message").unwrap_or(&Value::Null);
    if field(record, "type") != "user" && field(msg, "role") != "user" {
        return vec![];
    }
    if record.get("isMeta").and_then(Value::as_bool) == Some(true)
        || record.get("isCompactSummary").and_then(Value::as_bool) == Some(true)
        || record
            .get("toolUseResult")
            .is_some_and(|value| !value.is_null())
    {
        return vec![];
    }
    let mut parts = Vec::new();
    let c = msg.get("content").unwrap_or(&Value::Null);
    if let Some(s) = c.as_str() {
        parts.push(s.to_string());
    } else if let Some(a) = c.as_array() {
        for b in a {
            if field(b, "type") == "text" {
                parts.push(field(b, "text").to_string());
            }
        }
    }
    parts
        .into_iter()
        .map(|s| strip_reminders(&s))
        .filter(|s| !s.is_empty() && !s.starts_with('<'))
        .collect()
}
fn strip_reminders(s: &str) -> String {
    let mut out = s.to_string();
    let mut cursor = 0;
    while let Some(rel) = out[cursor..].find('<') {
        let start = cursor + rel;
        let Some(end_rel) = out[start..].find('>') else {
            break;
        };
        let end = start + end_rel;
        let tag = &out[start + 1..end];
        let removable = matches!(tag, "system-reminder" | "task-notification")
            || tag.starts_with("command-")
            || tag.starts_with("local-command-");
        if !removable {
            cursor = end + 1;
            continue;
        }
        let close = format!("</{tag}>");
        if let Some(close_rel) = out[end + 1..].find(&close) {
            out.replace_range(start..end + 1 + close_rel + close.len(), "");
            cursor = start;
        } else {
            cursor = end + 1;
        }
    }
    out.trim().to_string()
}
fn session_start(records: &[Value]) -> Option<f64> {
    records
        .iter()
        .find_map(|r| parse_timestamp(field(r, "timestamp")))
}
// The parsed month is range-checked before indexing the fixed twelve-month table.
#[allow(clippy::cast_possible_truncation)]
fn parse_timestamp(s: &str) -> Option<f64> {
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let y: i64 = d.next()?.parse().ok()?;
    let m: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() || !(1..=9999).contains(&y) || !(1..=12).contains(&m) {
        return None;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days_in_month = [
        31,
        28 + i64::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=days_in_month[(m - 1) as usize]).contains(&day) {
        return None;
    }
    let time = time.trim_end_matches('Z');
    let (time, offset) = if let Some(i) = time.rfind('+') {
        (&time[..i], time[i + 1..].to_string())
    } else if let Some(i) = time.rfind('-') {
        (&time[..i], format!("-{}", &time[i + 1..]))
    } else {
        (time, String::new())
    };
    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next()?.parse().ok()?;
    let sec: f64 = t.next()?.parse().ok()?;
    if t.next().is_some()
        || !(0..24).contains(&hour)
        || !(0..60).contains(&min)
        || !(0.0..60.0).contains(&sec)
    {
        return None;
    }
    let adj_y = y - if m <= 2 { 1 } else { 0 };
    let era = adj_y.div_euclid(400);
    let yoe = adj_y - era * 400;
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let off = if offset.is_empty() {
        0
    } else {
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let v = offset.trim_start_matches(['+', '-']);
        let mut p = v.split(':');
        let hours: i64 = p.next()?.parse().ok()?;
        let minutes: i64 = p.next().unwrap_or("0").parse().ok()?;
        if p.next().is_some() || !(0..24).contains(&hours) || !(0..60).contains(&minutes) {
            return None;
        }
        sign * (hours * 3600 + minutes * 60)
    };
    Some((days * 86400 + hour * 3600 + min * 60 - off) as f64 + sec)
}
fn unquoted_approvals(records: &[Value], cwd: &Path, edited: &[PathBuf]) -> Vec<PathBuf> {
    let mut said = BTreeSet::new();
    let mut dirs = BTreeSet::from([canonical(cwd.to_path_buf())]);
    for p in edited {
        if let Some(r) = project_root(p) {
            dirs.insert(r);
        }
    }
    for r in records {
        for t in human_texts(r) {
            said.insert(norm(&t));
            for l in t.lines().filter(|l| !l.trim().is_empty()) {
                said.insert(norm(l));
            }
        }
        for b in content_blocks(r) {
            if field(b, "type") != "tool_use" {
                continue;
            }
            let name = field(b, "name");
            let inp = b.get("input").unwrap_or(&Value::Null);
            if EDIT_TOOLS.contains(&name) && field(inp, "file_path").ends_with(".lock") {
                let p = resolve(cwd, field(inp, "file_path"));
                if let Some(d) = p.parent() {
                    dirs.insert(d.to_path_buf());
                }
            }
            if name == "Bash" {
                let cmd = field(inp, "command");
                if cmd.contains("approve") {
                    let words = shell_tokens(cmd);
                    let mut i = 0;
                    while i < words.len() {
                        if words[i] == "--project-dir" {
                            if let Some(v) = words.get(i + 1) {
                                dirs.insert(resolve(cwd, v));
                            }
                        } else if words[i].starts_with("--project-dir=") {
                            if let Some((_, value)) = words[i].split_once('=') {
                                dirs.insert(resolve(cwd, value));
                            }
                        } else if words[i] == "cd"
                            && let Some(v) = words.get(i + 1)
                        {
                            dirs.insert(resolve(cwd, v));
                        }
                        i += 1;
                    }
                }
            }
        }
    }
    let start = session_start(records).unwrap_or(0.0);
    let mut bad = BTreeSet::new();
    for d in dirs {
        for name in ["acceptance.lock", "limits.lock", "requirements.lock"] {
            let p = d.join(name);
            let Ok(meta) = fs::metadata(&p) else { continue };
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let secs = modified
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            if secs < start {
                continue;
            }
            let lock: Value = match fs::read(&p)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
            {
                Some(v) => v,
                None => {
                    bad.insert(canonical(p));
                    continue;
                }
            };
            let quote = norm(field(&lock, "quote"));
            if quote.chars().count() < scad_core::MIN_QUOTE || !said.contains(&quote) {
                bad.insert(canonical(p));
            }
        }
    }
    bad.into_iter().collect()
}
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
fn display_path(path: &Path) -> String {
    let value = path.to_string_lossy();
    value
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| value.strip_prefix(r"\\?\").map(str::to_string))
        .unwrap_or_else(|| value.into_owned())
}
fn shell_path(path: &Path) -> String {
    shell_quote(&display_path(path))
}
fn command_for(path: &Path) -> String {
    let d = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let assembly_root = project_root(path).filter(|root| {
        receipt(root).is_some_and(|record| requires_assembly_validation(path, root, &record))
    });
    let assembly_root = assembly_root.as_deref().or_else(|| {
        (d.file_name().and_then(|s| s.to_str()) == Some("parts")).then(|| d.parent().unwrap_or(d))
    });
    if let Some(dir) = assembly_root {
        format!(
            "scad-check validate --project-dir {} --all",
            shell_path(dir)
        )
    } else {
        format!(
            "scad-check validate --project-dir {} -- {}",
            shell_path(d),
            shell_quote(&name)
        )
    }
}
fn cmd_all(path: &Path) -> String {
    format!(
        "scad-check validate --project-dir {} --all",
        shell_path(path.parent().unwrap_or(Path::new(".")))
    )
}
