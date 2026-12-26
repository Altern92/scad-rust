//! Validation Record v2 (NEXT.md P66) and the interval verdict rule NUM-007 (P64).
//! Pure builders: no I/O, no hashing. Callers pass sha256 digests they computed.
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};

/// Format a geometry path for portable record JSON: project-relative when under `project_root`,
/// `/`-separated on every OS. Only Windows separators are rewritten; a Unix file name may contain `\\`.
#[must_use]
pub fn geometry_path(project_root: &Path, path: &Path) -> String {
    let text = path
        .strip_prefix(project_root)
        .unwrap_or(path)
        .to_string_lossy();
    if std::path::MAIN_SEPARATOR == '\\' {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvidenceClass {
    Proven,
    Bounded,
    Measured,
    Simulated,
    Sampled,
    Inspection,
    Estimated,
    Heuristic,
    Unknown,
}

impl EvidenceClass {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proven => "PROVEN",
            Self::Bounded => "BOUNDED",
            Self::Measured => "MEASURED",
            Self::Simulated => "SIMULATED",
            Self::Sampled => "SAMPLED",
            Self::Inspection => "INSPECTION",
            Self::Estimated => "ESTIMATED",
            Self::Heuristic => "HEURISTIC",
            Self::Unknown => "UNKNOWN",
        }
    }
}

/// Whether an interval is a proven error bound (e.g. NUM-001 chord error of a known `$fn`)
/// or an empirical estimate. Only a proven bound may support a PASS close to a limit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bound {
    Proven,
    Empirical,
}

/// Kind of uncertainty attached to a validation record's measured quantity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UncertaintyKind {
    Enclosure,
    ConfidenceInterval,
    CoverageInterval,
    ModelFormUnquantified,
    ApplicabilityLimit,
}

impl UncertaintyKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Enclosure => "enclosure",
            Self::ConfidenceInterval => "confidence_interval",
            Self::CoverageInterval => "coverage_interval",
            Self::ModelFormUnquantified => "model_form_unquantified",
            Self::ApplicabilityLimit => "applicability_limit",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Interval {
    pub lo: f64,
    pub hi: f64,
    pub bound: Bound,
    pub basis: String,
}

impl Interval {
    /// The evidence class a measurement with this interval can claim.
    #[must_use]
    pub fn evidence_class(&self) -> EvidenceClass {
        match self.bound {
            Bound::Proven => EvidenceClass::Bounded,
            Bound::Empirical => EvidenceClass::Measured,
        }
    }

