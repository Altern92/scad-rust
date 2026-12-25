use regex::Regex;
use scad_core::{Checked, Outcome, Verdict};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const CLEARANCE_SUFFIXES: &[&str] = &["_clearance", "_fit", "_bias", "_offset", "_backlash"];
const DIMENSIONAL_SUFFIXES: &[&str] = &[
    "_depth",
    "_thickness",
    "_clearance",
    "_fit",
    "_bias",
    "_offset",
    "_backlash",
    "_gap",
    "_pitch",
    "_margin",
    "_wall",
];
const GEOMETRY_PRIMITIVES: &[&str] = &[
    "cylinder",
    "cube",
    "sphere",
    "polyhedron",
    "polygon",
    "linear_extrude",
    "rotate_extrude",
    "translate",
    "rotate",
    "scale",
    "offset",
    "hull",
];

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[],
};

type Assignments = BTreeMap<String, (String, usize)>;

fn parse_assignments(path: &Path) -> Result<Assignments, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("error: cannot read {}: {e}", path.display()))?;
    let re = Regex::new(r"(?m)^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.+?)\s*;\s*(?://.*)?$")
        .map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for m in re.captures_iter(&text) {
        let all = m
            .get(0)
            .ok_or_else(|| "assignment match missing".to_owned())?;
        let name = m
            .get(1)
            .ok_or_else(|| "assignment name missing".to_owned())?
            .as_str();
        let expr = m
            .get(2)
            .ok_or_else(|| "assignment expression missing".to_owned())?
            .as_str();
        let line = text[..all.start()].bytes().filter(|b| *b == b'\n').count() + 1;
        out.insert(name.to_owned(), (expr.to_owned(), line));
    }
    Ok(out)
}

fn identifiers() -> Regex {
    Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\b")
        .unwrap_or_else(|_| Regex::new("a^").unwrap_or_else(|_| unreachable!()))
}

fn split_top_level(s: &str, sep: char) -> (&str, Option<&str>) {
    let mut depth = 0_i32;
    let mut in_string = None;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    for (pos, ch) in chars.iter().copied() {
        if let Some(quote) = in_string {
            if ch == quote && (pos == 0 || s.as_bytes()[pos - 1] != b'\\') {
                in_string = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => in_string = Some(ch),
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if ch == sep && depth == 0 => return (&s[..pos], Some(&s[pos + ch.len_utf8()..])),
            _ => (),
        }
    }
    (s, None)
}

fn find_calls(text: &str, keyword: &str) -> Vec<(String, usize)> {
    let Ok(re) = Regex::new(&format!(r"\b{}\s*\(", regex::escape(keyword))) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in re.find_iter(text) {
        let start = m.end();
        let (mut depth, mut end) = (1_i32, start);
        for (off, ch) in text[start..].char_indices() {
            end = start + off + ch.len_utf8();
            if ch == '(' {
                depth += 1;
            }
            if ch == ')' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
        let content_end = if depth == 0 {
            end.saturating_sub(1)
        } else {
            text.len()
        };
        let line = text[..m.start()].bytes().filter(|b| *b == b'\n').count() + 1;
        out.push((text[start..content_end].to_owned(), line));
    }
    out
}

fn find_asserts(text: &str) -> Vec<(String, usize)> {
    find_calls(text, "assert")
        .into_iter()
        .map(|(args, line)| (split_top_level(&args, ',').0.to_owned(), line))
        .collect()
}

fn transitive_deps(starts: &BTreeSet<String>, assignments: &Assignments) -> BTreeSet<String> {
    let ids = identifiers();
    let mut seen = BTreeSet::new();
    let mut stack: Vec<String> = starts.iter().cloned().collect();
    while let Some(name) = stack.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Some((expr, _)) = assignments.get(&name) {
            for m in ids.find_iter(expr) {
                let tok = m.as_str();
                if assignments.contains_key(tok) && !seen.contains(tok) {
                    stack.push(tok.to_owned());
                }
            }
        }
    }
    seen
}

fn clearance_vars(assignments: &Assignments) -> BTreeSet<String> {
    assignments
        .keys()
        .filter(|n| CLEARANCE_SUFFIXES.iter().any(|s| n.ends_with(s)))
        .cloned()
        .collect()
}

fn find_opt_outs(path: &Path) -> BTreeSet<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return BTreeSet::new();
    };
    let Ok(re) = Regex::new(r"//\s*MARGIN_EXCLUDES_OK:\s*(.+)") else {
        return BTreeSet::new();
    };
    re.captures_iter(&text)
        .filter_map(|m| m.get(1))
        .flat_map(|m| {
            m.as_str()
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

fn find_clearance_applications(
    parts_dir: Option<&Path>,
    dep: &str,
    clearance: &str,
) -> Vec<String> {
    let Some(dir) = parts_dir.filter(|p| p.is_dir()) else {
        return Vec::new();
    };
    let pattern = format!(
        r"\b{}\b\s*[+\-]\s*\b{}\b|\b{}\b\s*[+\-]\s*\b{}\b",
        regex::escape(dep),
        regex::escape(clearance),
        regex::escape(clearance),
        regex::escape(dep)
    );
    let Ok(re) = Regex::new(&pattern) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.ends_with(".scad"))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|p| {
            let text = fs::read_to_string(&p).ok()?;
            if re.is_match(&text) {
                p.file_name()?.to_str().map(str::to_owned)
            } else {
                None
            }
        })
        .collect()
}

