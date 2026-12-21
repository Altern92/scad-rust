//! Formula registry gate (NEXT.md [E]): every `scad_core::formula` ID has `formulas/<ID>.toml`
//! with all keys, and the named reference and negative tests exist in the workspace.
use std::path::{Path, PathBuf};

const KEYS: [&str; 8] = [
    "equation",
    "source",
    "source_status",
    "assumptions",
    "validity",
    "units",
    "reference_test",
    "negative_test",
];

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// shortcut: a line-based `key = value` reader, not a TOML parser (no toml crate); upgrade when an
/// entry needs tables or multi-line strings.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, rest) = line.split_once('=')?;
        (name.trim() == key).then(|| rest.trim())
    })
}

fn rust_sources(dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() && !path.ends_with("target") {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(std::fs::read_to_string(&path).unwrap_or_default());
        }
    }
}

/// CI runs every `#[test]` in the workspace and fails on a failing one, so a named test passes in
/// CI only if it carries `#[test]` and no `#[ignore]` among the attributes right above it.
fn runs_as_test(source: &str, signature: &str) -> bool {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    lines.iter().enumerate().any(|(i, line)| {
        line.contains(signature) && {
            let attributes: Vec<&str> = lines[..i]
                .iter()
                .rev()
                .take_while(|l| l.starts_with("#["))
                .copied()
                .collect();
            attributes.contains(&"#[test]") && !attributes.iter().any(|a| a.starts_with("#[ignore"))
        }
    })
}

fn problems(ids: &[String], formulas: &Path, sources: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for id in ids {
        let Ok(text) = std::fs::read_to_string(formulas.join(format!("{id}.toml"))) else {
            found.push(format!("{id}: no formulas/{id}.toml"));
            continue;
        };
        for key in KEYS {
            match value(&text, key) {
                None | Some("" | "\"\"" | "[]") => found.push(format!("{id}: missing {key}")),
                Some(v) if key.ends_with("_test") => {
                    let name = v.trim_matches('"');
                    let signature = format!("fn {name}()");
                    if !sources.iter().any(|s| s.contains(&signature)) {
                        found.push(format!("{id}: {key} {name} is not a test in the workspace"));
                    } else if !sources.iter().any(|s| runs_as_test(s, &signature)) {
                        found.push(format!("{id}: {key} {name} is not a #[test] that CI runs"));
                    }
                }
                Some(_) => {}
            }
        }
        match value(&text, "source_status").map(|v| v.trim_matches('"')) {
            Some("verified") => {
                if matches!(value(&text, "source_url"), None | Some("" | "\"\"")) {
                    found.push(format!("{id}: source_status verified needs a source_url"));
                }
            }
            Some("secondary" | "not found") | None => {}
            Some(other) => found.push(format!("{id}: unknown source_status {other}")),
        }
        if value(&text, "id").map(|v| v.trim_matches('"')) != Some(id.as_str()) {
            found.push(format!("{id}: id key does not match the file name"));
        }
    }
    found
}

fn source_has_edition(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    lower.contains("edition")
        || lower.contains(" ed.")
        || lower.contains("version")
        || source
            .split(|c: char| !c.is_ascii_digit())
            .any(|part| part.len() == 4)
}

