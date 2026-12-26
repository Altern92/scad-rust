//! Project tests (NEXT.md [F]): a declarative file of requirements, each pointing at an existing
//! validate check and, optionally, one joint or scenario of the model. Nothing is computed here:
//! verdicts come from the Validation Records of `validate --all`. The file holds no limits, so it
//! cannot change or loosen what limits.lock protects (schema `additionalProperties: false`).
use scad_core::model::{Feature, FeatureGeometry, FeatureKind, Joint, Model, resolve_name};
use scad_core::record::{Bound, EvidenceClass, Interval, Judged, Sense, judge};
use scad_core::{Checked, ExitMap, Outcome, Verdict, num};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const DEFAULT_FILE: &str = "scad_tests.json";
/// FAIL 3, usage 4, INCONCLUSIVE 5; not checked, unverified, below the evidence minimum or
/// unapproved 2. An unknown reason falls back to fail (3).
pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[
        ("inconclusive", 5),
        ("not-checked", 2),
        ("unverified", 2),
        ("evidence", 2),
        ("unapproved", 2),
    ],
};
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
    "budget",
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
    "wear",
    "stackup",
    "metal",
    "dfm",
    "fea",
    "drawing",
    "dynamics",
    "motion-sweep",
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
pub const EVIDENCE: [EvidenceClass; 9] = [
    EvidenceClass::Proven,
    EvidenceClass::Bounded,
    EvidenceClass::Measured,
    EvidenceClass::Simulated,
    EvidenceClass::Sampled,
    EvidenceClass::Inspection,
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

#[derive(Clone, Debug, PartialEq)]
pub struct Requirement {
    pub id: String,
    pub parent: Option<String>,
    pub rationale: Option<String>,
    pub method: Option<String>,
    pub status: Option<String>,
    pub check: String,
    /// The one record ID selected, or `None` for every record of the check.
    pub record_id: Option<String>,
    pub feature_id: Option<String>,
    pub selected_part: Option<String>,
    pub subjects: Vec<String>,
    pub min_evidence: Option<String>,
    /// The protected range for a motion-sweep requirement, copied from joints.json.
    pub motion_range: Option<[f64; 2]>,
    pub parameter_effect: Option<(String, bool, String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// `None` is `"all"`.
    pub requirements: Option<Vec<String>>,
    pub min_evidence: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub requirements: Vec<Requirement>,
    pub profiles: BTreeMap<String, Profile>,
    pub sha256: String,
}

pub const WAIVERS_FILE: &str = "waivers.json";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Waiver {
    pub id: String,
    pub requirement: String,
    pub reason: String,
    pub approver: String,
    pub expiry: String,
}

fn valid_date(value: &str) -> bool {
    let b = value.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b
            .iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit())
    {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        value[0..4].parse::<u32>(),
        value[5..7].parse::<u32>(),
        value[8..10].parse::<u32>(),
    ) else {
        return false;
    };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    y > 0 && d > 0 && d <= days
}

pub fn load_waivers(project: &Path, spec: &Spec, today: &str) -> Result<Vec<Waiver>, String> {
    if !valid_date(today) {
        return Err(format!("SCAD_CHECK_TODAY: invalid date '{today}'"));
    }
    let path = project.join(WAIVERS_FILE);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let bytes = fs::read(&path).map_err(|e| format!("waivers.json: {e}"))?;
    let waivers: Vec<Waiver> =
        serde_json::from_slice(&bytes).map_err(|e| format!("waivers.json: {e}"))?;
    let ids: BTreeSet<&str> = spec.requirements.iter().map(|r| r.id.as_str()).collect();
    let mut seen = BTreeSet::new();
    for w in &waivers {
        if w.id.trim().is_empty() {
            return Err("waivers.json: field id must not be empty".into());
        }
        if !ids.contains(w.requirement.as_str()) {
            return Err(format!(
                "waivers.json: field requirement has unknown id '{}'",
                w.requirement
            ));
        }
        if w.reason.trim().is_empty() {
            return Err(format!(
                "waivers.json: field reason is empty (waiver {})",
                w.id
            ));
        }
        if w.approver.trim().is_empty() {
            return Err(format!(
                "waivers.json: field approver is empty (waiver {})",
                w.id
            ));
        }
        if !valid_date(&w.expiry) {
            return Err(format!(
                "waivers.json: field expiry has bad date '{}' (waiver {})",
                w.expiry, w.id
            ));
        }
        if !seen.insert(w.id.as_str()) {
            return Err(format!("waivers.json: duplicate field id '{}'", w.id));
        }
    }
    Ok(waivers)
}

pub fn today() -> String {
    std::env::var("SCAD_CHECK_TODAY").unwrap_or_else(|_| {
        let days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            / 86_400;
        let z = days as i64 + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let mut y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = mp + if mp < 10 { 3 } else { -9 };
        y += i64::from(m <= 2);
        format!("{y:04}-{m:02}-{d:02}")
    })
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

fn traceability_errors(doc: &Value) -> Result<(), String> {
    let requirements = doc["requirements"].as_array().cloned().unwrap_or_default();
    let ids: BTreeSet<&str> = requirements
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    let schema = doc["schema"].as_u64().unwrap_or_default();
    for requirement in &requirements {
        let id = requirement["id"].as_str().unwrap_or("<unknown>");
        for field in ["parent", "rationale", "method", "status"] {
            if schema == 1 && requirement.get(field).is_some() {
                return Err(format!("{id}: '{field}' is only valid in schema 2"));
            }
        }
        if let Some(method) = requirement["method"].as_str()
            && !METHODS.contains(&method)
        {
            return Err(format!(
                "{id}: unknown method '{method}' (one of: {})",
                METHODS.join(", ")
            ));
        }
        if let Some(status) = requirement["status"].as_str()
            && status != "tbr"
        {
            return Err(format!(
                "{id}: unknown status '{status}' (only 'tbr' is supported)"
            ));
        }
        if let Some(parent) = requirement["parent"].as_str()
            && !ids.contains(parent)
        {
            return Err(format!(
                "{id}: parent '{parent}' does not name a requirement in this file"
            ));
        }
    }
    let parents: BTreeMap<&str, &str> = requirements
        .iter()
        .filter_map(|r| Some((r["id"].as_str()?, r["parent"].as_str()?)))
        .collect();
    for id in parents.keys() {
        let mut path = BTreeSet::new();
        let mut at = *id;
        while path.insert(at) {
            let Some(parent) = parents.get(at) else { break };
            at = parent;
        }
        if path.contains(at) && parents.contains_key(at) {
            return Err(format!("{id}: parent cycle detected"));
        }
    }
    Ok(())
}

/// Requirement method to acceptable record evidence classes. Keep in sync with references/requirements.md.
pub const METHOD_EVIDENCE: &[(&str, &[&str])] = &[
    ("test", &["MEASURED", "SAMPLED"]),
    ("analysis", &["PROVEN", "BOUNDED", "ESTIMATED", "SIMULATED"]),
    ("inspection", &["INSPECTION"]),
    ("demonstration", &["SAMPLED", "SIMULATED"]),
];
const METHODS: &[&str] = &["test", "analysis", "inspection", "demonstration"];

/// The shared name rule over positioned instances, or parts when nothing is positioned yet.
fn resolve<'a>(model: &'a Model, name: &str) -> Result<&'a str, String> {
    let result = if model.instances.is_empty() {
        resolve_name(model.parts.iter().map(|p| p.id.0.as_str()), name)
    } else {
        resolve_name(model.instances.iter().map(|i| i.id.0.as_str()), name)
    };
    result.map_err(|e| e.to_string())
}

fn resolve_part<'a>(model: &'a Model, name: &str) -> Result<&'a str, String> {
    resolve_name(model.parts.iter().map(|part| part.id.0.as_str()), name)
        .map_err(|error| error.to_string())
}

fn joint_record_id(check: &str, joint: &Joint, model: &Model) -> String {
    if check == "fits" {
        let name = |n: &str| resolve(model, n).map_or_else(|_| n.to_owned(), str::to_owned);
        crate::model::fits_record_id(&name(&joint.a), &name(&joint.b))
    } else {
        joint.id.0.clone()
    }
}

