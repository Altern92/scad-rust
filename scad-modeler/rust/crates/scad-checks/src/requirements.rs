//! Project tests (NEXT.md [F]): a declarative file of requirements, each pointing at an existing
//! validate check and, optionally, one joint or scenario of the model. Nothing is computed here:
//! verdicts come from the Validation Records of `validate --all`. The file holds no limits, so it
//! cannot change or loosen what limits.lock protects (schema `additionalProperties: false`).
use scad_core::model::{Joint, Model, resolve_name};
use scad_core::record::EvidenceClass;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const DEFAULT_FILE: &str = "scad_tests.json";
const SCHEMA: &str = include_str!("../../../../schema/tests.schema.json");

/// The CHECK_RESULT names validate announces; `select.check` must be one of them.
pub const CHECKS: &[&str] = &[
    "env",
    "analytic_bounds",
    "margin_provenance",
    "param_context",
    "scad_lint",
    "assumptions",
    "service_envelope",
    "plan",
    "acceptance",
    "limits",
    "step",
    "render",
    "connectivity",
    "dimensions",
    "features",
    "topology",
    "sensitivity",
    "proportions",
    "silhouette",
    "bore_reachability",
    "attachment",
    "fasteners",
    "subfeature_overlap",
    "collisions",
    "mechanics",
    "contact_geometry",
    "assembly_sequence",
    "fits",
    "joints",
    "behavior",
    "strength",
    "stackup",
    "metal",
    "dfm",
    "fea",
    "drawing",
    "dynamics",
    "relations",
    "printability",
    "intake",
    "dependencies",
    "declarations",
    "input_snapshot",
    "receipt",
];

/// Strongest first. Used as a total order although SIMULATED, SAMPLED and MEASURED are not
/// strictly comparable (a documented simplification: a profile minimum is a rank, not a kind).
pub const EVIDENCE: [EvidenceClass; 8] = [
    EvidenceClass::Proven,
    EvidenceClass::Bounded,
    EvidenceClass::Measured,
    EvidenceClass::Simulated,
    EvidenceClass::Sampled,
    EvidenceClass::Estimated,
    EvidenceClass::Heuristic,
    EvidenceClass::Unknown,
];

/// Rank of an evidence class name (0 strongest); an unknown name ranks as UNKNOWN.
pub fn evidence_rank(name: &str) -> usize {
    EVIDENCE
        .iter()
        .position(|class| class.as_str() == name)
        .unwrap_or(EVIDENCE.len() - 1)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub id: String,
    pub check: String,
    /// The one record ID selected, or `None` for every record of the check.
    pub record_id: Option<String>,
    pub min_evidence: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// `None` is `"all"`.
    pub requirements: Option<Vec<String>>,
    pub min_evidence: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub requirements: Vec<Requirement>,
    pub profiles: BTreeMap<String, Profile>,
    pub sha256: String,
}

fn schema_errors(doc: &Value) -> Result<(), String> {
    let schema: Value = serde_json::from_str(SCHEMA).map_err(|e| e.to_string())?;
    let validator = jsonschema::validator_for(&schema).map_err(|e| e.to_string())?;
    let errors: Vec<String> = validator
        .iter_errors(doc)
        .take(5)
        .map(|e| {
            let at = e.instance_path().to_string();
            format!("{} {e}", if at.is_empty() { "/" } else { &at })
        })
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!("schema: {}", errors.join("; ")))
    }
}

/// The shared name rule over positioned instances, or parts when nothing is positioned yet.
fn resolve<'a>(model: &'a Model, name: &str) -> Result<&'a str, String> {
    let result = if model.instances.is_empty() {
        resolve_name(model.parts.iter().map(|p| p.id.0.as_str()), name)
    } else {
        resolve_name(model.instances.iter().map(|i| i.id.0.as_str()), name)
    };
    result.map_err(|e| e.to_string())
}

fn joint_record_id(check: &str, joint: &Joint, model: &Model) -> String {
    if check == "fits" {
        let name = |n: &str| resolve(model, n).map_or_else(|_| n.to_owned(), str::to_owned);
        crate::model::fits_record_id(&name(&joint.a), &name(&joint.b))
    } else {
        joint.id.0.clone()
    }
}

