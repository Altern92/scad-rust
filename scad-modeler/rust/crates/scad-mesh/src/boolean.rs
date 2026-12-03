//! Solid mesh intersection through the pinned Manifold engine.

use crate::Mesh;
use manifold3d::{CsgError, Manifold, OpType};

#[allow(clippy::cast_possible_truncation)]
fn as_manifold(mesh: &Mesh) -> Result<Manifold, CsgError> {
    if mesh
        .faces
        .iter()
        .flatten()
        .any(|&index| index as usize >= mesh.vertices.len())
    {
        return Err(CsgError::InvalidInput(
            "triangle vertex index out of bounds".into(),
        ));
    }
    // Trimesh's Manifold backend passes f32 coordinates across the API.
    let vertices: Vec<_> = mesh
        .vertices
        .iter()
        .flatten()
        .map(|&value| value as f32)
        .collect();
    if vertices.iter().any(|value| !value.is_finite()) || !mesh.topology().is_volume {
        return Err(CsgError::InvalidInput("Not all meshes are volumes!".into()));
    }
    let indices: Vec<_> = mesh.faces.iter().flatten().copied().collect();
    Manifold::from_mesh_f32(&vertices, 3, &indices)
}

/// Intersect two watertight volumes. Face contact can produce a zero-volume
/// surface, while separated solids produce an empty mesh.
pub fn intersection(left: &Mesh, right: &Mesh) -> Result<Mesh, CsgError> {
    let a = as_manifold(left)?;
    let b = as_manifold(right)?;
    let result = a.boolean(&b, OpType::Intersect);
    result.status()?;
    let (positions, stride, triangles) = result.to_mesh_f32();
    if positions.is_empty() {
        return Ok(Mesh::default());
    }
    let vertices = positions
        .chunks_exact(stride)
        .map(|point| {
            [
                f64::from(point[0]),
                f64::from(point[1]),
                f64::from(point[2]),
            ]
        })
        .collect();
    let faces = triangles.as_chunks::<3>().0.to_vec();
    Ok(Mesh { vertices, faces })
}
