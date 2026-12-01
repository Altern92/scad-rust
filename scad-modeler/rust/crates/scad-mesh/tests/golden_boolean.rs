use scad_mesh::{Mesh, boolean::intersection, load};
use std::{error::Error, path::Path};

#[test]
fn golden_boolean_matches_python_manifold() -> Result<(), Box<dyn Error>> {
    let skill = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let data = include_str!("data/mesh_boolean.tsv");
    for row in data.lines().skip(2) {
        let [name, left, right, shift_x, volume]: [&str; 5] = row
            .split('\t')
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| "bad golden row")?;
        let a = load(skill.join(left))?;
        let mut b = load(skill.join(right))?;
        let shift_x = shift_x.parse::<f64>()?;
        for vertex in &mut b.vertices {
            vertex[0] += shift_x;
        }
        let expected = volume.parse::<f64>()?;
        let mesh = intersection(&a, &b)?;
        let actual = mesh.metrics().volume;
        assert!(
            (actual - expected).abs() <= 1e-6,
            "{name}: {actual} != {expected}"
        );
        if name == "separated" {
            assert!(mesh.faces.is_empty());
        }
    }
    Ok(())
}

#[test]
fn golden_boolean_rejects_invalid_inputs() {
    let broken = Mesh {
        vertices: vec![[0.0, 0.0, 0.0]],
        faces: vec![[0, 1, 2]],
    };
    assert!(intersection(&broken, &broken).is_err());

    let open = Mesh {
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        faces: vec![[0, 1, 2]],
    };
    assert!(intersection(&open, &open).is_err());
}
