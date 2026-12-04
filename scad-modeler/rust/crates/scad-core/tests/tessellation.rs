#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_core::tessellation::{across_flats_deficit, bbox_error_bound, fragments_for_r};

#[test]
fn tessellation_matches_python_oracle_golden_table() {
    let mut lines = include_str!("data/tessellation.tsv").lines();
    assert_eq!(
        lines.next(),
        Some("radius\tfn\tfa\tfs\tfragments\tacross_flats_deficit\tbbox_error_bound")
    );
    let mut count = 0;
    for line in lines {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 7, "bad golden row: {line}");
        let parse = |i: usize| fields[i].parse::<f64>().expect("numeric golden field");
        let r = parse(0);
        let fn_ = parse(1);
        let fa = parse(2);
        let fs = parse(3);
        let expected_n = fields[4].parse::<u32>().expect("fragment count");
        assert_eq!(fragments_for_r(r, fn_, fa, fs), Ok(expected_n), "{line}");
        let expected_across = parse(5);
        let expected_bbox = parse(6);
        let actual_across = across_flats_deficit(2.0 * r, fn_, fa, fs).expect("valid input");
        let actual_bbox = bbox_error_bound(2.0 * r, fn_, fa, fs).expect("valid input");
        assert!(
            (actual_across - expected_across).abs() <= 2e-14 * expected_across.abs().max(1.0),
            "across: {line}"
        );
        assert!(
            (actual_bbox - expected_bbox).abs() <= 2e-14 * expected_bbox.abs().max(1.0),
            "bbox: {line}"
        );
        count += 1;
    }
    assert!(count >= 500, "only {count} oracle rows");
}

#[test]
fn tessellation_open_scad_rendered_cases_match_python_oracle() {
    let mut lines = include_str!("data/tessellation_openscad.tsv").lines();
    assert_eq!(
        lines.next(),
        Some("radius\tfn\tfa\tfs\tobserved_fragments\toracle_fragments\tstatus\topenscad_version")
    );
    let mut count = 0;
    for line in lines {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 8, "bad rendered case row: {line}");
        assert_eq!(
            fields[4], fields[5],
            "rendered/OpenSCAD oracle mismatch: {line}"
        );
        assert_eq!(fields[6], "match", "rendered case not matched: {line}");
        assert!(!fields[7].is_empty(), "OpenSCAD version missing: {line}");
        count += 1;
    }
    assert!(count >= 20, "only {count} rendered OpenSCAD cases");
}
