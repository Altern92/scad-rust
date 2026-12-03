#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{path::PathBuf, str::FromStr};

use scad_mesh::load;

#[test]
fn golden_load_matches_trimesh_processed_counts() {
    let mut rows = include_str!("data/mesh_golden.tsv").lines();
    assert!(
        rows.next()
            .is_some_and(|line| line.contains("oracle_commit=e42df09"))
    );
    assert_eq!(rows.next(), Some("path\tvertices\tfaces"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../");
    let mut count = 0;
    for row in rows {
        let fields: Vec<_> = row.split('\t').collect();
        assert_eq!(fields.len(), 3, "malformed golden row: {row}");
        let mesh = match load(root.join(fields[0])) {
            Ok(mesh) => mesh,
            Err(error) => panic!("failed to load {}: {error}", fields[0]),
        };
        let expected_vertices =
            usize::from_str(fields[1]).unwrap_or_else(|error| panic!("bad vertex count: {error}"));
        let expected_faces =
            usize::from_str(fields[2]).unwrap_or_else(|error| panic!("bad face count: {error}"));
        assert_eq!(
            mesh.vertices.len(),
            expected_vertices,
            "vertices for {}",
            fields[0]
        );
        assert_eq!(mesh.faces.len(), expected_faces, "faces for {}", fields[0]);
        count += 1;
    }
    assert!(count >= 1, "golden table has no fixtures");
}