fn select(
    id: &str,
    check: &str,
    select: &Value,
    model: &Model,
    historical_features: &BTreeSet<String>,
) -> Result<Option<String>, String> {
    if let Some(feature) = select.get("feature").and_then(Value::as_str) {
        if select.get("id").is_some() || select.get("parts").is_some() {
            return Err(format!(
                "{id}: select.feature cannot be combined with id or parts"
            ));
        }
        if check != "features" {
            return Err(format!(
                "{id}: select.feature is supported only by the features check"
            ));
        }
        if !model.features.iter().any(|f| f.id.0 == feature)
            && !historical_features.contains(feature)
        {
            return Err(format!("{id}: no feature with id '{feature}'"));
        }
        return Ok(None);
    }
    if let Some(want) = select.get("id").and_then(Value::as_str) {
        if check == "motion-sweep" {
            let motion_id = model
                .scenarios
                .iter()
                .find(|scenario| {
                    scenario.kind == scad_core::model::ScenarioKind::Motion
                        && (scenario.id.0 == want || scenario.raw["id"] == want)
                })
                .and_then(|scenario| scenario.raw["id"].as_str())
                .or_else(|| {
                    want.strip_prefix("joints.json motion[")
                        .and_then(|id| id.strip_suffix(']'))
                })
                .unwrap_or(want);
            return Ok(Some(format!("motion sweep {motion_id}")));
        }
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
    traceability_errors(&doc).map_err(|e| format!("{}: {e}", file.display()))?;
    schema_errors(&doc).map_err(|e| format!("{}: {e}", file.display()))?;
    let model = crate::model::import(project, None)?;
    let historical_features: BTreeSet<String> = fs::read(project.join(LOCK))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|lock| lock["feature_fingerprints"].as_object().cloned())
        .into_iter()
        .flatten()
        .filter_map(|(_, value)| value["feature_id"].as_str().map(str::to_owned))
        .collect();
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
        let selected_part = entry["select"]["part"]
            .as_str()
            .map(|name| resolve_part(&model, name).map(str::to_owned))
            .transpose()
            .map_err(|e| format!("{id}: {e}"))?;
        let effect_part = entry["select"]["effect"]["part"]
            .as_str()
            .map(|name| resolve_part(&model, name).map(str::to_owned))
            .transpose()
            .map_err(|error| format!("{id}: {error}"))?;
        let mut subjects = if matches!(check, "dimensions" | "sensitivity" | "features") {
            model
                .parts
                .iter()
                .filter(|part| {
                    let source = fs::read_to_string(project.join(&part.scad)).unwrap_or_default();
                    match check {
                        "dimensions" => !source.contains("// NO_BBOX:"),
                        "features" => source.contains("EXPECTED_HOLE"),
                        "sensitivity" => source.contains("SENSITIVE_TO"),
                        _ => true,
                    }
                })
                .map(|part| part.id.0.clone())
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        if let Some(part) = effect_part {
            subjects = vec![part];
        }
        if let Some(part) = &selected_part {
            subjects = vec![part.clone()];
        }
        if entry["select"]["feature"].is_string() {
            // One feature is the whole subject: its matching record (by feature_id) decides coverage.
            subjects = Vec::new();
        }
        requirements.push(Requirement {
            parent: entry["parent"].as_str().map(str::to_owned),
            rationale: entry["rationale"].as_str().map(str::to_owned),
            method: entry["method"].as_str().map(str::to_owned),
            status: entry["status"].as_str().map(str::to_owned),
            record_id: select(&id, check, &entry["select"], &model, &historical_features)?,
            feature_id: entry["select"]["feature"].as_str().map(str::to_owned),
            selected_part,
            subjects,
            check: check.to_owned(),
            min_evidence: entry["min_evidence"].as_str().map(str::to_owned),
            motion_range: if check == "motion-sweep" {
                entry["select"]["id"]
                    .as_str()
                    .and_then(|motion_id| {
                        model.scenarios.iter().find(|scenario| {
                            scenario.kind == scad_core::model::ScenarioKind::Motion
                                && (scenario.raw["id"] == motion_id || scenario.id.0 == motion_id)
                        })
                    })
                    .and_then(|scenario| scenario.raw["range_deg"].as_array())
                    .and_then(|range| {
                        Some([
                            num::finite(range.first()?, "range_deg").ok()?,
                            num::finite(range.get(1)?, "range_deg").ok()?,
                        ])
                    })
            } else {
                None
            },
            parameter_effect: entry["select"]["effect"]
                .as_object()
                .map(|effect| {
                    let part = effect["part"].as_str().unwrap_or_default();
                    Ok::<_, String>((
                        effect["quantity"].as_str().unwrap_or_default().to_owned(),
                        effect["direction"] == "increase",
                        effect["parameter"].as_str().unwrap_or_default().to_owned(),
                        resolve_part(&model, part)
                            .map_err(|error| format!("{id}: {error}"))?
                            .to_owned(),
                    ))
                })
                .transpose()?,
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

pub(crate) fn usage(message: &str) -> Outcome {
    Outcome::new(Verdict::Usage(message.to_owned()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}

/// Coverage verdict of one requirement, ordered by severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Covered {
    Pass,
    Waived,
    Unverified,
    Inconclusive,
    Fail,
}

impl Covered {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Waived => "WAIVED",
            Self::Unverified => "UNVERIFIED",
            Self::Inconclusive => "INCONCLUSIVE",
            Self::Fail => "FAIL",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub parent: Option<String>,
    pub method: Option<String>,
    pub status: Option<String>,
    pub verdict: Covered,
    /// Weakest evidence class of the PASS/ADVISORY records; only for a PASS.
    pub evidence: Option<String>,
    pub records: Vec<String>,
    pub subjects_passed: usize,
    pub subjects_total: usize,
    pub detail: Option<String>,
}

/// One row per requirement: any FAIL record is FAIL; else any INCONCLUSIVE (or unknown verdict)
/// is INCONCLUSIVE; else no PASS record (none, or only NOT_APPLICABLE/ADVISORY) is UNVERIFIED.
pub fn matrix(requirements: &[&Requirement], records: &[Value]) -> Vec<Row> {
    requirements
        .iter()
        .map(|req| {
            let candidates: Vec<&Value> = records
                .iter()
                .filter(|r| {
                    (r["check"] == req.check.as_str()
                        || record_parent_check(r["check"].as_str().unwrap_or_default())
                            == Some(req.check.as_str()))
                        && req.record_id.as_ref().is_none_or(|id| {
                            r["id"] == id.as_str() || r["id"] == format!("validate {}", req.check)
                        })
                        && req.feature_id.as_ref().is_none_or(|feature| {
                            r["id"] == format!("validate {}", req.check)
                                || r["feature_id"] == feature.as_str()
                        })
                        && req
                            .parameter_effect
                            .as_ref()
                            .is_none_or(|(_, _, parameter, part)| {
                                r["id"] == format!("validate {}", req.check)
                                    || sensitivity_subject_record(r, parameter, part)
                            })
                        && req.selected_part.as_ref().is_none_or(|part| {
                            r["id"] == format!("validate {}", req.check) || record_subject(r, part)
                        })
                })
                .collect();
            let matched: Vec<&Value> = candidates
                .iter()
                .copied()
                .filter(|r| {
                    // The check-line record remains a candidate so its worse status can
                    // override a selected record, but it cannot satisfy a narrower selector.
                    let line_status = r["id"] == format!("validate {}", req.check);
                    !(line_status
                        && (req.record_id.is_some()
                            || req.selected_part.is_some()
                            || req.feature_id.is_some()
                            || req.parameter_effect.is_some()))
                        && req.method.as_deref().is_none_or(|method| {
                            METHOD_EVIDENCE
                                .iter()
                                .find(|(name, _)| *name == method)
                                .is_some_and(|(_, classes)| {
                                    r["evidence_class"]
                                        .as_str()
                                        .is_some_and(|class| classes.contains(&class))
                                })
                        })
                })
                .filter(|r| {
                    req.parameter_effect
                        .as_ref()
                        .is_none_or(|(_, _, parameter, part)| {
                            r["id"] == format!("validate {}", req.check)
                                || sensitivity_subject_record(r, parameter, part)
                        })
                })
                .collect();
            let verdicts: Vec<&str> = candidates.iter().map(|r| effective_verdict(r)).collect();
            let effect = req
                .parameter_effect
                .as_ref()
                .map(|(quantity, increase, _, _)| {
                    let effects: Vec<_> = matched
                        .iter()
                        .filter(|r| {
                            r["check"] == "sensitivity" && r["evidence_class"] == "MEASURED"
                        })
                        .collect();
                    let effect_record = (effects.len() == 1).then(|| effects[0]);
                    let delta = effect_record.and_then(|r| {
                        num::produced(&r["resolve"]["measured"]["quantities"][quantity]["change"])
                    });
                    let uncertainty = effect_record.and_then(|r| {
                        num::produced(&r["resolve"]["measured"]["quantities"][quantity]["uncertainty"])
                            .or_else(|| {
                                num::produced(
                                    &r["resolve"]["measured"]["quantities"][quantity]
                                        ["render_tolerance"],
                                )
                            })
                    });
                    match (effect_record, delta, uncertainty) {
                        (Some(record), Some(delta), Some(u))
                            if effective_verdict(record) == "PASS" && delta.abs() > u =>
                        {
                            if (delta > 0.0) == *increase {
                                Covered::Pass
                            } else {
                                Covered::Fail
                            }
                        }
                        (Some(record), _, _) if effective_verdict(record) == "FAIL" => {
                            Covered::Fail
                        }
                        (Some(record), _, _) if effective_verdict(record) == "INCONCLUSIVE" => {
                            Covered::Inconclusive
                        }
                        _ => Covered::Unverified,
                    }
                });
            let range_short = req.check == "motion-sweep"
                && req.motion_range.is_some_and(|required| {
                    matched.iter().any(|r| {
                        effective_verdict(r) == "PASS"
                            && r["resolve"]["swept_deg"]
                                .as_array()
                                .and_then(|swept| {
                                    Some([num::produced(swept.first()?)?, num::produced(swept.get(1)?)?])
                                })
                                .is_some_and(|[lo, hi]| lo > required[0] || hi < required[1])
                    })
                });
            let range_unverified = req.check == "motion-sweep"
                && (!req.motion_range.is_some()
                    || (verdicts.contains(&"PASS")
                        && matched.iter().any(|r| {
                            effective_verdict(r) == "PASS"
                                && r["resolve"]["swept_deg"]
                                    .as_array()
                                    .and_then(|swept| {
                                        Some([num::produced(swept.first()?)?, num::produced(swept.get(1)?)?])
                                    })
                                    .is_none()
                        })));
            let detail =
                if req.check == "motion-sweep" && (range_short || verdicts.contains(&"FAIL")) {
                    matched.iter().find_map(|r| {
                        let required = req.motion_range?;
                        let swept = r["resolve"]["swept_deg"].as_array()?;
                        let lo = num::produced(swept.first()?)?;
                        let hi = num::produced(swept.get(1)?)?;
                        Some(format!(
                            "motion {} reached [{lo}, {hi}] deg; required [{}, {}] deg",
                            r["resolve"]["motion_id"].as_str().unwrap_or("unknown"),
                            required[0],
                            required[1]
                        ))
                    })
                } else {
                    None
                };
            let subjects_passed = req
                .subjects
                .iter()
                .filter(|subject| {
                    matched
                        .iter()
                        .any(|r| record_subject(r, subject) && effective_verdict(r) == "PASS")
                })
                .count();
            let subjects_total = req.subjects.len();
            // FAIL first: a missing protected range must never hide a failing sweep.
            let verdict =
                if verdicts.contains(&"FAIL") || range_short || effect == Some(Covered::Fail) {
                    Covered::Fail
                } else if verdicts
                    .iter()
                    .any(|v| !["PASS", "NOT_APPLICABLE", "ADVISORY", "SKIPPED"].contains(v))
                {
                    Covered::Inconclusive
                } else if range_unverified
                    || candidates.iter().any(|r| {
                        r["id"] == format!("validate {}", req.check)
                            && effective_verdict(r) == "SKIPPED"
                    })
                    || effect == Some(Covered::Unverified)
                    || req.status.as_deref() == Some("tbr")
                    || (subjects_total > 0 && subjects_passed < subjects_total)
                {
                    Covered::Unverified
                } else if effect == Some(Covered::Pass) {
                    Covered::Pass
                } else if !matched
                    .iter()
                    .any(|record| effective_verdict(record) == "PASS")
                {
                    Covered::Unverified
                } else {
                    Covered::Pass
                };
            let evidence = (verdict == Covered::Pass)
                .then(|| {
                    matched
                        .iter()
                        .filter(|r| {
                            effective_verdict(r) != "NOT_APPLICABLE"
                                && r["id"] != format!("validate {}", req.check)
                        })
                        .map(|r| {
                            EVIDENCE
                                [evidence_rank(r["evidence_class"].as_str().unwrap_or_default())]
                        })
                        .max_by_key(|class| evidence_rank(class.as_str()))
                })
                .flatten()
                .map(|class| class.as_str().to_owned());
            Row {
                id: req.id.clone(),
                parent: req.parent.clone(),
                method: req.method.clone(),
                status: req.status.clone(),
                verdict,
                evidence,
                records: matched
                    .iter()
                    .map(|r| r["id"].as_str().unwrap_or_default().to_owned())
                    .collect(),
                subjects_passed,
                subjects_total,
                detail,
            }
        })
        .collect()
}

/// Evaluate requirement coverage and evidence minima for one variant, without human approval.
/// The returned rows are the same rows consumed by release-gate and can be serialized directly.
pub fn variant_gate(
    spec: &Spec,
    records: &[Value],
    waivers: &[Waiver],
    today: &str,
) -> (Verdict, Vec<Row>) {
    let selected: Vec<&Requirement> = spec.requirements.iter().collect();
    let mut rows = matrix(&selected, records);
    apply_waivers(&mut rows, waivers, today);
    let profile_min = spec
        .profiles
        .get("all")
        .and_then(|profile| profile.min_evidence.as_deref());
    let verdict = gate_status(&rows, &selected, profile_min);
    (verdict, rows)
}

fn apply_waivers(rows: &mut [Row], waivers: &[Waiver], today: &str) {
    for row in rows {
        if row.verdict == Covered::Fail {
            continue;
        }
        if let Some(w) = waivers
            .iter()
            .find(|w| w.requirement == row.id && w.expiry.as_str() >= today)
        {
            if row.verdict != Covered::Pass {
                row.verdict = Covered::Waived;
                row.detail = Some(format!("waived by {} through {}", w.id, w.expiry));
            }
        } else if let Some(w) = waivers.iter().find(|w| w.requirement == row.id)
            && row.verdict != Covered::Pass
        {
            row.detail = Some(format!("waiver {} expired {}", w.id, w.expiry));
        }
    }
}

fn gate_status(rows: &[Row], selected: &[&Requirement], profile_min: Option<&str>) -> Verdict {
    if rows.iter().any(|row| row.verdict == Covered::Fail) {
        return Verdict::Fail;
    }
    if rows.iter().any(|row| row.verdict == Covered::Inconclusive) {
        return Verdict::Inconclusive("inconclusive".into());
    }
    if rows
        .iter()
        .any(|row| row.verdict != Covered::Pass && row.verdict != Covered::Waived)
    {
        return Verdict::NotApplicable("unverified".into());
    }
    for (row, requirement) in rows.iter().zip(selected) {
        if row.verdict == Covered::Waived {
            continue;
        }
        let have = row.evidence.as_deref().unwrap_or("UNKNOWN");
        if [profile_min, requirement.min_evidence.as_deref()]
            .into_iter()
            .flatten()
            .any(|minimum| evidence_rank(have) > evidence_rank(minimum))
        {
            return Verdict::NotApplicable("evidence".into());
        }
    }
    if selected
        .iter()
        .any(|requirement| requirement.status.as_deref() == Some("tbr"))
    {
        return Verdict::NotApplicable("unverified".into());
    }
    Checked::new(
        rows.iter()
            .filter(|row| row.verdict == Covered::Pass)
            .count(),
    )
    .map_or(Verdict::Done, Verdict::Pass)
}

fn record_subject(record: &Value, subject: &str) -> bool {
    let subject = subject.strip_suffix(".scad").unwrap_or(subject);
    record["location"]["part"].as_str() == Some(subject)
        || record["parametric"]["part"].as_str() == Some(subject)
        || record["parametric"]["parts"]
            .as_array()
            .is_some_and(|parts| parts.iter().any(|part| part.as_str() == Some(subject)))
        || record["id"].as_str().is_some_and(|id| {
            id.starts_with(&format!("{subject} "))
                || id.starts_with(&format!("dimensions {subject}.stl "))
                || id.starts_with(&format!("features {subject}.stl "))
                || id.starts_with(&format!("parts/{subject}.scad "))
                || id.contains(&format!("/parts/{subject}.scad "))
        })
}

fn sensitivity_subject_record(record: &Value, parameter: &str, part: &str) -> bool {
    let Some(id) = record["id"].as_str() else {
        return false;
    };
    let parameter_matches = record["parametric"]["parameter"] == parameter
        || id.contains(&format!("SENSITIVE_TO[{parameter}]"));
    let part_matches = id.starts_with(&format!("parts/{part}.scad "))
        || id.contains(&format!("/parts/{part}.scad "))
        || id.starts_with(&format!("{part}.scad "))
        || id.starts_with(&format!("{part} SENSITIVE_TO["));
    parameter_matches && part_matches
}

fn record_parent_check(check: &str) -> Option<&'static str> {
    match check {
        "volume_formula" => Some("dimensions"),
        "joint-contact" | "joint-graph" => Some("joints"),
        "assembly-insertion" => Some("assembly_sequence"),
        "check-wear" => Some("wear"),
        "service-access" => Some("service_envelope"),
        "voxel-audit" => Some("collisions"),
        _ => None,
    }
}

pub(crate) fn effective_verdict(record: &Value) -> &str {
    if record["verdict"] != "PASS" {
        return record["verdict"].as_str().unwrap_or("INCONCLUSIVE");
    }
    let measured = &record["measured"];
    let uncertainty = &measured["uncertainty"];
    // Exact and yes/no records have no uncertainty payload (serialized as null, or with
    // no measured payload at all). Once any interval metadata is present, validate it.
    if uncertainty.is_null() {
        return "PASS";
    }
    if uncertainty
        .as_object()
        .is_some_and(serde_json::Map::is_empty)
    {
        return "INCONCLUSIVE";
    }
    let Some(lo) = num::produced(&uncertainty["lo"]) else {
        return "INCONCLUSIVE";
    };
    let Some(hi) = num::produced(&uncertainty["hi"]) else {
        return "INCONCLUSIVE";
    };
    let Some(limit) = num::produced(&measured["limit"]) else {
        return "INCONCLUSIVE";
    };
    let bound = match uncertainty["bound"].as_str() {
        Some("proven") => Bound::Proven,
        Some("empirical") => Bound::Empirical,
        _ => return "INCONCLUSIVE",
    };
    let sense = match measured["sense"].as_str() {
        Some("at_most") => Sense::AtMost,
        Some("at_least") => Sense::AtLeast,
        _ => return "INCONCLUSIVE",
    };
    if judge(
        &Interval {
            lo,
            hi,
            bound,
            basis: "recorded interval".into(),
        },
        limit,
        sense,
    ) == Judged::Pass
    {
        "PASS"
    } else {
        "INCONCLUSIVE"
    }
}

/// The records of the current signed `--all` receipt made by this checker version.
pub fn receipt_records(project: &Path) -> Result<(Value, Vec<Value>), String> {
    let receipt = crate::validate::current_receipt(project)?;
    if receipt["defines"]
        .as_array()
        .is_some_and(|defines| !defines.is_empty())
    {
        return Err("validation used user supplied OpenSCAD defines".into());
    }
    if receipt["skill"] != crate::validate::checker_identity() {
        return Err("the receipt was made by another checker version".into());
    }
    let records = receipt["records"]
        .as_array()
        .cloned()
        .ok_or("the receipt has no validation records")?;
    if let Some(name) = stale_material_source(&records, crate::strength::skill_root().as_deref()) {
        return Err(format!("material source changed: {name}"));
    }
    Ok((receipt, records))
}

fn stale_material_source(records: &[Value], root: Option<&Path>) -> Option<String> {
    let root = root?;
    records.iter().find_map(|record| {
        let source = &record["derived_from"]["material_source"];
        let name = source["name"].as_str()?;
        let expected = source["sha256"].as_str()?;
        let path = root.join(name);
        let resolved_root = root.canonicalize().ok()?;
        let resolved = path.canonicalize().ok()?;
        if resolved.starts_with(resolved_root)
            && crate::validate::hash(&resolved).as_deref() != Some(expected)
        {
            Some(name.to_owned())
        } else {
            None
        }
    })
}

fn not_checked(reason: &str) -> Outcome {
    Outcome::new(
        Verdict::NotApplicable("not-checked".into()),
        vec![format!(
            "COVERAGE_MATRIX: NOT CHECKED ({reason}). Run scad-check validate --all."
        )],
    )
}

/// The matrix as stdout lines, the overall verdict and the --result-json rows.
fn report(rows: &[Row]) -> (Verdict, Vec<String>, Value) {
    let mut lines: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "REQUIREMENT {} {} evidence={} records={}{}{}{}{}{}",
                r.id,
                r.verdict.label(),
                r.evidence.as_deref().unwrap_or("-"),
                r.records.len(),
                r.detail
                    .as_ref()
                    .map_or_else(String::new, |detail| format!(" -- {detail}")),
                r.parent
                    .as_deref()
                    .map_or_else(String::new, |v| format!(" parent={v}")),
                r.method
                    .as_deref()
                    .map_or_else(String::new, |v| format!(" method={v}")),
                r.status
                    .as_deref()
                    .map_or_else(String::new, |v| format!(" status={v}")),
                if r.subjects_total > 0 {
                    format!(" {} of {} subjects", r.subjects_passed, r.subjects_total)
                } else {
                    String::new()
                }
            )
        })
        .collect();
    let count = |c| rows.iter().filter(|r| r.verdict == c).count();
    lines.push(format!(
        "COVERAGE_MATRIX: {} pass, {} fail, {} inconclusive, {} unverified of {} requirement(s)",
        count(Covered::Pass),
        count(Covered::Fail),
        count(Covered::Inconclusive),
        count(Covered::Unverified),
        rows.len()
    ));
    let verdict = match rows.iter().map(|r| r.verdict).max() {
        Some(Covered::Fail) => Verdict::Fail,
        Some(Covered::Inconclusive) => Verdict::Inconclusive("inconclusive".into()),
        Some(Covered::Unverified) | None => Verdict::NotApplicable("unverified".into()),
        Some(Covered::Pass | Covered::Waived) => Checked::new(
            rows.iter()
                .filter(|row| row.verdict == Covered::Pass)
                .count(),
        )
        .map_or(Verdict::Done, Verdict::Pass),
    };
    let json = Value::Array(
        rows.iter()
            .map(|r| {
                let mut value = serde_json::json!({"id": r.id, "verdict": r.verdict.label(),
                    "evidence_class": r.evidence, "records": r.records, "detail": r.detail,
                    "subjects_passed": r.subjects_passed, "subjects_total": r.subjects_total});
                for (key, field) in [
                    ("parent", &r.parent),
                    ("method", &r.method),
                    ("status", &r.status),
                ] {
                    if let Some(field) = field {
                        value[key] = serde_json::json!(field);
                    }
                }
                value
            })
            .collect(),
    );
    (verdict, lines, json)
}

/// `scad-check coverage`: requirement -> records -> verdict. Only an all-PASS matrix exits 0,
/// and it says `PROPOSED_COMPLETE`: COMPLETE is the release gate's word alone.
pub fn coverage(project: &Path, file: &Path) -> Outcome {
    let spec = match load(project, file) {
        Ok(spec) => spec,
        Err(e) => return usage(&e),
    };
    let records = match receipt_records(project) {
        Ok((_, records)) => records,
        Err(reason) => return not_checked(&reason),
    };
    let mut rows = matrix(&spec.requirements.iter().collect::<Vec<_>>(), &records);
    apply_feature_evolution(&mut rows, &spec, project);
    let (verdict, mut lines, json) = report(&rows);
    lines.push(if verdict.is_pass() {
        "STATUS: PROPOSED_COMPLETE (a human release needs scad-check release-gate)".into()
    } else {
        "STATUS: INCOMPLETE".into()
    });
    let mut outcome = Outcome::new(verdict, lines);
    outcome.json = Some(serde_json::json!({"requirements": json}));
    outcome
}

/// `scad-check test`: validate --all, then the coverage matrix of its fresh receipt. A validate
/// that could not run (no OpenSCAD, bad project) is NOT CHECKED even if an older receipt exists.
pub fn test(project: &Path, file: &Path) -> Outcome {
    if let Err(e) = load(project, file) {
        return usage(&e);
    }
    let validation = crate::validate::run(project, None);
    let mut outcome = if matches!(validation.verdict, Verdict::Usage(_)) {
        not_checked("validate --all could not run")
    } else {
        coverage(project, file)
    };
    outcome.lines = [validation.lines, outcome.lines].concat();
    outcome.stderr_lines = [validation.stderr_lines, outcome.stderr_lines].concat();
    outcome
}

const LOCK: &str = "requirements.lock";

fn feature_kind_name(kind: FeatureKind) -> &'static str {
    match kind {
        FeatureKind::Hole => "Hole",
        FeatureKind::PlanarFace => "PlanarFace",
        FeatureKind::CylindricalFace => "CylindricalFace",
        FeatureKind::Datum => "Datum",
    }
}

