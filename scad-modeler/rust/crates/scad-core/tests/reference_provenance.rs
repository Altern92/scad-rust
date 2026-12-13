//! AC-R30.1 gate: every golden/oracle file, test data table, genkit expected message and bench
//! expected file is listed by its repository path in `docs/spec/reference-provenance.md`.
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

/// Repository-relative paths (with `/`) of the files that hold reference values.
fn reference_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(name.as_str(), ".git" | "target" | "node_modules") {
                reference_files(root, &path, out);
            }
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let table = matches!(ext, "tsv" | "csv" | "json" | "toml");
        let bench = rel.starts_with("bench/") || rel.starts_with("scad-modeler/bench/");
        if name.contains("golden")
            || (name.contains("oracle") && table)
            || (rel.contains("/tests/data/") && matches!(ext, "tsv" | "csv"))
            || rel.starts_with("scad-modeler/tests/genkit/expected/")
            || (bench && matches!(ext, "tsv" | "csv" | "toml"))
            || rel == "bench/reference/run.sh"
        {
            out.push(rel);
        }
    }
}

fn unlisted(files: &[String], doc: &str) -> Vec<String> {
    files
        .iter()
        .filter(|f| !doc.contains(&format!("`{f}`")))
        .cloned()
        .collect()
}

#[test]
fn every_golden_and_bench_expected_file_is_in_the_provenance_document() {
    let root = repo();
    let doc =
        std::fs::read_to_string(root.join("docs/spec/reference-provenance.md")).unwrap_or_default();
    assert!(
        !doc.is_empty(),
        "docs/spec/reference-provenance.md is missing"
    );
    let mut files = Vec::new();
    reference_files(&root, &root, &mut files);
    files.sort();
    // The known families must be found, or the walk itself is broken.
    for must in [
        "scad-modeler/rust/crates/scad-mesh/tests/data/mesh_golden.tsv",
        "scad-modeler/rust/crates/scad-mesh/tests/golden_load.rs",
        "scad-modeler/tests/genkit/expected/box_wall.txt",
        "bench/external/cases.tsv",
        "scad-modeler/bench/fea/benchmarks.toml",
    ] {
        assert!(files.iter().any(|f| f == must), "walk missed {must}");
    }
    let missing = unlisted(&files, &doc);
    assert!(
        missing.is_empty(),
        "not listed in docs/spec/reference-provenance.md: {missing:#?}"
    );
}

#[test]
fn provenance_gate_names_an_unlisted_file() {
    let files = vec!["a/golden_x.rs".to_owned(), "bench/b/cases.tsv".to_owned()];
    assert_eq!(
        unlisted(&files, "| `a/golden_x.rs` | ... |"),
        ["bench/b/cases.tsv"]
    );
    // A bare mention without backticks (e.g. inside prose) does not count as a row.
    assert_eq!(
        unlisted(&files, "a/golden_x.rs `bench/b/cases.tsv`"),
        ["a/golden_x.rs"]
    );
}
