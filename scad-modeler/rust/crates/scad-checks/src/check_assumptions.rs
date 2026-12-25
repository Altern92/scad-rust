use scad_core::{Checked, ExitMap, Outcome, Verdict};
use std::fs;
use std::path::Path;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("no-critical-items", 2), ("no-assumptions-table", 2)],
};

const RESOLVED_STATUSES: &[&str] = &["confirmed", "verified", "resolved", "closed"];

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

fn find_table(lines: &[&str]) -> Option<(Vec<String>, usize)> {
    for (index, line) in lines.iter().enumerate() {
        let Some(cells) = table_cells(line) else {
            continue;
        };
        let header: Vec<String> = cells.iter().map(|cell| cell.to_lowercase()).collect();
        if header.iter().any(|cell| cell == "criticality")
            && header.iter().any(|cell| cell == "status")
            && lines
                .get(index + 1)
                .is_some_and(|next| is_separator(next.trim()))
        {
            return Some((header, index + 2));
        }
    }
    None
}

fn column(header: &[String], name: &str) -> Option<usize> {
    header.iter().position(|cell| cell == name)
}

fn row_value(cells: &[String], index: Option<usize>) -> &str {
    index.and_then(|i| cells.get(i)).map_or("", String::as_str)
}

fn collect_rows<'a>(lines: &'a [&'a str], start: usize, width: usize) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for line in lines.iter().skip(start) {
        let Some(cells) = table_cells(line) else {
            break;
        };
        if cells.len() >= width {
            rows.push(cells);
        }
    }
    rows
}

/// Check unresolved Critical assumptions and risks in a calculations Markdown file.
pub fn run(calc_path: &Path) -> Outcome {
    if !calc_path.is_file() {
        return Outcome::new(Verdict::Usage("file not found".to_owned()), Vec::new()).with_stderr(
            vec![format!("ERROR: file not found: {}", calc_path.display())],
        );
    }

    let text = match fs::read_to_string(calc_path) {
        Ok(text) => text,
        Err(error) => {
            return Outcome::new(Verdict::Fail, Vec::new()).with_stderr(vec![format!(
                "check_assumptions.py: error: could not read file: {error}"
            )]);
        }
    };
    let lines: Vec<&str> = text.lines().collect();
    let Some((header, start)) = find_table(&lines) else {
        return Outcome::new(
            Verdict::NotApplicable("no-assumptions-table".into()),
            vec![format!(
                "WARNING: no decisions/assumptions log table (with a Criticality column) found in {}; skipping.",
                calc_path.display()
            )],
        );
    };

    let rows = collect_rows(&lines, start, header.len());
    let criticality_col = column(&header, "criticality");
    let status_col = column(&header, "status");
    let id_col = column(&header, "id");
    let statement_col = column(&header, "statement");
    let unresolved: Vec<&Vec<String>> = rows
        .iter()
        .filter(|row| {
            row_value(row, criticality_col).to_lowercase() == "critical"
                && !RESOLVED_STATUSES.contains(&row_value(row, status_col).to_lowercase().as_str())
        })
        .collect();

    if unresolved.is_empty() {
        let critical_count = rows
            .iter()
            .filter(|row| row_value(row, criticality_col).to_lowercase() == "critical")
            .count();
        return Outcome::new(
            Checked::new(rows.len()).map_or(
                Verdict::NotApplicable("no-critical-items".into()),
                Verdict::Passed,
            ),
            vec![format!(
                "OK: {critical_count} critical item(s) in the log, all resolved ({} rows total).",
                rows.len()
            )],
        );
    }

    let mut output = vec![format!(
        "FAIL: {} CRITICAL assumption(s)/risk(s) still unresolved in {}:",
        unresolved.len(),
        calc_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_else(|| calc_path.to_str().unwrap_or("calculations.md"))
    )];
    for row in unresolved {
        let id = row_value(row, id_col);
        let statement = row_value(row, statement_col);
        let status = row_value(row, status_col);
        let id = if id_col.is_some() { id } else { "?" };
        output.push(format!("  - {id}: \"{statement}\" -- status: {status}"));
    }
    output.push(
        "  -> Hint: confirm each in the assumptions table and set its Status to confirmed/verified/resolved/closed. These feed load-bearing/fit-critical calculations and must be confirmed (datasheet/measurement/test/literature), not just left as a guess, before this design is finalized.".to_owned(),
    );
    Outcome::new(Verdict::Fail, output)
}

#[cfg(test)]
mod tests {
    use super::run;
    use scad_core::{Checked, Verdict};
    use std::path::PathBuf;

    fn temp_file(label: &str, text: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "scad-check-assumptions-{label}-{}.md",
            std::process::id()
        ));
        assert!(std::fs::write(&path, text).is_ok());
        path
    }

    #[test]
    fn pass_reports_resolved_critical_and_ordinary_open_rows() {
        let path = temp_file(
            "pass",
            "| ID | Criticality | Statement | Status |\n|---|---|---|---|\n| A1 | Critical | Measured | Verified |\n| A2 | Ordinary | Cosmetic | Open |\n",
        );
        let outcome = run(&path);
        assert!(outcome.verdict.is_pass());
        assert_eq!(
            outcome.lines,
            ["OK: 1 critical item(s) in the log, all resolved (2 rows total)."]
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn pass_count_is_number_of_rows_examined() {
        let path = temp_file(
            "count",
            "| Criticality | Status |\n|---|---|\n| Critical | Verified |\n| Critical | Closed |\n| Ordinary | Open |\n",
        );
        let outcome = run(&path);
        assert_eq!(outcome.verdict, Verdict::Passed(Checked::new(3).unwrap()));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn fail_reports_only_unresolved_critical_rows() {
        let path = temp_file(
            "fail",
            "| ID | Criticality | Statement | Status |\n|---|---|---|---|\n| A1 | Critical | Load unknown | Open |\n| A2 | Critical | Fit unknown | In review |\n| A3 | Ordinary | Color | Open |\n",
        );
        let outcome = run(&path);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert!(outcome.lines[0].contains("2 CRITICAL"));
        assert!(outcome.lines.iter().any(|line| line.contains("A1")));
        assert!(outcome.lines.iter().any(|line| line.contains("A2")));
        assert!(!outcome.lines.iter().any(|line| line.contains("A3")));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn missing_file_uses_usage_verdict_and_exit_map_message() {
        let path = std::env::temp_dir().join(format!(
            "scad-check-assumptions-missing-{}.md",
            std::process::id()
        ));
        let outcome = run(&path);
        assert_eq!(outcome.verdict, Verdict::Usage("file not found".to_owned()));
        assert_eq!(
            outcome.stderr_lines,
            [format!("ERROR: file not found: {}", path.display())]
        );
    }
}
