use regex::Regex;
use scad_core::{Checked, Outcome, Verdict};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const NUM: &str = r"^-?(?:\d+\.?\d*|\.\d+)$";
type DefaultArg = (String, String, String, usize);

fn blank_comments_and_strings(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            out.push_str("  ");
            i += 2;
            while i < chars.len() {
                if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    out.push_str("  ");
                    i += 2;
                    break;
                }
                out.push(if chars[i] == '\n' { '\n' } else { ' ' });
                i += 1;
            }
        } else if chars[i] == '"' {
            out.push('"');
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '"' {
                    out.push('"');
                    i += 1;
                    break;
                } else {
                    out.push(if chars[i] == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn balanced(src: &str, open: usize) -> &str {
    let bytes = src.as_bytes();
    let mut depth = 0i32;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open + 1..i];
                }
            }
            _ => {}
        }
        i += 1;
    }
    &src[open + 1..]
}

fn split_top(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                let p = text[start..i].trim();
                if !p.is_empty() {
                    parts.push(p);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let p = text[start..].trim();
    if !p.is_empty() {
        parts.push(p);
    }
    parts
}

fn is_keyword(text: &str, re: &Regex) -> bool {
    re.captures(text)
        .is_some_and(|c| !c[2].trim_start().starts_with('='))
}

fn kwargs(text: &str, re: &Regex) -> Vec<(String, String)> {
    let mut map = Vec::new();
    for p in split_top(text) {
        if let Some(c) = re
            .captures(p)
            .filter(|c| !c[2].trim_start().starts_with('='))
        {
            let key = c[1].to_owned();
            let value = c[2].trim().to_owned();
            if let Some((_, previous)) = map.iter_mut().find(|(name, _)| *name == key) {
                *previous = value;
            } else {
                map.push((key, value));
            }
        }
    }
    map
}

fn line_of(src: &str, at: usize) -> usize {
    src.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() + 1
}
fn is_num(s: &str, re: &Regex) -> bool {
    re.is_match(s.trim())
}

fn standards() -> Vec<(f64, &'static str, Regex)> {
    [
        (
            44.45,
            "EIA-310 1U",
            r"(?i)(^|_)(1u|u1|unit_?1u|1u_?unit|rack_?u(nit)?|u_?height|ru)($|_)",
        ),
        (
            25.4,
            "inch",
            r"(?i)(^|_)(inch(es)?|in_?mm|mm_?per_?in)($|_)",
        ),
        (
            482.6,
            "19-inch panel width",
            r"(?i)(^|_)(19_?in(ch)?|panel_?w(idth)?|rack_?w(idth)?)($|_)",
        ),
        (
            15.875,
            "EIA-310 hole pitch",
            r"(?i)(eia|rail|hole).*(pitch|spacing)|(pitch|spacing).*(eia|rail|hole)",
        ),
    ]
    .into_iter()
    .filter_map(|(v, n, r)| Regex::new(r).ok().map(|re| (v, n, re)))
    .collect()
}

fn scad_paths(project: &Path, extras: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = vec![
        project.join("params.scad"),
        project.join("layout.scad"),
        project.join("assembly.scad"),
    ];
    let mut parts = Vec::new();
    if let Ok(entries) = fs::read_dir(project.join("parts")) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "scad") {
                parts.push(p);
            }
        }
    }
    parts.sort();
    paths.extend(parts);
    paths.extend(extras.iter().cloned());
    let mut seen = BTreeSet::new();
    paths
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

