//! Signed point-to-surface deviation after scan-to-nominal registration.
use crate::metrology::{
    icp::{self, Transform},
    scan::PointCloud,
};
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
    if is_closed(mesh) && signed_volume(mesh) < 0.0 {
        return Err("nominal mesh is inward-oriented (negative signed volume)".into());
    }
    let pose = QueryPose::identity();
    let corner_normals = icp::corner_normals(mesh);
    let mut pts = Vec::with_capacity(scan.points.len());
    let mut values = Vec::new();
    let mut matched_positions = Vec::new();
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
            let weights = icp::barycentric(a, b, c, hit.point);
            let smooth = corner_normals[face];
            let pseudo = unit(std::array::from_fn(|axis| {
                (0..3).map(|k| smooth[k][axis] * weights[k]).sum()
            }));
            let signed = norm(delta) * if dot(delta, pseudo) < 0.0 { -1.0 } else { 1.0 };
            matched_positions.push(p);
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
            Some(
                values[((values.len() as f64 * pct[i]).ceil() as usize)
                    .saturating_sub(1)
                    .min(values.len() - 1)],
            )
        }
    });
    let min = values.first().copied();
    let max = values.last().copied();
    let mut scan_grid = std::collections::HashMap::<(i64, i64, i64), Vec<[f64; 3]>>::new();
    for p in &matched_positions {
        let key = grid_key(*p, sampling_radius);
        scan_grid.entry(key).or_default().push(*p);
    }
    let mut uncovered_samples = 0usize;
    let mut sample_count = 0usize;
    let mut uncovered = 0.0;
    let mut total = 0.;
    for f in &mesh.faces {
        let a = mesh.vertices[f[0] as usize];
        let b = mesh.vertices[f[1] as usize];
        let c = mesh.vertices[f[2] as usize];
        let area = norm(cross(sub(b, a), sub(c, a))) * 0.5;
        total += area;
        let subdivisions = (area.sqrt() / sampling_radius).ceil().max(1.0) as usize;
        let per_sample = area / (subdivisions * subdivisions) as f64;
        for i in 0..subdivisions {
            for j in 0..(subdivisions - i) {
                let u = (i as f64 + 1.0 / 3.0) / subdivisions as f64;
                let v = (j as f64 + 1.0 / 3.0) / subdivisions as f64;
                let q =
                    std::array::from_fn(|axis| a[axis] * (1.0 - u - v) + b[axis] * u + c[axis] * v);
                sample_count += 1;
                if !grid_has_nearby(&scan_grid, q, sampling_radius) {
                    uncovered_samples += 1;
                    uncovered += per_sample;
                }
            }
        }
    }
    let _ = (sample_count, uncovered_samples);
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
fn is_closed(mesh: &Mesh) -> bool {
    let mut edges = std::collections::HashMap::<(u32, u32), usize>::new();
    for f in &mesh.faces {
        for (a, b) in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    !edges.is_empty() && edges.values().all(|count| *count == 2)
}
#[allow(clippy::cast_possible_truncation)]
fn grid_key(p: [f64; 3], cell: f64) -> (i64, i64, i64) {
    (
        (p[0] / cell).floor() as i64,
        (p[1] / cell).floor() as i64,
        (p[2] / cell).floor() as i64,
    )
}
fn grid_has_nearby(
    grid: &std::collections::HashMap<(i64, i64, i64), Vec<[f64; 3]>>,
    q: [f64; 3],
    radius: f64,
) -> bool {
    let (x, y, z) = grid_key(q, radius);
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if let Some(points) = grid.get(&(x + dx, y + dy, z + dz))
                    && points.iter().any(|p| norm(sub(*p, q)) <= radius)
                {
                    return true;
                }
            }
        }
    }
    false
}
fn signed_volume(mesh: &Mesh) -> f64 {
    mesh.faces
        .iter()
        .map(|f| {
            let [a, b, c] = f.map(|i| mesh.vertices[i as usize]);
            dot(a, cross(b, c)) / 6.0
        })
        .sum()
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
fn unit(a: [f64; 3]) -> [f64; 3] {
    let n = norm(a);
    if n > 0.0 { a.map(|x| x / n) } else { [0.0; 3] }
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

    #[test]
    fn signed_magnitude_is_euclidean_at_a_sharp_edge() {
        let cube = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [10., 0., 0.],
                [10., 10., 0.],
                [0., 10., 0.],
                [0., 0., 10.],
                [10., 0., 10.],
                [10., 10., 10.],
                [0., 10., 10.],
            ],
            faces: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        };
        let cloud = PointCloud {
            points: vec![[10.1, 10.1, 5.]],
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
        };
        let result = analyze(&cloud, &cube, Transform::IDENTITY, 1., 1., 0.1).unwrap();
        assert!((result.points[0].deviation_mm.unwrap() - 0.141421356).abs() < 1e-6);
    }

    #[test]
    fn closed_inward_oriented_nominal_is_rejected() {
        let mut cube = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [10., 0., 0.],
                [10., 10., 0.],
                [0., 10., 0.],
                [0., 0., 10.],
                [10., 0., 10.],
                [10., 10., 10.],
                [0., 10., 10.],
            ],
            faces: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        };
        for face in &mut cube.faces {
            face.swap(1, 2);
        }
        let cloud = PointCloud {
            points: vec![[5., 5., 10.1]],
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
        };
        let error = analyze(&cloud, &cube, Transform::IDENTITY, 1., 0.1, 1.).unwrap_err();
        assert!(error.contains("inward-oriented"));
    }
}
