//! Project tests (NEXT.md [F]): a declarative file of requirements, each pointing at an existing
//! validate check and, optionally, one joint or scenario of the model. Nothing is computed here:
//! verdicts come from the Validation Records of `validate --all`. The file holds no limits, so it
//! cannot change or loosen what limits.lock protects (schema `additionalProperties: false`).
use scad_core::model::{Joint, Model, resolve_name};
use scad_core::record::EvidenceClass;
use scad_core::{ExitMap, Outcome, Verdict};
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
    "coaxial",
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

#[derive(Clone, Debug, PartialEq)]
pub struct Requirement {
    pub id: String,
    pub check: String,
    /// The one record ID selected, or `None` for every record of the check.
    pub record_id: Option<String>,
    pub min_evidence: Option<String>,
    pub coaxial: Option<Coaxial>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Coaxial {
    pub parts: [String; 2],
    pub angle_tolerance_deg: f64,
    pub offset_tolerance_mm: f64,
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
        let coaxial = if check == "coaxial" {
            let parts = entry["select"]["parts"]
                .as_array()
                .ok_or_else(|| format!("{id}: coaxial requires select.parts"))?;
            let names = parts
                .iter()
                .map(|p| resolve(&model, p.as_str().unwrap_or_default()).map(str::to_owned))
                .collect::<Result<Vec<_>, _>>()?;
            Some(Coaxial {
                parts: [names[0].clone(), names[1].clone()],
                angle_tolerance_deg: entry["angle_tolerance_deg"]
                    .as_f64()
                    .ok_or_else(|| format!("{id}: coaxial requires angle_tolerance_deg"))?,
                offset_tolerance_mm: entry["offset_tolerance_mm"]
                    .as_f64()
                    .ok_or_else(|| format!("{id}: coaxial requires offset_tolerance_mm"))?,
            })
        } else {
            None
        };
        requirements.push(Requirement {
            record_id: if check == "coaxial" {
                None
            } else {
                select(&id, check, &entry["select"], &model)?
            },
            check: check.to_owned(),
            min_evidence: entry["min_evidence"].as_str().map(str::to_owned),
            coaxial,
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
    Unverified,
    Inconclusive,
    Fail,
}

impl Covered {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Unverified => "UNVERIFIED",
            Self::Inconclusive => "INCONCLUSIVE",
            Self::Fail => "FAIL",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub verdict: Covered,
    /// Weakest evidence class of the PASS/ADVISORY records; only for a PASS.
    pub evidence: Option<String>,
    pub records: Vec<String>,
}

/// One row per requirement: any FAIL record is FAIL; else any INCONCLUSIVE (or unknown verdict)
/// is INCONCLUSIVE; else no PASS record (none, or only NOT_APPLICABLE/ADVISORY) is UNVERIFIED.
pub fn matrix(requirements: &[&Requirement], records: &[Value]) -> Vec<Row> {
    requirements
        .iter()
        .map(|req| {
            let matched: Vec<&Value> = records
                .iter()
                .filter(|r| {
                    r["check"] == req.check.as_str()
                        && req
                            .record_id
                            .as_ref()
                            .is_none_or(|id| r["id"] == id.as_str())
                })
                .collect();
            let verdicts: Vec<&str> = matched
                .iter()
                .map(|r| r["verdict"].as_str().unwrap_or_default())
                .collect();
            let verdict = if verdicts.contains(&"FAIL") {
                Covered::Fail
            } else if verdicts
                .iter()
                .any(|v| !["PASS", "NOT_APPLICABLE", "ADVISORY"].contains(v))
            {
                Covered::Inconclusive
            } else if !verdicts.contains(&"PASS") {
                Covered::Unverified
            } else {
                Covered::Pass
            };
            let evidence = (verdict == Covered::Pass)
                .then(|| {
                    matched
                        .iter()
                        .filter(|r| r["verdict"] != "NOT_APPLICABLE")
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
                verdict,
                evidence,
                records: matched
                    .iter()
                    .map(|r| r["id"].as_str().unwrap_or_default().to_owned())
                    .collect(),
            }
        })
        .collect()
}

fn evaluated_matrix(
    project: &Path,
    requirements: &[&Requirement],
    records: &[Value],
) -> (Vec<Row>, Vec<String>) {
    let mut rows = Vec::new();
    let mut lines = Vec::new();
    for requirement in requirements {
        if requirement.coaxial.is_some() {
            let (row, line) = coaxial_row(project, requirement);
            rows.push(row);
            lines.push(line);
        } else {
            rows.extend(matrix(&[*requirement], records));
        }
    }
    (rows, lines)
}

fn driver_axis(project: &Path, part: &str) -> Option<([f64; 3], [f64; 3])> {
    let joints: Value =
        serde_json::from_slice(&fs::read(project.join("joints.json")).ok()?).ok()?;
    let mut found = Vec::new();
    for driver in joints.get("motion")?.as_array()?.iter().flat_map(|m| {
        m.get("drivers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    }) {
        let Some(driver_part) = driver.get("part").and_then(Value::as_str) else {
            continue;
        };
        if !driver_part.eq_ignore_ascii_case(part)
            || driver
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind != "revolute")
        {
            continue;
        }
        let vec3 = |key: &str| -> Option<[f64; 3]> {
            let a = driver.get(key)?.as_array()?;
            let v = [
                a.first()?.as_f64()?,
                a.get(1)?.as_f64()?,
                a.get(2)?.as_f64()?,
            ];
            v.iter().all(|n| n.is_finite()).then_some(v)
        };
        let axis = vec3("axis")?;
        let origin = vec3("origin")?;
        let norm = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        if norm <= f64::EPSILON {
            return None;
        }
        found.push(([axis[0] / norm, axis[1] / norm, axis[2] / norm], origin));
    }
    match found.as_slice() {
        [axis] => Some(*axis),
        _ => None,
    }
}

fn coaxial_row(project: &Path, req: &Requirement) -> (Row, String) {
    let Some(data) = req.coaxial.as_ref() else {
        return (
            Row {
                id: req.id.clone(),
                verdict: Covered::Unverified,
                evidence: None,
                records: vec![],
            },
            format!(
                "REQUIREMENT {} UNVERIFIED: coaxial specification is incomplete",
                req.id
            ),
        );
    };
    let [a, b] = &data.parts;
    let unverified = || {
        (
            Row {
                id: req.id.clone(),
                verdict: Covered::Unverified,
                evidence: None,
                records: vec![],
            },
            format!(
                "REQUIREMENT {} UNVERIFIED: axis for '{}' or '{}' could not be found",
                req.id, a, b
            ),
        )
    };
    let (Some((u, p)), Some((v, q))) = (driver_axis(project, a), driver_axis(project, b)) else {
        return unverified();
    };
    let dot = (u[0] * v[0] + u[1] * v[1] + u[2] * v[2])
        .abs()
        .clamp(0.0, 1.0);
    let angle = dot.acos().to_degrees();
    let cross = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let cross_norm = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let offset = if cross_norm <= 1e-12 {
        let along = d[0] * u[0] + d[1] * u[1] + d[2] * u[2];
        ((d[0] - along * u[0]).powi(2)
            + (d[1] - along * u[1]).powi(2)
            + (d[2] - along * u[2]).powi(2))
        .sqrt()
    } else {
        (d[0] * cross[0] + d[1] * cross[1] + d[2] * cross[2]).abs() / cross_norm
    };
    let pass = angle <= data.angle_tolerance_deg && offset <= data.offset_tolerance_mm;
    let verdict = if pass { Covered::Pass } else { Covered::Fail };
    let line = format!(
        "REQUIREMENT {} {}: axes '{}' and '{}' angle {:.4} deg (limit {:.4} deg), offset {:.4} mm (limit {:.4} mm)",
        req.id,
        verdict.label(),
        a,
        b,
        angle,
        data.angle_tolerance_deg,
        offset,
        data.offset_tolerance_mm
    );
    (
        Row {
            id: req.id.clone(),
            verdict,
            evidence: pass.then(|| "MEASURED".into()),
            records: vec![],
        },
        line,
    )
}

/// The records of the current signed `--all` receipt made by this checker version.
pub fn receipt_records(project: &Path) -> Result<(Value, Vec<Value>), String> {
    let receipt = crate::validate::current_receipt(project)?;
    if receipt["skill"] != concat!("scad-rust-", env!("CARGO_PKG_VERSION")) {
        return Err("the receipt was made by another checker version".into());
    }
    let records = receipt["records"]
        .as_array()
        .cloned()
        .ok_or("the receipt has no validation records")?;
    Ok((receipt, records))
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
                "REQUIREMENT {} {} evidence={} records={}",
                r.id,
                r.verdict.label(),
                r.evidence.as_deref().unwrap_or("-"),
                r.records.len()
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
        Some(Covered::Pass) => Verdict::Pass,
    };
    let json = Value::Array(
        rows.iter()
            .map(|r| {
                serde_json::json!({"id": r.id, "verdict": r.verdict.label(),
                    "evidence_class": r.evidence, "records": r.records})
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
    let (rows, requirement_lines) = evaluated_matrix(
        project,
        &spec.requirements.iter().collect::<Vec<_>>(),
        &records,
    );
    let (verdict, mut lines, json) = report(&rows);
    for line in requirement_lines {
        let id = line.split_whitespace().nth(1).unwrap_or_default();
        if let Some(slot) = lines
            .iter_mut()
            .find(|existing| existing.starts_with(&format!("REQUIREMENT {id} ")))
        {
            *slot = line;
        }
    }
    lines.push(if verdict == Verdict::Pass {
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
/// The checker identity a receipt and an approval record (`skill` in the receipt).
const CHECKER: &str = concat!("scad-rust-", env!("CARGO_PKG_VERSION"));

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

pub fn approval_state(project: &Path, spec: &Spec) -> Approval {
    let geometry = receipt_records(project)
        .ok()
        .and_then(|(receipt, _)| geometry_sha256(&receipt));
    let report = |states: [&str; 3], approval: &str| {
        vec![
            format!("SPEC_CHECKSUM {}", states[0]),
            format!("GEOMETRY {}", states[1]),
            format!("CHECKER {}", states[2]),
            format!("HUMAN_APPROVAL {approval}"),
        ]
    };
    let lock = match fs::read(project.join(LOCK)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Approval {
                lines: report(["UNRECORDED"; 3], "WAITING"),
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
            lines: report(["UNVERIFIED"; 3], "VOID"),
            approved: false,
            geometry,
        };
    };
    let state = |matches: bool| if matches { "MATCH" } else { "CHANGED" };
    let states = [
        state(lock["spec_sha256"] == spec.sha256.as_str()),
        geometry
            .as_deref()
            .map_or("UNVERIFIED", |g| state(lock["geometry_sha256"] == g)),
        state(lock["checker_version"] == CHECKER),
    ];
    let quoted = lock["quote"]
        .as_str()
        .is_some_and(|quote| !quote.trim().is_empty());
    let approval = if states.iter().any(|s| *s != "MATCH") {
        "VOID"
    } else if quoted {
        "APPROVED"
    } else {
        "WAITING"
    };
    Approval {
        lines: report(states, approval),
        approved: approval == "APPROVED",
        geometry,
    }
}

/// `scad-check approval status|approve`: status exits 0 only when APPROVED (else 2); approve
/// needs the user's own words and a current signed receipt, and writes requirements.lock.
pub fn approval(action: &str, project: &Path, file: &Path, quote: Option<&str>) -> Outcome {
    let spec = match load(project, file) {
        Ok(spec) => spec,
        Err(e) => return usage(&e),
    };
    if action == "status" {
        let state = approval_state(project, &spec);
        let verdict = if state.approved {
            Verdict::Pass
        } else {
            Verdict::NotApplicable("unapproved".into())
        };
        return Outcome::new(verdict, state.lines);
    }
    if action != "approve" {
        return usage("expected approval status or approval approve");
    }
    let quote = quote.unwrap_or_default().trim();
    if quote.is_empty() {
        return usage("approve needs --quote \"<the user's own words>\"; the stop hook checks it");
    }
    let Some(geometry) = approval_state(project, &spec).geometry else {
        return usage(
            "approve needs a current signed validate --all receipt: run scad-check validate --all",
        );
    };
    let body = serde_json::json!({
        "spec_sha256": spec.sha256, "geometry_sha256": geometry, "checker_version": CHECKER,
        "quote": quote, "when": crate::validation_log::utc_timestamp(),
    });
    let tmp = project.join(format!("{LOCK}.tmp"));
    let written =
        fs::write(&tmp, format!("{body:#}\n")).and_then(|()| fs::rename(&tmp, project.join(LOCK)));
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return usage(&format!("{LOCK}: {e}"));
    }
    Outcome::new(
        Verdict::Pass,
        vec![format!(
            "approved {} ({}, geometry {}): \"{quote}\"",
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
/// 1 file and profile (usage 4); 2 current signed receipt (2); 3 profile requirements all PASS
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
    let records = match receipt_records(project) {
        Ok((_, records)) => records,
        Err(reason) => {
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
    let selected: Vec<&Requirement> = match &chosen.requirements {
        None => spec.requirements.iter().collect(),
        Some(ids) => ids
            .iter()
            .filter_map(|id| spec.requirements.iter().find(|r| &r.id == id))
            .collect(),
    };
    let (rows, requirement_lines) = evaluated_matrix(project, &selected, &records);
    let (verdict, mut lines, json) = report(&rows);
    for line in requirement_lines {
        let id = line.split_whitespace().nth(1).unwrap_or_default();
        if let Some(slot) = lines
            .iter_mut()
            .find(|existing| existing.starts_with(&format!("REQUIREMENT {id} ")))
        {
            *slot = line;
        }
    }
    if verdict != Verdict::Pass {
        return blocked(verdict, lines, "coverage", Some(json));
    }
    let mut weak = false;
    for (row, req) in rows.iter().zip(&selected) {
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
    if weak {
        return blocked(
            Verdict::NotApplicable("evidence".into()),
            lines,
            "evidence below the minimum",
            Some(json),
        );
    }
    let state = approval_state(project, &spec);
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
    let mut outcome = Outcome::new(Verdict::Pass, lines);
    outcome.json = Some(serde_json::json!({"requirements": json}));
    outcome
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

    fn rec(id: &str, check: &str, verdict: &str, class: &str) -> Value {
        serde_json::json!({"id": id, "check": check, "verdict": verdict, "evidence_class": class})
    }

    fn req(id: &str, check: &str, record: Option<&str>) -> Requirement {
        Requirement {
            id: id.into(),
            check: check.into(),
            record_id: record.map(str::to_owned),
            min_evidence: None,
            coaxial: None,
        }
    }

    fn coaxial_req() -> Requirement {
        Requirement {
            id: "AXES".into(),
            check: "coaxial".into(),
            record_id: None,
            min_evidence: None,
            coaxial: Some(Coaxial {
                parts: ["board".into(), "lid".into()],
                angle_tolerance_deg: 0.1,
                offset_tolerance_mm: 0.2,
            }),
        }
    }

    #[test]
    fn coaxial_requirement_passes_fails_offset_and_unverifies_missing_axis() {
        let spec = load_with(
            r#"{"schema":1,"requirements":[{"id":"AXES","require":"axes align","select":{"check":"coaxial","parts":["board","lid"]},"angle_tolerance_deg":0.1,"offset_tolerance_mm":0.2}]}"#,
            &[],
        )
        .unwrap();
        assert_eq!(spec.requirements[0].check, "coaxial");
        let joint_file = |offset: f64| {
            serde_json::json!({"motion": [{"drivers": [
                {"part": "board", "axis": [0, 0, 1], "origin": [0, 0, 0]},
                {"part": "lid", "axis": [0, 0, 1], "origin": [offset, 0, 0]}
            ]}]})
            .to_string()
        };
        let req = coaxial_req();
        let pass = project(&[("joints.json", &joint_file(0.0))]);
        let (row, line) = coaxial_row(&pass.0, &req);
        assert_eq!(row.verdict, Covered::Pass);
        assert!(line.contains("board") && line.contains("lid"), "{line}");

        let fail = project(&[("joints.json", &joint_file(2.0))]);
        let (row, line) = coaxial_row(&fail.0, &req);
        assert_eq!(row.verdict, Covered::Fail);
        assert!(
            line.contains("offset 2.0000 mm (limit 0.2000 mm)"),
            "{line}"
        );

        let missing = project(&[(
            "joints.json",
            r#"{"motion":[{"drivers":[{"part":"board","axis":[0,0,1],"origin":[0,0,0]}]}]}"#,
        )]);
        let (row, line) = coaxial_row(&missing.0, &req);
        assert_eq!(row.verdict, Covered::Unverified);
        assert!(
            line.contains("axis for 'board' or 'lid' could not be found"),
            "{line}"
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
        assert_eq!(verdict(&pass), Verdict::Pass);
        let rows = matrix(&[&r1, &r2], &pass);
        assert_eq!(rows[0].evidence.as_deref(), Some("BOUNDED"));
        assert_eq!(rows[1].evidence.as_deref(), Some("UNKNOWN"));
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
}
