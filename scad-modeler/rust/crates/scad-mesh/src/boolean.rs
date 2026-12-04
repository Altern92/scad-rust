//! Solid mesh intersection through the pinned Manifold engine.

use crate::Mesh;
use manifold3d::{CsgError, Manifold, OpType};

/// A mesh converted to Manifold once for reuse in repeated boolean queries.
pub struct PreparedSolid {
    manifold: Manifold,
    is_volume: bool,
}

impl PreparedSolid {
    pub fn new(mesh: &Mesh) -> Result<Self, CsgError> {
        validate_indices(mesh)?;
        Self::with_volume(mesh, mesh.topology().is_volume)
    }

    /// Prepare a mesh using a topology result already computed by the caller.
    pub fn with_volume(mesh: &Mesh, is_volume: bool) -> Result<Self, CsgError> {
        validate_indices(mesh)?;
        // Keep the flag explicit: callers that cache prepared solids can inspect
        // the classification without triggering another topology pass.
        let manifold = as_manifold_with_volume(mesh, is_volume)?;
        Ok(Self {
            manifold,
            is_volume,
        })
    }

    pub fn is_volume(&self) -> bool {
        self.is_volume
    }

    /// Return a lazily transformed copy while preserving this prepared solid.
    pub fn transformed(&self, transform: &[f64; 12]) -> Self {
        Self {
            manifold: self.manifold.transform(transform),
            is_volume: self.is_volume,
        }
    }
}

fn validate_indices(mesh: &Mesh) -> Result<(), CsgError> {
    if mesh
        .faces
        .iter()
        .flatten()
        .any(|&index| index as usize >= mesh.vertices.len())
    {
        Err(CsgError::InvalidInput(
            "triangle vertex index out of bounds".into(),
        ))
    } else {
        Ok(())
    }
}

// Manifold's vertex API is f32, so converting the f64 mesh coordinates is required.
#[allow(clippy::cast_possible_truncation)]
fn as_manifold_with_volume(mesh: &Mesh, is_volume: bool) -> Result<Manifold, CsgError> {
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
    if !is_volume {
        return Err(CsgError::InvalidInput("Not all meshes are volumes!".into()));
    }
    let vertices: Vec<_> = mesh
        .vertices
        .iter()
        .flatten()
        .map(|&value| value as f32)
        .collect();
    if vertices.iter().any(|value| !value.is_finite()) {
        return Err(CsgError::InvalidInput("Not all meshes are volumes!".into()));
    }
    let indices: Vec<_> = mesh.faces.iter().flatten().copied().collect();
    Manifold::from_mesh_f32(&vertices, 3, &indices)
}

/// Intersect two watertight volumes. Face contact can produce a zero-volume
/// surface, while separated solids produce an empty mesh.
pub fn intersection(left: &Mesh, right: &Mesh) -> Result<Mesh, CsgError> {
    let a = PreparedSolid::new(left)?;
    let b = PreparedSolid::new(right)?;
    intersection_prepared(&a, &b)
}

/// Intersect prepared volumes without rebuilding their Manifold handles.
pub fn intersection_prepared(
    left: &PreparedSolid,
    right: &PreparedSolid,
) -> Result<Mesh, CsgError> {
    let result = left.manifold.boolean(&right.manifold, OpType::Intersect);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn tetra(offset: f64) -> Mesh {
        Mesh {
            vertices: vec![
                [offset, 0.0, 0.0],
                [offset + 2.0, 0.0, 0.0],
                [offset, 2.0, 0.0],
                [offset, 0.0, 2.0],
            ],
            faces: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        }
    }

    #[test]
    fn prepared_intersection_matches_wrapper_for_overlapping_volumes() {
        let left = tetra(0.0);
        let right = tetra(0.25);
        let expected = intersection(&left, &right).unwrap();
        let prepared_left = PreparedSolid::new(&left).unwrap();
        let prepared_right = PreparedSolid::new(&right).unwrap();
        assert!(prepared_left.is_volume());
        assert!(prepared_right.is_volume());
        let actual = intersection_prepared(&prepared_left, &prepared_right).unwrap();
        assert!((actual.metrics().volume.abs() - expected.metrics().volume.abs()).abs() < 1e-8);
    }
}
