#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{
    load,
    query::{QueryMesh, QueryPose},
};
use std::path::PathBuf;

#[test]
fn golden_ray_matches_trimesh_intersections() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../");
    let mesh = load(root.join("tests/fixtures/p27_strength/s2/blk_655.stl")).unwrap();
    let query = QueryMesh::new(&mesh).unwrap();
    let mut rows = include_str!("data/mesh_rays.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'));
    assert_eq!(
        rows.next(),
        Some("ox\toy\toz\tdx\tdy\tdz\tmax_distance\thit\tdistance\tx\ty\tz")
    );
    let mut cases = 0;
    for row in rows {
        let fields: Vec<_> = row.split('\t').collect();
        assert_eq!(fields.len(), 12, "{row}");
        let values: Vec<f64> = fields
            .iter()
            .map(|field| field.parse().unwrap_or(0.0))
            .collect();
        let origin = [values[0], values[1], values[2]];
        let direction = [values[3], values[4], values[5]];
        let maximum = values[6];
        let expected_hit = values[7] == 1.0;
        let hit = query
            .cast_ray(&QueryPose::IDENTITY, origin, direction, maximum)
            .unwrap();
        assert_eq!(hit.is_some(), expected_hit, "{row}");
        if let Some(hit) = hit {
            assert!((hit.distance - values[8]).abs() <= 1e-6, "{row}: {hit:?}");
            for axis in 0..3 {
                assert!(
                    (hit.point[axis] - values[9 + axis]).abs() <= 1e-6,
                    "{row}: hit={hit:?}"
                );
            }
        }
        cases += 1;
    }
    assert_eq!(cases, 3);
}
