use regex::Regex;
use scad_core::{Checked, ExitMap, Outcome, Verdict};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("read", 1), ("missing plan", 2)],
};

fn section_map(lines: &[&str]) -> BTreeMap<String, Vec<String>> {
    let mut sections = BTreeMap::new();
    let mut current: Option<String> = None;
    let Ok(section_re) = Regex::new(r"^\s*##\s+(.+?)\s*$") else {
        return sections;
    };
    for line in lines {
        if let Some(captures) = section_re.captures(line) {
            if let Some(heading) = captures.get(1) {
                let key = heading.as_str().to_lowercase();
                sections.insert(key.clone(), Vec::new());
                current = Some(key);
            }
        } else if let Some(key) = &current
            && let Some(section) = sections.get_mut(key)
        {
            section.push((*line).to_owned());
        }
    }
    sections
}

fn is_separator_row(line: &str) -> bool {
    line.trim()
        .chars()
        .all(|c| c.is_whitespace() || matches!(c, '|' | ':' | '-'))
}

fn table_rows(lines: &[String]) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut header_seen = false;
    for line in lines {
        let trimmed = line.trim();
        if !(trimmed.starts_with('|') && trimmed.ends_with('|')) {
            if header_seen {
                break;
            }
            continue;
        }
        if is_separator_row(trimmed) {
            continue;
        }
        let inner = &trimmed[1..trimmed.len() - 1];
        let cells: Vec<String> = inner
            .split('|')
            .map(|cell| cell.trim().to_owned())
            .collect();
        if !header_seen {
            header_seen = true;
            continue;
        }
        if cells.iter().any(|cell| !cell.is_empty()) {
            rows.push(cells);
        }
    }
    rows
}

fn plan_exemption(plan_text: &str) -> Option<String> {
    let exemption_re = Regex::new(r"<!--\s*PLAN_EXEMPT\s*:\s*(.*?)\s*-->").ok()?;
    exemption_re
        .captures(plan_text)
        .and_then(|captures| captures.get(1))
        .map(|reason| reason.as_str().to_owned())
}

fn architecture_check(
    plan_text: &str,
    sections: &BTreeMap<String, Vec<String>>,
) -> (Option<String>, Option<String>) {
    if let Some(reason) = plan_exemption(plan_text) {
        return (None, Some(format!("exempt: {reason}")));
    }
    let options = sections
        .get("architecture options")
        .map_or_else(Vec::new, |lines| table_rows(lines));
    if options.len() < 2 {
        return (
            Some(format!(
                "fewer than 2 architecture options listed (found {}), and no <!-- PLAN_EXEMPT: ... --> declared -- \
                 comparing one option against itself isn't a comparison. Hint: list at least two options in \
                 ## Architecture options, or add <!-- PLAN_EXEMPT: reason -->.",
                options.len()
            )),
            None,
        );
    }
    (None, Some(format!("{} options listed", options.len())))
}

fn decision_check(sections: &BTreeMap<String, Vec<String>>) -> Option<String> {
    let rows = sections
        .get("decision")
        .map_or_else(Vec::new, |lines| table_rows(lines));
    let confirmed = rows.iter().any(|row| {
        row.len() >= 5
            && row[1].eq_ignore_ascii_case("decision")
            && matches!(
                row[4].to_lowercase().as_str(),
                "confirmed" | "verified" | "resolved"
            )
    });
    (!confirmed).then(|| {
        "no 'Decision' row with Status: Confirmed found in the ## Decision table -- \
         options were compared but nothing was actually chosen. Hint: add a Decision row with \
         Status Confirmed to the ## Decision table."
            .to_owned()
    })
}

fn layout_names(layout_text: &str) -> Vec<String> {
    let Ok(layout_re) = Regex::new(r#"\[\s*"([^"]+)"\s*,"#) else {
        return Vec::new();
    };
    layout_re
        .captures_iter(layout_text)
        .filter_map(|captures| captures.get(1).map(|name| name.as_str().to_owned()))
        .collect()
}

fn parts_check(
    sections: &BTreeMap<String, Vec<String>>,
    layout_path: Option<&Path>,
) -> Result<(Option<String>, Option<String>, usize), String> {
    let Some(path) = layout_path.filter(|p| p.is_file()) else {
        return Ok((
            None,
            Some("no layout.scad given/found -- skipped".to_owned()),
            0,
        ));
    };
    let layout_text = fs::read_to_string(path)
        .map_err(|error| format!("check_plan.py: error: could not read layout file: {error}"))?;
    let names: BTreeSet<String> = layout_names(&layout_text).into_iter().collect();
    if names.is_empty() {
        return Ok((
            None,
            Some("layout.scad has no LAYOUT entries yet -- skipped".to_owned()),
            0,
        ));
    }
    let planned: Vec<String> = sections
        .get("parts and dependency order")
        .map_or_else(Vec::new, |lines| table_rows(lines))
        .into_iter()
        .filter_map(|row| row.into_iter().next())
        .collect();
    let mut missing: Vec<String> = names
        .iter()
        .filter(|name| !planned.contains(name))
        .cloned()
        .collect();
    missing.sort();
    missing.dedup();
    if !missing.is_empty() {
        return Ok((
            Some(format!(
                "layout.scad names part(s) not in the plan's parts table: {} -- invented during detailing, skipped \
                 planning entirely. Hint: add the part(s) to the plan's parts table, or remove them from layout.scad.",
                missing.join(", ")
            )),
            None,
            0,
        ));
    }
    Ok((
        None,
        Some(format!("{} layout part(s), all planned", names.len())),
        names.len(),
    ))
}

