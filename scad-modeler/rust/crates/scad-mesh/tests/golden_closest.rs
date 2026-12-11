#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{
    load,
    query::{QueryMesh, QueryPose},
};
use std::path::PathBuf;

#[test]
fn golden_closest_matches_trimesh_surface_projection() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../");
    let mesh = load(root.join("tests/fixtures/p27_strength/s2/blk_655.stl")).unwrap();
    let query = QueryMesh::new(&mesh).unwrap();
    let mut rows = include_str!("data/mesh_closest.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'));
    assert_eq!(
        rows.next(),
        Some("x\ty\tz\tclosest_x\tclosest_y\tclosest_z\tdistance")
    );
    let mut cases = 0;
    for row in rows {
        let values: Vec<f64> = row
            .split('\t')
            .map(|field| field.parse().unwrap())
            .collect();
        assert_eq!(values.len(), 7, "{row}");
        let point = [values[0], values[1], values[2]];
        let expected = [values[3], values[4], values[5]];
        let projection = query
            .closest_point(&QueryPose::IDENTITY, point, false, None)
            .unwrap()
            .unwrap();
        assert!(projection.face_index < mesh.faces.len());
        for axis in 0..3 {
            assert!(
                (projection.point[axis] - expected[axis]).abs() <= 1e-6,
                "{row}: projected={:?}",
                projection.point
            );
        }
        let measured = point
            .iter()
            .zip(projection.point)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt();
        assert!((measured - values[6]).abs() <= 1e-6, "{row}: {measured}");
        cases += 1;
    }
    assert_eq!(cases, 3);
}
