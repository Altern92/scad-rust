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
    let vertices: Vec<_> = mesh.vertices.iter().flatten().copied().collect();
    if vertices.iter().any(|value| !value.is_finite()) {
        return Err(CsgError::InvalidInput("Not all meshes are volumes!".into()));
    }
    let indices: Vec<_> = mesh
        .faces
        .iter()
        .flatten()
        .copied()
        .map(u64::from)
        .collect();
    Manifold::from_mesh_f64(&vertices, 3, &indices)
}

fn from_manifold(manifold: &Manifold) -> Result<Mesh, CsgError> {
    let (positions, stride, triangles) = manifold.to_mesh_f64();
    if positions.is_empty() {
        // An empty result (e.g. face contact) can report stride 0; chunks_exact(0) would panic.
        return Ok(Mesh::default());
    }
    let vertices = positions
        .chunks_exact(stride)
        .map(|point| [point[0], point[1], point[2]])
        .collect();
    let mut faces = Vec::with_capacity(triangles.len() / 3);
    for triangle in triangles.as_chunks::<3>().0 {
        faces.push([
            u32::try_from(triangle[0])
                .map_err(|_| CsgError::InvalidInput("vertex index exceeds mesh limit".into()))?,
            u32::try_from(triangle[1])
                .map_err(|_| CsgError::InvalidInput("vertex index exceeds mesh limit".into()))?,
            u32::try_from(triangle[2])
                .map_err(|_| CsgError::InvalidInput("vertex index exceeds mesh limit".into()))?,
        ]);
    }
    Ok(Mesh { vertices, faces })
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
    from_manifold(&result)
}

/// Volume of A xor B as |A| + |B| - 2|A ∩ B|; zero for identical solids. The volumes are the
/// callers' already-measured magnitudes of the meshes behind `left` and `right`.
pub fn symmetric_difference_volume(
    left: &PreparedSolid,
    left_volume: f64,
    right: &PreparedSolid,
    right_volume: f64,
) -> Result<f64, CsgError> {
    let common = intersection_prepared(left, right)?.metrics().volume.abs();
    Ok(left_volume.abs() + right_volume.abs() - 2.0 * common)
}

/// Subtract the right watertight volume from the left.
pub fn difference(left: &Mesh, right: &Mesh) -> Result<Mesh, CsgError> {
    let a = PreparedSolid::new(left)?;
    let b = PreparedSolid::new(right)?;
    let result = a.manifold.boolean(&b.manifold, OpType::Subtract);
    result.status()?;
    from_manifold(&result)
}

