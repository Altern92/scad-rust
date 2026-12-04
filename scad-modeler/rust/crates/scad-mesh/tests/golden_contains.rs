#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{Containment, load};
use std::path::PathBuf;

fn probe(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9E3779B97F4A7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
}

#[test]
fn golden_contains_matches_trimesh_on_watertight_meshes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../");
    let mut meshes = 0;
    let mut rows = include_str!("data/mesh_contains.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'));
    for line in rows.by_ref().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 3, "bad containment row");
        let name = fields[0];
        let count: usize = fields[1]
            .parse()
            .unwrap_or_else(|error| panic!("bad point count: {error}"));
        assert!(count >= 10_000, "short sample for {name}");
        let bytes: Vec<_> = fields[2]
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let pair =
                    std::str::from_utf8(pair).unwrap_or_else(|error| panic!("bad hex: {error}"));
                u8::from_str_radix(pair, 16).unwrap_or_else(|error| panic!("bad bitmask: {error}"))
            })
            .collect();
        let mesh = load(root.join(name)).unwrap_or_else(|error| panic!("load {name}: {error}"));
        assert!(mesh.topology().is_watertight, "{name}");
        let index = Containment::new(&mesh).unwrap_or_else(|| panic!("empty mesh: {name}"));
        let [low, high] = mesh
            .metrics()
            .bounds
            .unwrap_or_else(|| panic!("missing bounds: {name}"));
        let mut state = 0x5CAD;
        for point_index in 0..count {
            let point = std::array::from_fn(|axis| {
                low[axis] + (probe(&mut state) * 1.25 - 0.125) * (high[axis] - low[axis])
            });
            let oracle = (bytes[point_index / 8] >> (point_index % 8)) & 1 != 0;
            assert_eq!(
                index.contains(point),
                oracle,
                "{name}, point {point_index}: {point:?}"
            );
        }
        meshes += 1;
    }
    assert!(meshes >= 10);
}
