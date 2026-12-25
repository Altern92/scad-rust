use scad_core::{Checked, ExitMap, Outcome, Verdict};
use std::fs;
use std::path::Path;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("not-opted-in", 2)],
};

fn table_cells(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|')?.strip_suffix('|')?;
    if inner.is_empty() {
        return None;
    }
    Some(
        inner
            .split('|')
            .map(|cell| cell.trim().to_owned())
            .collect(),
    )
}

fn is_separator(line: &str) -> bool {
    !line.is_empty()
        && line
            .chars()
            .all(|character| character.is_whitespace() || matches!(character, '|' | ':' | '-'))
}

fn basename(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| path.to_str().unwrap_or("service_envelope.md"))
}

/// Check that every field in an opted-in service-envelope table has a value.
pub fn run(envelope_path: &Path) -> Outcome {
    if !envelope_path.is_file() {
        return Outcome::new(
            Verdict::NotApplicable("not-opted-in".into()),
            vec![format!(
                "WARNING: no {} found; skipping (not opted in). See templates/service_envelope.md if this assembly bears real load/vibration/thermal service.",
                basename(envelope_path)
            )],
        );
    }

    let text = match fs::read_to_string(envelope_path) {
        Ok(text) => text,
        Err(error) => {
            return Outcome::new(Verdict::Fail, Vec::new()).with_stderr(vec![format!(
                "check_service_envelope.py: error: could not read envelope: {error}"
            )]);
        }
    };

    let mut rows = Vec::new();
    let mut in_table = false;
    for line in text.lines() {
        let Some(cells) = table_cells(line) else {
            in_table = false;
            continue;
        };
        if is_separator(line.trim()) {
            continue;
        }
        if !in_table {
            if cells.len() >= 2
                && cells[0].eq_ignore_ascii_case("field")
                && cells[1].eq_ignore_ascii_case("value")
            {
                in_table = true;
            }
            continue;
        }
        rows.push(cells);
    }

    if rows.is_empty() {
        return Outcome::new(
            Verdict::Usage("envelope table not found".to_owned()),
            Vec::new(),
        )
        .with_stderr(vec![format!(
            "ERROR: {} exists but no '| Field | Value |' table found in it.",
            envelope_path.display()
        )]);
    }

    let blank_fields: Vec<&str> = rows
        .iter()
        .filter(|row| row.len() < 2 || row[1].trim().is_empty())
        .map(|row| row.first().map_or("", String::as_str))
        .collect();
    if !blank_fields.is_empty() {
        let mut output = vec![format!(
            "FAIL: {} has {} blank field(s):",
            basename(envelope_path),
            blank_fields.len()
        )];
        output.extend(blank_fields.iter().map(|field| format!("  - {field}")));
        output.push(
            "  -> Hint: fill in a real value, or 'TBD' if genuinely unknown -- never leave it blank."
                .to_owned(),
        );
        return Outcome::new(Verdict::Fail, output);
    }

    Outcome::new(
        Checked::new(rows.len()).map_or(Verdict::Done, Verdict::Passed),
        vec![format!(
            "OK: {} -- all {} fields declared.",
            basename(envelope_path),
            rows.len()
        )],
    )
}

#[cfg(test)]
mod tests {
    use super::run;
    use scad_core::{Checked, Verdict};
    use std::path::PathBuf;

    fn temp_file(label: &str, text: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "scad-check-service-envelope-{label}-{}.md",
            std::process::id()
        ));
        assert!(std::fs::write(&path, text).is_ok());
        path
    }

    #[test]
    fn pass_counts_nonblank_rows() {
        let path = temp_file(
            "pass",
            "| Field | Value |\n|---|---|\n| Load | Mixed |\n| Life | TBD |\n",
        );
        let outcome = run(&path);
        assert_eq!(outcome.verdict, Verdict::Passed(Checked::new(2).unwrap()));
        assert_eq!(
            outcome.lines,
            [format!(
                "OK: {} -- all 2 fields declared.",
                path.file_name().and_then(|x| x.to_str()).unwrap_or("")
            )]
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn fail_lists_only_blank_value_rows() {
        let path = temp_file(
            "fail",
            "| Field | Value |\n|---|---|\n| Load | Mixed |\n| Life |   |\n",
        );
        let outcome = run(&path);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert!(outcome.lines[0].contains("1 blank field(s)"));
        assert!(outcome.lines.iter().any(|line| line == "  - Life"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn missing_file_is_an_opt_out_skip() {
        let path = std::env::temp_dir().join(format!(
            "scad-check-service-envelope-missing-{}.md",
            std::process::id()
        ));
        let outcome = run(&path);
        assert_eq!(
            outcome.verdict,
            Verdict::NotApplicable("not-opted-in".into())
        );
        assert!(outcome.lines[0].starts_with("WARNING: no "));
    }

    #[test]
    fn existing_file_without_table_is_usage_error_four() {
        let path = temp_file("no-table", "plain text\n");
        let outcome = run(&path);
        assert_eq!(
            outcome.verdict,
            Verdict::Usage("envelope table not found".to_owned())
        );
        assert_eq!(outcome.stderr_lines.len(), 1);
        assert!(outcome.stderr_lines[0].contains("exists but no '| Field | Value |' table"));
        let _ = std::fs::remove_file(path);
    }
}
