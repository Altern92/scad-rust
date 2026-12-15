//! Boolean operations backed by the optional pure Rust manifold-rust engine.
use crate::Mesh;
use manifold_rust::{
    linalg::{Mat3x4, Vec3},
    manifold::Manifold,
    types::{Error, MeshGL64, OpType},
};
use manifold3d::CsgError;

pub struct PreparedSolid {
    manifold: Manifold,
    is_volume: bool,
}

impl PreparedSolid {
    pub fn new(mesh: &Mesh) -> Result<Self, CsgError> {
        validate_indices(mesh)?;
        Self::with_volume(mesh, mesh.topology().is_volume)
    }
    pub fn with_volume(mesh: &Mesh, is_volume: bool) -> Result<Self, CsgError> {
        let manifold = as_manifold(mesh, is_volume)?;
        Ok(Self {
            manifold,
            is_volume,
        })
    }
    pub fn is_volume(&self) -> bool {
        self.is_volume
    }
    pub fn transformed(&self, transform: &[f64; 12]) -> Self {
        let t = Mat3x4::from_cols(
            Vec3::new(transform[0], transform[1], transform[2]),
            Vec3::new(transform[3], transform[4], transform[5]),
            Vec3::new(transform[6], transform[7], transform[8]),
            Vec3::new(transform[9], transform[10], transform[11]),
        );
        Self {
            manifold: self.manifold.transform(&t),
            is_volume: self.is_volume,
        }
    }
}

fn map_status(status: Error) -> Result<(), CsgError> {
    if status == Error::NoError {
        Ok(())
    } else {
        Err(CsgError::InvalidInput(format!(
            "manifold-rust status: {status:?}"
        )))
    }
}

fn validate_indices(mesh: &Mesh) -> Result<(), CsgError> {
    if mesh
        .faces
        .iter()
        .flatten()
        .any(|&i| i as usize >= mesh.vertices.len())
    {
        Err(CsgError::InvalidInput(
            "triangle vertex index out of bounds".into(),
        ))
    } else {
        Ok(())
    }
}

fn as_manifold(mesh: &Mesh, is_volume: bool) -> Result<Manifold, CsgError> {
    validate_indices(mesh)?;
    if mesh
        .faces
        .iter()
        .flatten()
        .any(|&i| i as usize >= mesh.vertices.len())
    {
        return Err(CsgError::InvalidInput(
            "triangle vertex index out of bounds".into(),
        ));
    }
    if mesh.vertices.iter().flatten().any(|v| !v.is_finite()) {
        return Err(CsgError::InvalidInput("mesh has non-finite vertex".into()));
    }
    if !is_volume && mesh.topology().is_watertight {
        return Err(CsgError::InvalidInput("Not all meshes are volumes!".into()));
    }
    let mut gl = MeshGL64 {
        num_prop: 3,
        ..MeshGL64::default()
    };
    gl.vert_properties = mesh.vertices.iter().flatten().copied().collect();
    gl.tri_verts = mesh.faces.iter().flatten().map(|&i| u64::from(i)).collect();
    // Let manifold-rust classify open meshes so its NotClosed status is
    // preserved at the checker boundary instead of being replaced here.
    let manifold = if is_volume {
        Manifold::from_mesh_gl64(&gl)
    } else {
        Manifold::from_mesh_gl64_robust(&gl)
    };
    map_status(manifold.status())?;
    Ok(manifold)
}

fn output(manifold: Manifold) -> Result<Mesh, CsgError> {
    map_status(manifold.status())?;
    let gl = manifold.get_mesh_gl64(-1);
    if gl.num_prop < 3 {
        return Ok(Mesh::default());
    }
    let stride = usize::try_from(gl.num_prop)
        .map_err(|_| CsgError::InvalidInput("invalid output stride".into()))?;
    let vertices = gl
        .vert_properties
        .chunks_exact(stride)
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    let faces = gl
        .tri_verts
        .as_chunks::<3>()
        .0
        .iter()
        .map(|f| {
            let a = u32::try_from(f[0])
                .map_err(|_| CsgError::InvalidInput("output index overflow".into()))?;
            let b = u32::try_from(f[1])
                .map_err(|_| CsgError::InvalidInput("output index overflow".into()))?;
            let c = u32::try_from(f[2])
                .map_err(|_| CsgError::InvalidInput("output index overflow".into()))?;
            Ok([a, b, c])
        })
        .collect::<Result<_, CsgError>>()?;
    Ok(Mesh { vertices, faces })
}

pub fn intersection(left: &Mesh, right: &Mesh) -> Result<Mesh, CsgError> {
    intersection_prepared(&PreparedSolid::new(left)?, &PreparedSolid::new(right)?)
}
pub fn intersection_prepared(
    left: &PreparedSolid,
    right: &PreparedSolid,
) -> Result<Mesh, CsgError> {
    output(left.manifold.boolean(&right.manifold, OpType::Intersect))
}
pub fn difference(left: &Mesh, right: &Mesh) -> Result<Mesh, CsgError> {
    let a = PreparedSolid::new(left)?;
    let b = PreparedSolid::new(right)?;
    output(a.manifold.difference(&b.manifold))
}
pub fn union(left: &Mesh, right: &Mesh) -> Result<Mesh, CsgError> {
    let a = PreparedSolid::new(left)?;
    let b = PreparedSolid::new(right)?;
    output(a.manifold.union(&b.manifold))
}
pub fn symmetric_difference_volume(
    left: &PreparedSolid,
    left_volume: f64,
    right: &PreparedSolid,
    right_volume: f64,
) -> Result<f64, CsgError> {
    let common = intersection_prepared(left, right)?.metrics().volume.abs();
    Ok(left_volume.abs() + right_volume.abs() - 2.0 * common)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_non_success_engine_status_is_an_error() {
        for status in [
            Error::NotClosed,
            Error::Cancelled,
            Error::NotManifold,
            Error::InvalidConstruction,
        ] {
            assert!(map_status(status).is_err(), "{status:?}");
        }
        assert!(map_status(Error::NoError).is_ok());
    }
    fn tetra(x: f64) -> Mesh {
        Mesh {
            vertices: vec![
                [x, 0.0, 0.0],
                [x + 2.0, 0.0, 0.0],
                [x, 2.0, 0.0],
                [x, 0.0, 2.0],
            ],
            faces: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        }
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
}
