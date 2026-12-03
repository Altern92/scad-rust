#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{
    load,
    query::{QueryMesh, QueryPose, contact},
};
use std::path::PathBuf;

#[test]
fn golden_contact_matches_fcl_collision_pair_set_and_prediction() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../");
    let mesh = load(root.join("tests/fixtures/p27_strength/s2/blk_655.stl")).unwrap();
    let query = QueryMesh::new(&mesh).unwrap();
    let mut rows = include_str!("data/mesh_distance.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'));
    assert_eq!(
        rows.next(),
        Some("scenario\tname_a\toffset_a\tname_b\toffset_b\tcolliding\tmin_distance")
    );
    let mut cases = 0;
    for row in rows {
        let fields: Vec<_> = row.split('\t').collect();
        assert_eq!(fields.len(), 7, "{row}");
        let offset_a: f64 = fields[2].parse().unwrap();
        let offset_b: f64 = fields[4].parse().unwrap();
        let expected_collision = fields[5] == "1";
        let separation: f64 = fields[6].parse().unwrap();
        let pose_a = QueryPose::translation(offset_a, 0.0, 0.0);
        let pose_b = QueryPose::translation(offset_b, 0.0, 0.0);
        let actual = contact(&query, &pose_a, &query, &pose_b, 0.0).unwrap();
        assert_eq!(actual.is_some(), expected_collision, "{row}");
        if let Some(hit) = actual {
            assert!(hit.signed_distance <= 1e-6, "{row}: {hit:?}");
            assert!(hit.normal1.iter().all(|value| value.is_finite()));
            assert!(hit.point1.iter().all(|value| value.is_finite()));
        }
        let predicted = contact(&query, &pose_a, &query, &pose_b, 0.5).unwrap();
        assert_eq!(
            predicted.is_some(),
            separation <= 0.5,
            "prediction at {row}"
        );
        cases += 1;
    }
    assert_eq!(cases, 8);
}