fn quantized(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn feature_fingerprint(feature: &Feature) -> Value {
    let geometry = match &feature.geometry {
        FeatureGeometry::Hole {
            axis_point,
            axis_direction,
            diameter_mm,
            depth_mm,
            through,
        } => serde_json::json!({
            "axis_point_mm": axis_point.map(quantized), "axis_direction": axis_direction.map(quantized),
            "diameter_mm": quantized(*diameter_mm), "depth_mm": quantized(*depth_mm), "through": through,
        }),
        FeatureGeometry::Plane { point, normal } => {
            serde_json::json!({"point_mm": point.map(quantized), "normal": normal.map(quantized)})
        }
        FeatureGeometry::Axis {
            point,
            direction,
            radius_mm,
        } => {
            serde_json::json!({"point_mm": point.map(quantized), "direction": direction.map(quantized), "radius_mm": quantized(*radius_mm)})
        }
        FeatureGeometry::Datum { name, reference } => {
            serde_json::json!({"name": name, "reference": reference})
        }
    };
    serde_json::json!({"feature_id": feature.id.0, "kind": feature_kind_name(feature.kind), "part": feature.part.0, "geometry": geometry, "quantum_mm": 0.001})
}

fn fingerprint_numbers(value: &Value) -> Vec<f64> {
    fn add(value: &Value, out: &mut Vec<f64>) {
        match value {
            Value::Number(_) => {
                if let Some(number) = num::produced(value) {
                    out.push(number);
                }
            }
            Value::Array(values) => values.iter().for_each(|value| add(value, out)),
            Value::Object(values) => values.values().for_each(|value| add(value, out)),
            _ => {}
        }
    }
    let mut values = Vec::new();
    add(&value["geometry"], &mut values);
    values
}

fn feature_evolution_reasons(project: &Path, spec: &Spec) -> BTreeMap<String, String> {
    if spec.requirements.iter().all(|r| r.feature_id.is_none()) {
        return BTreeMap::new();
    }
    let path = project.join(LOCK);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return BTreeMap::new(),
        Err(_) => return missing_feature_fingerprints(spec, "requirements.lock cannot be read"),
    };
    let Ok(lock) = serde_json::from_slice::<Value>(&bytes) else {
        return missing_feature_fingerprints(spec, "requirements.lock is invalid JSON");
    };
    let Some(locked) = lock["feature_fingerprints"].as_object() else {
        return missing_feature_fingerprints(spec, "requirements.lock has no feature fingerprints");
    };
    let Ok(model) = crate::model::import(project, None) else {
        return missing_feature_fingerprints(
            spec,
            "current feature geometry cannot be uniquely imported",
        );
    };
    let current: Vec<Value> = model.features.iter().map(feature_fingerprint).collect();
    let mut reasons = BTreeMap::new();
    for requirement in spec.requirements.iter().filter(|r| r.feature_id.is_some()) {
        let Some(old) = locked.get(&requirement.id) else {
            reasons.insert(
                requirement.id.clone(),
                "ambiguous: no locked geometry fingerprint exists for this named feature".into(),
            );
            continue;
        };
        let old_id = old["feature_id"].as_str().unwrap_or_default();
        let exact: Vec<&Value> = current
            .iter()
            .filter(|now| now["feature_id"] == old_id)
            .collect();
        if exact.len() == 1 {
            if exact[0] != old {
                reasons.insert(
                    requirement.id.clone(),
                    "moved: feature geometry differs from its locked fingerprint".into(),
                );
            }
            continue;
        }
        if exact.len() > 1 {
            reasons.insert(
                requirement.id.clone(),
                "ambiguous: feature id matches more than one current feature".into(),
            );
            continue;
        }
        let same_owner: Vec<&Value> = current
            .iter()
            .filter(|now| now["part"] == old["part"] && now["kind"] == old["kind"])
            .collect();
        let locked_owner_count = locked
            .values()
            .filter(|fingerprint| {
                fingerprint["part"] == old["part"] && fingerprint["kind"] == old["kind"]
            })
            .filter_map(|fingerprint| fingerprint["feature_id"].as_str())
            .collect::<BTreeSet<_>>()
            .len();
        let reason = match same_owner.len() {
            0 => "deleted: no current feature has the locked kind and owning part",
            1 if locked_owner_count > 1 => {
                "merged: multiple locked features now resolve to one current feature"
            }
            1 => "moved: feature moved beyond the 0.001 mm identity quantum",
            _ => "split: multiple current features match the locked kind and owning part",
        };
        reasons.insert(requirement.id.clone(), reason.into());
    }
    // Two distinct geometric keys within one identity quantum cannot be assigned safely.
    for (index, left) in current.iter().enumerate() {
        for right in current.iter().skip(index + 1) {
            if left["part"] != right["part"] || left["kind"] != right["kind"] {
                continue;
            }
            let a = fingerprint_numbers(left);
            let b = fingerprint_numbers(right);
            if a.len() == b.len()
                && !a.is_empty()
                && a.iter().zip(&b).all(|(a, b)| (a - b).abs() <= 0.001)
                && a.iter().zip(&b).any(|(a, b)| (a - b).abs() > 0.0)
            {
                for requirement in spec.requirements.iter().filter(|r| {
                    r.feature_id.as_deref() == Some(left["feature_id"].as_str().unwrap_or_default())
                        || r.feature_id.as_deref()
                            == Some(right["feature_id"].as_str().unwrap_or_default())
                }) {
                    reasons.insert(
                        requirement.id.clone(),
                        "ambiguous: a neighboring feature key lies within the 0.001 mm quantum"
                            .into(),
                    );
                }
            }
        }
    }
    reasons
}

fn missing_feature_fingerprints(spec: &Spec, message: &str) -> BTreeMap<String, String> {
    spec.requirements
        .iter()
        .filter(|requirement| requirement.feature_id.is_some())
        .map(|requirement| (requirement.id.clone(), format!("ambiguous: {message}")))
        .collect()
}

fn apply_feature_evolution(rows: &mut [Row], spec: &Spec, project: &Path) {
    let reasons = feature_evolution_reasons(project, spec);
    for row in rows {
        if matches!(row.verdict, Covered::Fail | Covered::Inconclusive) {
            continue;
        }
        if let Some(reason) = reasons.get(&row.id) {
            let feature = spec
                .requirements
                .iter()
                .find(|r| r.id == row.id)
                .and_then(|r| r.feature_id.as_deref())
                .unwrap_or("?");
            row.verdict = Covered::Unverified;
            row.evidence = None;
            row.detail = Some(format!("{reason} (feature {feature})"));
        }
    }
}

/// sha256 over the sorted `path\tdigest\n` lines of the receipt's rendered STLs.
fn geometry_sha256(receipt: &Value) -> Option<String> {
    let stls = receipt["rendered_stls"]
        .as_object()
        .filter(|stls| !stls.is_empty())?;
    let mut lines: Vec<String> = stls
        .iter()
        .map(|(path, digest)| format!("{path}\t{}\n", digest.as_str().unwrap_or_default()))
        .collect();
    lines.sort();
    Some(format!("{:x}", Sha256::digest(lines.concat())))
}