#[allow(clippy::float_cmp)]
pub fn run(project: &Path, extras: &[PathBuf]) -> Outcome {
    if !project.is_dir() {
        return Outcome::new(Verdict::Usage("project directory not found".into()), vec![])
            .with_stderr(vec![format!(
                "ERROR: not a directory: {}",
                project.display()
            )]);
    }
    let module_re = match Regex::new(r"\bmodule\s+([A-Za-z_]\w*)\s*\(") {
        Ok(r) => r,
        Err(_) => return Outcome::new(Verdict::Fail, vec![]),
    };
    let assign_re = match Regex::new(r"([A-Za-z_]\w*)\s*=\s*(-?(?:\d+\.?\d*|\.\d+))\s*;") {
        Ok(r) => r,
        Err(_) => return Outcome::new(Verdict::Fail, vec![]),
    };
    let kw_re = match Regex::new(r"(?s)^([A-Za-z_]\w*)\s*=(.*)$") {
        Ok(r) => r,
        Err(_) => return Outcome::new(Verdict::Fail, vec![]),
    };
    let num_re = match Regex::new(NUM) {
        Ok(r) => r,
        Err(_) => return Outcome::new(Verdict::Fail, vec![]),
    };
    let paths = scad_paths(project, extras);
    let mut files: Vec<(String, String)> = Vec::new();
    let mut seen_files = BTreeSet::new();
    for path in paths {
        if !path.is_file() {
            continue;
        }
        let text = match fs::read(&path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(_) => continue,
        };
        let rel = path
            .strip_prefix(project)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.to_string_lossy().into_owned());
        if !seen_files.insert(rel.clone()) {
            continue;
        }
        files.push((rel, blank_comments_and_strings(&text)));
    }
    let mut defaults: Vec<(String, Vec<DefaultArg>)> = Vec::new();
    for (rel, src) in &files {
        for m in module_re.captures_iter(src) {
            let Some(mt) = m.get(0) else { continue };
            let Some(args) = m.get(1) else { continue };
            let open = mt.end() - 1;
            let args_text = balanced(src, open);
            for (arg, val) in kwargs(args_text, &kw_re) {
                if is_num(&val, &num_re)
                    && val
                        .parse::<f64>()
                        .ok()
                        .is_some_and(|n| n.abs() != 0.0 && n.abs() != 1.0)
                {
                    let module = args.as_str();
                    let module_defaults =
                        if let Some(index) = defaults.iter().position(|(name, _)| name == module) {
                            &mut defaults[index].1
                        } else {
                            defaults.push((module.to_owned(), Vec::new()));
                            let index = defaults.len() - 1;
                            &mut defaults[index].1
                        };
                    let row = (arg.clone(), val, rel.clone(), line_of(src, mt.start()));
                    if let Some(previous) = module_defaults
                        .iter_mut()
                        .find(|(name, _, _, _)| *name == arg)
                    {
                        *previous = row;
                    } else {
                        module_defaults.push(row);
                    }
                }
            }
        }
    }
    let mut findings = Vec::new();
    for (module, args) in defaults {
        let call_re = match Regex::new(&format!(r"{}\s*\(", regex::escape(&module))) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for (arg, lit, drel, dline) in args {
            let mut computed: Option<(String, usize, String)> = None;
            let mut omitted: Option<(String, usize)> = None;
            for (rel, src) in &files {
                for m in call_re.find_iter(src) {
                    if m.start() > 0 {
                        let previous = src[..m.start()].chars().next_back();
                        if previous.is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.')
                        {
                            continue;
                        }
                    }
                    if src[..m.start()].trim_end().ends_with("module") {
                        continue;
                    }
                    let open = m.end() - 1;
                    let inner = balanced(src, open);
                    let kw = kwargs(inner, &kw_re);
                    let npos = split_top(inner)
                        .iter()
                        .filter(|p| !is_keyword(p, &kw_re))
                        .count();
                    if let Some((_, value)) = kw.iter().find(|(name, _)| *name == arg) {
                        if !is_num(value, &num_re) && computed.is_none() {
                            computed = Some((
                                rel.clone(),
                                line_of(src, m.start()),
                                value.split_whitespace().collect::<Vec<_>>().join(" "),
                            ));
                        }
                    } else if npos == 0 && omitted.is_none() {
                        omitted = Some((rel.clone(), line_of(src, m.start())));
                    }
                }
            }
            if let (Some((cref, cl, expr)), Some((oref, ol))) = (computed, omitted) {
                findings.push(format!("{drel}:{dline}: module {module}({arg} = {lit}): {cref}:{cl} computes {arg} ({arg} = {expr}) but {oref}:{ol} omits it and silently gets {lit}. Hint: make it `{arg} = undef` with assert(!is_undef({arg})) and pass it everywhere."));
            }
        }
    }
    for (rel, src) in &files {
        for cap in assign_re.captures_iter(src) {
            if let Some(full) = cap.get(0)
                && full.start() > 0
            {
                let previous = src[..full.start()].chars().next_back();
                if previous
                    .is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == '$')
                {
                    continue;
                }
            }
            let Some(m) = cap.get(1) else { continue };
            let name = m.as_str();
            let val = cap[2].parse::<f64>().unwrap_or(f64::NAN);
            for (exact, std, re) in standards() {
                if re.is_match(name) && val != exact && (val - exact).abs() <= 0.02 * exact {
                    let exact = format_number(exact);
                    findings.push(format!("{rel}:{}: {name} = {} looks like a rounded {std}; the exact value is {exact}. Rounding a standard spreads its error into every part that uses it. Hint: use the exact value {exact} (or name it from a library constant).", line_of(src, m.start()), &cap[2]));
                }
            }
        }
    }
    if !findings.is_empty() {
        let mut lines: Vec<_> = findings.iter().map(|f| format!("FAIL: {f}")).collect();
        lines.push(format!(
            "scad_lint: {} finding(s) in {} file(s)",
            findings.len(),
            files.len()
        ));
        Outcome::new(Verdict::Fail, lines)
    } else {
        if files.is_empty() {
            return Outcome::new(
                Verdict::NotApplicable("no-files".into()),
                vec!["SKIP: scad_lint, no SCAD files to inspect".into()],
            );
        }
        Outcome::new(
            Checked::new(files.len()).map_or(Verdict::Done, Verdict::Passed),
            vec![format!(
                "PASS: scad_lint, {} file(s), no computed-default or rounded-standard findings",
                files.len()
            )],
        )
    }
}