fn variable_family(name: &str) -> String {
    let n = name.trim_start_matches('_');
    let parts: Vec<_> = n.split('_').collect();
    if parts.len() >= 3 {
        parts[1..].join("_")
    } else {
        n.to_owned()
    }
}

fn python_string_list(items: &[String]) -> String {
    let quoted = items
        .iter()
        .map(|item| format!("'{}'", item.replace('\\', "\\\\").replace('\'', "\\'")))
        .collect::<Vec<_>>();
    format!("[{}]", quoted.join(", "))
}

fn check_wrong_variable_family(
    path: &Path,
    assignments: &Assignments,
    opted_out: &BTreeSet<String>,
) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let ids = identifiers();
    let mut geometry_used = BTreeSet::new();
    for primitive in GEOMETRY_PRIMITIVES {
        for (args, _) in find_calls(&text, primitive) {
            for m in ids.find_iter(&args) {
                if assignments.contains_key(m.as_str()) {
                    geometry_used.insert(m.as_str().to_owned());
                }
            }
        }
    }
    let dimensional: BTreeSet<_> = geometry_used
        .into_iter()
        .filter(|v| DIMENSIONAL_SUFFIXES.iter().any(|s| v.ends_with(s)))
        .collect();
    if dimensional.is_empty() {
        return Vec::new();
    }
    let mut asserted = BTreeSet::new();
    for (condition, _) in find_asserts(&text) {
        for m in ids.find_iter(&condition) {
            asserted.insert(m.as_str().to_owned());
        }
    }
    let mut families: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for v in assignments.keys() {
        families
            .entry(variable_family(v))
            .or_default()
            .push(v.clone());
    }
    let mut failures = Vec::new();
    for variable in dimensional {
        if asserted.contains(&variable) || opted_out.contains(&variable) {
            continue;
        }
        let siblings: Vec<_> = families
            .get(&variable_family(&variable))
            .into_iter()
            .flatten()
            .filter(|s| *s != &variable)
            .filter(|s| asserted.contains(*s))
            .cloned()
            .collect();
        if !siblings.is_empty() {
            let siblings_repr = python_string_list(&siblings);
            failures.push(format!("'{variable}' (in {}) is used in geometry but has no assert() of its own; same-family sibling(s) {siblings_repr} IS/ARE asserted instead. Verify '{variable}' doesn't also need its own guard, or that the existing assert is actually meant to constrain '{variable}' too, not just {siblings_repr} -- this is exactly the shape of a refactor that introduced a new, more-specific local variable without updating the assert meant to guard it (INCIDENTS.md, 2026-09-02, nas_deck_v3). Hint: add an assert() on '{variable}' itself, or '// MARGIN_EXCLUDES_OK: {variable}' if the sibling's assert really covers it.", path.display()));
        }
    }
    failures
}