/// P76: checksum state and human approval apart. Any changed (or unverifiable) spec, geometry
/// or checker voids the approval; a matching checksum alone is never an approval.
pub struct Approval {
    pub lines: Vec<String>,
    pub approved: bool,
    pub geometry: Option<String>,
}

fn input_sha256(receipt: &Value) -> Option<String> {
    let value = serde_json::json!({"sources": receipt.get("sources")?, "declarations": receipt.get("declarations")?});
    Some(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&value).ok()?)
    ))
}

pub fn approval_state(project: &Path, spec: &Spec, profile: &str) -> Approval {
    let receipt_result = receipt_records(project);
    let stale = receipt_result.as_ref().err().is_some_and(|reason| {
        reason.contains("changed after full validation")
            || reason.contains("changed or disappeared after full validation")
    });
    let geometry = receipt_result
        .as_ref()
        .ok()
        .and_then(|(receipt, _)| geometry_sha256(receipt));
    let report = |states: [&str; 4], approval: &str| {
        vec![
            format!("SPEC_CHECKSUM {}", states[0]),
            format!("GEOMETRY {}", states[1]),
            format!("INPUTS {}", states[2]),
            format!("CHECKER {}", states[3]),
            format!("HUMAN_APPROVAL {approval}"),
        ]
    };
    let lock = match fs::read(project.join(LOCK)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Approval {
                lines: report(["UNRECORDED"; 4], "WAITING"),
                approved: false,
                geometry,
            };
        }
        read => read
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .filter(Value::is_object),
    };
    let Some(lock) = lock else {
        return Approval {
            lines: report(["UNVERIFIED"; 4], "VOID"),
            approved: false,
            geometry,
        };
    };
    let state = |matches: bool| if matches { "MATCH" } else { "CHANGED" };
    let receipt_inputs = receipt_result
        .as_ref()
        .ok()
        .and_then(|(receipt, _)| input_sha256(receipt));
    let geometry_state = geometry.as_deref().map_or("UNVERIFIED", |g| {
        if lock["geometry_sha256"] == g {
            "MATCH"
        } else {
            "STALE"
        }
    });
    let inputs_state = if stale {
        "STALE"
    } else {
        receipt_inputs.as_deref().map_or("UNVERIFIED", |digest| {
            if lock["inputs_sha256"] == digest {
                "MATCH"
            } else {
                "STALE"
            }
        })
    };
    let states = [
        state(lock["spec_sha256"] == spec.sha256.as_str()),
        geometry_state,
        inputs_state,
        state(lock["checker_version"] == crate::validate::checker_identity()),
    ];
    let quoted = lock["quote"]
        .as_str()
        .is_some_and(|quote| !quote.trim().is_empty());
    let profile_matches = lock["profile"] == profile;
    let approval = if stale || states[1] == "STALE" || states[2] == "STALE" {
        "STALE"
    } else if states.iter().any(|s| *s != "MATCH") || !profile_matches {
        "VOID"
    } else if quoted {
        "APPROVED"
    } else {
        "WAITING"
    };
    let mut lines = report(states, approval);
    if let Some(quote) = lock["quote"].as_str() {
        lines.push(format!("APPROVAL_QUOTE {quote}"));
    }
    if let Some(when) = lock["when"].as_str() {
        lines.push(format!("APPROVAL_DATE {when}"));
    }
    lines.push(format!(
        "APPROVAL_PROFILE {}",
        if profile_matches { profile } else { "CHANGED" }
    ));
    Approval {
        lines,
        approved: approval == "APPROVED",
        geometry,
    }
}

/// `scad-check approval status|approve`: status exits 0 only when APPROVED (else 2); approve
/// needs the user's own words and a current signed receipt, and writes requirements.lock.
pub fn approval(
    action: &str,
    project: &Path,
    file: &Path,
    profile: &str,
    quote: Option<&str>,
) -> Outcome {
    let _project_lock = if action == "approve" {
        match crate::validate::lock_project(project) {
            Ok(lock) => Some(lock),
            Err(error) => {
                return Outcome::new(
                    Verdict::NotApplicable("not-checked".into()),
                    vec![format!("cannot lock project: {error}")],
                );
            }
        }
    } else {
        None
    };
    let spec = match load(project, file) {
        Ok(spec) => spec,
        Err(e) => return usage(&e),
    };
    if !spec.profiles.is_empty() && !spec.profiles.contains_key(profile) {
        return usage(&format!("no profile '{profile}' in {}", file.display()));
    }
    if action == "status" {
        let state = approval_state(project, &spec, profile);
        let verdict = if state.approved {
            Verdict::Done
        } else {
            Verdict::NotApplicable("unapproved".into())
        };
        return Outcome::new(verdict, state.lines);
    }
    if action != "approve" {
        return usage("expected approval status or approval approve");
    }
    let quote = quote.unwrap_or_default().trim();
    if quote.chars().count() < scad_core::MIN_QUOTE {
        return usage(&format!(
            "approve needs --quote with at least {} characters of the user's own words",
            scad_core::MIN_QUOTE
        ));
    }
    let Ok((receipt, records)) = receipt_records(project) else {
        return usage(
            "approve needs a current signed validate --all receipt: run scad-check validate --all",
        );
    };
    let mut coverage_rows = matrix(&spec.requirements.iter().collect::<Vec<_>>(), &records);
    apply_feature_evolution(&mut coverage_rows, &spec, project);
    if coverage_rows.iter().any(|row| row.verdict == Covered::Fail) {
        return Outcome::new(
            Verdict::Fail,
            vec!["approval refused: coverage contains FAIL".into()],
        );
    }
    let feature_requirement_ids: BTreeSet<&str> = spec
        .requirements
        .iter()
        .filter(|requirement| requirement.feature_id.is_some())
        .map(|requirement| requirement.id.as_str())
        .collect();
    if coverage_rows.iter().any(|row| {
        row.verdict == Covered::Unverified && feature_requirement_ids.contains(row.id.as_str())
    }) {
        return Outcome::new(
            Verdict::NotApplicable("unverified".into()),
            coverage_rows
                .iter()
                .filter(|row| {
                    row.verdict == Covered::Unverified
                        && feature_requirement_ids.contains(row.id.as_str())
                })
                .map(|row| {
                    format!(
                        "approval refused: requirement {} UNVERIFIED ({})",
                        row.id,
                        row.detail.as_deref().unwrap_or("feature evolution")
                    )
                })
                .collect(),
        );
    }
    let Some(geometry) = geometry_sha256(&receipt) else {
        return usage(
            "approve needs a current signed validate --all receipt: run scad-check validate --all",
        );
    };
    let Some(inputs) = input_sha256(&receipt) else {
        return usage("receipt source/declaration digest is missing");
    };
    let model = match crate::model::import(project, None) {
        Ok(model) => model,
        Err(error) => return usage(&error),
    };
    let feature_fingerprints: BTreeMap<String, Value> = spec
        .requirements
        .iter()
        .filter_map(|requirement| {
            let id = requirement.feature_id.as_deref()?;
            let feature = model.features.iter().find(|feature| feature.id.0 == id)?;
            Some((requirement.id.clone(), feature_fingerprint(feature)))
        })
        .collect();
    if spec.requirements.iter().any(|requirement| {
        requirement.feature_id.is_some() && !feature_fingerprints.contains_key(&requirement.id)
    }) {
        return Outcome::new(
            Verdict::NotApplicable("unverified".into()),
            vec![
                "approval refused: a named feature has no unique current geometry fingerprint"
                    .into(),
            ],
        );
    }
    let body = serde_json::json!({
        "spec_sha256": spec.sha256, "geometry_sha256": geometry, "inputs_sha256": inputs, "checker_version": crate::validate::checker_identity(),
        "profile": profile, "quote": quote, "when": crate::validation_log::utc_timestamp(), "feature_fingerprints": feature_fingerprints,
    });
    let tmp = project.join(format!("{LOCK}.tmp"));
    if let Err(error) = fs::write(&tmp, format!("{body:#}\n")) {
        let _ = fs::remove_file(&tmp);
        return usage(&format!("{LOCK}: {error}"));
    }
    // Test seam: widens the window between the first check and the recheck so a test can edit inputs in it.
    #[cfg(feature = "test-seams")]
    if let Some(ms) = std::env::var("SCAD_CHECK_TEST_APPROVAL_PAUSE_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        std::thread::sleep(std::time::Duration::from_millis(ms.min(10_000)));
    }
    let current = match crate::validate::current_receipt(project) {
        Ok(receipt) => receipt,
        Err(reason) => {
            let _ = fs::remove_file(&tmp);
            let which = if reason.contains("SCAD sources changed") {
                "sources"
            } else if reason.contains("project declarations changed") {
                "declarations"
            } else if reason.contains("STL changed") {
                "rendered geometry"
            } else {
                "inputs"
            };
            return Outcome::new(
                Verdict::NotApplicable("not-checked".into()),
                vec![format!("inputs changed since the checking run: {which}")],
            );
        }
    };
    let which = if load(project, file).map(|now| now.sha256) != Ok(spec.sha256.clone()) {
        Some("spec")
    } else if input_sha256(&current).as_deref() != Some(&inputs)
        || geometry_sha256(&current).as_deref() != Some(&geometry)
    {
        Some("inputs")
    } else {
        None
    };
    if let Some(which) = which {
        let _ = fs::remove_file(&tmp);
        return Outcome::new(
            Verdict::NotApplicable("not-checked".into()),
            vec![format!("inputs changed since the checking run: {which}")],
        );
    }
    if let Err(e) = fs::rename(&tmp, project.join(LOCK)) {
        let _ = fs::remove_file(&tmp);
        return usage(&format!("{LOCK}: {e}"));
    }
    Outcome::new(
        Verdict::Done,
        vec![format!(
            "approved {} profile={profile} ({}, geometry {}): \"{quote}\"",
            file.display(),
            &spec.sha256[..12],
            &geometry[..12]
        )],
    )
}

fn blocked(verdict: Verdict, mut lines: Vec<String>, reason: &str, rows: Option<Value>) -> Outcome {
    lines.push(format!("RELEASE_STATUS: BLOCKED ({reason})"));
    let mut outcome = Outcome::new(verdict, lines);
    outcome.json = rows.map(|rows| serde_json::json!({"requirements": rows}));
    outcome
}