fn format_number(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::run;
    use scad_core::Verdict;
    use std::path::Path;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn clean_fixture_passes_with_python_summary() {
        let outcome = run(&fixture("scad_lint_clean_pass"), &[]);
        assert_eq!(
            outcome.verdict,
            Verdict::Passed(scad_core::Checked::new(3).unwrap()),
            "{outcome:?}"
        );
        assert_eq!(
            outcome.lines,
            ["PASS: scad_lint, 3 file(s), no computed-default or rounded-standard findings"]
        );
    }

    #[test]
    fn empty_project_is_not_checked() {
        let dir = std::env::temp_dir().join(format!("scad-lint-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let outcome = run(&dir, &[]);
        assert_eq!(outcome.verdict, Verdict::NotApplicable("no-files".into()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn computed_default_fixture_fails_with_location_and_remedy() {
        let outcome = run(&fixture("scad_lint_computed_default_fail"), &[]);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("parts/beam.scad:3")
                    && line.contains("assembly.scad")
                    && line.contains("beam")
                    && line.contains("211"))
        );
    }

    #[test]
    fn rounded_standard_fixture_fails_with_exact_value() {
        let outcome = run(&fixture("scad_lint_rounded_standard_fail"), &[]);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert_eq!(
            outcome
                .lines
                .iter()
                .filter(|line| line.contains("rounded EIA-310 1U"))
                .count(),
            2
        );
        assert!(
            outcome
                .lines
                .iter()
                .filter(|line| line.starts_with("FAIL:"))
                .all(|line| line.contains("44.45"))
        );
    }

    #[test]
    fn missing_project_is_a_stderr_usage_error() {
        let outcome = run(Path::new("/definitely/not/a/scad/project"), &[]);
        assert_eq!(
            outcome.verdict,
            Verdict::Usage("project directory not found".into())
        );
        assert!(outcome.lines.is_empty());
        assert_eq!(
            outcome.stderr_lines,
            ["ERROR: not a directory: /definitely/not/a/scad/project"]
        );
    }
}
