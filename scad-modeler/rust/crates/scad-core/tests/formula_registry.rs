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

/// `pub const NAME: &str = "ID";` lines of formula.rs.
fn registry_ids(source: &str) -> Vec<String> {
    source
        .lines()
        .filter(|line| line.starts_with("pub const ") && line.contains(": &str = \""))
        .filter_map(|line| line.split('"').nth(1).map(str::to_owned))
        .collect()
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

#[test]
fn every_registered_formula_has_a_complete_entry_and_existing_tests() {
    let source = std::fs::read_to_string(manifest().join("src/formula.rs")).unwrap_or_default();
    let ids = registry_ids(&source);
    assert!(ids.len() >= 11, "registry parsed {ids:?}");
    let mut sources = Vec::new();
    rust_sources(&manifest().join(".."), &mut sources);
    let formulas = manifest().join("../../../formulas");
    let found = problems(&ids, &formulas, &sources);
    assert!(found.is_empty(), "{found:#?}");
    // Every entry file is registered too, so an orphan entry cannot claim coverage.
    for entry in std::fs::read_dir(&formulas).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().replace(".toml", "");
        assert!(
            ids.contains(&name),
            "formulas/{name}.toml has no const in formula.rs"
        );
    }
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
