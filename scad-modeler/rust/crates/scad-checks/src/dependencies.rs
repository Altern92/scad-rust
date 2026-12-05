use regex::Regex;
use scad_core::{Outcome, Verdict};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
struct Assignment {
    expression: String,
    line: usize,
}

const NOTE: &str = "  NOTE  - per change_propagation.md: if any construct was unparsed, re-run validate_scad.sh --all instead of trusting this subset. This is advisory scoping, not an automated skip mechanism -- when in doubt, the full validate_scad.sh --all remains the safe default (SKILL.md §7).";
const CONTACT_ADVICE: &str = "    -> re-run check_collisions.py / motion_sweep.py / check_bore_reachability.py for these specifically, not just the file-level parts above -- a part being 'affected' doesn't by itself say a DECLARED requirement on it needs re-checking.";

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("missing-variable", 4)],
};

fn parse_assignments(path: &Path) -> Result<(BTreeMap<String, Assignment>, Vec<String>), String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("error: cannot read {}: {e}", path.display()))?;
    let re = Regex::new(r"(?m)^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.+?)\s*;\s*(?://.*)?$")
        .map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    let mut order = Vec::new();
    for m in re.captures_iter(&text) {
        let whole = m
            .get(0)
            .ok_or_else(|| "assignment match missing".to_owned())?;
        let name = m
            .get(1)
            .ok_or_else(|| "assignment name missing".to_owned())?
            .as_str();
        let expression = m
            .get(2)
            .ok_or_else(|| "assignment expression missing".to_owned())?
            .as_str();
        if !out.contains_key(name) {
            order.push(name.to_owned());
        }
        out.insert(
            name.to_owned(),
            Assignment {
                expression: expression.to_owned(),
                line: text[..whole.start()]
                    .bytes()
                    .filter(|b| *b == b'\n')
                    .count()
                    + 1,
            },
        );
    }
    Ok((out, order))
}

