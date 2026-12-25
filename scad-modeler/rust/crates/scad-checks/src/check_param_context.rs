use regex::Regex;
use scad_core::{Checked, Outcome, Verdict};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub(crate) static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    crate::static_regex(r#"use_param\s*\(\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*\)"#)
});
pub(crate) static ASSERT: LazyLock<Regex> = LazyLock::new(|| crate::static_regex(r"assert\s*\("));
pub(crate) static IDENTIFIER: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"\b[A-Za-z_][A-Za-z0-9_]*\b"));

struct Context<'a> {
    context: &'a str,
    constraint: &'a str,
    path: &'a Path,
    source: &'a str,
}

fn find_files(project: &Path) -> Vec<PathBuf> {
    let mut pending = vec![project.to_path_buf()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(path);
            } else if entry.file_name().to_string_lossy().ends_with(".scad") && !path.is_dir() {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn assert_contents(text: &str) -> &str {
    let mut depth = 1;
    for (position, character) in text.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => continue,
        }
        if depth == 0 {
            return &text[..position];
        }
    }
    let last = text
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index);
    &text[..last]
}

fn asserts_parameter(source: &str, name: &str) -> bool {
    ASSERT.find_iter(source).any(|start| {
        IDENTIFIER
            .find_iter(assert_contents(&source[start.end()..]))
            .any(|identifier| identifier.as_str() == name)
    })
}

fn evaluate(sources: &[(PathBuf, String)]) -> Outcome {
    let mut by_name: BTreeMap<&str, Vec<Context<'_>>> = BTreeMap::new();
    let mut declaration_count = 0;
    for (path, source) in sources {
        for captures in DECLARATION.captures_iter(source) {
            let (_, [name, context, constraint]) = captures.extract();
            by_name.entry(name).or_default().push(Context {
                context,
                constraint,
                path,
                source,
            });
            declaration_count += 1;
        }
    }
    if by_name.is_empty() {
        return Outcome::new(Verdict::Done, vec![
            "OK: no use_param() declarations found -- nothing to check (opt-in, see SKILL.md §2).".into(),
        ]);
    }

    let mut failures = Vec::new();
    let mut checked_names = 0;
    let mut judged_contexts = 0;
    for (name, uses) in &by_name {
        let distinct_contexts: HashSet<_> = uses
            .iter()
            .map(|usage| (usage.context, usage.path))
            .collect();
        if distinct_contexts.len() < 2 {
            continue;
        }
        checked_names += 1;
        for usage in uses {
            judged_contexts += 1;
            if !asserts_parameter(usage.source, name) {
                let path = usage.path.display();
                let context = usage.context;
                failures.push(format!(
                    "  - '{name}' context '{}' ({}) declared in {path}, but no assert() in {path} references '{name}' -- this context's constraint was named but never actually verified where it was declared. Hint: add an assert() on '{name}' for context '{context}' in {path}.",
                    usage.context, usage.constraint
                ));
            }
        }
    }

    if failures.is_empty() {
        return Outcome::new(
            Checked::new(judged_contexts).map_or(Verdict::Done, Verdict::Passed),
            vec![format!(
                "OK: {declaration_count} use_param() declaration(s) across {} parameter name(s), {checked_names} of them shared across ≥2 contexts -- every context has a matching assert().",
                by_name.len()
            )],
        );
    }
    let mut lines = vec![format!(
        "FAIL: {} parameter-context gap(s) found (checked {checked_names} multi-context parameter(s)):",
        failures.len()
    )];
    lines.extend(failures);
    lines.push("A shared parameter with multiple hardware-fit contexts needs each context's own assert() -- one verified context proves nothing about the others.".into());
    Outcome::new(Verdict::Fail, lines)
}

pub fn run(project: &Path) -> Outcome {
    if !project.is_dir() {
        let message = format!("error: {} is not a directory", project.display());
        return Outcome::new(Verdict::Usage(message.clone()), Vec::new())
            .with_stderr(vec![message]);
    }
    let mut sources = Vec::new();
    for path in find_files(project) {
        match fs::read_to_string(&path) {
            Ok(source) => sources.push((path, source.replace("\r\n", "\n").replace('\r', "\n"))),
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                return Outcome::new(Verdict::Inconclusive("decode".into()), Vec::new())
                    .with_stderr(vec![format!(
                        "ERROR: cannot decode {} as UTF-8: {error}",
                        path.display()
                    )]);
            }
            Err(_) => continue,
        }
    }
    evaluate(&sources)
}

#[cfg(test)]
mod tests {
    use super::{Verdict, run};
    use std::path::Path;

    #[test]
    fn missing_project_dir_is_a_usage_error() {
        let result = run(Path::new("missing-parameter-fixture-directory"));
        assert!(matches!(result.verdict, Verdict::Usage(_)));
        assert!(!result.stderr_lines.is_empty());
    }

    #[test]
    fn real_evaluation_counts_each_shared_context() {
        let sources = vec![
            (
                "a.scad".into(),
                "use_param(\"gap\",\"one\",\"x\"); assert(gap > 0);".into(),
            ),
            (
                "b.scad".into(),
                "use_param(\"gap\",\"two\",\"y\"); assert(gap > 0);".into(),
            ),
        ];
        let out = super::evaluate(&sources);
        assert_eq!(
            out.verdict,
            scad_core::Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
    }
}