pub fn run(scad: &Path, parts_dir: Option<&Path>) -> Outcome {
    if !scad.is_file() {
        return Outcome::new(Verdict::Usage("missing-file".into()), vec![])
            .with_stderr(vec![format!("error: {} not found", scad.display())]);
    }
    let text = match fs::read_to_string(scad) {
        Ok(text) => text,
        Err(error) => {
            return Outcome::new(Verdict::Usage("read".into()), vec![]).with_stderr(vec![format!(
                "error: cannot read {}: {error}",
                scad.display()
            )]);
        }
    };
    let assignments = match parse_assignments(scad) {
        Ok(v) => v,
        Err(e) => return Outcome::new(Verdict::Usage("read".into()), vec![]).with_stderr(vec![e]),
    };
    let asserts = find_asserts(&text);
    let cvars = clearance_vars(&assignments);
    let opted_out = find_opt_outs(scad);
    let mut failures = Vec::new();
    let mut dependency_comparisons = 0usize;
    if !asserts.is_empty() && !cvars.is_empty() {
        let ids = identifiers();
        for (condition, line) in &asserts {
            let direct: BTreeSet<String> = ids
                .find_iter(condition)
                .map(|m| m.as_str())
                .filter(|v| assignments.contains_key(*v))
                .map(str::to_owned)
                .collect();
            if direct.is_empty() {
                continue;
            }
            let deps = transitive_deps(&direct, &assignments);
            for dep in &deps {
                for clearance in &cvars {
                    if deps.contains(clearance) || opted_out.contains(clearance) {
                        continue;
                    }
                    dependency_comparisons += 1;
                    let hits = find_clearance_applications(parts_dir, dep, clearance);
                    if !hits.is_empty() {
                        failures.push(format!("assert() at {}:{line} depends on '{dep}', but {} applies '{clearance}' directly to '{dep}' in geometry -- the assert's own formula never references '{clearance}'. Verify the assert's margin still holds once '{clearance}' is included, or add '// MARGIN_EXCLUDES_OK: {clearance}' if it genuinely doesn't apply here. Hint: add '{clearance}' to the assert's formula.", scad.display(), hits.join(", ")));
                    }
                }
            }
        }
    }
    let mut scan_files = vec![scad.to_path_buf()];
    if let Some(dir) = parts_dir.filter(|p| p.is_dir())
        && let Ok(entries) = fs::read_dir(dir)
    {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.ends_with(".scad"))
            })
            .collect();
        files.sort();
        scan_files.extend(files);
    }
    for file in &scan_files {
        let file_assignments = if file == scad {
            assignments.clone()
        } else {
            match parse_assignments(file) {
                Ok(v) => v,
                Err(e) => {
                    return Outcome::new(Verdict::Usage("read".into()), vec![])
                        .with_stderr(vec![e]);
                }
            }
        };
        let file_optouts = if file == scad {
            opted_out.clone()
        } else {
            find_opt_outs(file)
        };
        failures.extend(check_wrong_variable_family(
            file,
            &file_assignments,
            &file_optouts,
        ));
    }
    if !failures.is_empty() {
        let mut lines = vec!["FAIL: possible margin-provenance gap(s):".to_owned()];
        lines.extend(failures.into_iter().map(|f| format!("  - {f}")));
        return Outcome::new(Verdict::Fail, lines);
    }
    Outcome::new(
        Checked::new(scan_files.len().saturating_add(dependency_comparisons))
            .map_or(Verdict::Done, Verdict::Passed),
        vec![format!(
            "OK: {} assert(s) in {} checked against {} clearance variable(s); {} file(s) checked for wrong-variable-family gaps -- nothing found.",
            asserts.len(),
            scad.display(),
            cvars.len(),
            scan_files.len()
        )],
    )
}

#[cfg(test)]
mod tests {
    use super::run;
    use scad_core::{Checked, Verdict};
    use std::path::Path;

    fn fixture(name: &str) -> String {
        format!(
            "{}/../../../tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        )
    }

    #[test]
    fn margin_provenance_fixtures_detect_and_accept_clearance_terms() {
        let fail = fixture("margin_provenance_fail");
        let fail_out = run(
            Path::new(&format!("{fail}/params.scad")),
            Some(Path::new(&format!("{fail}/parts"))),
        );
        assert_eq!(fail_out.verdict, Verdict::Fail);
        assert!(
            fail_out
                .lines
                .iter()
                .any(|l| l.contains("gear_spin_clearance"))
        );
        let pass = fixture("margin_provenance_pass");
        let pass_out = run(
            Path::new(&format!("{pass}/params.scad")),
            Some(Path::new(&format!("{pass}/parts"))),
        );
        assert_eq!(
            pass_out.verdict,
            Checked::new(2).map_or(Verdict::Done, Verdict::Passed)
        );
    }

    #[test]
    fn margin_provenance_counts_each_assert_clearance_comparison() {
        let dir = std::env::temp_dir().join(format!(
            "scad-margin-count-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let scad = dir.join("params.scad");
        std::fs::write(
            &scad,
            "first_margin = 1;\nsecond_margin = 2;\ngear_clearance = 0.2;\nassert(first_margin > 0);\nassert(second_margin > 0);\n",
        )
        .unwrap();
        let outcome = run(&scad, None);
        assert_eq!(outcome.verdict, Verdict::Passed(Checked::new(3).unwrap()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wrong_variable_family_fixtures_detect_and_accept_exact_guard() {
        let fail = fixture("margin_wrong_variable_fail");
        let fail_out = run(
            Path::new(&format!("{fail}/params.scad")),
            Some(Path::new(&format!("{fail}/parts"))),
        );
        assert_eq!(fail_out.verdict, Verdict::Fail);
        assert!(
            fail_out
                .lines
                .iter()
                .any(|l| l.contains("_deck_socket_depth") && l.contains("no assert"))
        );
        let pass = fixture("margin_wrong_variable_pass");
        let pass_out = run(
            Path::new(&format!("{pass}/params.scad")),
            Some(Path::new(&format!("{pass}/parts"))),
        );
        assert!(pass_out.verdict.is_pass());
    }
}

#[cfg(test)]
#[test]
fn missing_params_is_a_usage_error() {
    let outcome = run(Path::new("missing-margin-parameters.scad"), None);
    assert!(matches!(outcome.verdict, Verdict::Usage(_)));
    assert!(!outcome.stderr_lines.is_empty());
}
