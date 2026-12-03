use super::p38_overhang::{region_area_center, regions};
use super::{Face, Point, dot, scale, sub};
use scad_mesh::{
    Mesh,
    query::{QueryMesh, QueryPose},
};

const STAIR_FLAT_DEG: f64 = 0.5;
const STAIR_DEG: f64 = 20.0;
const SUPPORT_SAMPLE_CAP: usize = 3000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StairStep {
    pub area: f64,
    pub angle: f64,
    pub cusp: f64,
    pub step: f64,
    pub center: Point,
}

/// Return connected shallow, up-facing face regions and their layer geometry.
pub(super) fn stair_steps(mesh: &Mesh, faces: &[Face], up: Point, layer: f64) -> Vec<StairStep> {
    let angles: Vec<f64> = faces
        .iter()
        .map(|face| dot(face.normal, up).clamp(-1.0, 1.0).acos().to_degrees())
        .collect();
    let mask: Vec<bool> = angles
        .iter()
        .map(|angle| *angle > STAIR_FLAT_DEG && *angle < STAIR_DEG)
        .collect();

    let mut result: Vec<StairStep> = regions(mesh, &mask)
        .into_iter()
        .filter_map(|indices| {
            let (area, center) = region_area_center(faces, &indices);
            if area == 0.0 {
                return None;
            }
            let angle = indices
                .iter()
                .map(|&index| angles[index] * faces[index].area)
                .sum::<f64>()
                / area;
            let radians = angle.to_radians();
            Some(StairStep {
                area,
                angle,
                cusp: layer * radians.cos(),
                step: layer / radians.tan(),
                center,
            })
        })
        .collect();
    result.sort_by(|a, b| b.area.total_cmp(&a.area));
    result
}

/// Estimate support volume below selected overhang faces using centroid rays.
pub(super) fn support_volume(
    mesh: &Mesh,
    faces: &[Face],
    kept: &[usize],
    up: Point,
    query: &QueryMesh,
) -> Result<f64, String> {
    if kept.is_empty() {
        return Ok(0.0);
    }

    let mut indices = kept.to_vec();
    let mut projected: Vec<f64> = indices
        .iter()
        .map(|&index| faces[index].area * dot(faces[index].normal, scale(up, -1.0)))
        .collect();
    let mut scale_back = 1.0;
    if indices.len() > SUPPORT_SAMPLE_CAP {
        let selection =
            scad_mesh::sampling::sample_face_indices_seed_zero(indices.len(), SUPPORT_SAMPLE_CAP);
        let selected_projection = selection.iter().map(|&i| projected[i]).sum::<f64>();
        let all_projection = projected.iter().sum::<f64>();
        scale_back = all_projection / selected_projection;
        indices = selection.iter().map(|&i| indices[i]).collect();
        projected = selection.iter().map(|&i| projected[i]).collect();
    }

    let floor = mesh
        .vertices
        .iter()
        .map(|&vertex| dot(vertex, up))
        .fold(f64::INFINITY, f64::min);
    let mut volume = 0.0;
    for (index, projected_area) in indices.into_iter().zip(projected) {
        let face = faces[index];
        let origin = sub(face.center, scale(up, 1e-3));
        let origin_height = dot(origin, up);
        let mut drop = origin_height - floor;
        if let Some(hit) = query
            .cast_ray(&QueryPose::IDENTITY, origin, scale(up, -1.0), drop.max(0.0))
            .map_err(|error| error.to_string())?
        {
            drop = drop.min(origin_height - dot(hit.point, up));
        }
        volume += projected_area * drop.max(0.0);
    }
    Ok(volume * scale_back)
}