/// `scad-check release-gate <file> --profile <name>`, fail closed, first failing step wins:
/// 1 file and profile (usage 4); 2 current signed receipt (2); 3 uncovered checks and profile requirements
/// (FAIL 3, INCONCLUSIVE 5, UNVERIFIED 2); 4 evidence at least the profile's and each
/// requirement's minimum (2); 5 human approval APPROVED, not VOID (2). Only then COMPLETE: the
/// one place that word is printed.
pub fn release_gate(project: &Path, file: &Path, profile: &str) -> Outcome {
    let spec = match load(project, file) {
        Ok(spec) => spec,
        Err(e) => return usage(&e),
    };
    let Some(chosen) = spec.profiles.get(profile) else {
        let known: Vec<&str> = spec.profiles.keys().map(String::as_str).collect();
        return usage(&format!(
            "no profile '{profile}' in {} (profiles: {})",
            file.display(),
            if known.is_empty() {
                "none".into()
            } else {
                known.join(", ")
            }
        ));
    };
    let (receipt, records) = match receipt_records(project) {
        Ok((receipt, records)) => (receipt, records),
        Err(reason) => {
            if reason.contains("SCAD sources changed")
                || reason.contains("project declarations changed")
                || reason.contains("STL changed")
            {
                return blocked(
                    Verdict::NotApplicable("not-checked".into()),
                    vec!["APPROVAL_STATUS: STALE (inputs changed since the checking run)".into()],
                    "not checked",
                    None,
                );
            }
            return blocked(
                Verdict::NotApplicable("not-checked".into()),
                vec![format!(
                    "COVERAGE_MATRIX: NOT CHECKED ({reason}). Run scad-check validate --all."
                )],
                "not checked",
                None,
            );
        }
    };
    let mut unselected_failures = unselected_checks(&spec, &records, "FAIL");
    let mut unselected_inconclusives = unselected_checks(&spec, &records, "INCONCLUSIVE");
    add_unselected_status_checks(&mut unselected_failures, &spec, &receipt, "FAIL");
    add_unselected_status_checks(
        &mut unselected_inconclusives,
        &spec,
        &receipt,
        "INCONCLUSIVE",
    );
    let uncovered_inconclusive = || {
        let lines = unselected_inconclusives
            .iter()
            .map(|check| format!("CHECK_RESULT {check}=INCONCLUSIVE (no requirement covers it)"))
            .collect();
        blocked(
            Verdict::Inconclusive("inconclusive".into()),
            lines,
            "uncovered inconclusive check",
            None,
        )
    };
    if !unselected_failures.is_empty() {
        let lines = unselected_failures
            .iter()
            .map(|check| format!("CHECK_RESULT {check}=FAIL (no requirement covers it)"))
            .collect();
        return blocked(Verdict::Fail, lines, "uncovered validation failure", None);
    }
    for check in ["limits", "env", "declarations", "receipt"] {
        match receipt["checks"][check]["status"].as_str() {
            Some("FAIL") => {
                return blocked(
                    Verdict::Fail,
                    vec![format!("CHECK_RESULT {check}=FAIL")],
                    "validation check failed",
                    None,
                );
            }
            Some("INCONCLUSIVE") => {
                return blocked(
                    Verdict::Inconclusive("inconclusive".into()),
                    vec![format!("CHECK_RESULT {check}=INCONCLUSIVE")],
                    "validation check inconclusive",
                    None,
                );
            }
            Some("PASS" | "SKIP" | "ADVISORY") => {}
            None => {
                return blocked(
                    Verdict::NotApplicable("not-checked".into()),
                    vec![format!("CHECK_RESULT {check}=UNVERIFIED")],
                    "validation check unverified",
                    None,
                );
            }
            _ => {
                return blocked(
                    Verdict::NotApplicable("not-checked".into()),
                    vec![format!("CHECK_RESULT {check}=UNVERIFIED")],
                    "validation check unverified",
                    None,
                );
            }
        }
    }
    let current_day = today();
    let mut date_lines = Vec::new();
    if std::env::var_os("SCAD_CHECK_TODAY").is_some() {
        date_lines.push(format!("TODAY {current_day} (from SCAD_CHECK_TODAY)"));
        if receipt["when"]
            .as_str()
            .is_some_and(|date| date.get(..10).is_some_and(|d| d > current_day.as_str()))
        {
            return blocked(
                Verdict::NotApplicable("not-checked".into()),
                date_lines,
                "date precedes receipt",
                None,
            );
        }
    }
    let waivers = match load_waivers(project, &spec, &current_day) {
        Ok(waivers) => waivers,
        Err(error) => return usage(&error),
    };
    let tbr: Vec<&Requirement> = spec
        .requirements
        .iter()
        .filter(|requirement| requirement.status.as_deref() == Some("tbr"))
        .collect();
    if !tbr.is_empty() {
        // Check all records for FAIL first; a TBR must not mask known failure evidence.
        let mut all_rows = matrix(&spec.requirements.iter().collect::<Vec<_>>(), &records);
        apply_waivers(&mut all_rows, &waivers, &today());
        apply_feature_evolution(&mut all_rows, &spec, project);
        let (all_verdict, mut lines, _) = report(&all_rows);
        if matches!(all_verdict, Verdict::Fail | Verdict::Inconclusive(_)) {
            return blocked(all_verdict, lines, "coverage", None);
        }
        if !unselected_inconclusives.is_empty() {
            return uncovered_inconclusive();
        }
        for requirement in tbr {
            lines.push(format!("REQUIREMENT {} status=tbr", requirement.id));
        }
        return blocked(
            Verdict::NotApplicable("unverified".into()),
            lines,
            "to-be-resolved requirements",
            None,
        );
    }
    let selected: Vec<&Requirement> = match &chosen.requirements {
        None => spec.requirements.iter().collect(),
        Some(ids) => ids
            .iter()
            .filter_map(|id| spec.requirements.iter().find(|r| &r.id == id))
            .collect(),
    };
    let mut rows = matrix(&selected, &records);
    apply_waivers(&mut rows, &waivers, &today());
    apply_feature_evolution(&mut rows, &spec, project);
    let (_, mut lines, json) = report(&rows);
    let gate_verdict = gate_status(&rows, &selected, chosen.min_evidence.as_deref());
    // A selected requirement failure has higher priority than an uncovered inconclusive check.
    if gate_verdict == Verdict::Fail {
        return blocked(gate_verdict, lines, "coverage", Some(json));
    }
    if !unselected_inconclusives.is_empty() {
        return uncovered_inconclusive();
    }
    if !gate_verdict.is_pass()
        && gate_verdict != Verdict::Done
        && gate_verdict != Verdict::NotApplicable("evidence".into())
    {
        return blocked(gate_verdict, lines, "coverage", Some(json));
    }
    let mut weak = false;
    for (row, req) in rows.iter().zip(&selected) {
        // A waived row skips the evidence minimum, as in gate_status (owner decision 2026-12-15).
        if row.verdict == Covered::Waived {
            continue;
        }
        let have = row.evidence.as_deref().unwrap_or("UNKNOWN");
        for min in [&chosen.min_evidence, &req.min_evidence]
            .into_iter()
            .flatten()
        {
            if evidence_rank(have) > evidence_rank(min) {
                weak = true;
                lines.push(format!("EVIDENCE {} {have} below {min}", row.id));
            }
        }
    }
    if gate_verdict == Verdict::NotApplicable("evidence".into()) || weak {
        return blocked(
            Verdict::NotApplicable("evidence".into()),
            lines,
            "evidence below the minimum",
            Some(json),
        );
    }
    let state = approval_state(project, &spec, profile);
    lines.extend(date_lines);
    lines.extend(state.lines);
    let geometry = state.geometry.as_deref().and_then(|g| g.get(..12));
    let (true, Some(geometry)) = (state.approved, geometry) else {
        return blocked(
            Verdict::NotApplicable("unapproved".into()),
            lines,
            "no current human approval",
            Some(json),
        );
    };
    lines.push(format!(
        "RELEASE_STATUS: COMPLETE profile={profile} spec={} geometry={geometry}",
        &spec.sha256[..12]
    ));
    let judged = rows
        .iter()
        .filter(|row| row.verdict == Covered::Pass)
        .count();
    let mut outcome = Outcome::new(
        Checked::new(judged.saturating_add(1)).map_or(Verdict::Done, Verdict::Pass),
        lines,
    );
    outcome.json = Some(serde_json::json!({"requirements": json}));
    outcome
}

/// Checks with a `verdict` record that no requirement of the specification selects. The
/// administrative checks are left out: release-gate always looks at them.
fn unselected_checks(spec: &Spec, records: &[Value], verdict: &str) -> BTreeSet<String> {
    records
        .iter()
        .filter(|record| effective_verdict(record) == verdict)
        .filter(|record| {
            !matches!(
                record["check"].as_str(),
                Some("limits" | "env" | "declarations" | "receipt")
            )
        })
        .filter(|record| {
            let id = record["id"].as_str().unwrap_or_default();
            !spec.requirements.iter().any(|requirement| {
                matrix(&[requirement], std::slice::from_ref(record))
                    .iter()
                    .any(|row| row.records.iter().any(|row_id| row_id == id))
            })
        })
        .filter_map(|record| record["check"].as_str().map(str::to_owned))
        .collect()
}

/// Failed receipt checks that no requirement in the specification selects.
pub fn unselected_failed_checks(project: &Path, file: &Path) -> BTreeSet<String> {
    let (Ok((receipt, records)), Ok(spec)) = (receipt_records(project), load(project, file)) else {
        return BTreeSet::new();
    };
    let mut checks = unselected_checks(&spec, &records, "FAIL");
    add_unselected_status_checks(&mut checks, &spec, &receipt, "FAIL");
    checks
}

/// Inconclusive receipt checks that no requirement in the specification selects.
pub fn unselected_inconclusive_checks(project: &Path, file: &Path) -> BTreeSet<String> {
    let (Ok((receipt, records)), Ok(spec)) = (receipt_records(project), load(project, file)) else {
        return BTreeSet::new();
    };
    let mut checks = unselected_checks(&spec, &records, "INCONCLUSIVE");
    add_unselected_status_checks(&mut checks, &spec, &receipt, "INCONCLUSIVE");
    checks
}

