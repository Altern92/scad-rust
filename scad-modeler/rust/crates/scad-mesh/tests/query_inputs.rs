#![allow(clippy::unwrap_used, clippy::expect_used)]

use scad_mesh::{
    Mesh,
    query::{QueryError, QueryMesh, QueryPose},
};

fn triangle() -> Mesh {
    Mesh {
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        faces: vec![[0, 1, 2]],
    }
}

#[test]
fn query_mesh_rejects_empty_nonfinite_and_invalid_meshes() {
    let empty = Mesh::default();
    assert!(matches!(QueryMesh::new(&empty), Err(QueryError::EmptyMesh)));

    let mut nonfinite = triangle();
    nonfinite.vertices[0][0] = f64::NAN;
    assert!(matches!(
        QueryMesh::new(&nonfinite),
        Err(QueryError::InvalidMesh(_))
    ));

    let mut invalid = triangle();
    invalid.faces[0][2] = 9;
    assert!(matches!(
        QueryMesh::new(&invalid),
        Err(QueryError::InvalidMesh(_))
    ));
}

#[test]
fn point_and_ray_queries_reject_invalid_limits_and_directions() {
    let mesh = QueryMesh::new(&triangle()).unwrap();
    let identity = QueryPose::IDENTITY;
    assert!(matches!(
        mesh.closest_point(&identity, [0.0, 0.0, 0.0], false, Some(-1.0)),
        Err(QueryError::InvalidInput(_))
    ));
    assert!(matches!(
        mesh.cast_ray(&identity, [0.0; 3], [0.0; 3], 10.0),
        Err(QueryError::InvalidInput(_))
    ));
    assert!(matches!(
        mesh.cast_ray(&identity, [0.0; 3], [1.0, 0.0, 0.0], f64::INFINITY),
        Err(QueryError::InvalidInput(_))
    ));
}
