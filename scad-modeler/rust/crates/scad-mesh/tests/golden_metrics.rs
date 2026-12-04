#![allow(clippy::panic)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{Mesh, load};
use std::path::PathBuf;

fn rows() -> impl Iterator<Item = Vec<&'static str>> {
    include_str!("data/mesh_metrics.tsv")
        .lines()
        .skip(1)
        .map(|line| line.split('\t').collect())
}

fn read_mesh(row: &[&str]) -> Mesh {
    assert_eq!(row.len(), 10, "bad golden row: {row:?}");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../");
    load(root.join(row[0])).unwrap_or_else(|error| panic!("failed to load {}: {error}", row[0]))
}

fn number<T: std::str::FromStr>(field: &str) -> T {
    field
        .parse()
        .unwrap_or_else(|_| panic!("invalid golden number: {field}"))
}

#[test]
fn golden_topology_matches_trimesh() {
    for row in rows() {
        let mesh = read_mesh(&row);
        let measured = mesh.topology();
        assert_eq!(measured.euler_number, number::<i64>(row[1]), "{}", row[0]);
        assert_eq!(measured.body_count, number::<usize>(row[2]), "{}", row[0]);
        assert_eq!(measured.split_count, number::<usize>(row[3]), "{}", row[0]);
        assert_eq!(mesh.split().len(), measured.split_count, "{}", row[0]);
        assert_eq!(measured.is_watertight, row[4] == "1", "{}", row[0]);
        assert_eq!(measured.is_winding_consistent, row[5] == "1", "{}", row[0]);
        assert_eq!(measured.is_volume, row[6] == "1", "{}", row[0]);
    }
}

fn close(actual: f64, expected: f64, relative: f64, fixture: &str) {
    assert!(
        (actual - expected).abs() <= relative * expected.abs().max(1.0),
        "{fixture}: actual {actual}, expected {expected}"
    );
}

#[test]
fn golden_metrics_match_trimesh() {
    for row in rows() {
        let measured = read_mesh(&row).metrics();
        let expected = row[7];
        if expected == "null" {
            assert!(measured.bounds.is_none(), "{}", row[0]);
        } else {
            let bounds = measured
                .bounds
                .unwrap_or_else(|| panic!("missing bounds: {}", row[0]));
            let coordinates = expected
                .split(['[', ']', ','])
                .filter(|field| !field.is_empty())
                .map(number);
            for (actual, expected) in bounds.into_iter().flatten().zip(coordinates) {
                close(actual, expected, 1e-9, row[0]);
            }
        }
        close(measured.area, number(row[8]), 1e-6, row[0]);
        close(measured.volume, number(row[9]), 1e-6, row[0]);
    }
}

#[test]
fn golden_topology_keeps_point_touching_faces_as_separate_groups() {
    let mesh = Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
        ],
        faces: vec![[0, 1, 2], [0, 3, 4]],
    };
    assert_eq!(mesh.topology().body_count, 1);
    assert_eq!(mesh.topology().split_count, 2);
    assert_eq!(
        mesh.split()
            .iter()
            .map(|part| part.faces.len())
            .sum::<usize>(),
        2
    );
}