fn source_has_clause(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    let numbered_clause = source
        .split(|c: char| c.is_whitespace() || c == ',')
        .any(|word| {
            let parts: Vec<&str> = word
                .trim_matches(|c: char| !c.is_ascii_digit())
                .split('.')
                .collect();
            parts.len() >= 2
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        });
    numbered_clause
        || [
            "clause",
            "section",
            "chapter",
            "ch. ",
            "sec. ",
            "§",
            "eq.",
            "eqs.",
            "equation",
            "table",
            "slide",
            "example",
            "definition",
            "lines ",
            "p. ",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
}

fn citation_problems(ids: &[String], formulas: &Path) -> Vec<String> {
    ids.iter()
        .flat_map(|id| {
            let text =
                std::fs::read_to_string(formulas.join(format!("{id}.toml"))).unwrap_or_default();
            let status = value(&text, "source_status").map(|v| v.trim_matches('"'));
            if status == Some("not found") {
                return Vec::new();
            }
            let Some(source) = value(&text, "source") else {
                return vec![format!("{id}: missing source")];
            };
            let source = source.trim_matches('"');
            let mut found = Vec::new();
            if !source_has_edition(source) {
                found.push(format!("{id}: source has no edition"));
            }
            if !source_has_clause(source) {
                found.push(format!("{id}: source has no clause"));
            }
            found
        })
        .collect()
}

#[test]
fn registry_gate_requires_edition_and_clause_except_for_unavailable_sources() {
    let dir = std::env::temp_dir().join(format!("formula-citation-{}", scad_core::unique_suffix()));
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let entry = |id: &str, source: &str, status: &str| {
        format!(
            "id = \"{id}\"\nequation = \"x\"\nsource = \"{source}\"\nsource_status = \"{status}\"\nassumptions = [\"a\"]\nvalidity = \"all real x\"\nunits = \"mm\"\nreference_test = \"ref_t\"\nnegative_test = \"neg_t\"\n"
        )
    };
    std::fs::write(
        dir.join("C-001.toml"),
        entry("C-001", "Standard 2024, edition 2, clause 3.1", "secondary"),
    )
    .unwrap_or_default();
    std::fs::write(
        dir.join("C-002.toml"),
        entry("C-002", "Standard 2024, edition 2", "secondary"),
    )
    .unwrap_or_default();
    std::fs::write(
        dir.join("C-003.toml"),
        entry("C-003", "source not located", "not found"),
    )
    .unwrap_or_default();
    std::fs::write(
        dir.join("C-004.toml"),
        entry("C-004", "Standard, clause 3.1", "secondary"),
    )
    .unwrap_or_default();
    let ids = ["C-001", "C-002", "C-003", "C-004"].map(str::to_owned);
    let found = citation_problems(&ids, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        found,
        [
            "C-002: source has no clause",
            "C-004: source has no edition"
        ]
    );
}

#[test]
fn citation_gate_accepts_common_clause_forms_and_rejects_a_bare_page_title() {
    for source in [
        "Shigley's Mechanical Engineering Design, 10th ed., Eqs. 6-13 through 6-16.",
        "JCGM 106:2012 (BIPM, October 2012): 5.1.3",
        "Cornell CS 569 (Spring 2008), slide 2",
    ] {
        assert!(
            source_has_edition(source) && source_has_clause(source),
            "{source}"
        );
    }
    assert!(!source_has_clause(
        "E. W. Weisstein, Symmetric Difference, MathWorld, an outline"
    ));
}

#[test]
fn every_registered_formula_source_names_edition_and_clause() {
    let ids: Vec<String> = scad_core::formula::ALL
        .iter()
        .map(|s| s.to_string())
        .collect();
    let formulas = manifest().join("../../../formulas");
    let found = citation_problems(&ids, &formulas);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn every_registered_formula_has_a_complete_entry_and_existing_tests() {
    // IDs are generated by build.rs from formulas/*.toml, so every entry file is registered.
    let ids: Vec<String> = scad_core::formula::ALL
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(ids.len() >= 11, "registry parsed {ids:?}");
    let mut sources = Vec::new();
    rust_sources(&manifest().join(".."), &mut sources);
    let formulas = manifest().join("../../../formulas");
    let found = problems(&ids, &formulas, &sources);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn registry_gate_names_the_id_of_a_missing_file_or_a_missing_source() {
    let dir = std::env::temp_dir().join(format!("formula-reg-{}", scad_core::unique_suffix()));
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let entry = "id = \"X-002\"\nequation = \"a\"\nsource_status = \"not found\"\nassumptions = [\"b\"]\nvalidity = \"c\"\nunits = \"d\"\nreference_test = \"ref_t\"\nnegative_test = \"neg_t\"\n";
    std::fs::write(dir.join("X-002.toml"), entry).unwrap_or_default();
    let sources = vec!["#[test]\nfn ref_t() {}\n#[test]\nfn neg_t() {}".to_owned()];
    let found = problems(&["X-001".into(), "X-002".into()], &dir, &sources);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        found,
        ["X-001: no formulas/X-001.toml", "X-002: missing source"]
    );
}

#[test]
fn registry_gate_rejects_reference_or_negative_tests_that_ci_would_not_run() {
    let dir = std::env::temp_dir().join(format!("formula-run-{}", scad_core::unique_suffix()));
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let entry = |id: &str| {
        format!(
            "id = \"{id}\"\nequation = \"a\"\nsource = \"s\"\nsource_status = \"not found\"\nassumptions = [\"b\"]\nvalidity = \"c\"\nunits = \"d\"\nreference_test = \"ref_{id}\"\nnegative_test = \"neg_{id}\"\n"
        )
    };
    for id in ["Z1", "Z2"] {
        std::fs::write(dir.join(format!("{id}.toml")), entry(id)).unwrap_or_default();
    }
    // Z1: a plain helper and an ignored test; Z2: both run (extra attributes are fine).
    let sources = vec![
        "fn ref_Z1() {}\n#[test]\n#[ignore = \"slow\"]\nfn neg_Z1() {}\n#[test]\nfn ref_Z2() {}\n#[test]\n#[allow(clippy::unwrap_used)]\nfn neg_Z2() {}".to_owned(),
    ];
    let found = problems(&["Z1".into(), "Z2".into()], &dir, &sources);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        found,
        [
            "Z1: reference_test ref_Z1 is not a #[test] that CI runs",
            "Z1: negative_test neg_Z1 is not a #[test] that CI runs",
        ]
    );
}

#[test]
fn registry_gate_rejects_a_verified_source_without_url_or_an_unknown_status() {
    let dir = std::env::temp_dir().join(format!("formula-src-{}", scad_core::unique_suffix()));
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let base = "equation = \"a\"\nsource = \"s\"\nassumptions = [\"b\"]\nvalidity = \"c\"\nunits = \"d\"\nreference_test = \"ref_t\"\nnegative_test = \"neg_t\"\n";
    let entries = [
        ("Y-001", "source_status = \"verified\"\n"),
        ("Y-002", "source_status = \"verified\"\nsource_url = \"\"\n"),
        ("Y-003", "source_status = \"maybe\"\n"),
        (
            "Y-004",
            "source_status = \"verified\"\nsource_url = \"https://example.org\"\n",
        ),
        ("Y-005", "source_status = \"secondary\"\n"),
    ];
    for (id, extra) in entries {
        let text = format!("id = \"{id}\"\n{base}{extra}");
        std::fs::write(dir.join(format!("{id}.toml")), text).unwrap_or_default();
    }
    let ids: Vec<String> = entries.iter().map(|(id, _)| (*id).to_owned()).collect();
    let sources = vec!["#[test]\nfn ref_t() {}\n#[test]\nfn neg_t() {}".to_owned()];
    let found = problems(&ids, &dir, &sources);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        found,
        [
            "Y-001: source_status verified needs a source_url",
            "Y-002: source_status verified needs a source_url",
            "Y-003: unknown source_status maybe",
        ]
    );
}