fn read_json(path: &str) -> Option<Value> {
    let p = Path::new(path);
    if !p.is_file() {
        return None;
    }
    fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn json_list(value: Option<&Value>, key: &str) -> Vec<Value> {
    value
        .and_then(|v| v.get(key))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
fn name_hits(name: &Value, affected: &[String]) -> bool {
    let n = name
        .as_str()
        .map_or_else(|| name.to_string(), str::to_owned)
        .to_lowercase();
    affected.iter().any(|b| n.contains(b) || b.contains(&n))
}

/// A dependency edge (from, to).
type Edge = (String, String);

/// `change` and every variable downstream of it, with all dependency edges (from, to).
fn propagate(
    assignments: &BTreeMap<String, Assignment>,
    order: &[String],
    change: &str,
) -> Option<(BTreeSet<String>, Vec<Edge>)> {
    let names: BTreeSet<_> = assignments.keys().cloned().collect();
    let ids = Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\b").ok()?;
    let mut edges: Vec<(String, String)> = Vec::new();
    for name in order {
        let Some(a) = assignments.get(name) else {
            continue;
        };
        for token in ids.find_iter(&a.expression).map(|m| m.as_str()) {
            if names.contains(token) && token != name {
                edges.push((token.to_owned(), name.clone()));
            }
        }
    }
    let mut dirty = BTreeSet::from([change.to_owned()]);
    loop {
        let mut added = false;
        for (from, to) in &edges {
            if dirty.contains(from) && dirty.insert(to.clone()) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    Some((dirty, edges))
}

/// Part files in `parts_dir` (file name -> the dirty variables each one names).
fn part_files(
    dirty: &BTreeSet<String>,
    parts_dir: Option<&Path>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut parts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if let Some(dir) = parts_dir.filter(|p| p.is_dir())
        && let Ok(entries) = fs::read_dir(dir)
    {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) != Some("scad") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let found: BTreeSet<_> = dirty
                .iter()
                .filter(|n| {
                    Regex::new(&format!(r"\b{}\b", regex::escape(n)))
                        .is_ok_and(|r| r.is_match(&text))
                })
                .cloned()
                .collect();
            if !found.is_empty()
                && let Some(filename) = p.file_name().and_then(|s| s.to_str())
            {
                parts.insert(filename.to_owned(), found);
            }
        }
    }
    parts
}

/// The part files (stems) in `parts_dir` that use `change` or a variable derived from it in
/// `scad`; `None` when `scad` does not assign `change`. Same rule as `check-dependencies --change`.
pub fn affected(scad: &Path, change: &str, parts_dir: Option<&Path>) -> Option<BTreeSet<String>> {
    let (assignments, order) = parse_assignments(scad).ok()?;
    if !assignments.contains_key(change) {
        return None;
    }
    let (dirty, _) = propagate(&assignments, &order, change)?;
    Some(
        part_files(&dirty, parts_dir)
            .keys()
            .filter_map(|f| {
                Path::new(f)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_owned)
            })
            .collect(),
    )
}

fn run_change(
    change: &str,
    scad: &str,
    parts_dir: Option<&Path>,
    joints_path: &str,
    bores_path: &str,
) -> Outcome {
    let (assignments, order) = match parse_assignments(Path::new(scad)) {
        Ok(v) => v,
        Err(e) => return Outcome::new(Verdict::Usage("read".into()), vec![]).with_stderr(vec![e]),
    };
    let Some(root) = assignments.get(change) else {
        return Outcome::new(Verdict::Inconclusive("missing-variable".into()), vec![]).with_stderr(
            vec![format!("error: variable '{change}' not found in {scad}")],
        );
    };
    let Some((dirty, edges)) = propagate(&assignments, &order, change) else {
        return Outcome::new(Verdict::Fail, vec![]);
    };
    let downstream = dirty
        .iter()
        .filter(|v| v.as_str() != change)
        .cloned()
        .collect::<Vec<_>>();
    let relevant: Vec<_> = edges.iter().filter(|(_, to)| dirty.contains(to)).collect();
    let parts = part_files(&dirty, parts_dir);
    let affected: Vec<String> = parts
        .keys()
        .map(|f| {
            Path::new(f)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(f)
                .to_lowercase()
        })
        .collect();
    let joints = read_json(joints_path);
    let bores_data = read_json(bores_path);
    let mut contacts: Vec<Vec<Value>> = Vec::new();
    let mut motion = Vec::new();
    let mut bores = Vec::new();
    let mut contact_source = json_list(joints.as_ref(), "contacts");
    if let Some(Value::Array(a)) = joints.as_ref() {
        contact_source = a.clone();
    }
    for c in contact_source {
        if let Some(pair) = c.get("pair").and_then(Value::as_array)
            && pair.len() == 2
            && pair.iter().any(|p| name_hits(p, &affected))
        {
            contacts.push(pair.clone());
        }
    }
    for m in json_list(joints.as_ref(), "motion") {
        if m.get("drivers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|d| d.get("part").is_some_and(|p| name_hits(p, &affected)))
        {
            motion.push(
                m.get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned(),
            );
        }
    }
    if let Some(Value::Array(a)) = bores_data.as_ref() {
        for b in a {
            if b.get("part").is_some_and(|p| name_hits(p, &affected)) {
                bores.push(
                    b.get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_owned(),
                );
            }
        }
    }
    let class = if !motion.is_empty() {
        "C5"
    } else if !contacts.is_empty() {
        "C4"
    } else if !bores.is_empty() {
        "C3"
    } else if !affected.is_empty() {
        "C2"
    } else {
        "C1"
    };
    let (desc, validation) = match class {
        "C5" => (
            "reaches a declared motion driver",
            "full validate_scad.sh --all -- a motion/ratio change invalidates the static collision precondition AND the sweep, not just one local check",
        ),
        "C4" => (
            "reaches a declared cross-part contact",
            "the affected part(s) plus check_collisions.py for the affected contact(s)",
        ),
        "C3" => (
            "reaches a declared bore",
            "the affected part(s) plus check_bore_reachability.py for the affected bore(s)",
        ),
        "C2" => (
            "reaches a part file, but no declared cross-part contact, motion, or bore",
            "part-local geometry (connectivity/bbox/features) for the affected part(s)",
        ),
        _ => (
            "no downstream part or declared requirement",
            "recalculate affected formulas/asserts only -- no render needed",
        ),
    };
    let mut lines = vec![
        format!("Change: {change} (line {} in {scad})", root.line),
        format!(
            "  expr  - {}",
            if downstream.is_empty() {
                "(none)".into()
            } else {
                downstream.join(", ")
            }
        ),
        format!(
            "  parts - {}",
            if parts.is_empty() {
                "(none)".into()
            } else {
                parts
                    .iter()
                    .map(|(f, v)| {
                        format!(
                            "{} ({})",
                            f,
                            v.iter().cloned().collect::<Vec<_>>().join(", ")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ),
        format!(
            "  edges - {} dependency edge(s): {}",
            relevant.len(),
            if relevant.is_empty() {
                "none".into()
            } else {
                relevant
                    .iter()
                    .map(|(f, t)| format!("{f}->{t}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ),
        format!("  edit class - {class} ({desc})"),
        format!("    minimum validation - {validation}"),
    ];
    if joints.is_some() || bores_data.is_some() {
        lines.push(format!(
            "  requirement influence (from {joints_path}/{bores_path}, if present):"
        ));
        lines.push(format!(
            "    contacts affected - {}",
            if contacts.is_empty() {
                "(none)".into()
            } else {
                contacts
                    .iter()
                    .map(|p| {
                        format!(
                            "{}<->{}",
                            p[0].as_str().unwrap_or(""),
                            p[1].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ));
        lines.push(format!(
            "    motion affected   - {}",
            if motion.is_empty() {
                "(none)".into()
            } else {
                motion.join(", ")
            }
        ));
        lines.push(format!(
            "    bores affected    - {}",
            if bores.is_empty() {
                "(none)".into()
            } else {
                bores.join(", ")
            }
        ));
        if !contacts.is_empty() || !motion.is_empty() || !bores.is_empty() {
            lines.push(CONTACT_ADVICE.into());
        }
    }
    lines.push(NOTE.into());
    Outcome::new(Verdict::Pass, lines)
}

pub fn run_all(scad: &Path) -> Outcome {
    let (assignments, order) = match parse_assignments(scad) {
        Ok(v) => v,
        Err(e) => return Outcome::new(Verdict::Usage("read".into()), vec![]).with_stderr(vec![e]),
    };
    let names: BTreeSet<String> = assignments.keys().cloned().collect();
    let ids = Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\b");
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for name in order {
        let Some(a) = assignments.get(&name) else {
            continue;
        };
        nodes.push(json!({"name":name,"line":a.line,"expression":a.expression}));
        if let Ok(re) = &ids {
            for token in re.find_iter(&a.expression).map(|m| m.as_str()) {
                if names.contains(token) && token != name {
                    edges.push(json!({"from":token,"to":name}));
                }
            }
        }
    }
    let rendered =
        serde_json::to_string_pretty(&json!({"nodes":nodes,"edges":edges})).unwrap_or_default();
    let mut outcome = Outcome::new(Verdict::Pass, vec![rendered]);
    if assignments.is_empty() {
        outcome
            .stderr_lines
            .push("note: no top-level assignments found; nothing to graph.".into());
    }
    Outcome::new(outcome.verdict, outcome.lines).with_stderr(outcome.stderr_lines)
}

pub fn run_change_args(
    change: &str,
    scad: &Path,
    parts: Option<&Path>,
    joints: &Path,
    bores: &Path,
) -> Outcome {
    run_change(
        change,
        &scad.display().to_string(),
        parts,
        &joints.display().to_string(),
        &bores.display().to_string(),
    )
}

#[cfg(test)]
#[test]
fn missing_scad_is_a_usage_error() {
    let result = run_all(Path::new("missing-direct-dependency-source.scad"));
    assert!(matches!(result.verdict, Verdict::Usage(_)));
}

#[cfg(test)]
#[test]
fn affected_follows_derived_variables_into_part_files() {
    let root = std::env::temp_dir().join(format!("scad-affected-{}", scad_core::unique_suffix()));
    let _ = fs::create_dir_all(root.join("parts"));
    let _ = fs::write(
        root.join("params.scad"),
        "gap = 0.2;\nbore = 10 + gap;\nother = 3;\n",
    );
    let _ = fs::write(root.join("parts/lid.scad"), "cylinder(d = bore);\n");
    let _ = fs::write(root.join("parts/base.scad"), "cube(other);\n");
    let parts = root.join("parts");
    let found = affected(&root.join("params.scad"), "gap", Some(&parts));
    let missing = affected(&root.join("params.scad"), "nope", Some(&parts));
    let _ = fs::remove_dir_all(&root);
    assert_eq!(found, Some(BTreeSet::from(["lid".to_owned()])));
    assert_eq!(missing, None);
}
