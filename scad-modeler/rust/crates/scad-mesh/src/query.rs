//! Parry-backed spatial queries for triangle meshes.

use crate::{Mesh, Point};
use parry3d_f64::{
    math::{Pose, Vector},
    query::{self, PointQuery, Ray, RayCast},
    shape::TriMesh,
};
use std::{error::Error, fmt};

pub use parry3d_f64::math::Pose as QueryPose;
pub use parry3d_f64::math::{Rotation as QueryRotation, Vector as QueryVector};

#[derive(Debug)]
pub enum QueryError {
    EmptyMesh,
    InvalidMesh(String),
    InvalidInput(&'static str),
    InvalidResult(&'static str),
    Unsupported(String),
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyMesh => write!(f, "mesh has no triangles"),
            Self::InvalidMesh(message) => write!(f, "invalid mesh: {message}"),
            Self::InvalidInput(message) => write!(f, "invalid query input: {message}"),
            Self::InvalidResult(message) => write!(f, "invalid query result: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported mesh query: {message}"),
        }
    }
}

impl Error for QueryError {}

/// A reusable Parry BVH built from a welded `scad_mesh::Mesh`.
pub struct QueryMesh {
    shape: TriMesh,
}

impl QueryMesh {
    pub fn new(mesh: &Mesh) -> Result<Self, QueryError> {
        if mesh.faces.is_empty() {
            return Err(QueryError::EmptyMesh);
        }
        if mesh
            .vertices
            .iter()
            .any(|point| !point.iter().all(|value| value.is_finite()))
        {
            return Err(QueryError::InvalidMesh(
                "vertices must be finite".to_owned(),
            ));
        }
        if mesh
            .faces
            .iter()
            .flatten()
            .any(|index| *index as usize >= mesh.vertices.len())
        {
            return Err(QueryError::InvalidMesh(
                "face index is out of bounds".to_owned(),
            ));
        }
        let vertices = mesh
            .vertices
            .iter()
            .map(|point| Vector::new(point[0], point[1], point[2]))
            .collect();
        let shape = TriMesh::new(vertices, mesh.faces.clone())
            .map_err(|error| QueryError::InvalidMesh(error.to_string()))?;
        crate::geometry_stats::record_bvh();
        Ok(Self { shape })
    }

    /// Project a world-space point to the mesh surface. `max_distance` limits
    /// how far the projected point may be; `solid` returns the input point for
    /// points classified inside a closed mesh.
    pub fn closest_point(
        &self,
        pose: &Pose,
        point: Point,
        solid: bool,
        max_distance: Option<f64>,
    ) -> Result<Option<ClosestPoint>, QueryError> {
        if !point.iter().all(|value| value.is_finite()) {
            return Err(QueryError::InvalidInput("point must be finite"));
        }
        if max_distance.is_some_and(|value| !value.is_finite() || value < 0.0) {
            return Err(QueryError::InvalidInput(
                "max_distance must be finite and nonnegative",
            ));
        }
        let point = vector(point);
        let projected = match max_distance {
            Some(limit) => self
                .shape
                .project_point_with_max_dist(pose, point, solid, limit),
            None => Some(self.shape.project_point(pose, point, solid)),
        };
        Ok(projected.map(|projection| ClosestPoint {
            point: array(projection.point),
            is_inside: projection.is_inside,
            face_index: usize::try_from(projection.subshape).unwrap_or(usize::MAX),
        }))
    }

    /// Cast a normalized world-space ray and return its first surface hit.
    pub fn cast_ray(
        &self,
        pose: &Pose,
        origin: Point,
        direction: Point,
        max_distance: f64,
    ) -> Result<Option<RayHit>, QueryError> {
        if !origin.iter().all(|value| value.is_finite()) {
            return Err(QueryError::InvalidInput("ray origin must be finite"));
        }
        if !direction.iter().all(|value| value.is_finite()) {
            return Err(QueryError::InvalidInput("ray direction must be finite"));
        }
        if !max_distance.is_finite() || max_distance < 0.0 {
            return Err(QueryError::InvalidInput(
                "max_distance must be finite and nonnegative",
            ));
        }
        let direction = vector(direction);
        let norm = direction.length();
        if !norm.is_finite() || norm == 0.0 {
            return Err(QueryError::InvalidInput(
                "ray direction must have a finite, nonzero length",
            ));
        }
        let ray = Ray::new(vector(origin), direction / norm);
        Ok(self
            .shape
            .cast_ray_and_get_normal(pose, &ray, max_distance, false)
            .map(|hit| RayHit {
                distance: hit.time_of_impact,
                point: array(ray.point_at(hit.time_of_impact)),
                normal: array(hit.normal),
            }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClosestPoint {
    pub point: Point,
    pub is_inside: bool,
    /// Face index for a triangle-mesh query; identifies the Parry sub-shape.
    pub face_index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub distance: f64,
    pub point: Point,
    pub normal: Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub point1: Point,
    pub point2: Point,
    pub normal1: Point,
    pub normal2: Point,
    pub signed_distance: f64,
}

/// Return the nonnegative minimum separation, or zero for intersecting meshes.
pub fn distance(
    a: &QueryMesh,
    pose_a: &Pose,
    b: &QueryMesh,
    pose_b: &Pose,
) -> Result<f64, QueryError> {
    let result = query::distance(pose_a, &a.shape, pose_b, &b.shape)
        .map_err(|error| QueryError::Unsupported(error.to_string()))?;
    if !result.distance.is_finite() {
        return Err(QueryError::InvalidResult("distance must be finite"));
    }
    Ok(result.distance.max(0.0))
}

/// Test whether the two positioned triangle surfaces intersect.
pub fn intersects(
    a: &QueryMesh,
    pose_a: &Pose,
    b: &QueryMesh,
    pose_b: &Pose,
) -> Result<bool, QueryError> {
    query::intersection_test(pose_a, &a.shape, pose_b, &b.shape)
        .map(|result| result.intersecting)
        .map_err(|error| QueryError::Unsupported(error.to_string()))
}

/// Return a penetrating or predicted contact, if one exists within `prediction`.
pub fn contact(
    a: &QueryMesh,
    pose_a: &Pose,
    b: &QueryMesh,
    pose_b: &Pose,
    prediction: f64,
) -> Result<Option<Contact>, QueryError> {
    if !prediction.is_finite() || prediction < 0.0 {
        return Err(QueryError::InvalidInput(
            "contact prediction must be finite and nonnegative",
        ));
    }
    let result = query::contact(pose_a, &a.shape, pose_b, &b.shape, prediction)
        .map_err(|error| QueryError::Unsupported(error.to_string()))?;
    result
        .map(|value| {
            if !value.dist.is_finite() {
                return Err(QueryError::InvalidResult("contact distance must be finite"));
            }
            Ok(Contact {
                point1: array(value.point1),
                point2: array(value.point2),
                normal1: array(value.normal1),
                normal2: array(value.normal2),
                signed_distance: value.dist,
            })
        })
        .transpose()
}

fn vector(point: Point) -> Vector {
    Vector::new(point[0], point[1], point[2])
}

fn array(vector: Vector) -> Point {
    [vector.x, vector.y, vector.z]
}