/// Native Rust implementation of the text-only planning check.
pub fn run(plan_path: &Path, layout_path: Option<&Path>) -> Outcome {
    if !plan_path.is_file() {
        let name = plan_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("plan.md");
        return Outcome::new(
            Verdict::NotApplicable("missing plan".into()),
            vec![format!(
                "WARNING: no {name} found; skipping (not opted in). See templates/plan.md if this assembly has a genuinely uncertain architecture (SKILL.md §0.5)."
            )],
        );
    }
    let plan_text = match fs::read_to_string(plan_path) {
        Ok(text) => text,
        Err(error) => {
            return Outcome::new(Verdict::Inconclusive("read".into()), Vec::new()).with_stderr(
                vec![format!(
                    "check_plan.py: error: could not read plan file: {error}"
                )],
            );
        }
    };
    let lines: Vec<&str> = plan_text.lines().collect();
    let sections = section_map(&lines);
    let mut failures = Vec::new();
    let mut notes = Vec::new();

    let mut judged = 0usize;
    let (failure, note) = architecture_check(&plan_text, &sections);
    if let Some(message) = failure {
        failures.push(message);
    }
    if let Some(message) = note {
        if !message.starts_with("exempt:") {
            judged += 1;
        }
        notes.push(message);
    }

    if let Some(message) = decision_check(&sections) {
        failures.push(message);
    } else {
        judged += 1;
        notes.push("decision confirmed".to_owned());
    }

    let (failure, note, parts_judged) = match parts_check(&sections, layout_path) {
        Ok(result) => result,
        Err(error) => {
            return Outcome::new(Verdict::Inconclusive("read".into()), Vec::new())
                .with_stderr(vec![error]);
        }
    };
    if let Some(message) = failure {
        failures.push(message);
    }
    if let Some(message) = note {
        notes.push(message);
    }
    judged += parts_judged;

    if failures.is_empty() {
        let name = plan_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("plan.md");
        Outcome::new(
            Checked::new(judged).map_or(Verdict::Done, Verdict::Passed),
            vec![format!("OK: {name} -- {}.", notes.join("; "))],
        )
    } else {
        let name = plan_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("plan.md");
        let mut output = vec![format!("FAIL: {name} is incomplete:")];
        output.extend(failures.into_iter().map(|failure| format!("  - {failure}")));
        Outcome::new(Verdict::Fail, output)
    }
}

#[cfg(test)]
mod tests {
    use super::{architecture_check, decision_check, section_map};

    #[test]
    fn plan_requires_an_architecture_choice_and_accepts_an_explicit_exemption() {
        let plan = "## Architecture options\n| Option | Design |\n|---|---|\n| A | Plate |\n\n\
                    ## Decision\n| ID | Type | Impact | Text | Status |\n|---|---|---|---|---|\n\
                    | 1 | Decision | Low | Keep the plate | Confirmed |";
        let sections = section_map(&plan.lines().collect::<Vec<_>>());
        assert!(architecture_check(plan, &sections).0.is_some());
        assert!(decision_check(&sections).is_none());

        let exempt = "<!-- PLAN_EXEMPT: flat spacer -->";
        assert_eq!(
            architecture_check(exempt, &sections),
            (None, Some("exempt: flat spacer".to_owned())),
        );
    }

    #[test]
    fn real_plan_check_counts_two_judgments() {
        let dir = std::env::temp_dir().join(format!("plan-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plan = dir.join("plan.md");
        std::fs::write(&plan, "## Architecture options\n| Option | Design |\n|---|---|\n| A | Plate |\n| B | Beam |\n\n## Decision\n| ID | Type | Impact | Text | Status |\n|---|---|---|---|---|\n| 1 | Decision | Low | Keep plate | Confirmed |\n").unwrap();
        let out = super::run(&plan, None);
        assert_eq!(
            out.verdict,
            scad_core::Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exempt_plan_counts_only_the_confirmed_decision() {
        let dir = std::env::temp_dir().join(format!("plan-exempt-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plan = dir.join("plan.md");
        std::fs::write(&plan, "<!-- PLAN_EXEMPT: flat spacer -->\n\n## Decision\n| ID | Type | Impact | Text | Status |\n|---|---|---|---|---|\n| 1 | Decision | Low | Keep plate | Confirmed |\n").unwrap();
        let out = super::run(&plan, None);
        assert_eq!(
            out.verdict,
            scad_core::Verdict::Passed(scad_core::Checked::new(1).unwrap())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn real_plan_check_counts_each_layout_part_comparison() {
        let dir = std::env::temp_dir().join(format!("plan-layout-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plan = dir.join("plan.md");
        let layout = dir.join("layout.scad");
        std::fs::write(&plan, "## Architecture options\n| Option | Design |\n|---|---|\n| A | Plate |\n| B | Beam |\n\n## Decision\n| ID | Type | Impact | Text | Status |\n|---|---|---|---|---|\n| 1 | Decision | Low | Keep plate | Confirmed |\n\n## Parts and dependency order\n| Part | Order |\n|---|---|\n| base | 1 |\n| cover | 2 |\n").unwrap();
        std::fs::write(&layout, "LAYOUT = [[\"base\", 0], [\"cover\", 1]];\n").unwrap();
        let out = super::run(&plan, Some(&layout));
        assert_eq!(
            out.verdict,
            scad_core::Verdict::Passed(scad_core::Checked::new(4).unwrap())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