/// String literals like `"NUM-099"` whose prefix is a registry prefix but which have no entry.
/// Constants (`formula::NUM_001`) only exist for registered IDs (build.rs), so literals are the gap.
/// shortcut: splits on every `"`, so an escaped quote can shift pairing and miss a literal; upgrade to a
/// Rust tokenizer if a miss is seen.
fn unregistered_literals(ids: &[String], sources: &[String]) -> Vec<String> {
    let prefixes: Vec<&str> = ids.iter().filter_map(|id| id.split('-').next()).collect();
    let mut found = Vec::new();
    for source in sources {
        for literal in source.split('"').skip(1).step_by(2) {
            let Some((prefix, number)) = literal.split_once('-') else {
                continue;
            };
            if prefixes.contains(&prefix)
                && number.len() == 3
                && number.bytes().all(|b| b.is_ascii_digit())
                && !ids.iter().any(|id| id == literal)
                && !found.iter().any(|f| f == literal)
            {
                found.push(literal.to_owned());
            }
        }
    }
    found
}

#[test]
fn every_formula_id_named_in_the_workspace_has_a_registry_entry() {
    let ids: Vec<String> = scad_core::formula::ALL
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut sources = Vec::new();
    rust_sources(&manifest().join(".."), &mut sources);
    assert!(sources.len() > 50, "read {} sources", sources.len());
    let found = unregistered_literals(&ids, &sources);
    assert!(
        found.is_empty(),
        "formula IDs without a registry entry: {found:?}"
    );
    // Negative case: a checker naming an unregistered formula of a known family fails the gate;
    // other quoted text (requirement IDs, a registered ID) does not.
    // The unregistered ID is built at run time, or this file would fail its own scan.
    let missing = format!("NUM-{}", 999);
    let checker =
        format!("record.formulas = vec![\"NUM-001\", \"{missing}\"]; let r = \"REQ-001\";");
    assert_eq!(unregistered_literals(&ids, &[checker]), [missing]);
}