fn add_unselected_status_checks(
    checks: &mut BTreeSet<String>,
    spec: &Spec,
    receipt: &serde_json::Value,
    status: &str,
) {
    if let Some(statuses) = receipt["checks"].as_object() {
        for (check, entry) in statuses {
            if entry["status"] == status
                && !matches!(
                    check.as_str(),
                    "limits" | "env" | "declarations" | "receipt"
                )
                && !spec
                    .requirements
                    .iter()
                    .any(|requirement| requirement.check == *check)
            {
                checks.insert(check.clone());
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn stale_material_source_only_checks_files_beneath_skill_root() {
        let root =
            std::env::temp_dir().join(format!("scad-material-{}", scad_core::unique_suffix()));
        fs::create_dir_all(root.join("references")).unwrap();
        let file = root.join("references/materials.json");
        fs::write(&file, "current").unwrap();
        let mut record = scad_core::record::Record::new(
            "strength",
            "strength",
            crate::validate::checker_identity(),
            Judged::Pass,
            EvidenceClass::Estimated,
        );
        record.derived_from.material_source = Some(scad_core::record::Source {
            name: "references/materials.json".into(),
            sha256: Some(format!("{:x}", Sha256::digest(b"old"))),
        });
        let mut records = Vec::new();
        scad_core::record::push(&record, &mut records).unwrap();
        assert_eq!(
            stale_material_source(&records, Some(&root)).as_deref(),
            Some("references/materials.json")
        );
        records[0]["derived_from"]["material_source"]["sha256"] =
            format!("{:x}", Sha256::digest(b"current")).into();
        assert_eq!(stale_material_source(&records, Some(&root)), None);
        records[0]["derived_from"]["material_source"]["name"] = "../../outside.json".into();
        assert_eq!(stale_material_source(&records, Some(&root)), None);
        let _ = fs::remove_dir_all(root);
    }

    fn hole_declarations(xs: &[f64]) -> String {
        let declarations = xs
            .iter()
            .map(|x| format!("// EXPECTED_HOLE: [{x}, 0, 0, Z, 4, 8]\n"))
            .collect::<String>();
        format!("{declarations}cube(1);\n")
    }

    fn feature_project(initial: &[f64], requirements: &[(&str, usize)]) -> (Temp, Spec) {
        let source = hole_declarations(initial);
        let temp = project(&[("parts/plate.scad", &source)]);
        let model = crate::model::import(&temp.0, None).unwrap();
        let locked: BTreeMap<String, Value> = requirements
            .iter()
            .map(|(id, index)| {
                (
                    (*id).to_owned(),
                    feature_fingerprint(&model.features[*index]),
                )
            })
            .collect();
        let selectors = requirements.iter().map(|(id, index)| serde_json::json!({"id":id,"require":"feature remains safe","select":{"check":"features","feature":model.features[*index].id.0}})).collect::<Vec<_>>();
        fs::write(
            temp.0.join("scad_tests.json"),
            serde_json::to_vec(&serde_json::json!({"schema":2,"requirements":selectors})).unwrap(),
        )
        .unwrap();
        fs::write(
            temp.0.join(LOCK),
            serde_json::to_vec(&serde_json::json!({"feature_fingerprints":locked})).unwrap(),
        )
        .unwrap();
        let spec = load(&temp.0, &temp.0.join("scad_tests.json")).unwrap();
        (temp, spec)
    }

    fn feature_record(feature_id: &str, verdict: Judged) -> Value {
        let mut record = scad_core::record::Record::new(
            "feature check",
            "features",
            crate::validate::checker_identity(),
            verdict,
            EvidenceClass::Measured,
        );
        record.feature_id = Some(feature_id.to_owned());
        let mut records = Vec::new();
        scad_core::record::push(&record, &mut records).unwrap();
        records.pop().unwrap()
    }

    fn assert_feature_unverified(project: &Temp, spec: &Spec, id: &str) {
        let requirement = spec
            .requirements
            .iter()
            .find(|requirement| requirement.id == id)
            .unwrap();
        // Start from a PASS record so the assertion proves the evolution check demotes it.
        let pass = feature_record(requirement.feature_id.as_deref().unwrap(), Judged::Pass);
        let mut rows = matrix(&[requirement], &[pass]);
        assert_eq!(rows[0].verdict, Covered::Pass);
        apply_feature_evolution(&mut rows, spec, &project.0);
        assert_eq!(
            rows[0].verdict,
            Covered::Unverified,
            "{}",
            rows[0].detail.as_deref().unwrap_or("no reason")
        );
    }

    #[test]
    fn feature_evolution_fixtures_cover_identity_changes_and_verdict_order() {
        let (preserved, preserved_spec) = feature_project(&[0.0], &[("R1", 0)]);
        let before = feature_evolution_reasons(&preserved.0, &preserved_spec);
        let after_rerender = feature_evolution_reasons(&preserved.0, &preserved_spec);
        assert!(before.is_empty());
        assert_eq!(
            before, after_rerender,
            "unchanged re-render must preserve the feature verdict"
        );
        let pass = feature_record(
            preserved_spec.requirements[0]
                .feature_id
                .as_deref()
                .unwrap(),
            Judged::Pass,
        );
        let mut rows = matrix(&[&preserved_spec.requirements[0]], &[pass]);
        apply_feature_evolution(&mut rows, &preserved_spec, &preserved.0);
        assert_eq!(rows[0].verdict, Covered::Pass);

        let (moved, moved_spec) = feature_project(&[0.0], &[("R1", 0)]);
        fs::write(
            moved.0.join("parts/plate.scad"),
            hole_declarations(&[0.002]),
        )
        .unwrap();
        assert!(load(&moved.0, &moved.0.join("scad_tests.json")).is_ok());
        assert!(feature_evolution_reasons(&moved.0, &moved_spec)["R1"].starts_with("moved:"));
        assert_feature_unverified(&moved, &moved_spec, "R1");

        let (deleted, deleted_spec) = feature_project(&[0.0], &[("R1", 0)]);
        fs::write(deleted.0.join("parts/plate.scad"), "cube(1);\n").unwrap();
        assert!(feature_evolution_reasons(&deleted.0, &deleted_spec)["R1"].starts_with("deleted:"));
        let mut deleted_rows = matrix(
            &[&deleted_spec.requirements[0]],
            &[feature_record(
                deleted_spec.requirements[0].feature_id.as_deref().unwrap(),
                Judged::Pass,
            )],
        );
        apply_feature_evolution(&mut deleted_rows, &deleted_spec, &deleted.0);
        let detail = deleted_rows[0].detail.as_deref().unwrap();
        assert!(
            detail.contains(deleted_spec.requirements[0].feature_id.as_deref().unwrap()),
            "{detail}"
        );
        assert_feature_unverified(&deleted, &deleted_spec, "R1");

        let (split, split_spec) = feature_project(&[0.0], &[("R1", 0)]);
        fs::write(
            split.0.join("parts/plate.scad"),
            hole_declarations(&[2.0, 4.0]),
        )
        .unwrap();
        assert!(feature_evolution_reasons(&split.0, &split_spec)["R1"].starts_with("split:"));
        assert_feature_unverified(&split, &split_spec, "R1");

        let (merged, merged_spec) = feature_project(&[0.0, 4.0], &[("R1", 0), ("R2", 1)]);
        fs::write(merged.0.join("parts/plate.scad"), hole_declarations(&[2.0])).unwrap();
        let merge_reasons = feature_evolution_reasons(&merged.0, &merged_spec);
        assert!(merge_reasons["R1"].starts_with("merged:"));
        assert!(merge_reasons["R2"].starts_with("merged:"));
        assert_feature_unverified(&merged, &merged_spec, "R1");
        assert_feature_unverified(&merged, &merged_spec, "R2");

        let (ambiguous, ambiguous_spec) = feature_project(&[0.0], &[("R1", 0)]);
        fs::write(
            ambiguous.0.join("parts/plate.scad"),
            hole_declarations(&[0.0, 0.0006]),
        )
        .unwrap();
        assert!(
            feature_evolution_reasons(&ambiguous.0, &ambiguous_spec)["R1"]
                .starts_with("ambiguous:")
        );
        assert_feature_unverified(&ambiguous, &ambiguous_spec, "R1");

        let failed = feature_record(
            split_spec.requirements[0].feature_id.as_deref().unwrap(),
            Judged::Fail,
        );
        let mut failed_rows = matrix(&[&split_spec.requirements[0]], &[failed]);
        apply_feature_evolution(&mut failed_rows, &split_spec, &split.0);
        assert_eq!(failed_rows[0].verdict, Covered::Fail);

        let inconclusive = feature_record(
            split_spec.requirements[0].feature_id.as_deref().unwrap(),
            Judged::Inconclusive,
        );
        let mut inconclusive_rows = matrix(&[&split_spec.requirements[0]], &[inconclusive]);
        apply_feature_evolution(&mut inconclusive_rows, &split_spec, &split.0);
        assert_eq!(inconclusive_rows[0].verdict, Covered::Inconclusive);
    }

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
            &one(r#"{"check":"relations","id":"joints.json contacts[lid|board]"}"#),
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

    #[test]
    fn feature_selection_resolves_schema_two_and_coverage_is_unverified_without_its_record() {
        let tests = r#"{"schema":2,"requirements":[{"id":"REQ-HOLE","require":"hole is clear","select":{"check":"features","feature":"board:hole:[0.000, 0.000, 0.000]:[0.000, 0.000, 1.000]:4.000:8.000:false"}}]}"#;
        let spec = load_with(
            tests,
            &[(
                "parts/board.scad",
                "// EXPECTED_HOLE: [0, 0, 0, Z, 4, 8]\ncube(1);\n",
            )],
        )
        .unwrap();
        let requirement = &spec.requirements[0];
        assert_eq!(
            requirement.feature_id.as_deref(),
            Some("board:hole:[0.000, 0.000, 0.000]:[0.000, 0.000, 1.000]:4.000:8.000:false")
        );
        assert_eq!(matrix(&[requirement], &[])[0].verdict, Covered::Unverified);
        let matching = serde_json::json!({"id":"hole record","check":"features","feature_id":"board:hole:[0.000, 0.000, 0.000]:[0.000, 0.000, 1.000]:4.000:8.000:false","verdict":"PASS","evidence_class":"MEASURED"});
        assert_eq!(
            matrix(&[requirement], &[matching])[0].verdict,
            Covered::Pass
        );
        let wrong = serde_json::json!({"id":"wrong feature","check":"features","feature_id":"other","verdict":"PASS","evidence_class":"MEASURED"});
        assert_eq!(
            matrix(&[requirement], &[wrong])[0].verdict,
            Covered::Unverified
        );
        let fail = serde_json::json!({"id":"bad hole","check":"features","feature_id":"board:hole:[0.000, 0.000, 0.000]:[0.000, 0.000, 1.000]:4.000:8.000:false","verdict":"FAIL","evidence_class":"MEASURED"});
        assert_eq!(matrix(&[requirement], &[fail])[0].verdict, Covered::Fail);
    }

    #[test]
    fn feature_selector_for_unknown_id_is_a_usage_error() {
        let tests = r#"{"schema":2,"requirements":[{"id":"REQ-HOLE","require":"hole is clear","select":{"check":"features","feature":"missing"}}]}"#;
        let err = load_with(tests, &[]).unwrap_err();
        assert!(err.contains("no feature with id 'missing'"), "{err}");
    }

    #[test]
    fn feature_selector_is_rejected_by_schema_one() {
        let tests = r#"{"schema":1,"requirements":[{"id":"REQ-HOLE","require":"hole is clear","select":{"check":"features","feature":"missing"}}]}"#;
        let err = load_with(tests, &[]).unwrap_err();
        assert!(err.contains("schema"), "{err}");
    }

    #[test]
    fn feature_selector_rejects_other_checks_and_other_selectors() {
        let unsupported = r#"{"schema":2,"requirements":[{"id":"REQ-HOLE","require":"x","select":{"check":"fits","feature":"missing"}}]}"#;
        assert!(load_with(unsupported, &[]).unwrap_err().contains("schema"));
        let combined = r#"{"schema":2,"requirements":[{"id":"REQ-HOLE","require":"x","select":{"check":"features","feature":"missing","id":"x"}}]}"#;
        assert!(load_with(combined, &[]).unwrap_err().contains("schema"));
    }

    #[test]
    fn motion_sweep_requirement_checks_measured_range_and_missing_motion_is_unverified() {
        let requirement = Requirement {
            id: "REQ-MOTION".into(),
            parent: None,
            rationale: None,
            method: None,
            status: None,
            check: "motion-sweep".into(),
            record_id: Some("motion sweep hinge".into()),
            feature_id: None,
            selected_part: None,
            subjects: Vec::new(),
            min_evidence: None,
            motion_range: Some([0.0, 90.0]),
            parameter_effect: None,
        };
        let record = |verdict: &str, range: Option<Value>| {
            let mut value = serde_json::json!({
                "id": "motion sweep hinge", "check": "motion-sweep", "verdict": verdict,
                "evidence_class": "SAMPLED", "resolve": {"motion_id":"hinge"}
            });
            if let Some(range) = range {
                value["resolve"]["swept_deg"] = range;
            }
            value
        };
        let pass = record("PASS", Some(serde_json::json!([0.0, 90.0])));
        assert_eq!(matrix(&[&requirement], &[pass])[0].verdict, Covered::Pass);

        // A sweep record marked PASS but covering only part of the declared range must fail.
        let short = record("PASS", Some(serde_json::json!([0.0, 45.0])));
        let failed = matrix(&[&requirement], &[short]);
        assert_eq!(failed[0].verdict, Covered::Fail);
        assert!(
            failed[0]
                .detail
                .as_deref()
                .unwrap()
                .contains("reached [0, 45]")
        );

        // The selected ID has no matching motion-sweep record: it cannot pass.
        assert_eq!(matrix(&[&requirement], &[])[0].verdict, Covered::Unverified);

        // Even a PASS record cannot cover a selected motion whose protected range is absent.
        let missing_range = Requirement {
            motion_range: None,
            parameter_effect: None,
            ..requirement.clone()
        };
        let pass = record("PASS", Some(serde_json::json!([0.0, 90.0])));
        assert_eq!(
            matrix(&[&missing_range], &[pass])[0].verdict,
            Covered::Unverified
        );

        // A missing range never hides a FAIL: a colliding sweep stays FAIL.
        let collided = record("FAIL", Some(serde_json::json!([0.0, 30.0])));
        assert_eq!(
            matrix(&[&missing_range], &[collided])[0].verdict,
            Covered::Fail
        );
    }

    #[test]
    fn min_clearance_and_coaxial_requirements_get_a_verdict_per_requirement_id() {
        let tests = r#"{"schema":1,"requirements":[
            {"id":"REQ-CLEAR","require":"lid clears board","select":{"check":"fits","parts":["lid","board"]}},
            {"id":"REQ-COAX","require":"lid is coaxial with board","select":{"check":"relations","parts":["lid","board"]}}]}"#;
        let spec = load_with(tests, &[]).unwrap();
        // The IDs the fits and coaxial checkers write for this joint.
        let clear = crate::model::fits_record_id("lid", "board");
        let coax =
            crate::model::contact_key(&[serde_json::json!("lid"), serde_json::json!("board")]);
        assert_eq!(spec.requirements[0].record_id.as_deref(), Some(&*clear));
        assert_eq!(spec.requirements[1].record_id.as_deref(), Some(&*coax));
        let requirements: Vec<&Requirement> = spec.requirements.iter().collect();
        let record = |id: &str, check: &str, verdict: &str| serde_json::json!({"id": id, "check": check, "verdict": verdict, "evidence_class": "MEASURED"});
        let verdicts = |records: &[Value]| -> Vec<(String, Covered)> {
            matrix(&requirements, records)
                .into_iter()
                .map(|row| (row.id, row.verdict))
                .collect()
        };
        let by_id = |clear: Covered, coax: Covered| {
            vec![
                ("REQ-CLEAR".to_owned(), clear),
                ("REQ-COAX".to_owned(), coax),
            ]
        };
        assert_eq!(
            verdicts(&[
                record(&clear, "fits", "PASS"),
                record(&coax, "relations", "FAIL")
            ]),
            by_id(Covered::Pass, Covered::Fail)
        );
        assert_eq!(
            verdicts(&[
                record(&clear, "fits", "FAIL"),
                record(&coax, "relations", "PASS")
            ]),
            by_id(Covered::Fail, Covered::Pass)
        );
        // A PASS from the other check, or for another pair, covers neither requirement.
        assert_eq!(
            verdicts(&[
                record(&coax, "fits", "PASS"),
                record(&clear, "relations", "PASS"),
                record("joints.json contact[a|b]", "fits", "PASS"),
            ]),
            by_id(Covered::Unverified, Covered::Unverified)
        );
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
        let err = select("REQ-001", "fits", &parts, &model, &BTreeSet::new()).unwrap_err();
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
            (one(r#"{"check":"sensitivity","effect":{"quantity":"x","direction":"increase"}}"#), "schema"),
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
            // AC-R47.2: a shell command, a file write or a locked-limit change is rejected.
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"}}],"run":"touch pwned"}"#.into(),
                "schema",
            ),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"},"command":["sh","-c","touch pwned"]}]}"#.into(),
                "schema",
            ),
            (one(r#"{"check":"fits","exec":"rm -rf build"}"#), "schema"),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"}}],"write":{"path":"limits.lock","content":"{}"}}"#.into(),
                "schema",
            ),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"},"output":"../limits.lock"}]}"#.into(),
                "schema",
            ),
            (
                r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"}}],"limits.lock":{"min_clearance_mm":0.0}}"#.into(),
                "'limits.lock' was unexpected",
            ),
            (one(r#"{"check":"strength","id":"loads.json cases[c1]","min_safety_factor":1.0}"#), "min_safety_factor"),
        ] {
            let err = load_with(&tests, &[]).unwrap_err();
            assert!(err.contains(want), "{tests}: {err}");
        }
    }

    // AC-R17.1: a schema-1 file using every schema-1 field still validates as written: no
    // migration, no rewrite, the recorded hash is the hash of the unchanged bytes.
    #[test]
    fn schema_one_file_still_validates_unchanged() {
        let schema1 = r#"{"schema":1,"requirements":[
            {"id":"REQ-DIM","require":"box is the declared size","select":{"check":"dimensions"}},
            {"id":"REQ-FIT","require":"lid fits","applies":"assembled","exception":"none","min_evidence":"BOUNDED","select":{"check":"fits"}}
        ]}"#;
        let mut files = BOX.to_vec();
        files.push(("scad_tests.json", schema1));
        let p = project(&files);
        let file = p.0.join("scad_tests.json");
        let spec = load(&p.0, &file).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), schema1);
        assert_eq!(spec.sha256, format!("{:x}", Sha256::digest(schema1)));
        let ids: Vec<_> = spec.requirements.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["REQ-DIM", "REQ-FIT"]);
        assert_eq!(spec.requirements[1].check, "fits");
        assert_eq!(
            spec.requirements[1].min_evidence.as_deref(),
            Some("BOUNDED")
        );
        assert!(
            spec.requirements
                .iter()
                .all(|r| r.parent.is_none() && r.method.is_none())
        );
        // Negative: an unknown schema number and a schema-2-only field are still refused.
        for bad in [
            schema1.replace(r#""schema":1"#, r#""schema":3"#),
            schema1.replace(r#""min_evidence":"BOUNDED""#, r#""method":"test""#),
        ] {
            assert!(load_with(&bad, &[]).is_err(), "{bad}");
        }
    }

    #[test]
    fn schema_two_file_with_a_numeric_limit_is_rejected() {
        let two = |requirement: &str, top: &str| {
            format!(
                r#"{{"schema":2,"requirements":[{{"id":"R1","require":"x","method":"test",{requirement}}}]{top}}}"#
            )
        };
        let select = r#""select":{"check":"fits","parts":["board","lid"]}"#;
        // The same file without a limit loads, so each rejection below is the limit's.
        assert!(load_with(&two(select, ""), &[]).is_ok());
        for (tests, key) in [
            (
                two(&format!(r#"{select},"min_clearance_mm":0.2"#), ""),
                "min_clearance_mm",
            ),
            (two(&format!(r#"{select},"limit":0.2"#), ""), "limit"),
            (
                two(
                    r#""select":{"check":"fits","parts":["board","lid"],"max_mm":0.2}"#,
                    "",
                ),
                "max_mm",
            ),
            (
                two(
                    r#""select":{"check":"sensitivity","effect":{"quantity":"x","direction":"increase","parameter":"gap","part":"lid","min_delta":0.1}}"#,
                    "",
                ),
                "min_delta",
            ),
            (
                two(select, r#","limits":{"min_clearance_mm":0.2}"#),
                "limits",
            ),
            (
                two(
                    select,
                    r#","profiles":{"print":{"requirements":"all","max_mm":0.2}}"#,
                ),
                "max_mm",
            ),
        ] {
            let err = load_with(&tests, &[]).unwrap_err();
            assert!(
                err.contains("schema") && err.contains(key),
                "{tests}: {err}"
            );
        }
    }

    #[test]
    fn schema_two_traceability_is_validated_with_requirement_ids() {
        let schema2 = |items: &str| format!(r#"{{"schema":2,"requirements":[{items}]}}"#);
        for (contents, expected) in [
            (schema2(r#"{"id":"R1","require":"x","select":{"check":"fits"},"method":"other"}"#), "R1: unknown method"),
            (schema2(r#"{"id":"R1","require":"x","select":{"check":"fits"},"status":"done"}"#), "R1: unknown status"),
            (schema2(r#"{"id":"R1","require":"x","select":{"check":"fits"},"parent":"MISSING"}"#), "R1: parent 'MISSING'"),
            (r#"{"schema":1,"requirements":[{"id":"R1","require":"x","select":{"check":"fits"},"method":"test"}]}"#.into(), "R1: 'method' is only valid in schema 2"),
            (schema2(r#"{"id":"R1","require":"x","select":{"check":"fits"},"parent":"R2"},{"id":"R2","require":"y","select":{"check":"fits"},"parent":"R1"}"#), "R1: parent cycle"),
        ] {
            let err = load_with(&contents, &[]).unwrap_err();
            assert!(err.contains(expected), "{contents}: {err}");
        }
        let valid = load_with(&schema2(r#"{"id":"R1","require":"x","select":{"check":"fits"},"parent":"R2","rationale":"why","method":"inspection"},{"id":"R2","require":"y","select":{"check":"fits"}}"#), &[]).unwrap();
        assert_eq!(valid.requirements[0].parent.as_deref(), Some("R2"));
        assert_eq!(valid.requirements[0].rationale.as_deref(), Some("why"));
        assert_eq!(valid.requirements[0].method.as_deref(), Some("inspection"));
        assert!(load_with(&schema2(r#"{"id":"R1","require":"x","select":{"check":"fits"},"parent":"R2"},{"id":"R2","require":"y","select":{"check":"fits"},"parent":"R3"},{"id":"R3","require":"z","select":{"check":"fits"}}"#), &[]).is_ok());
    }

    #[test]
    fn method_inspection_requires_inspection_evidence_and_tbr_never_passes() {
        let mut requirement = req("R-INSPECT", "dimensions", None);
        requirement.method = Some("inspection".into());
        let ordinary = rec("record", "dimensions", "PASS", "MEASURED");
        assert_eq!(
            matrix(&[&requirement], &[ordinary])[0].verdict,
            Covered::Unverified
        );
        let inspection = rec("inspection record", "dimensions", "PASS", "INSPECTION");
        assert_eq!(
            matrix(&[&requirement], &[inspection])[0].verdict,
            Covered::Pass
        );

        let mut tbr = req("R-TBR", "fits", None);
        tbr.status = Some("tbr".into());
        let pass = rec("fit record", "fits", "PASS", "BOUNDED");
        let row = matrix(&[&tbr], std::slice::from_ref(&pass))[0].clone();
        assert_eq!(row.verdict, Covered::Unverified);
        let (_, lines, json) = report(&[row]);
        assert!(
            lines
                .iter()
                .any(|line| line.contains("R-TBR") && line.contains("status=tbr"))
        );
        assert_eq!(json[0]["status"], "tbr");
        let failed = rec("failed fit", "fits", "FAIL", "BOUNDED");
        assert_eq!(matrix(&[&tbr], &[failed])[0].verdict, Covered::Fail);
        let normal = req("R-NORMAL", "fits", None);
        assert_eq!(matrix(&[&normal], &[pass])[0].verdict, Covered::Pass);

        // Even when the evidence class is disallowed by method, a FAIL remains the strongest verdict.
        let failing = rec("record", "dimensions", "FAIL", "MEASURED");
        assert_eq!(
            matrix(&[&requirement], &[failing])[0].verdict,
            Covered::Fail
        );
    }

    #[test]
    fn waiver_applies_only_to_nonpass_nonfail_and_expiry_is_injected() {
        let requirement = req("R1", "fits", None);
        let waiver = Waiver {
            id: "W1".into(),
            requirement: "R1".into(),
            reason: "accepted risk".into(),
            approver: "reviewer".into(),
            expiry: "2027-01-01".into(),
        };
        let (verdict, rows) = variant_gate(
            &Spec {
                requirements: vec![requirement.clone()],
                profiles: BTreeMap::new(),
                sha256: String::new(),
            },
            &[],
            std::slice::from_ref(&waiver),
            "2026-12-31",
        );
        assert_eq!(verdict, Verdict::Done);
        assert_eq!(rows[0].verdict, Covered::Waived);
        let (expired, rows) = variant_gate(
            &Spec {
                requirements: vec![requirement.clone()],
                profiles: BTreeMap::new(),
                sha256: String::new(),
            },
            &[],
            &[Waiver {
                expiry: "2026-12-30".into(),
                ..waiver.clone()
            }],
            "2026-12-31",
        );
        assert_eq!(expired, Verdict::NotApplicable("unverified".into()));
        assert_eq!(
            rows[0].detail.as_deref(),
            Some("waiver W1 expired 2026-12-30")
        );
        let failed = rec("bad", "fits", "FAIL", "MEASURED");
        let (failed_gate, rows) = variant_gate(
            &Spec {
                requirements: vec![requirement],
                profiles: BTreeMap::new(),
                sha256: String::new(),
            },
            &[failed],
            &[waiver],
            "2026-12-31",
        );
        assert_eq!(failed_gate, Verdict::Fail);
        assert_eq!(rows[0].verdict, Covered::Fail);
    }

    #[test]
    fn variant_gate_reports_the_count_of_passed_requirements() {
        let requirements = vec![req("R1", "fits", None), req("R2", "fits", None)];
        let records = [
            rec("record-1", "fits", "PASS", "MEASURED"),
            rec("record-2", "fits", "PASS", "MEASURED"),
        ];
        let (verdict, rows) = variant_gate(
            &Spec {
                requirements,
                profiles: BTreeMap::new(),
                sha256: String::new(),
            },
            &records,
            &[],
            "2026-12-25",
        );

        assert_eq!(rows.len(), 2);
        assert_eq!(verdict, Verdict::Pass(Checked::new(2).unwrap()));
    }

    #[test]
    fn waiver_loader_rejects_unknown_requirement_bad_date_and_empty_fields() {
        let temp = project(&[(WAIVERS_FILE, "[]")]);
        let spec = Spec {
            requirements: vec![req("R1", "fits", None)],
            profiles: BTreeMap::new(),
            sha256: String::new(),
        };
        fs::write(temp.0.join(WAIVERS_FILE), r#"[{"id":"W","requirement":"OTHER","reason":"r","approver":"a","expiry":"2027-01-01"}]"#).unwrap();
        assert!(
            load_waivers(&temp.0, &spec, "2026-12-31")
                .unwrap_err()
                .contains("requirement")
        );
        fs::write(
            temp.0.join(WAIVERS_FILE),
            r#"[{"id":"W","requirement":"R1","reason":"r","approver":"a","expiry":"2027-02-29"}]"#,
        )
        .unwrap();
        assert!(
            load_waivers(&temp.0, &spec, "2026-12-31")
                .unwrap_err()
                .contains("expiry")
        );
        fs::write(
            temp.0.join(WAIVERS_FILE),
            r#"[{"id":"W","requirement":"R1","reason":" ","approver":"a","expiry":"2027-01-01"}]"#,
        )
        .unwrap();
        assert!(
            load_waivers(&temp.0, &spec, "2026-12-31")
                .unwrap_err()
                .contains("reason")
        );
        fs::write(
            temp.0.join(WAIVERS_FILE),
            r#"[{"id":"W","requirement":"R1","reason":"r","approver":" ","expiry":"2027-01-01"}]"#,
        )
        .unwrap();
        assert!(
            load_waivers(&temp.0, &spec, "2026-12-31")
                .unwrap_err()
                .contains("approver")
        );
    }

    #[test]
    fn evidence_rank_is_strongest_first_and_unknown_names_are_weakest() {
        assert!(evidence_rank("PROVEN") < evidence_rank("MEASURED"));
        assert!(evidence_rank("MEASURED") < evidence_rank("HEURISTIC"));
        assert_eq!(evidence_rank("bogus"), evidence_rank("UNKNOWN"));
    }

    fn rec(id: &str, check: &str, verdict: &str, class: &str) -> Value {
        serde_json::json!({"id": id, "check": check, "verdict": verdict, "evidence_class": class})
    }

    fn req(id: &str, check: &str, record: Option<&str>) -> Requirement {
        Requirement {
            id: id.into(),
            parent: None,
            rationale: None,
            method: None,
            status: None,
            check: check.into(),
            record_id: record.map(str::to_owned),
            feature_id: None,
            selected_part: None,
            subjects: Vec::new(),
            min_evidence: None,
            motion_range: None,
            parameter_effect: None,
        }
    }

    #[test]
    fn parameter_effect_uses_measured_delta_and_uncertainty_and_fail_precedes_missing_data() {
        let mut requirement = req(
            "REQ-DIR",
            "sensitivity",
            Some("part.scad SENSITIVE_TO[size]"),
        );
        requirement.parameter_effect = Some(("x".into(), true, "size".into(), "part".into()));
        let measured = |verdict: &str, change: f64, uncertainty: f64| {
            serde_json::json!({
                "id":"part.scad SENSITIVE_TO[size]", "check":"sensitivity", "verdict":verdict,
                "parametric":{"parameter":"size"},
                "evidence_class":"MEASURED", "resolve":{"measured":{"quantities":{"x":{"change":change,"uncertainty":uncertainty}}}}
            })
        };
        assert_eq!(
            matrix(&[&requirement], &[measured("PASS", 2.0, 0.1)])[0].verdict,
            Covered::Pass
        );
        assert_eq!(
            matrix(&[&requirement], &[measured("PASS", -2.0, 0.1)])[0].verdict,
            Covered::Fail
        );
        assert_eq!(
            matrix(&[&requirement], &[measured("PASS", 0.05, 0.1)])[0].verdict,
            Covered::Unverified
        );
        assert_eq!(matrix(&[&requirement], &[])[0].verdict, Covered::Unverified);
        let fits_only = serde_json::json!({"id":"part SENSITIVE_TO[size]","check":"fits","verdict":"PASS","gain":2.0});
        assert_eq!(
            matrix(&[&requirement], &[fits_only])[0].verdict,
            Covered::Unverified
        );
        let other_parameter = serde_json::json!({
            "id":"part.scad SENSITIVE_TO[height]", "check":"sensitivity", "verdict":"PASS",
            "parametric":{"parameter":"height"}, "evidence_class":"MEASURED",
            "resolve":{"measured":{"quantities":{"x":{"change":9.0,"uncertainty":0.1}}}}
        });
        assert_eq!(
            matrix(&[&requirement], &[other_parameter])[0].verdict,
            Covered::Unverified,
            "a different parameter's sensitivity record cannot satisfy this effect"
        );
        assert_eq!(
            matrix(&[&requirement], &[measured("FAIL", 0.0, 1.0)])[0].verdict,
            Covered::Fail
        );
        let failing_without_measurement = serde_json::json!({
            "id":"part.scad SENSITIVE_TO[size]", "check":"sensitivity", "verdict":"FAIL",
            "parametric":{"parameter":"size"},
            "evidence_class":"MEASURED"
        });
        assert_eq!(
            matrix(&[&requirement], &[failing_without_measurement])[0].verdict,
            Covered::Fail,
            "a FAIL record must outrank missing direction measurement data"
        );
        assert_eq!(
            matrix(&[&requirement], &[measured("INCONCLUSIVE", 0.0, 1.0)])[0].verdict,
            Covered::Inconclusive
        );
    }

    // AC-1 / AC-6 and the PASS path, one blocking condition at a time.
    #[test]
    fn matrix_ranks_fail_over_inconclusive_over_unverified_and_passes_only_with_a_pass_record() {
        let fit = "joints.json contact[board|lid]";
        let r1 = req("R1", "fits", Some(fit));
        let r2 = req("R2", "relations", None);
        let verdict = |records: &[Value]| report(&matrix(&[&r1, &r2], records)).0;
        let pass = [
            rec(fit, "fits", "PASS", "BOUNDED"),
            rec("validate relations", "relations", "PASS", "UNKNOWN"),
        ];
        assert!(verdict(&pass).is_pass());
        let rows = matrix(&[&r1, &r2], &pass);
        assert_eq!(rows[0].evidence.as_deref(), Some("BOUNDED"));
        assert_eq!(
            rows[1].evidence, None,
            "line status records do not satisfy evidence minima"
        );
        // Remove R2's record: UNVERIFIED (exit 2), never PASS.
        assert_eq!(
            verdict(&pass[..1]),
            Verdict::NotApplicable("unverified".into())
        );
        assert_eq!(EXIT_MAP.code_for(&verdict(&pass[..1])), 2);
        // NOT_APPLICABLE-only or ADVISORY-only is not a PASS.
        for v in ["NOT_APPLICABLE", "ADVISORY"] {
            let records = [
                pass[0].clone(),
                rec("validate relations", "relations", v, "HEURISTIC"),
            ];
            assert_eq!(
                verdict(&records),
                Verdict::NotApplicable("unverified".into()),
                "{v}"
            );
        }
        // A record of another pair or check does not cover R1.
        let other = [
            rec("joints.json contact[a|b]", "fits", "PASS", "BOUNDED"),
            rec(fit, "collisions", "PASS", "BOUNDED"),
            pass[1].clone(),
        ];
        assert_eq!(verdict(&other), Verdict::NotApplicable("unverified".into()));
        // INCONCLUSIVE (or an unknown verdict) beats UNVERIFIED; FAIL beats everything.
        for v in ["INCONCLUSIVE", "MAYBE"] {
            let records = [
                pass[0].clone(),
                rec("validate relations", "relations", v, "UNKNOWN"),
            ];
            assert_eq!(EXIT_MAP.code_for(&verdict(&records)), 5, "{v}");
        }
        let records = [rec(fit, "fits", "FAIL", "BOUNDED")];
        assert_eq!(verdict(&records), Verdict::Fail);
        assert_eq!(EXIT_MAP.code_for(&verdict(&records)), 3);
        let records = [
            rec(fit, "fits", "PASS", "BOUNDED"),
            rec("validate relations", "relations", "PASS", "UNKNOWN"),
            rec("validate relations", "relations", "FAIL", "UNKNOWN"),
        ];
        assert_eq!(verdict(&records), Verdict::Fail);
        // No requirements at all is not a PASS.
        assert_eq!(report(&[]).0, Verdict::NotApplicable("unverified".into()));
    }

    #[test]
    fn skipped_validate_line_keeps_mixed_pass_requirement_unverified() {
        let requirement = req("R1", "fits", Some("joints.json contact[board|lid]"));
        let records = [
            rec("joints.json contact[board|lid]", "fits", "PASS", "MEASURED"),
            rec("validate fits", "fits", "SKIPPED", "UNKNOWN"),
        ];
        assert_eq!(
            matrix(&[&requirement], &records)[0].verdict,
            Covered::Unverified,
            "a skipped check-line record must not be hidden by a hand-mixed PASS"
        );
        let failing = [
            rec("joints.json contact[board|lid]", "fits", "FAIL", "MEASURED"),
            records[1].clone(),
        ];
        assert_eq!(matrix(&[&requirement], &failing)[0].verdict, Covered::Fail);
    }

    #[test]
    fn selected_record_cannot_hide_a_worse_check_line_status() {
        let mut requirement = req("R", "fits", Some("joints.json contact[board|lid]"));
        requirement.record_id = Some("joints.json contact[board|lid]".into());
        let records = [
            rec("joints.json contact[board|lid]", "fits", "PASS", "BOUNDED"),
            rec("validate fits", "fits", "INCONCLUSIVE", "UNKNOWN"),
        ];
        assert_eq!(
            matrix(&[&requirement], &records)[0].verdict,
            Covered::Inconclusive
        );
        let records = [
            rec("joints.json contact[board|lid]", "fits", "PASS", "BOUNDED"),
            rec("validate fits", "fits", "FAIL", "UNKNOWN"),
        ];
        assert_eq!(matrix(&[&requirement], &records)[0].verdict, Covered::Fail);

        // A passing line status is still insufficient when the selected record is absent.
        // This applies to joint IDs, scenario IDs, and fits selectors alike.
        for (check, id) in [
            ("collisions", "J1"),
            ("strength", "loads.json cases[c1]"),
            ("fits", "joints.json contact[board|lid]"),
        ] {
            let mut selected = req("R-SELECTED", check, Some(id));
            selected.record_id = Some(id.into());
            let line = rec(&format!("validate {check}"), check, "PASS", "UNKNOWN");
            assert_eq!(
                matrix(&[&selected], &[line])[0].verdict,
                Covered::Unverified,
                "{check} selector {id} must not fall back to the check line"
            );
        }
    }

    #[test]
    fn parent_check_failure_beats_a_passing_subcheck_record() {
        let requirement = req("DIM", "dimensions", None);
        let records = [
            rec("validate dimensions", "dimensions", "FAIL", "UNKNOWN"),
            rec("formula", "volume_formula", "PASS", "MEASURED"),
        ];
        assert_eq!(matrix(&[&requirement], &records)[0].verdict, Covered::Fail);
    }

    #[test]
    fn named_subchecks_are_visible_to_their_parent_requirement() {
        for (subcheck, parent) in [
            ("volume_formula", "dimensions"),
            ("joint-contact", "joints"),
            ("joint-graph", "joints"),
            ("assembly-insertion", "assembly_sequence"),
            ("check-wear", "wear"),
            ("service-access", "service_envelope"),
            ("voxel-audit", "collisions"),
        ] {
            let requirement = req("SUBCHECK", parent, None);
            let record = rec("subcheck record", subcheck, "PASS", "MEASURED");
            assert_eq!(
                matrix(&[&requirement], &[record])[0].verdict,
                Covered::Pass,
                "{subcheck} must count for {parent}"
            );
        }
    }

    #[test]
    fn pass_with_uncertainty_crossing_its_limit_is_inconclusive() {
        let requirement = req("LIMIT", "dimensions", None);
        let mut record = rec("measurement", "dimensions", "PASS", "MEASURED");
        record["measured"] = serde_json::json!({"value": 0.9, "limit": 1.0, "sense":"at_most",
            "uncertainty":{"lo":0.9,"hi":1.1,"bound":"empirical","basis":"sample"}});
        assert_eq!(
            matrix(&[&requirement], &[record])[0].verdict,
            Covered::Inconclusive
        );
    }

    #[test]
    fn damaged_declared_interval_cannot_keep_a_pass() {
        let record = |measured| serde_json::json!({"verdict":"PASS", "measured":measured});

        // A stored FAIL has precedence over damaged or missing measurement data.
        assert_eq!(
            effective_verdict(&serde_json::json!({
                "verdict":"FAIL",
                "measured":{"uncertainty":{"hi":2},"limit":1,"sense":"at_least"}
            })),
            "FAIL"
        );

        assert_eq!(
            effective_verdict(&record(
                serde_json::json!({"uncertainty":{"hi":2},"limit":1,"sense":"at_least"})
            )),
            "INCONCLUSIVE"
        );
        for lo in [serde_json::Value::Null, serde_json::json!("0")] {
            assert_eq!(
                effective_verdict(&record(
                    serde_json::json!({"uncertainty":{"lo":lo,"hi":2,"bound":"proven"},"limit":1,"sense":"at_least"})
                )),
                "INCONCLUSIVE"
            );
        }
        assert_eq!(effective_verdict(&record(serde_json::Value::Null)), "PASS");
        assert_eq!(
            effective_verdict(&record(serde_json::json!({"uncertainty":{}}))),
            "INCONCLUSIVE"
        );
        assert_eq!(
            effective_verdict(&record(
                serde_json::json!({"uncertainty":{"lo":1.1,"hi":1.2,"bound":"proven"},"limit":1,"sense":"at_least"})
            )),
            "PASS"
        );
        assert_eq!(
            effective_verdict(&record(
                serde_json::json!({"uncertainty":{"lo":0.8,"hi":0.9,"bound":"proven"},"limit":1,"sense":"at_least"})
            )),
            "INCONCLUSIVE"
        );
    }

    #[test]
    fn check_wide_requirement_needs_pass_for_every_subject() {
        let mut requirement = req("ALL-DIMS", "dimensions", None);
        requirement.subjects = vec!["board".into(), "lid".into()];
        let one = rec(
            "parts/board.scad dimensions",
            "dimensions",
            "PASS",
            "MEASURED",
        );
        let row = matrix(&[&requirement], &[one])[0].clone();
        assert_eq!(row.verdict, Covered::Unverified);
        assert_eq!((row.subjects_passed, row.subjects_total), (1, 2));
    }

    #[test]
    fn no_bbox_part_is_not_a_dimensions_subject_and_features_ids_map_to_parts() {
        let tests = one(r#"{"check":"dimensions"}"#);
        let spec = load_with(
            &tests,
            &[
                (
                    "parts/board.scad",
                    "// EXPECTED_BBOX: [1, 1, 1]\ncube(1);\n",
                ),
                ("parts/lid.scad", "// NO_BBOX: test opt-out\ncube(1);\n"),
            ],
        )
        .unwrap();
        assert_eq!(spec.requirements[0].subjects, ["board"]);
        let mut requirement = spec.requirements[0].clone();
        let board = rec(
            "parts/board.scad dimensions",
            "dimensions",
            "PASS",
            "MEASURED",
        );
        assert_eq!(matrix(&[&requirement], &[board])[0].verdict, Covered::Pass);

        requirement = req("FEATURES", "features", None);
        requirement.subjects = vec!["peg".into()];
        let feature = rec(
            "features peg.stl Z(0,0,0) Ø3",
            "features",
            "PASS",
            "MEASURED",
        );
        let row = matrix(&[&requirement], &[feature])[0].clone();
        assert_eq!(row.verdict, Covered::Pass);
        assert_eq!((row.subjects_passed, row.subjects_total), (1, 1));
    }

    #[test]
    fn sensitivity_effect_part_scopes_subjects_to_that_part() {
        let body = r#"{"schema":1,"requirements":[{"id":"E","require":"width changes x","select":{"check":"sensitivity","effect":{"quantity":"x","direction":"increase","parameter":"size","part":"board"}}}]}"#;
        let spec = load_with(
            body,
            &[
                ("parts/board.scad", "// SENSITIVE_TO: size\ncube(1);\n"),
                ("parts/lid.scad", "// SENSITIVE_TO: size\ncube(1);\n"),
            ],
        )
        .unwrap();
        assert_eq!(spec.requirements[0].subjects, ["board"]);
        let mut record = serde_json::json!({
            "id":"parts/board.scad SENSITIVE_TO[size]", "check":"sensitivity", "verdict":"PASS",
            "evidence_class":"MEASURED", "parametric":{"parameter":"size"},
            "resolve":{"measured":{"quantities":{"x":{"change":2.0,"uncertainty":0.1}}}}
        });
        assert_eq!(
            matrix(&[&spec.requirements[0]], &[record.clone()])[0].verdict,
            Covered::Pass
        );
        record["id"] = "parts/lid.scad SENSITIVE_TO[size]".into();
        assert_eq!(
            matrix(&[&spec.requirements[0]], &[record])[0].verdict,
            Covered::Unverified
        );
    }

    #[test]
    fn evidence_is_the_weakest_pass_or_advisory_record() {
        let r = req("R1", "strength", None);
        let records = [
            rec("loads.json cases[a]", "strength", "PASS", "PROVEN"),
            rec("loads.json cases[b]", "strength", "ADVISORY", "ESTIMATED"),
            rec(
                "loads.json cases[c]",
                "strength",
                "NOT_APPLICABLE",
                "UNKNOWN",
            ),
        ];
        let rows = matrix(&[&r], &records);
        assert_eq!(rows[0].verdict, Covered::Pass);
        assert_eq!(rows[0].evidence.as_deref(), Some("ESTIMATED"));
        assert_eq!(rows[0].records.len(), 3);
    }

    fn gate(requirement: &Requirement, records: &[Value], profile_min: Option<&str>) -> Verdict {
        let rows = matrix(&[requirement], records);
        gate_status(&rows, &[requirement], profile_min)
    }

    #[test]
    fn h4_gate_status_keeps_verdict_order_evidence_minimum_and_tbr() {
        let r = req("R", "fits", None);
        let pass = rec("fit", "fits", "PASS", "MEASURED");
        assert_eq!(
            gate(&r, &[rec("fit", "fits", "FAIL", "MEASURED")], None),
            Verdict::Fail
        );
        assert_eq!(
            gate(&r, &[rec("fit", "fits", "INCONCLUSIVE", "MEASURED")], None),
            Verdict::Inconclusive("inconclusive".into())
        );
        assert_eq!(
            gate(&r, &[], None),
            Verdict::NotApplicable("unverified".into())
        );
        assert!(gate(&r, std::slice::from_ref(&pass), None).is_pass());
        // MEASURED meets a MEASURED minimum and is below a PROVEN one.
        assert_eq!(
            gate(&r, std::slice::from_ref(&pass), Some("MEASURED")),
            Verdict::Pass(Checked::new(1).unwrap())
        );
        assert_eq!(
            gate(&r, std::slice::from_ref(&pass), Some("PROVEN")),
            Verdict::NotApplicable("evidence".into())
        );
        let mut own_minimum = req("R", "fits", None);
        own_minimum.min_evidence = Some("PROVEN".into());
        assert_eq!(
            gate(&own_minimum, std::slice::from_ref(&pass), None),
            Verdict::NotApplicable("evidence".into())
        );
    }

    #[test]
    fn h4_pass_record_inside_its_limit_stays_pass_for_each_bound_and_sense() {
        let requirement = req("LIMIT", "dimensions", None);
        // at_most: hi 0.95 <= 1.0; at_least: lo 1.05 >= 1.0. Both intervals clear the limit.
        for (bound, sense, lo, hi) in [
            ("proven", "at_most", 0.9, 0.95),
            ("empirical", "at_least", 1.05, 1.1),
        ] {
            let mut record = rec("measurement", "dimensions", "PASS", "MEASURED");
            record["measured"] = serde_json::json!({"value": lo, "limit": 1.0, "sense": sense,
                "uncertainty": {"lo": lo, "hi": hi, "bound": bound, "basis": "sample"}});
            assert_eq!(
                matrix(&[&requirement], &[record])[0].verdict,
                Covered::Pass,
                "{bound} {sense}"
            );
        }
    }
}
