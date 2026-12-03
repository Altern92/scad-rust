#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{
    load,
    query::{QueryMesh, QueryPose, distance},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[test]
fn golden_distance_matches_fcl_minimum_separation_and_pair_set() {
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
    let mut expected_pairs = BTreeMap::<String, BTreeSet<(String, String)>>::new();
    let mut actual_pairs = BTreeMap::<String, BTreeSet<(String, String)>>::new();
    let mut cases = 0;
    for row in rows {
        let fields: Vec<_> = row.split('\t').collect();
        assert_eq!(fields.len(), 7, "{row}");
        let scenario = fields[0].to_owned();
        let name_a = fields[1].to_owned();
        let offset_a: f64 = fields[2].parse().unwrap();
        let name_b = fields[3].to_owned();
        let offset_b: f64 = fields[4].parse().unwrap();
        let expected_collision = fields[5] == "1";
        let expected_distance: f64 = fields[6].parse().unwrap();
        let pose_a = QueryPose::translation(offset_a, 0.0, 0.0);
        let pose_b = QueryPose::translation(offset_b, 0.0, 0.0);
        let actual_distance = distance(&query, &pose_a, &query, &pose_b).unwrap();
        assert!(
            (actual_distance - expected_distance).abs() <= 1e-6,
            "{scenario} {name_a}/{name_b}: {actual_distance} != {expected_distance}"
        );
        if expected_collision {
            let pair = if name_a < name_b {
                (name_a.clone(), name_b.clone())
            } else {
                (name_b.clone(), name_a.clone())
            };
            expected_pairs
                .entry(scenario.clone())
                .or_default()
                .insert(pair.clone());
            actual_pairs.entry(scenario).or_default().insert(pair);
        } else {
            expected_pairs.entry(scenario.clone()).or_default();
            actual_pairs.entry(scenario).or_default();
        }
        assert_eq!(
            actual_distance <= 1e-8,
            expected_collision,
            "FCL collision pair at {row}"
        );
        cases += 1;
    }
    assert_eq!(cases, 8);
    assert_eq!(actual_pairs, expected_pairs);
    assert_eq!(expected_pairs["triad"].len(), 2);
}
