#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod acceptance;
pub mod assembly_sequence;
pub mod attachment;
pub mod audit;
pub mod behavior;
pub mod bore_candidates;
pub mod bore_reachability;
pub mod budget;
pub mod check_assumptions;
pub mod check_connectivity;
pub mod check_features;
pub mod check_fits;
pub mod check_joint_graph;
pub mod check_limits;
pub mod check_param_context;
pub mod check_plan;
pub mod check_proportions;
pub mod check_relations;
pub mod check_rules;
pub mod check_sensitivity;
pub mod check_service_envelope;
pub mod check_silhouette;
pub mod check_stackup;
pub mod check_topology;
pub mod collisions;
pub mod compare;
pub mod dependencies;
pub mod diff;
pub mod dimensions;
pub mod drawing;
pub mod dynamics;
pub mod env_gate;
pub mod fasteners;
pub mod fea;
pub mod feature_discovery;
mod fit_limits;
pub mod gcode;
pub mod genkit;
pub mod incidents;
pub mod intake;
pub mod margin_provenance;
mod mesh_assets;
pub mod metal_dfm;
pub mod metal_strength;
pub mod metrology;
pub mod model;
pub mod motion_sweep;
pub mod pmi;
pub mod printability;
mod process;
pub mod receipt_sign;
pub mod requirements;
pub mod scad_lint;
mod scad_render;
pub mod service_access;
pub mod slicer_oracle;
pub mod step;
pub mod stl_extent;
pub mod strength;
pub mod subfeature_overlap;
pub mod validate;
pub mod validation_log;
mod volume_formula;
pub mod voxel_audit;
pub mod wear;
/// Compile a regex literal that is fixed at build time. The one allowed panic
/// site for static patterns; `every_static_regex_compiles` forces each of them.
#[allow(clippy::expect_used)]
pub(crate) fn static_regex(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).expect("static regex pattern is valid")
}

/// This checker build (#109): `g<commit>` for a build from a clean git tree; for a dirty tree or a
/// build without git (crates.io, tarball) the SHA-256 of the running executable takes its place,
/// so two builds of different code never share it. None when neither is known: verdict caches
/// then stay off. Computed once per process.
pub fn build_identity() -> Option<&'static str> {
    use sha2::{Digest, Sha256};
    static IDENTITY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    IDENTITY
        .get_or_init(|| {
            let git = env!("SCAD_CHECK_GIT_IDENTITY");
            if !git.is_empty() && !git.ends_with("-dirty") {
                return Some(format!("g{git}"));
            }
            let exe = std::env::current_exe().and_then(std::fs::read).ok()?;
            let exe = format!("{:x}", Sha256::digest(exe));
            let exe = exe.get(..16)?;
            Some(match git.strip_suffix("-dirty") {
                Some(sha) => format!("g{sha}.dirty.exe.{exe}"),
                None => format!("exe.{exe}"),
            })
        })
        .as_deref()
}

/// `checker_version` of records and receipts: the scad-check binary version plus the build
/// identity as semver build metadata, e.g. `1.7.0+g4d4d8b2…`.
pub fn checker_version() -> &'static str {
    static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSION.get_or_init(|| {
        format!(
            "{}+{}",
            env!("SCAD_CHECK_BINARY_VERSION"),
            build_identity().unwrap_or("unknown")
        )
    })
}

/// Test helper: a `--result-json` document holding `records` validates against result.schema.json.
#[cfg(test)]
pub(crate) fn records_schema_valid(command: &str, records: &[serde_json::Value]) -> bool {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json"))
            .unwrap_or_default();
    let doc = serde_json::json!({"schema_version": "1.0", "command": command, "exit_code": 0,
        "verdict": "PASS", "records": records});
    jsonschema::validator_for(&schema).is_ok_and(|v| v.is_valid(&doc))
}

/// The records of an outcome, each checked against `schema/result.schema.json` (P66 golden).
#[cfg(test)]
pub(crate) fn schema_valid_records(outcome: &scad_core::Outcome) -> Vec<serde_json::Value> {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json"))
            .unwrap_or_default();
    let records = outcome
        .json
        .as_ref()
        .and_then(|json| json["records"].as_array().cloned())
        .unwrap_or_default();
    let doc = serde_json::json!({"schema_version": "1.0", "command": "test", "exit_code": 0, "verdict": "PASS", "records": records});
    assert!(
        jsonschema::validator_for(&schema).is_ok_and(|v| v.is_valid(&doc)),
        "records do not validate: {doc:#}"
    );
    records
}

#[cfg(test)]
mod static_regex_tests {
    use std::sync::LazyLock;

    #[test]
    fn every_static_regex_compiles() {
        let all: [&LazyLock<regex::Regex>; 29] = [
            &crate::check_features::DECLARATION,
            &crate::check_sensitivity::DECLARATION,
            &crate::check_sensitivity::INCLUDE,
            &crate::check_connectivity::EXPECTED_BODIES,
            &crate::check_connectivity::EXPECTED_CAVITIES,
            &crate::check_topology::DECLARATION,
            &crate::bore_candidates::IDENTIFIER,
            &crate::check_proportions::DECLARATION,
            &crate::check_proportions::ANY,
            &crate::env_gate::LIB_INCLUDE,
            &crate::env_gate::BOSL_VERSION,
            &crate::check_silhouette::DECLARATION,
            &crate::behavior::SOURCE_TOKEN,
            &crate::behavior::EXTERNAL_CALL,
            &crate::check_param_context::DECLARATION,
            &crate::check_param_context::ASSERT,
            &crate::check_param_context::IDENTIFIER,
            &crate::volume_formula::VOL_RE,
            &crate::volume_formula::TOL_RE,
            &crate::volume_formula::MASS_RE,
            &crate::volume_formula::TOL_MARKER,
            &crate::volume_formula::VOL_MARKER,
            &crate::volume_formula::MASS_MARKER,
            &crate::volume_formula::PI_MARKER,
            &crate::validate::FILE_CALL,
            &crate::validate::MAYBE_CALL,
            &crate::validate::SCAD_CALL,
            &crate::validate::SCAD_DYNAMIC,
            &crate::validate::SCAD_RANDS,
        ];
        for regex in all {
            LazyLock::force(regex);
        }
        // A new static that is not listed above makes this count differ.
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut pending = vec![src];
        let mut uses = 0;
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    uses += text
                        .lines()
                        .map(str::trim_start)
                        .filter(|line| {
                            line.starts_with("pub(crate) static ") || line.starts_with("static ")
                        })
                        .filter(|line| line.contains("LazyLock<") && line.contains("Regex>"))
                        .count();
                }
            }
        }
        assert_eq!(uses, all.len());
    }
}
