use std::process::Command;
fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
}
#[test]
fn ctc01_reports_semantic_tolerance_counts() {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp"
    );
    let o = bin().args(["pmi", p, "--json"]).output().unwrap();
    let s = String::from_utf8_lossy(&o.stdout);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{s} {}",
        String::from_utf8_lossy(&o.stderr)
    );
    for (k, v) in [
        ("FLATNESS", 1),
        ("PERPENDICULARITY", 1),
        ("POSITION", 2),
        ("SURFACE_PROFILE", 2),
    ] {
        assert!(s.contains(&format!("\"{k}\":{v}")), "missing {k} in {s}");
    }
}
#[test]
fn ctc01_extracts_tolerance_value_unit_and_datum_system() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp");
    let report = scad_checks::pmi::read(&p).unwrap().report();
    let perp = report
        .tolerances
        .iter()
        .find(|t| t.kind == "PERPENDICULARITY")
        .unwrap();
    assert_eq!(perp.value, Some(1.5));
    assert_eq!(perp.unit.as_deref(), Some("SI_UNIT(.MILLI.,.METRE.)"));
    assert_eq!(perp.datum_count, 1);
    assert_eq!(perp.datums, ["A"]);
}
#[test]
fn no_semantic_pmi_is_inconclusive() {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pmi/no_pmi.stp");
    std::fs::write(p, "DATA; ENDSEC;").unwrap();
    let o = bin().args(["pmi", p]).output().unwrap();
    let _ = std::fs::remove_file(p);
    assert_eq!(
        o.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
}
#[test]
fn dangling_tolerance_reference_is_parse_failure() {
    let p = std::env::temp_dir().join(format!(
        "scad-check-pmi-dangling-{}.stp",
        std::process::id()
    ));
    std::fs::write(&p, "DATA; #1=POSITION_TOLERANCE('',$,#88,#99); ENDSEC;").unwrap();
    let o = bin().args(["pmi", p.to_str().unwrap()]).output().unwrap();
    let _ = std::fs::remove_file(p);
    assert_eq!(o.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&o.stdout).contains("missing #88"));
}
#[test]
fn table12_negative_edits_fail_with_instance_ids() {
    let source = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp"
    ))
    .unwrap();
    for (tag,changed,id) in [("form",source.replace("#57=FLATNESS_TOLERANCE('Flatness.1','',#82,#297);","#57=(GEOMETRIC_TOLERANCE('Flatness.1','',#82,#297) GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE((#51)) FLATNESS_TOLERANCE());"),"#57"),("orientation",source.replace("#56=PERPENDICULARITY_TOLERANCE('Perpendicularity.1','',#83,#298,(#51));","#56=PERPENDICULARITY_TOLERANCE('Perpendicularity.1','',#83,#298,$);"),"#56")] {assert_ne!(changed,source,"fixture pattern missing for {tag}");let p=std::env::temp_dir().join(format!("scad-check-pmi-{tag}-{}.stp",std::process::id()));std::fs::write(&p,changed).unwrap();let o=bin().args(["pmi",p.to_str().unwrap()]).output().unwrap();let _=std::fs::remove_file(p);let stdout=String::from_utf8_lossy(&o.stdout);assert_eq!(o.status.code(),Some(3),"{tag}: {stdout}");assert!(stdout.contains(id),"{tag}: {stdout}");}
}
