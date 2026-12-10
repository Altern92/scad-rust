//! Signed point-to-surface deviation after scan-to-nominal registration.
use crate::metrology::{icp::Transform, scan::PointCloud};
use scad_mesh::{
    Mesh,
    query::{QueryMesh, QueryPose},
};

#[derive(Clone, Debug, PartialEq)]
pub struct DeviationPoint {
    pub point: [f64; 3],
    pub deviation_mm: Option<f64>,
    pub face_id: Option<usize>,
    pub flagged: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DeviationStats {
    pub matched: usize,
    pub unmatched: usize,
    pub mean_mm: Option<f64>,
    pub std_mm: Option<f64>,
    pub min_mm: Option<f64>,
    pub max_mm: Option<f64>,
    pub percentiles_mm: [Option<f64>; 5],
    pub uncovered_area_mm2: f64,
    pub uncovered_percent: f64,
    pub clusters: Vec<FlaggedCluster>,
    pub points: Vec<DeviationPoint>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FlaggedCluster {
    pub point_count: usize,
    pub area_mm2: f64,
    pub peak_deviation_mm: f64,
}
#[allow(clippy::cast_possible_truncation)]
pub fn analyze(
    scan: &PointCloud,
    mesh: &Mesh,
    transform: Transform,
    max_match: f64,
    tolerance: f64,
    sampling_radius: f64,
) -> Result<DeviationStats, String> {
    if !max_match.is_finite()
        || max_match <= 0.
        || !tolerance.is_finite()
        || tolerance < 0.
        || !sampling_radius.is_finite()
        || sampling_radius <= 0.
    {
        return Err("max-match and sampling-radius must be positive finite values; tolerance must be nonnegative".into());
    }
    let query = QueryMesh::new(mesh).map_err(|e| e.to_string())?;
    let pose = QueryPose::identity();
    let mut pts = Vec::with_capacity(scan.points.len());
    let mut values = Vec::new();
    let mut covered = vec![false; mesh.faces.len()];
    for raw in &scan.points {
        let p = transform.apply(*raw);
        let hit = query
            .closest_point(&pose, p, false, Some(max_match))
            .map_err(|e| e.to_string())?;
        if let Some(hit) = hit {
            let face = hit.face_index;
            let f = mesh
                .faces
                .get(face)
                .ok_or("nearest face index out of bounds")?;
            let a = mesh.vertices[f[0] as usize];
            let b = mesh.vertices[f[1] as usize];
            let c = mesh.vertices[f[2] as usize];
            let u = sub(b, a);
            let v = sub(c, a);
            let n = cross(u, v);
            let nlen = norm(n);
            if nlen == 0. {
                return Err("nominal mesh contains a degenerate triangle".into());
            }
            let delta = sub(p, hit.point);
            let signed = dot(delta, n) / nlen;
            // Coverage is based on actual proximity; only the matched face is covered.
            if norm(delta) <= sampling_radius {
                covered[face] = true;
            }
            values.push(signed);
            pts.push(DeviationPoint {
                point: p,
                deviation_mm: Some(signed),
                face_id: Some(face),
                flagged: signed.abs() > tolerance,
            });
        } else {
            pts.push(DeviationPoint {
                point: p,
                deviation_mm: None,
                face_id: None,
                flagged: false,
            });
        }
    }
    let matched = values.len();
    let mean = (!values.is_empty()).then(|| values.iter().sum::<f64>() / matched as f64);
    let std =
        mean.map(|m| (values.iter().map(|x| (x - m).powi(2)).sum::<f64>() / matched as f64).sqrt());
    values.sort_by(f64::total_cmp);
    let pct = [0.01, 0.05, 0.50, 0.95, 0.99];
    let percentiles: [Option<f64>; 5] = std::array::from_fn(|i| {
        if values.is_empty() {
            None
        } else {
            Some(values[((values.len() - 1) as f64 * pct[i]).round() as usize])
        }
    });
    let min = values.first().copied();
    let max = values.last().copied();
    let mut uncovered = 0.;
    let mut total = 0.;
    for (i, f) in mesh.faces.iter().enumerate() {
        let a = mesh.vertices[f[0] as usize];
        let b = mesh.vertices[f[1] as usize];
        let c = mesh.vertices[f[2] as usize];
        let area = norm(cross(sub(b, a), sub(c, a))) * 0.5;
        total += area;
        if !covered[i] {
            uncovered += area;
        }
    }
    let mut adjacency = vec![Vec::new(); mesh.faces.len()];
    let mut edges = std::collections::HashMap::<(u32, u32), usize>::new();
    for (index, face) in mesh.faces.iter().enumerate() {
        for (a, b) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
            let edge = (a.min(b), a.max(b));
            if let Some(other) = edges.insert(edge, index) {
                adjacency[index].push(other);
                adjacency[other].push(index);
            }
        }
    }
    let mut flagged_faces = vec![false; mesh.faces.len()];
    let mut counts = vec![0usize; mesh.faces.len()];
    let mut peaks = vec![0.0f64; mesh.faces.len()];
    for point in &pts {
        if point.flagged
            && let (Some(face), Some(deviation)) = (point.face_id, point.deviation_mm)
        {
            flagged_faces[face] = true;
            counts[face] += 1;
            peaks[face] = peaks[face].max(deviation.abs());
        }
    }
    let mut seen = vec![false; mesh.faces.len()];
    let mut clusters = Vec::new();
    for start in 0..mesh.faces.len() {
        if !flagged_faces[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let (mut point_count, mut area_mm2, mut peak_deviation_mm) = (0, 0.0, 0.0f64);
        while let Some(face_index) = stack.pop() {
            point_count += counts[face_index];
            peak_deviation_mm = peak_deviation_mm.max(peaks[face_index]);
            let f = mesh.faces[face_index];
            let a = mesh.vertices[f[0] as usize];
            let b = mesh.vertices[f[1] as usize];
            let c = mesh.vertices[f[2] as usize];
            area_mm2 += norm(cross(sub(b, a), sub(c, a))) * 0.5;
            for &next in &adjacency[face_index] {
                if flagged_faces[next] && !seen[next] {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        clusters.push(FlaggedCluster {
            point_count,
            area_mm2,
            peak_deviation_mm,
        });
    }
    Ok(DeviationStats {
        matched,
        unmatched: scan.points.len() - matched,
        mean_mm: mean,
        std_mm: std,
        min_mm: min,
        max_mm: max,
        percentiles_mm: percentiles,
        uncovered_area_mm2: uncovered,
        uncovered_percent: if total > 0. {
            100. * uncovered / total
        } else {
            0.
        },
        clusters,
        points: pts,
    })
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plane() -> Mesh {
        Mesh {
            vertices: vec![[0., 0., 0.], [10., 0., 0.], [0., 10., 0.]],
            faces: vec![[0, 1, 2]],
        }
    }
    #[test]
    fn signed_deviation_and_unmatched_are_measured_against_face() {
        let cloud = PointCloud {
            points: vec![[1., 1., 0.1], [1., 1., -0.1], [20., 20., 0.]],
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
        };
        let r = analyze(&cloud, &plane(), Transform::IDENTITY, 1., 0.05, 0.2).unwrap();
        assert_eq!((r.matched, r.unmatched), (2, 1));
        assert!((r.points[0].deviation_mm.unwrap() - 0.1).abs() < 1e-8);
        assert!((r.points[1].deviation_mm.unwrap() + 0.1).abs() < 1e-8);
        assert!(r.points[0].flagged);
        assert!(r.points[2].deviation_mm.is_none());
        assert_eq!(r.clusters.len(), 1);
        assert_eq!(r.clusters[0].point_count, 2);
        assert!((r.clusters[0].area_mm2 - 50.0).abs() < 1e-8);
    }
    #[test]
    fn invalid_match_limit_is_rejected() {
        let c = PointCloud {
            points: vec![[0., 0., 0.]],
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
        };
        assert!(analyze(&c, &plane(), Transform::IDENTITY, 0., 0.1, 1.).is_err());
    }
}