/// Union two watertight volumes.
pub fn union(left: &Mesh, right: &Mesh) -> Result<Mesh, CsgError> {
    let a = PreparedSolid::new(left)?;
    let b = PreparedSolid::new(right)?;
    let result = a.manifold.boolean(&b.manifold, OpType::Add);
    result.status()?;
    from_manifold(&result)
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

    fn cube(x0: f64, x1: f64) -> Mesh {
        Mesh {
            vertices: vec![
                [x0, 0.0, 0.0],
                [x1, 0.0, 0.0],
                [x1, 1.0, 0.0],
                [x0, 1.0, 0.0],
                [x0, 0.0, 1.0],
                [x1, 0.0, 1.0],
                [x1, 1.0, 1.0],
                [x0, 1.0, 1.0],
            ],
            faces: vec![
                [0, 2, 1],
                [0, 3, 2], // bottom
                [4, 5, 6],
                [4, 6, 7], // top
                [0, 1, 5],
                [0, 5, 4], // front
                [1, 2, 6],
                [1, 6, 5], // right
                [2, 3, 7],
                [2, 7, 6], // back
                [3, 0, 4],
                [3, 4, 7], // left
            ],
        }
    }

    #[test]
    fn far_origin_submillimeter_overlap_is_preserved_in_f64() {
        let left = cube(100_000.0, 100_001.0);
        let right = cube(100_000.999, 100_001.999);
        let overlap = intersection(&left, &right).unwrap().metrics().volume;
        assert!((overlap - 0.001).abs() < 1e-9, "{overlap}");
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

    /// Closed surface of a set of 2 mm voxels on a 5x5x5 grid (shared vertices, no T-junctions).
    fn voxels(filled: impl Fn([usize; 3]) -> bool) -> Mesh {
        let inside = |v: [i64; 3]| {
            v.iter().all(|&c| (0..5).contains(&c))
                && filled(v.map(|c| usize::try_from(c).unwrap_or(0)))
        };
        let mut mesh = Mesh::default();
        let mut index = std::collections::HashMap::new();
        let mut vertex = |p: [i64; 3], mesh: &mut Mesh| {
            *index.entry(p).or_insert_with(|| {
                mesh.vertices.push(p.map(|c| 2.0 * c as f64));
                u32::try_from(mesh.vertices.len() - 1).unwrap_or(0)
            })
        };
        for x in 0..5 {
            for y in 0..5 {
                for z in 0..5 {
                    let v = [x, y, z];
                    if !inside(v) {
                        continue;
                    }
                    for axis in 0..3 {
                        for side in [0, 1] {
                            let mut n = v;
                            n[axis] += if side == 1 { 1 } else { -1 };
                            if inside(n) {
                                continue;
                            }
                            let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
                            let corner = |du: i64, dw: i64| {
                                let mut p = v;
                                p[axis] += side;
                                p[u] += du;
                                p[w] += dw;
                                p
                            };
                            let q = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)]
                                .map(|p| vertex(p, &mut mesh));
                            let (a, b) = if side == 1 { (1, 3) } else { (3, 1) };
                            mesh.faces.push([q[0], q[a], q[2]]);
                            mesh.faces.push([q[0], q[2], q[b]]);
                        }
                    }
                }
            }
        }
        mesh
    }

    #[test]
    fn union_and_difference_return_measured_meshes() {
        let a = tetra(0.0);
        let b = tetra(0.25);
        let joined = union(&a, &b).unwrap();
        let cut = difference(&a, &b).unwrap();
        assert!(joined.metrics().volume >= a.metrics().volume);
        assert!(cut.metrics().volume < a.metrics().volume);
    }

    #[test]
    fn symmetric_difference_of_cubes_notched_at_different_corners_is_16_mm3() {
        // Same bbox and volume (992 mm^3); the 8 mm^3 notches sit at opposite corners.
        let a = voxels(|v| v != [0, 0, 0]);
        let b = voxels(|v| v != [4, 4, 4]);
        let (va, vb) = (a.metrics().volume, b.metrics().volume);
        assert!(
            (va - 992.0).abs() < 1e-9 && (vb - 992.0).abs() < 1e-9,
            "{va} {vb}"
        );
        let (pa, pb) = (
            PreparedSolid::new(&a).unwrap(),
            PreparedSolid::new(&b).unwrap(),
        );
        let diff = symmetric_difference_volume(&pa, va, &pb, vb).unwrap();
        assert!((diff - 16.0).abs() < 1e-3, "{diff}");
        let same = symmetric_difference_volume(&pa, va, &pa, va).unwrap();
        assert!(same.abs() < 1e-3, "{same}");
    }

    #[test]
    fn formula_col_003_negative_equal_volumes_but_moved_notch_is_not_zero() {
        // A volume-only comparison (|V_A - V_B|) would read 0 here; the intersection term must not.
        let a = voxels(|v| v != [0, 0, 0]);
        let b = voxels(|v| v != [4, 4, 4]);
        let (va, vb) = (a.metrics().volume, b.metrics().volume);
        assert!((va - vb).abs() < 1e-9);
        let (pa, pb) = (
            PreparedSolid::new(&a).unwrap(),
            PreparedSolid::new(&b).unwrap(),
        );
        assert!(symmetric_difference_volume(&pa, va, &pb, vb).unwrap() > 8.0);
    }
}