    fn to_value(&self) -> Value {
        json!({
            "lo": self.lo, "hi": self.hi,
            "bound": match self.bound { Bound::Proven => "proven", Bound::Empirical => "empirical" },
            "basis": self.basis,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sense {
    AtMost,
    AtLeast,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Judged {
    Pass,
    Fail,
    Inconclusive,
    NotApplicable,
    Skipped,
    Advisory,
}

impl Judged {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Inconclusive => "INCONCLUSIVE",
            Self::NotApplicable => "NOT_APPLICABLE",
            Self::Skipped => "SKIPPED",
            Self::Advisory => "ADVISORY",
        }
    }
}

/// NUM-007: PASS only when the whole interval meets the limit, FAIL only when none of it does.
/// A malformed interval (`lo > hi`, including unordered NaN bounds), or a non-finite limit,
/// gives INCONCLUSIVE. One-sided infinite intervals are valid when the compared endpoint is finite.
#[must_use]
pub fn judge(value: &Interval, limit: f64, sense: Sense) -> Judged {
    if !limit.is_finite()
        || !matches!(
            value.lo.partial_cmp(&value.hi),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        )
    {
        return Judged::Inconclusive;
    }
    let (pass, fail) = match sense {
        Sense::AtLeast => (value.lo.is_finite() && value.lo >= limit, value.hi < limit),
        Sense::AtMost => (value.hi.is_finite() && value.hi <= limit, value.lo > limit),
    };
    if pass && !fail {
        Judged::Pass
    } else if fail && !pass {
        Judged::Fail
    } else {
        Judged::Inconclusive
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    pub value: f64,
    pub unit: String,
    pub uncertainty: Option<Interval>,
    pub limit: f64,
    pub sense: Sense,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Geometry {
    pub path: String,
    pub sha256: Option<String>,
    pub repaired: bool,
}

/// A material or requirement source: a file with its digest, or a named rule (no digest).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Source {
    pub name: String,
    pub sha256: Option<String>,
}

impl Source {
    fn to_value(&self) -> Value {
        json!({"name": self.name, "sha256": self.sha256})
    }
    fn identity(&self) -> String {
        self.sha256.clone().unwrap_or_else(|| self.name.clone())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DerivedFrom {
    pub geometry: Vec<Geometry>,
    pub solver: Option<String>,
    pub material_source: Option<Source>,
    pub requirement_source: Option<Source>,
}

impl DerivedFrom {
    fn identities(&self) -> BTreeSet<String> {
        let mut set: BTreeSet<String> = self
            .geometry
            .iter()
            .map(|g| g.sha256.clone().unwrap_or_else(|| g.path.clone()))
            .collect();
        set.extend(self.solver.iter().map(|s| format!("solver:{s}")));
        set.extend(self.material_source.iter().map(Source::identity));
        set.extend(self.requirement_source.iter().map(Source::identity));
        set
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Environment {
    pub openscad: Option<String>,
    pub libs_lock_sha256: Option<String>,
}

/// A measured region of an input mesh, in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub part: Option<String>,
    pub geometry: String,
    pub bbox_mm: [[f64; 3]; 2],
}

impl Location {
    fn validate(&self) -> Result<(), RecordError> {
        if self
            .bbox_mm
            .iter()
            .flatten()
            .any(|value| !value.is_finite())
            || (0..3).any(|axis| self.bbox_mm[0][axis] > self.bbox_mm[1][axis])
        {
            return Err(RecordError::InvalidLocation);
        }
        Ok(())
    }
    fn to_value(&self) -> Value {
        let mut value = json!({"geometry": self.geometry, "bbox_mm": self.bbox_mm});
        if let Some(part) = &self.part {
            value["part"] = json!(part);
        }
        value
    }
}

/// The basis every gain-derived allowed range carries (schema `const`).
pub const DECLARED_GAIN_BASIS: &str = "declared gain: an AI declaration, not evidence";

/// Diagnostic only (NEXT.md [G] Parametric diagnostics): the parameter that controls a result.
/// It never changes a verdict.
#[derive(Clone, Debug, PartialEq)]
pub struct Parametric {
    pub parameter: String,
    pub value: Option<f64>,
    /// Parameter range `[lo, hi]` estimated from a declared gain; ESTIMATED, never evidence.
    pub allowed: Option<(f64, f64)>,
    pub dependent_parts: Vec<crate::model::PartId>,
    pub declared_by: String,
    pub gain_source: Option<String>,
    pub next_render: Option<f64>,
    pub diagnostic: Option<String>,
    pub gain: Option<f64>,
    pub delta: Option<f64>,
}

impl Parametric {
    fn to_value(&self) -> Value {
        let measured = self.gain_source.as_deref() == Some("measured");
        let mut value = json!({
            "parameter": self.parameter,
            "value": self.value,
            "allowed": self.allowed.map(|(lo, hi)| {
                let mut allowed = json!({
                    "lo": lo, "hi": hi,
                    "basis": if measured { "measured gain from re-rendered mesh" } else { DECLARED_GAIN_BASIS },
                    "evidence_class": if measured { "MEASURED" } else { "ESTIMATED" },
                });
                if measured { allowed["bound"] = json!("empirical"); }
                allowed
            }),
            "dependent_parts": self.dependent_parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(),
            "declared_by": self.declared_by,
        });
        if measured {
            value["gain_source"] = json!("measured");
            value["gain"] = json!(self.gain);
            value["delta"] = json!(self.delta);
        }
        if let Some(next) = self.next_render {
            value["next_render"] = json!(next);
        }
        if let Some(diagnostic) = &self.diagnostic {
            value["diagnostic"] = json!(diagnostic);
        }
        value
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub id: String,
    pub check: String,
    pub feature_id: Option<String>,
    pub checker_version: String,
    pub verdict: Judged,
    pub evidence_class: EvidenceClass,
    pub severity: String,
    pub applicability: String,
    pub assumptions: Vec<String>,
    pub formulas: Vec<&'static str>,
    pub measured: Option<Measured>,
    /// Optional classification of uncertainty in `measured`.
    pub uncertainty_kind: Option<UncertaintyKind>,
    /// Statistical confidence associated with `confidence_interval`.
    pub confidence: Option<f64>,
    /// Metrology coverage factor associated with `coverage_interval`.
    pub coverage_factor: Option<f64>,
    pub resolve: Value,
    pub derived_from: DerivedFrom,
    pub environment: Environment,
    pub parametric: Option<Parametric>,
    pub location: Option<Location>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecordError {
    /// A geometry input has no sha256: the result cannot be traced, so it is never a PASS.
    MissingHash(String),
    /// An empirical interval was given a proven-bound class (BOUNDED or PROVEN).
    EmpiricalClaimedBounded,
    /// A location contains a non-finite value or inverted bounds.
    InvalidLocation,
}

impl Record {
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        check: impl Into<String>,
        checker_version: impl Into<String>,
        verdict: Judged,
        evidence_class: EvidenceClass,
    ) -> Self {
        Self {
            id: id.into(),
            check: check.into(),
            feature_id: None,
            checker_version: checker_version.into(),
            verdict,
            evidence_class,
            severity: "error".into(),
            applicability: "applies".into(),
            assumptions: Vec::new(),
            formulas: Vec::new(),
            measured: None,
            uncertainty_kind: None,
            confidence: None,
            coverage_factor: None,
            resolve: Value::Null,
            derived_from: DerivedFrom::default(),
            environment: Environment::default(),
            parametric: None,
            location: None,
        }
    }

    /// The JSON record. Missing hashes reject PASS records; an already inconclusive or failing
    /// record remains serializable so its missing traceability stays visible.
    pub fn to_value(&self) -> Result<Value, RecordError> {
        if self.verdict == Judged::Pass
            && let Some(g) = self
                .derived_from
                .geometry
                .iter()
                .find(|g| g.sha256.as_deref().is_none_or(str::is_empty))
        {
            return Err(RecordError::MissingHash(g.path.clone()));
        }
        let empirical = self
            .measured
            .as_ref()
            .and_then(|m| m.uncertainty.as_ref())
            .is_some_and(|u| u.bound == Bound::Empirical);
        if empirical
            && matches!(
                self.evidence_class,
                EvidenceClass::Bounded | EvidenceClass::Proven
            )
        {
            return Err(RecordError::EmpiricalClaimedBounded);
        }
        let repaired = self.derived_from.geometry.iter().any(|g| g.repaired);
        let interval_verdict = self.measured.as_ref().and_then(|m| {
            let uncertainty = m.uncertainty.as_ref()?;
            Some(judge(uncertainty, m.limit, m.sense))
        });
        let unresolved_kind_near_limit = matches!(
            self.uncertainty_kind,
            Some(UncertaintyKind::ModelFormUnquantified | UncertaintyKind::ApplicabilityLimit)
        ) && self.measured.as_ref().is_none_or(|m| {
            m.uncertainty
                .as_ref()
                .is_none_or(|u| judge(u, m.limit, m.sense) != Judged::Pass)
        });
        // A named requirement or material source without a digest cannot be traced (AC-R29.2).
        let unhashed_source = [
            &self.derived_from.requirement_source,
            &self.derived_from.material_source,
        ]
        .into_iter()
        .flatten()
        .any(|s| s.sha256.as_deref().is_none_or(str::is_empty));
        let verdict = if self.verdict == Judged::Pass
            && (repaired
                || unhashed_source
                || interval_verdict.is_some_and(|judged| judged != Judged::Pass)
                || unresolved_kind_near_limit)
        {
            Judged::Inconclusive
        } else {
            self.verdict
        };
        let measured = self.measured.as_ref().map(|m| {
            json!({
                "value": m.value, "unit": m.unit,
                "uncertainty": m.uncertainty.as_ref().map(Interval::to_value),
                "limit": m.limit,
                "sense": match m.sense { Sense::AtMost => "at_most", Sense::AtLeast => "at_least" },
            })
        });
        let d = &self.derived_from;
        let mut value = json!({
            "id": self.id,
            "check": self.check,
            "checker_version": self.checker_version,
            "verdict": verdict.as_str(),
            "evidence_class": self.evidence_class.as_str(),
            "severity": self.severity,
            "applicability": self.applicability,
            "assumptions": self.assumptions,
            "formulas": self.formulas,
            "measured": measured,
            "resolve": self.resolve,
            "derived_from": {
                "geometry": d.geometry.iter().map(|g| json!({"path": geometry_path(Path::new(""), Path::new(&g.path)), "sha256": g.sha256, "repaired": g.repaired})).collect::<Vec<_>>(),
                "solver": d.solver,
                "material_source": d.material_source.as_ref().map(Source::to_value),
                "requirement_source": d.requirement_source.as_ref().map(Source::to_value),
            },
            "environment": {
                "openscad": self.environment.openscad,
                "libs_lock_sha256": self.environment.libs_lock_sha256,
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
            },
        });
        if let (Some(feature_id), Some(object)) = (&self.feature_id, value.as_object_mut()) {
            object.insert("feature_id".into(), json!(feature_id));
        }
        if let (Some(p), Some(object)) = (&self.parametric, value.as_object_mut()) {
            object.insert("parametric".into(), p.to_value());
        }
        if let (Some(kind), Some(object)) = (self.uncertainty_kind, value.as_object_mut()) {
            object.insert("uncertainty_kind".into(), json!(kind.as_str()));
        } else if self.uncertainty_kind.is_none()
            && self
                .measured
                .as_ref()
                .and_then(|m| m.uncertainty.as_ref())
                .is_some_and(|u| u.bound == Bound::Proven)
            && let Some(object) = value.as_object_mut()
        {
            object.insert(
                "uncertainty_kind".into(),
                json!(UncertaintyKind::Enclosure.as_str()),
            );
        }
        if let (Some(confidence), Some(object)) = (self.confidence, value.as_object_mut()) {
            object.insert("confidence".into(), json!(confidence));
        }
        if let (Some(k), Some(object)) = (self.coverage_factor, value.as_object_mut()) {
            object.insert("coverage_factor".into(), json!(k));
        }
        // An invalid location is dropped, never written; it must not cost the record (a FAIL would vanish).
        if let (Some(location), Some(object)) = (&self.location, value.as_object_mut())
            && location.validate().is_ok()
        {
            object.insert("location".into(), location.to_value());
        }
        Ok(value)
    }
}

/// Append a record's JSON. A record that cannot be written (missing hash) turns a PASS into an
/// `INCONCLUSIVE:` message for the caller; a FAIL or INCONCLUSIVE keeps its verdict and the record
/// is omitted.
pub fn push(record: &Record, records: &mut Vec<Value>) -> Result<(), String> {
    match record.to_value() {
        Ok(value) => {
            records.push(value);
            Ok(())
        }
        Err(error) if record.verdict == Judged::Pass => Err(format!(
            "INCONCLUSIVE: {}: no validation record for {} ({error:?}): the result is not traceable",
            record.check, record.id
        )),
        Err(_) => Ok(()),
    }
}

/// Whether any serialized validation record downgraded a declared PASS to INCONCLUSIVE.
#[must_use]
pub fn downgraded(records: &[Value]) -> bool {
    records
        .iter()
        .any(|record| record["verdict"] == "INCONCLUSIVE")
}

fn owned_reason(reason: &str) -> String {
    reason.to_owned()
}

/// Apply serialized record readback to a checker outcome while preserving known failures.
#[must_use]
pub fn apply_readback(
    verdict: crate::Verdict,
    records: &[Value],
    push_failed: bool,
    reason: &str,
) -> crate::Verdict {
    if verdict == crate::Verdict::Fail {
        crate::Verdict::Fail
    } else if verdict.is_pass() && (push_failed || downgraded(records)) {
        crate::Verdict::Inconclusive(owned_reason(reason))
    } else {
        verdict
    }
}

/// Two results are independent evidence only if they share no geometry, solver, material source
/// or requirement source (NEXT.md P66).
#[must_use]
pub fn independent(a: &Record, b: &Record) -> bool {
    a.derived_from
        .identities()
        .is_disjoint(&b.derived_from.identities())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downgraded_detects_record_inconclusive_without_masking_failures() {
        let mut pass = Record::new(
            "pass",
            "check",
            "1.0.0",
            Judged::Pass,
            EvidenceClass::Estimated,
        );
        pass.derived_from.requirement_source = Some(Source {
            name: "input.json".into(),
            sha256: None,
        });
        let mut fail = Record::new(
            "fail",
            "check",
            "1.0.0",
            Judged::Fail,
            EvidenceClass::Estimated,
        );
        fail.derived_from.requirement_source = pass.derived_from.requirement_source.clone();
        let mut records = Vec::new();
        push(&pass, &mut records).unwrap();
        assert!(downgraded(&records));
        let inconclusive = apply_readback(
            crate::Verdict::Pass(crate::Checked::new(1).unwrap()),
            &records,
            false,
            "record-inconclusive",
        );
        assert_eq!(
            inconclusive,
            crate::Verdict::Inconclusive("record-inconclusive".into())
        );
        assert_eq!(
            crate::ExitMap {
                pass: 0,
                fail: 3,
                degraded: None,
                usage: 4,
                extra: &[("record-inconclusive", 5)]
            }
            .code_for(&inconclusive),
            5
        );
        records.clear();
        push(&fail, &mut records).unwrap();
        assert!(!downgraded(&records));
        assert_eq!(records[0]["verdict"], "FAIL");
        assert_eq!(
            apply_readback(crate::Verdict::Fail, &records, true, "record-inconclusive"),
            crate::Verdict::Fail
        );
    }

    #[test]
    fn apply_readback_push_failure_downgrades_only_pass() {
        let pass = crate::Verdict::Pass(crate::Checked::new(1).unwrap());
        assert_eq!(
            apply_readback(pass.clone(), &[], true, "record-inconclusive"),
            crate::Verdict::Inconclusive("record-inconclusive".into())
        );
        assert_eq!(
            apply_readback(pass.clone(), &[], false, "record-inconclusive"),
            pass
        );
    }

    #[test]
    fn location_serializes_and_rejects_invalid_bounds() {
        let mut r = Record::new("x", "check", "1.0.0", Judged::Fail, EvidenceClass::Measured);
        r.location = Some(Location {
            part: Some("gear".into()),
            geometry: "gear.stl".into(),
            bbox_mm: [[0., 1., 2.], [3., 4., 5.]],
        });
        let value = r.to_value().unwrap();
        assert_eq!(value["location"]["part"], "gear");
        assert_eq!(value["location"]["geometry"], "gear.stl");
        assert_eq!(value["location"]["bbox_mm"][1][2], 5.0);
        r.location.as_mut().unwrap().bbox_mm[0][0] = 4.0;
        let value = r.to_value().unwrap();
        assert!(value.get("location").is_none() && value["verdict"] == "FAIL");
        r.location.as_mut().unwrap().bbox_mm = [[0., 0., f64::INFINITY], [1., 1., 1.]];
        assert!(r.to_value().unwrap().get("location").is_none());
    }

    #[test]
    fn feature_id_is_serialized_only_when_present() {
        let mut record = Record::new(
            "hole",
            "features",
            "1.0.0",
            Judged::Fail,
            EvidenceClass::Measured,
        );
        assert!(record.to_value().unwrap().get("feature_id").is_none());
        record.feature_id = Some("plate:hole:stable".into());
        assert_eq!(
            record.to_value().unwrap()["feature_id"],
            "plate:hole:stable"
        );
    }

    #[test]
    fn geometry_paths_use_forward_slashes_and_project_relative_components() {
        let root = Path::new("project");
        let path = root.join("build").join("behavior").join("x.stl");
        assert_eq!(geometry_path(root, &path), "build/behavior/x.stl");
        assert_eq!(
            geometry_path(Path::new("other-project"), &path),
            "project/build/behavior/x.stl"
        );
        #[cfg(unix)]
        assert_eq!(
            geometry_path(Path::new(""), Path::new(r"part\name.stl")),
            r"part\name.stl"
        );
        // Absolute paths keep a single leading separator (a components() join gave "//tmp/x.stl").
        #[cfg(unix)]
        assert_eq!(
            geometry_path(Path::new(""), Path::new("/tmp/x.stl")),
            "/tmp/x.stl"
        );
        #[cfg(windows)]
        assert_eq!(
            geometry_path(Path::new(""), Path::new(r"C:\tmp\x.stl")),
            "C:/tmp/x.stl"
        );
    }

    fn interval(lo: f64, hi: f64, bound: Bound) -> Interval {
        Interval {
            lo,
            hi,
            bound,
            basis: "test".into(),
        }
    }

    fn geometry(sha: Option<&str>, repaired: bool) -> Geometry {
        Geometry {
            path: "build/positioned/a.stl".into(),
            sha256: sha.map(str::to_owned),
            repaired,
        }
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    // Formula registry NUM-007 reference: docs/formulas.md requirement x >= L.
    #[test]
    fn formula_num_007_reference_interval_verdicts() {
        let p = Bound::Proven;
        assert_eq!(
            judge(&interval(1.0, 2.0, p), 1.0, Sense::AtLeast),
            Judged::Pass
        );
        assert_eq!(
            judge(&interval(0.1, 0.9, p), 1.0, Sense::AtLeast),
            Judged::Fail
        );
        assert_eq!(
            judge(&interval(0.9, 1.1, p), 1.0, Sense::AtLeast),
            Judged::Inconclusive
        );
        assert_eq!(
            judge(&interval(0.1, 1.0, p), 1.0, Sense::AtMost),
            Judged::Pass
        );
        assert_eq!(
            judge(&interval(1.1, 2.0, p), 1.0, Sense::AtMost),
            Judged::Fail
        );
        assert_eq!(
            judge(&interval(0.9, 1.1, p), 1.0, Sense::AtMost),
            Judged::Inconclusive
        );
    }

    #[test]
    fn formula_num_007_negative_straddle_or_nan_is_never_pass() {
        for sense in [Sense::AtLeast, Sense::AtMost] {
            for (lo, hi) in [(0.999, 1.001), (f64::NAN, 2.0), (0.0, f64::NAN)] {
                let j = judge(&interval(lo, hi, Bound::Proven), 1.0, sense);
                assert_ne!(j, Judged::Pass, "{lo} {hi} {sense:?}");
            }
        }
    }

    #[test]
    fn empirical_interval_can_only_claim_measured() {
        assert_eq!(
            interval(0.0, 1.0, Bound::Empirical).evidence_class(),
            EvidenceClass::Measured
        );
        assert_eq!(
            interval(0.0, 1.0, Bound::Proven).evidence_class(),
            EvidenceClass::Bounded
        );
        let mut r = Record::new("k", "fits", "1", Judged::Pass, EvidenceClass::Bounded);
        r.measured = Some(Measured {
            value: 0.5,
            unit: "mm".into(),
            uncertainty: Some(interval(0.4, 0.6, Bound::Empirical)),
            limit: 1.0,
            sense: Sense::AtMost,
        });
        assert_eq!(r.to_value(), Err(RecordError::EmpiricalClaimedBounded));
        r.evidence_class = EvidenceClass::Measured;
        assert!(r.to_value().is_ok());
    }

    #[test]
    fn geometry_without_sha256_is_a_missing_hash_error() {
        let mut r = Record::new("k", "fits", "1", Judged::Pass, EvidenceClass::Measured);
        r.derived_from.geometry = vec![geometry(None, false)];
        assert_eq!(
            r.to_value(),
            Err(RecordError::MissingHash("build/positioned/a.stl".into()))
        );
        r.derived_from.geometry = vec![geometry(Some(""), false)];
        assert!(r.to_value().is_err());
        r.derived_from.geometry = vec![geometry(Some(SHA), false)];
        let value = r.to_value().unwrap_or_default();
        assert_eq!(value["verdict"], "PASS");
        assert_eq!(value["derived_from"]["geometry"][0]["sha256"], SHA);
        assert_eq!(value["evidence_class"], "MEASURED");
    }

    #[test]
    fn missing_geometry_hash_does_not_hide_a_fail_record() {
        let mut r = Record::new("k", "fits", "1", Judged::Fail, EvidenceClass::Measured);
        r.derived_from.geometry = vec![geometry(None, false)];
        let value = r.to_value().unwrap_or_default();
        assert_eq!(value["verdict"], "FAIL");
        assert!(value["derived_from"]["geometry"][0]["sha256"].is_null());
    }

    #[test]
    fn inspection_evidence_class_serializes_as_a_distinct_class() {
        let record = Record::new(
            "visual-check",
            "dimensions",
            "1.0.0",
            Judged::Pass,
            EvidenceClass::Inspection,
        );
        assert_eq!(record.to_value().unwrap()["evidence_class"], "INSPECTION");
    }

    #[test]
    fn pass_with_an_unhashed_requirement_or_material_source_is_inconclusive() {
        for material in [false, true] {
            let mut r = Record::new("k", "strength", "1", Judged::Pass, EvidenceClass::Estimated);
            let hashed = Source {
                name: "loads.json".into(),
                sha256: Some(SHA.into()),
            };
            r.derived_from.requirement_source = Some(hashed.clone());
            r.derived_from.material_source = Some(hashed.clone());
            assert_eq!(r.to_value().unwrap()["verdict"], "PASS");
            let unhashed = Source {
                name: "loads.json".into(),
                sha256: None,
            };
            if material {
                r.derived_from.material_source = Some(unhashed);
            } else {
                r.derived_from.requirement_source = Some(unhashed);
            }
            assert_eq!(r.to_value().unwrap()["verdict"], "INCONCLUSIVE");
            r.verdict = Judged::Fail;
            assert_eq!(r.to_value().unwrap()["verdict"], "FAIL");
        }
    }

    #[test]
    fn missing_requirement_source_does_not_hide_a_fail() {
        let mut record = Record::new("k", "compare", "1", Judged::Fail, EvidenceClass::Measured);
        record.derived_from.requirement_source = Some(Source {
            name: "reference.csv".into(),
            sha256: None,
        });
        let mut records = Vec::new();
        assert_eq!(push(&record, &mut records), Ok(()));
        assert_eq!(records[0]["verdict"], "FAIL");
        assert_eq!(
            records[0]["derived_from"]["requirement_source"]["sha256"],
            Value::Null
        );
    }

    #[test]
    fn push_serializes_a_pass_with_an_unhashed_source_as_inconclusive() {
        let mut record = Record::new("k", "compare", "1", Judged::Pass, EvidenceClass::Measured);
        record.derived_from.requirement_source = Some(Source {
            name: "reference.csv".into(),
            sha256: None,
        });
        let mut records = Vec::new();
        assert_eq!(push(&record, &mut records), Ok(()));
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
    }

    #[test]
    fn push_retains_a_fail_record_when_geometry_hash_is_missing() {
        let mut r = Record::new("k", "fits", "1", Judged::Fail, EvidenceClass::Measured);
        r.derived_from.geometry = vec![geometry(None, false)];
        let mut records = Vec::new();
        assert_eq!(push(&r, &mut records), Ok(()));
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["verdict"], "FAIL");
        assert!(records[0]["derived_from"]["geometry"][0]["sha256"].is_null());
    }

    #[test]
    fn missing_geometry_hash_is_retained_on_an_inconclusive_record() {
        let mut r = Record::new(
            "k",
            "fits",
            "1",
            Judged::Inconclusive,
            EvidenceClass::Measured,
        );
        r.derived_from.geometry = vec![geometry(None, false)];
        let mut records = Vec::new();
        assert_eq!(push(&r, &mut records), Ok(()));
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
        assert!(records[0]["derived_from"]["geometry"][0]["sha256"].is_null());
    }

    #[test]
    fn repaired_geometry_turns_pass_into_inconclusive_only() {
        let mut r = Record::new("k", "fits", "1", Judged::Pass, EvidenceClass::Measured);
        r.derived_from.geometry = vec![geometry(Some(SHA), true)];
        assert_eq!(r.to_value().unwrap_or_default()["verdict"], "INCONCLUSIVE");
        r.verdict = Judged::Fail;
        assert_eq!(r.to_value().unwrap_or_default()["verdict"], "FAIL");
    }

    #[test]
    fn pass_with_interval_not_wholly_within_limit_is_inconclusive() {
        let mut r = Record::new(
            "measurement",
            "dimensions",
            "1",
            Judged::Pass,
            EvidenceClass::Measured,
        );
        r.measured = Some(Measured {
            value: 0.9,
            unit: "mm".into(),
            uncertainty: Some(Interval {
                lo: 0.9,
                hi: 1.1,
                bound: Bound::Empirical,
                basis: "mesh uncertainty".into(),
            }),
            limit: 1.0,
            sense: Sense::AtMost,
        });
        assert_eq!(r.to_value().unwrap()["verdict"], "INCONCLUSIVE");
        r.verdict = Judged::Fail;
        assert_eq!(r.to_value().unwrap()["verdict"], "FAIL");
    }

    #[test]
    fn unresolved_uncertainty_near_limit_cannot_pass_and_fail_precedes_missing_data() {
        for kind in [
            UncertaintyKind::ModelFormUnquantified,
            UncertaintyKind::ApplicabilityLimit,
        ] {
            let mut r = Record::new(
                "measurement",
                "fea",
                "1",
                Judged::Pass,
                EvidenceClass::Simulated,
            );
            r.uncertainty_kind = Some(kind);
            r.measured = Some(Measured {
                value: 0.9,
                unit: "mm".into(),
                uncertainty: Some(interval(0.9, 1.1, Bound::Empirical)),
                limit: 1.0,
                sense: Sense::AtMost,
            });
            assert_eq!(r.to_value().unwrap()["verdict"], "INCONCLUSIVE");
            // Only the kind rule catches this: a value under the limit with no interval at all.
            r.measured.as_mut().unwrap().uncertainty = None;
            assert_eq!(r.to_value().unwrap()["verdict"], "INCONCLUSIVE");
            r.measured = None;
            assert_eq!(r.to_value().unwrap()["verdict"], "INCONCLUSIVE");
            r.verdict = Judged::Fail;
            r.derived_from.geometry = vec![geometry(None, false)];
            let value = r.to_value().unwrap();
            assert_eq!(value["verdict"], "FAIL");
            assert!(value["derived_from"]["geometry"][0]["sha256"].is_null());
        }
    }

    #[test]
    fn records_sharing_any_source_are_not_independent() {
        let materials = Source {
            name: "materials.json".into(),
            sha256: Some(SHA.into()),
        };
        let mut a = Record::new("a", "strength", "1", Judged::Pass, EvidenceClass::Estimated);
        let mut b = Record::new("b", "strength", "1", Judged::Pass, EvidenceClass::Estimated);
        a.derived_from.material_source = Some(materials.clone());
        b.derived_from.material_source = Some(Source {
            name: "other.json".into(),
            sha256: Some("f".repeat(64)),
        });
        assert!(independent(&a, &b));
        b.derived_from.material_source = Some(materials);
        assert!(!independent(&a, &b));
        b.derived_from.material_source = None;
        a.derived_from.solver = Some("analytic".into());
        b.derived_from.solver = Some("analytic".into());
        assert!(!independent(&a, &b));
        // AC-R30.2: a shared geometry hash (under different paths) or requirement source.
        let geometry = |path: &str, sha: String| Geometry {
            path: path.into(),
            sha256: Some(sha),
            repaired: false,
        };
        b.derived_from.solver = Some("fem".into());
        a.derived_from.geometry = vec![geometry("a.stl", "1".repeat(64))];
        b.derived_from.geometry = vec![geometry("b.stl", "2".repeat(64))];
        assert!(independent(&a, &b));
        b.derived_from.geometry = vec![geometry("b.stl", "1".repeat(64))];
        assert!(!independent(&a, &b));
        b.derived_from.geometry = vec![geometry("b.stl", "2".repeat(64))];
        a.derived_from.requirement_source = Some(Source {
            name: "behavior.json".into(),
            sha256: Some("3".repeat(64)),
        });
        b.derived_from.requirement_source = Some(Source {
            name: "joints.json".into(),
            sha256: Some("4".repeat(64)),
        });
        assert!(independent(&a, &b));
        b.derived_from.requirement_source = a.derived_from.requirement_source.clone();
        assert!(!independent(&a, &b));
    }

    #[test]
    fn a_shared_ai_written_declaration_is_never_independent_evidence() {
        let record = |id: &str, mesh: &str| {
            let mut r = Record::new(id, "check", "1", Judged::Pass, EvidenceClass::Estimated);
            r.derived_from.geometry = vec![Geometry {
                path: mesh.into(),
                sha256: Some(mesh.repeat(64)),
                repaired: false,
            }];
            r.derived_from.solver = Some(format!("solver-{id}"));
            r
        };
        let source = |name: &str, digest: &str| Source {
            name: name.into(),
            sha256: Some(digest.repeat(64)),
        };
        for name in ["joints.json", "limits.lock", "loads.json", "materials.json"] {
            let is_material = name == "materials.json";
            let set = |r: &mut Record, s: Source| {
                if is_material {
                    r.derived_from.material_source = Some(s);
                } else {
                    r.derived_from.requirement_source = Some(s);
                }
            };
            let (mut a, mut b) = (record("a", "a"), record("b", "b"));
            // Different geometry, solver and declaration contents: independent.
            set(&mut a, source(name, "1"));
            set(&mut b, source(name, "2"));
            assert!(independent(&a, &b), "{name}");
            // The same declaration as the only shared support: not independent.
            set(&mut b, source(name, "1"));
            assert!(!independent(&a, &b), "{name}");
            // A named declaration without a digest is matched by name.
            set(
                &mut a,
                Source {
                    name: name.into(),
                    sha256: None,
                },
            );
            set(
                &mut b,
                Source {
                    name: name.into(),
                    sha256: None,
                },
            );
            assert!(!independent(&a, &b), "{name}");
        }
    }

    #[test]
    fn num_007_rejects_broken_or_nonfinite_compared_interval_inputs() {
        let p = Bound::Proven;
        for sense in [Sense::AtLeast, Sense::AtMost] {
            for (lo, hi, limit) in [
                (2.0, f64::NAN, 1.0),
                (2.0, 1.0, 1.0),
                (f64::NAN, 2.0, 1.0),
                (0.0, 1.0, f64::INFINITY),
            ] {
                assert_eq!(
                    judge(&interval(lo, hi, p), limit, sense),
                    Judged::Inconclusive,
                    "{lo} {hi} {limit} {sense:?}"
                );
            }
        }
        assert_eq!(
            judge(
                &interval(f64::INFINITY, f64::INFINITY, p),
                1.0,
                Sense::AtLeast
            ),
            Judged::Inconclusive
        );
        assert_eq!(
            judge(
                &interval(f64::NEG_INFINITY, f64::NEG_INFINITY, p),
                1.0,
                Sense::AtMost
            ),
            Judged::Inconclusive
        );
        assert_eq!(
            judge(&interval(1.0, f64::INFINITY, p), 1.0, Sense::AtLeast),
            Judged::Pass
        );
        assert_eq!(
            judge(&interval(f64::NEG_INFINITY, 1.0, p), 1.0, Sense::AtMost),
            Judged::Pass
        );
        assert_eq!(
            judge(
                &interval(f64::NEG_INFINITY, f64::NEG_INFINITY, p),
                1.0,
                Sense::AtLeast
            ),
            Judged::Fail
        );
        assert_eq!(
            judge(
                &interval(f64::INFINITY, f64::INFINITY, p),
                1.0,
                Sense::AtMost
            ),
            Judged::Fail
        );
    }

    #[test]
    fn num_007_equal_interval_at_limit_passes_for_both_senses() {
        let p = Bound::Proven;
        for sense in [Sense::AtLeast, Sense::AtMost] {
            assert_eq!(judge(&interval(1.0, 1.0, p), 1.0, sense), Judged::Pass);
        }
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    fn judge_verdict_rules() {
        let lo: f64 = kani::any();
        let hi: f64 = kani::any();
        let limit: f64 = kani::any();
        let at_least: bool = kani::any();
        let sense = if at_least {
            Sense::AtLeast
        } else {
            Sense::AtMost
        };
        let got = judge(
            &Interval {
                lo,
                hi,
                bound: Bound::Proven,
                basis: String::new(),
            },
            limit,
            sense,
        );
        let ordered = lo <= hi;
        let finite_limit = limit.is_finite();
        let (pass, fail) = match sense {
            Sense::AtLeast => (lo.is_finite() && lo >= limit, hi < limit),
            Sense::AtMost => (hi.is_finite() && hi <= limit, lo > limit),
        };
        if got == Judged::Pass {
            kani::assert(finite_limit && ordered && pass, "pass must cover interval");
        }
        if got == Judged::Fail {
            kani::assert(
                finite_limit && ordered && fail,
                "fail must exclude interval",
            );
        }
        if lo.is_nan() || hi.is_nan() || limit.is_nan() {
            kani::assert(
                got != Judged::Pass && got != Judged::Fail,
                "NaN is inconclusive",
            );
        }
    }

    #[kani::proof]
    fn readback_preserves_failure_and_never_promotes() {
        let variant: u8 = kani::any();
        let push_failed: bool = kani::any();
        kani::assume(variant <= 6);
        let verdict = match variant {
            0 => crate::Verdict::Fail,
            1 => crate::Verdict::Pass(crate::Checked::new(1).unwrap()),
            2 => crate::Verdict::Done,
            3 => crate::Verdict::Degraded("x".into()),
            4 => crate::Verdict::Inconclusive("x".into()),
            5 => crate::Verdict::NotApplicable("x".into()),
            _ => crate::Verdict::Usage("x".into()),
        };
        let got = apply_readback(verdict, &[], push_failed, "reason");
        if variant == 0 {
            kani::assert(got == crate::Verdict::Fail, "fail remains fail");
        }
        if push_failed {
            kani::assert(
                !matches!(got, crate::Verdict::Pass(_)),
                "push failure cannot pass",
            );
        } else {
            kani::assert(
                matches!(got, crate::Verdict::Pass(_)) == (variant == 1)
                    && matches!(got, crate::Verdict::Fail) == (variant == 0)
                    && matches!(got, crate::Verdict::Done) == (variant == 2)
                    && matches!(got, crate::Verdict::Degraded(_)) == (variant == 3)
                    && matches!(got, crate::Verdict::Inconclusive(_)) == (variant == 4)
                    && matches!(got, crate::Verdict::NotApplicable(_)) == (variant == 5)
                    && matches!(got, crate::Verdict::Usage(_)) == (variant == 6),
                "empty readback preserves the input variant",
            );
        }
        if matches!(got, crate::Verdict::Pass(_)) {
            kani::assert(variant == 1, "readback cannot promote");
        }
        // Record-list downgrades are intentionally outside this proof.
    }
}
