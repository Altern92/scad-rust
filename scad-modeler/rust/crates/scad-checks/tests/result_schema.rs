//! Result schema compatibility (NEXT.md [E] Result schema): the v0.1 goldens keep validating,
//! the negative goldens keep failing, and records built by scad_core::record validate.
use scad_core::record::{EvidenceClass, Geometry, Judged, Record};
use serde_json::{Value, json};
use std::path::PathBuf;

const SCHEMA: &str = include_str!("../../../../schema/result.schema.json");

fn data(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/result")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_default()).unwrap_or_default()
}

fn valid(doc: &Value) -> bool {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap_or_default();
    jsonschema::validator_for(&schema).is_ok_and(|v| v.is_valid(doc))
}

#[test]
fn v0_1_goldens_still_validate() {
    for name in ["v0_1_empty.json", "v0_1_fits_straddle.json"] {
        let doc = data(name);
        assert!(doc.is_object() && valid(&doc), "{name} no longer validates");
    }
}

#[test]
fn negative_goldens_fail_the_schema() {
    for name in [
        "invalid_no_evidence_class.json",
        "invalid_geometry_without_sha256.json",
        "invalid_unknown_evidence_class.json",
    ] {
        let doc = data(name);
        assert!(
            doc.is_object() && !valid(&doc),
            "{name} validates but must not"
        );
    }
}

#[test]
fn a_built_record_validates_against_the_schema() {
    let mut record = Record::new("k", "fits", "1.0.0", Judged::Pass, EvidenceClass::Measured);
    record.derived_from.geometry = vec![Geometry {
        path: "build/positioned/a.stl".into(),
        sha256: Some("0".repeat(64)),
        repaired: false,
    }];
    let value = record.to_value().unwrap_or_default();
    let doc = json!({"schema_version": "0.1", "command": "check-fits", "exit_code": 0, "verdict": "PASS", "records": [value]});
    assert!(valid(&doc), "{doc:#}");
    // A digest that is not 64 lower-case hex characters is rejected by the schema.
    record.derived_from.geometry[0].sha256 = Some("ABC".into());
    let bad = json!({"schema_version": "0.1", "command": "check-fits", "exit_code": 0, "verdict": "PASS", "records": [record.to_value().unwrap_or_default()]});
    assert!(!valid(&bad));
}

#[test]
fn requirement_rows_are_optional_and_checked_when_present() {
    let row =
        json!({"id": "REQ-001", "verdict": "UNVERIFIED", "evidence_class": null, "records": []});
    let doc = json!({"schema_version": "0.1", "command": "coverage", "exit_code": 2, "verdict": "NOT_APPLICABLE", "records": [], "requirements": [row]});
    assert!(valid(&doc), "{doc:#}");
    let mut bad = doc.clone();
    bad["requirements"][0]["verdict"] = json!("COMPLETE");
    assert!(!valid(&bad));
}