fn select(id: &str, check: &str, select: &Value, model: &Model) -> Result<Option<String>, String> {
    if let Some(want) = select.get("id").and_then(Value::as_str) {
        if let Some(joint) = model.joints.iter().find(|j| j.id.0 == want) {
            return Ok(Some(joint_record_id(check, joint, model)));
        }
        if model.scenarios.iter().any(|s| s.id.0 == want) {
            return Ok(Some(want.to_owned()));
        }
        return Err(format!("{id}: no joint or scenario with id '{want}'"));
    }
    let Some(parts) = select.get("parts").and_then(Value::as_array) else {
        return Ok(None);
    };
    let names = parts
        .iter()
        .map(|p| resolve(model, p.as_str().unwrap_or_default()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{id}: {e}"))?;
    let want: BTreeSet<&str> = names.iter().copied().collect();
    let matching: Vec<&Joint> = model
        .joints
        .iter()
        .filter(|j| {
            let a = resolve(model, &j.a).unwrap_or(&j.a);
            let b = resolve(model, &j.b).unwrap_or(&j.b);
            want.len() == 2 && BTreeSet::from([a, b]) == want
        })
        .collect();
    match matching.as_slice() {
        [joint] => Ok(Some(joint_record_id(check, joint, model))),
        [] => Err(format!(
            "{id}: no joint declared between '{}' and '{}'",
            names[0], names[1]
        )),
        many => Err(format!(
            "{id}: {} joints declared between '{}' and '{}' -- select one by id",
            many.len(),
            names[0],
            names[1]
        )),
    }
}

/// Parse and resolve a test file. Every error is a usage error (exit 4).
pub fn load(project: &Path, file: &Path) -> Result<Spec, String> {
    let bytes = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    let doc: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    schema_errors(&doc).map_err(|e| format!("{}: {e}", file.display()))?;
    let model = crate::model::import(project, None)?;
    let mut seen = BTreeSet::new();
    let mut requirements = Vec::new();
    for entry in doc["requirements"].as_array().into_iter().flatten() {
        let id = entry["id"].as_str().unwrap_or_default().to_owned();
        if !seen.insert(id.clone()) {
            return Err(format!("duplicate requirement id '{id}'"));
        }
        let check = entry["select"]["check"].as_str().unwrap_or_default();
        if !CHECKS.contains(&check) {
            return Err(format!(
                "{id}: unknown check '{check}' (one of: {})",
                CHECKS.join(", ")
            ));
        }
        requirements.push(Requirement {
            record_id: select(&id, check, &entry["select"], &model)?,
            check: check.to_owned(),
            min_evidence: entry["min_evidence"].as_str().map(str::to_owned),
            id,
        });
    }
    let mut profiles = BTreeMap::new();
    for (name, profile) in doc["profiles"].as_object().into_iter().flatten() {
        let ids = profile["requirements"].as_array().map(|ids| {
            ids.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
        if let Some(missing) = ids.iter().flatten().find(|id| !seen.contains(*id)) {
            return Err(format!(
                "profile '{name}': no requirement with id '{missing}'"
            ));
        }
        profiles.insert(
            name.clone(),
            Profile {
                requirements: ids,
                min_evidence: profile["min_evidence"].as_str().map(str::to_owned),
            },
        );
    }
    Ok(Spec {
        requirements,
        profiles,
        sha256,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(crate) struct Temp(pub PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    pub(crate) fn project(files: &[(&str, &str)]) -> Temp {
        let root = std::env::temp_dir().join(format!("scad-req-{}", scad_core::unique_suffix()));
        for (name, body) in files {
            let path = root.join(name);
            let _ = fs::create_dir_all(path.parent().unwrap_or(&root));
            let _ = fs::write(path, body);
        }
        Temp(root)
    }

    const BOX: &[(&str, &str)] = &[
        ("parts/board.scad", "cube(1);\n"),
        ("parts/lid.scad", "cube(1);\n"),
        ("build/positioned/board.stl", ""),
        ("build/positioned/lid.stl", ""),
        (
            "joints.json",
            r#"{"contacts":[{"pair":["lid","board"],"min_clearance_mm":0.2}]}"#,
        ),
        ("loads.json", r#"{"cases":[{"name":"c1","part":"lid"}]}"#),
    ];

    fn load_with(tests: &str, extra: &[(&str, &str)]) -> Result<Spec, String> {
        let mut files = BOX.to_vec();
        files.extend_from_slice(extra);
        files.push(("scad_tests.json", tests));
        let p = project(&files);
        load(&p.0, &p.0.join("scad_tests.json"))
    }

    fn one(select: &str) -> String {
        format!(
            r#"{{"schema":1,"requirements":[{{"id":"REQ-001","require":"lid clears board","select":{select}}}]}}"#
        )
    }

    #[test]
    fn parts_select_the_one_joint_and_map_to_the_fits_record_id() {
        let spec = load_with(&one(r#"{"check":"fits","parts":["board","LID"]}"#), &[]).unwrap();
        assert_eq!(
            spec.requirements[0].record_id.as_deref(),
            Some("joints.json contact[board|lid]")
        );
        let spec = load_with(
            &one(r#"{"check":"collisions","parts":["board","lid"]}"#),
            &[],
        )
        .unwrap();
        assert_eq!(
            spec.requirements[0].record_id.as_deref(),
            Some("joints.json contacts[lid|board]")
        );
        let spec = load_with(
            &one(r#"{"check":"strength","id":"loads.json cases[c1]"}"#),
            &[],
        )
        .unwrap();
        assert_eq!(
            spec.requirements[0].record_id.as_deref(),
            Some("loads.json cases[c1]")
        );
        let spec = load_with(&one(r#"{"check":"relations"}"#), &[]).unwrap();
        assert_eq!(spec.requirements[0].record_id, None);
        assert_eq!(spec.sha256.len(), 64);
    }

    // AC-4: missing part, case-only duplicates, no joint and two joints are usage errors.
    #[test]
    fn unresolvable_selections_are_usage_errors() {
        let err = load_with(&one(r#"{"check":"fits","parts":["ghost","lid"]}"#), &[]).unwrap_err();
        assert!(err.contains("no part named 'ghost'"), "{err}");
        // Case-only duplicates cannot coexist on a case-insensitive disk, so build the model.
        let model = Model {
            instances: ["lid", "LID", "board"]
                .iter()
                .map(|n| scad_core::model::Instance {
                    id: scad_core::model::InstanceId((*n).into()),
                    part: None,
                    stl: PathBuf::from(format!("{n}.stl")),
                })
                .collect(),
            ..Model::default()
        };
        let parts: Value = serde_json::json!({"check": "fits", "parts": ["Lid", "board"]});
        let err = select("REQ-001", "fits", &parts, &model).unwrap_err();
        assert!(err.contains("ambiguous"), "{err}");
        let err = load_with(
            &one(r#"{"check":"fits","parts":["board","lid"]}"#),
            &[("joints.json", r#"{"contacts":[]}"#)],
        )
        .unwrap_err();
        assert!(err.contains("no joint declared"), "{err}");
        let err = load_with(
            &one(r#"{"check":"fits","parts":["board","lid"]}"#),
            &[(
                "joints.json",
                r#"{"contacts":[{"pair":["lid","board"]},{"pair":["board","lid"]}]}"#,
            )],
        )
        .unwrap_err();
        assert!(err.contains("2 joints declared"), "{err}");
        let err = load_with(
            &one(r#"{"check":"fits","id":"joints.json contacts[x|y]"}"#),
            &[],
        )
        .unwrap_err();
        assert!(err.contains("no joint or scenario"), "{err}");
    }

    // AC-7: a limit-like key anywhere is a schema error; so are unknown checks, duplicate IDs,
    // an empty list, both id and parts, and a profile naming a missing requirement.
    #[test]
    fn the_file_cannot_carry_limits_or_malformed_requirements() {
        for (tests, want) in [
            (
                one(r#"{"check":"fits","parts":["board","lid"],"min_clearance_mm":0.01}"#),
                "min_clearance_mm",
            ),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"},"min_clearance_mm":0.01}]}"#.into(),
                "min_clearance_mm",
            ),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"}}],"limits":{}}"#.into(),
                "limits",
            ),
            (one(r#"{"check":"no_such_check"}"#), "unknown check"),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"}},{"id":"R1","require":"y","select":{"check":"fits"}}]}"#.into(),
                "duplicate requirement id",
            ),
            (r#"{"schema":1,"requirements":[]}"#.into(), "schema"),
            ("".into(), "EOF"),
            (
                one(r#"{"check":"fits","id":"loads.json cases[c1]","parts":["board","lid"]}"#),
                "schema",
            ),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"}}],"profiles":{"print":{"requirements":["R2"]}}}"#.into(),
                "no requirement with id 'R2'",
            ),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"},"min_evidence":"GOOD"}]}"#.into(),
                "schema",
            ),
        ] {
            let err = load_with(&tests, &[]).unwrap_err();
            assert!(err.contains(want), "{tests}: {err}");
        }
    }

    #[test]
    fn evidence_rank_is_strongest_first_and_unknown_names_are_weakest() {
        assert!(evidence_rank("PROVEN") < evidence_rank("MEASURED"));
        assert!(evidence_rank("MEASURED") < evidence_rank("HEURISTIC"));
        assert_eq!(evidence_rank("bogus"), evidence_rank("UNKNOWN"));
    }
}
