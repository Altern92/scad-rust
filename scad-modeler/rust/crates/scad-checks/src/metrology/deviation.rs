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
    pub orientation_warning: Option<String>,
    pub clusters: Vec<FlaggedCluster>,
    pub points: Vec<DeviationPoint>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FlaggedCluster {
    pub point_count: usize,
    pub area_mm2: f64,
    /// Signed extreme deviation; positive means material outside nominal.
    pub peak_deviation_mm: f64,
}

struct PseudoNormalIndex {
    face_normals: Vec<[f64; 3]>,
    edge_faces: std::collections::HashMap<(u32, u32), Vec<usize>>,
    vertex_corners: Vec<Vec<(usize, f64)>>,
}

impl PseudoNormalIndex {
    fn new(mesh: &Mesh) -> Self {
        let face_normals: Vec<_> = mesh
            .faces
            .iter()
            .map(|f| {
                let [a, b, c] = f.map(|i| mesh.vertices[i as usize]);
                unit(cross(sub(b, a), sub(c, a)))
            })
            .collect();
        let mut edge_faces = std::collections::HashMap::<(u32, u32), Vec<usize>>::new();
        let mut vertex_corners = vec![Vec::new(); mesh.vertices.len()];
        for (face_index, f) in mesh.faces.iter().enumerate() {
            for corner in 0..3 {
                let (oi, pi, qi) = (f[corner], f[(corner + 1) % 3], f[(corner + 2) % 3]);
                let [o, p, q] = [oi, pi, qi].map(|v| mesh.vertices[v as usize]);
                let angle = dot(unit(sub(p, o)), unit(sub(q, o)))
                    .clamp(-1.0, 1.0)
                    .acos();
                vertex_corners[f[corner] as usize].push((face_index, angle));
                let a = f[corner];
                let b = f[(corner + 1) % 3];
                edge_faces
                    .entry((a.min(b), a.max(b)))
                    .or_default()
                    .push(face_index);
            }
        }
        Self {
            face_normals,
            edge_faces,
            vertex_corners,
        }
    }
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
        || tolerance <= 0.
        || !sampling_radius.is_finite()
        || sampling_radius <= 0.
    {
        return Err("max-match and sampling-radius must be positive finite values; tolerance must be positive".into());
    }
    let query = QueryMesh::new(mesh).map_err(|e| e.to_string())?;
    if is_closed(mesh) && signed_volume(mesh) < 0.0 {
        return Err("nominal mesh is inward-oriented (negative signed volume)".into());
    }
    let pose = QueryPose::identity();
    let pseudo_normals = PseudoNormalIndex::new(mesh);
    let orientation_warning = (!is_closed(mesh)).then(|| {
        "nominal mesh is open; outward orientation cannot be checked, so signed deviations depend on face winding".to_owned()
    });
    let mut pts = Vec::with_capacity(scan.points.len());
    let mut values = Vec::new();
    let mut matched_positions = Vec::new();
    let mut matched_input_indices = Vec::new();
    for (input_index, raw) in scan.points.iter().enumerate() {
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
            let pseudo = feature_pseudo_normal(mesh, face, weights, &pseudo_normals);
            let signed = norm(delta) * if dot(delta, pseudo) < 0.0 { -1.0 } else { 1.0 };
            // Coverage asks whether nominal surface locations were sampled; project each
            // matched scan point to its nominal foot so a normal deviation is not a coverage hole.
            matched_positions.push(hit.point);
            matched_input_indices.push(input_index);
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
    let mut scan_grid = std::collections::HashMap::<(i64, i64, i64), Vec<(usize, [f64; 3])>>::new();
    let coverage_cell = sampling_radius;
    let mut scan_min = [f64::INFINITY; 3];
    let mut scan_max = [f64::NEG_INFINITY; 3];
    for (index, p) in matched_positions.iter().enumerate() {
        for axis in 0..3 {
            scan_min[axis] = scan_min[axis].min(p[axis]);
            scan_max[axis] = scan_max[axis].max(p[axis]);
        }
        let key = grid_key(*p, coverage_cell);
        scan_grid.entry(key).or_default().push((index, *p));
    }
    let mut uncovered = 0.0;
    let mut total = 0.;
    let mut represented_areas = vec![0.0; scan.points.len()];
    for f in &mesh.faces {
        let a = mesh.vertices[f[0] as usize];
        let b = mesh.vertices[f[1] as usize];
        let c = mesh.vertices[f[2] as usize];
        let area = norm(cross(sub(b, a), sub(c, a))) * 0.5;
        total += area;
        let edge = norm(sub(b, a)).max(norm(sub(c, b))).max(norm(sub(a, c)));
        let subdivisions = (edge / sampling_radius).ceil().max(1.0) as usize;
        let sample_count = subdivisions
            .checked_mul(subdivisions)
            .ok_or("sampling radius requests too many nominal coverage samples")?;
        let per_sample = area / sample_count as f64;
        for i in 0..subdivisions {
            for j in 0..subdivisions {
                // A stratified square mapped with sqrt(u) gives equal-area samples over a triangle.
                let root_u = ((i as f64 + 0.5) / subdivisions as f64).sqrt();
                let v = (j as f64 + 0.5) / subdivisions as f64;
                let wa = 1.0 - root_u;
                let wb = root_u * (1.0 - v);
                let wc = root_u * v;
                let q = std::array::from_fn(|axis| a[axis] * wa + b[axis] * wb + c[axis] * wc);
                if let Some(nearest) = grid_nearest(
                    &scan_grid,
                    q,
                    coverage_cell,
                    sampling_radius,
                    scan_min,
                    scan_max,
                ) {
                    represented_areas[matched_input_indices[nearest]] += per_sample;
                } else {
                    uncovered += per_sample;
                }
            }
        }
    }
    // Cluster scan samples, not nominal facets: tessellation density must not split a bump or
    // inflate its area. A spatial hash keeps single-linkage practical for large scans.
    let flagged: Vec<usize> = pts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.flagged.then_some(i))
        .collect();
    let cluster_radius = 2.0 * sampling_radius;
    let mut parent: Vec<usize> = (0..flagged.len()).collect();
    let mut rank = vec![0u8; flagged.len()];
    let mut grid = std::collections::HashMap::<(i64, i64, i64), Vec<usize>>::new();
    for (local, &point_index) in flagged.iter().enumerate() {
        let p = pts[point_index].point;
        let key = grid_key(p, cluster_radius);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(neighbors) = grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) {
                        for &other in neighbors {
                            let (Some(a), Some(b)) = (
                                pts[flagged[other]].deviation_mm,
                                pts[point_index].deviation_mm,
                            ) else {
                                continue;
                            };
                            if a.is_sign_positive() == b.is_sign_positive()
                                && norm(sub(p, pts[flagged[other]].point)) <= cluster_radius
                            {
                                union(&mut parent, &mut rank, local, other);
                            }
                        }
                    }
                }
            }
        }
        grid.entry(key).or_default().push(local);
    }
    let mut groups = std::collections::HashMap::<usize, FlaggedCluster>::new();
    for (local, &point_index) in flagged.iter().enumerate() {
        let root = find(&mut parent, local);
        let Some(deviation) = pts[point_index].deviation_mm else {
            continue;
        };
        let cluster = groups.entry(root).or_insert(FlaggedCluster {
            point_count: 0,
            area_mm2: 0.0,
            peak_deviation_mm: deviation,
        });
        cluster.point_count += 1;
        cluster.area_mm2 += represented_areas[point_index];
        if deviation.abs() > cluster.peak_deviation_mm.abs() {
            cluster.peak_deviation_mm = deviation;
        }
    }
    let mut clusters: Vec<_> = groups.into_values().collect();
    clusters.sort_by(|a, b| a.peak_deviation_mm.total_cmp(&b.peak_deviation_mm));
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
        orientation_warning,
        clusters,
        points: pts,
    })
}

fn feature_pseudo_normal(
    mesh: &Mesh,
    face_index: usize,
    weights: [f64; 3],
    index: &PseudoNormalIndex,
) -> [f64; 3] {
    let face = mesh.faces[face_index];
    let near_zero: Vec<usize> = weights
        .iter()
        .enumerate()
        .filter_map(|(i, weight)| (*weight <= 1e-8).then_some(i))
        .collect();
    if near_zero.is_empty() {
        return index.face_normals[face_index];
    }
    if near_zero.len() == 1 {
        // The zero-weight corner is opposite the edge containing the closest point.
        let edge = [face[(near_zero[0] + 1) % 3], face[(near_zero[0] + 2) % 3]];
        let edge_key = (edge[0].min(edge[1]), edge[0].max(edge[1]));
        let sum = index
            .edge_faces
            .get(&edge_key)
            .into_iter()
            .flatten()
            .map(|face| index.face_normals[*face])
            .fold([0.0; 3], |a, b| std::array::from_fn(|i| a[i] + b[i]));
        return unit(sum);
    }
    let vertex_corner = weights
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(i, _)| i);
    let vertex = face[vertex_corner];
    let mut sum = [0.0; 3];
    for (face, angle) in &index.vertex_corners[vertex as usize] {
        let n = index.face_normals[*face];
        for axis in 0..3 {
            sum[axis] += n[axis] * angle;
        }
    }
    unit(sum)
}

fn find(parent: &mut [usize], x: usize) -> usize {
    if parent[x] != x {
        parent[x] = find(parent, parent[x]);
    }
    parent[x]
}
fn union(parent: &mut [usize], rank: &mut [u8], a: usize, b: usize) {
    let (mut ra, mut rb) = (find(parent, a), find(parent, b));
    if ra == rb {
        return;
    }
    if rank[ra] < rank[rb] {
        std::mem::swap(&mut ra, &mut rb);
    }
    parent[rb] = ra;
    if rank[ra] == rank[rb] {
        rank[ra] = rank[ra].saturating_add(1);
    }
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
type ScanGrid = std::collections::HashMap<(i64, i64, i64), Vec<(usize, [f64; 3])>>;

fn grid_nearest(
    grid: &ScanGrid,
    q: [f64; 3],
    cell: f64,
    radius: f64,
    scan_min: [f64; 3],
    scan_max: [f64; 3],
) -> Option<usize> {
    if (0..3).any(|axis| q[axis] < scan_min[axis] - radius || q[axis] > scan_max[axis] + radius) {
        return None;
    }
    let (x, y, z) = grid_key(q, cell);
    let mut nearest: Option<(usize, f64)> = None;
    for dx in -2..=2 {
        for dy in -2..=2 {
            for dz in -2..=2 {
                if let Some(points) = grid.get(&(x + dx, y + dy, z + dz)) {
                    let cell_key = (x + dx, y + dy, z + dz);
                    let min = [cell_key.0 as f64, cell_key.1 as f64, cell_key.2 as f64]
                        .map(|coordinate| coordinate * cell);
                    let max = min.map(|coordinate| coordinate + cell);
                    let nearest_delta = std::array::from_fn(|axis| {
                        if q[axis] < min[axis] {
                            min[axis] - q[axis]
                        } else if q[axis] > max[axis] {
                            q[axis] - max[axis]
                        } else {
                            0.0
                        }
                    });
                    if norm(nearest_delta) > radius {
                        continue;
                    }
                    for (index, point) in points {
                        let distance = norm(sub(*point, q));
                        if distance <= radius && nearest.is_none_or(|(_, best)| distance < best) {
                            nearest = Some((*index, distance));
                        }
                    }
                }
            }
        }
    }
    nearest.map(|(index, _)| index)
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
            warnings: Vec::new(),
        };
        let r = analyze(&cloud, &plane(), Transform::IDENTITY, 1., 0.05, 0.2).unwrap();
        assert_eq!((r.matched, r.unmatched), (2, 1));
        assert!(
            r.orientation_warning
                .as_deref()
                .is_some_and(|warning| warning.contains("open"))
        );
        assert!((r.points[0].deviation_mm.unwrap() - 0.1).abs() < 1e-8);
        assert!((r.points[1].deviation_mm.unwrap() + 0.1).abs() < 1e-8);
        assert!(r.points[0].flagged);
        assert!(r.points[2].deviation_mm.is_none());
        assert_eq!(r.clusters.len(), 2, "opposite signs form separate clusters");
        assert!(r.clusters.iter().all(|c| c.point_count == 1));
        assert!(r.clusters.iter().all(|c| c.area_mm2 <= 50.0));
        assert!(r.clusters.iter().any(|c| c.peak_deviation_mm > 0.0));
        assert!(r.clusters.iter().any(|c| c.peak_deviation_mm < 0.0));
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
            warnings: Vec::new(),
        };
        assert!(analyze(&c, &plane(), Transform::IDENTITY, 0., 0.1, 1.).is_err());
        assert!(analyze(&c, &plane(), Transform::IDENTITY, 1., 0., 1.).is_err());
    }

    #[test]
    fn dense_coverage_cells_use_bounds_and_keep_the_radius_check() {
        let grid = std::collections::HashMap::from([(
            (0, 0, 0),
            (0..10_000)
                .map(|i| (i, [0.2 + i as f64 * 1e-8, 0.2, 0.0]))
                .collect::<Vec<_>>(),
        )]);
        assert!(
            grid_nearest(
                &grid,
                [0.5, 0.5, 0.0],
                0.5,
                1.0,
                [0.2, 0.2, 0.0],
                [0.3, 0.2, 0.0]
            )
            .is_some()
        );
        assert!(
            grid_nearest(
                &grid,
                [3.0, 0.5, 0.0],
                0.5,
                1.0,
                [0.2, 0.2, 0.0],
                [0.3, 0.2, 0.0]
            )
            .is_none()
        );
    }

    #[test]
    fn signed_magnitude_uses_face_edge_and_vertex_pseudo_normals() {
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
            points: vec![[10.1, 10.1, 5.], [10.1, 10.1, 10.1]],
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let result = analyze(&cloud, &cube, Transform::IDENTITY, 1., 1., 0.1).unwrap();
        assert!((result.points[0].deviation_mm.unwrap() - 0.141421356).abs() < 1e-6);
        assert!((result.points[1].deviation_mm.unwrap() - 0.173205081).abs() < 1e-6);
    }

    #[test]
    fn sharp_edge_sign_uses_shared_edge_pseudo_normal() {
        let wedge = Mesh {
            vertices: vec![
                [0.0, -1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.259, 0.0, -0.966],
                [-0.259, 0.0, -0.966],
            ],
            faces: vec![[1, 0, 2], [0, 1, 3]],
        };
        let direction = unit([-0.9, 0.0, 0.44]);
        let cloud = PointCloud {
            points: vec![
                direction.map(|v| v * 0.1),
                [-direction[0] * 0.1, 0.0, direction[2] * 0.1],
            ],
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let result = analyze(&cloud, &wedge, Transform::IDENTITY, 1.0, 0.01, 0.1).unwrap();
        assert!(
            result
                .points
                .iter()
                .all(|p| { p.deviation_mm.is_some_and(|deviation| deviation > 0.0) }),
            "deviations: {:?}; faces: {:?}",
            result
                .points
                .iter()
                .map(|p| p.deviation_mm)
                .collect::<Vec<_>>(),
            result.points.iter().map(|p| p.face_id).collect::<Vec<_>>()
        );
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
            warnings: Vec::new(),
        };
        let error = analyze(&cloud, &cube, Transform::IDENTITY, 1., 0.1, 1.).unwrap_err();
        assert!(error.contains("inward-oriented"));
    }

    fn plate_mesh(divisions: usize) -> Mesh {
        let mut vertices = Vec::new();
        for y in 0..=divisions {
            for x in 0..=divisions {
                vertices.push([
                    x as f64 * 10. / divisions as f64,
                    y as f64 * 10. / divisions as f64,
                    0.,
                ]);
            }
        }
        let row = divisions + 1;
        let mut faces = Vec::new();
        for y in 0..divisions {
            for x in 0..divisions {
                let a = u32::try_from(y * row + x).unwrap();
                let b = a + 1;
                let c = a + u32::try_from(row).unwrap();
                let d = c + 1;
                faces.extend([[a, b, d], [a, d, c]]);
            }
        }
        Mesh { vertices, faces }
    }

    fn flagged_plate_points(divisions: usize, patch: std::ops::Range<usize>) -> Vec<[f64; 3]> {
        let spacing = 10. / divisions as f64;
        let mut points = Vec::new();
        for y in 0..divisions {
            for x in 0..divisions {
                let z = if patch.contains(&x) && patch.contains(&y) {
                    0.1
                } else {
                    0.
                };
                points.push([(x as f64 + 0.5) * spacing, (y as f64 + 0.5) * spacing, z]);
            }
        }
        points
    }

    #[test]
    fn one_bump_is_one_scan_point_cluster_on_two_triangle_plate() {
        let scan = PointCloud {
            points: vec![
                [0.25, 0.25, 0.1],
                [0.75, 0.25, 0.1],
                [0.25, 0.75, 0.1],
                [0.75, 0.75, 0.1],
            ],
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let result = analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1., 0.05, 0.5).unwrap();
        assert_eq!(result.clusters.len(), 1);
        assert_eq!(result.clusters[0].point_count, 4);
        assert!(result.clusters[0].area_mm2 <= 50.0);
        assert!((result.clusters[0].peak_deviation_mm - 0.1).abs() < 1e-9);
    }

    #[test]
    fn one_bump_is_one_cluster_on_point_one_mm_tessellated_plate() {
        // 10 mm × 10 mm plate, triangulated at 0.1 mm, with a contiguous 1 mm² bump.
        let scan = PointCloud {
            points: flagged_plate_points(100, 40..50),
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let result = analyze(&scan, &plate_mesh(100), Transform::IDENTITY, 1., 0.05, 0.1).unwrap();
        assert_eq!(result.clusters.len(), 1);
        assert_eq!(result.clusters[0].point_count, 100);
        assert!(
            (result.clusters[0].area_mm2 - 1.).abs() < 1e-9,
            "{}",
            result.clusters[0].area_mm2
        );
        assert!((result.clusters[0].peak_deviation_mm - 0.1).abs() < 1e-9);
    }

    #[test]
    fn cluster_area_follows_nominal_sampling_and_connectivity_radius() {
        for divisions in [20, 40] {
            let width = divisions / 10;
            let scan = PointCloud {
                points: flagged_plate_points(divisions, (divisions / 2)..(divisions / 2 + width)),
                normals: None,
                source_format: "test",
                declared_count: None,
                rejected_non_finite: 0,
                invalid_e57_points: 0,
                warnings: Vec::new(),
            };
            let result =
                analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1.0, 0.05, 0.5).unwrap();
            assert_eq!(result.clusters.len(), 1);
            assert!(result.clusters[0].area_mm2 <= 1.5);
        }
    }

    #[test]
    fn duplicate_passes_at_scan_noise_scale_keep_nominal_cluster_area() {
        for offset in [0.001, 0.003, 0.010] {
            let mut points = flagged_plate_points(100, 40..50);
            for (index, point) in points.iter_mut().enumerate() {
                let x = index % 100;
                point[2] = if (20..70).contains(&x) && (40..60).contains(&(index / 100)) {
                    0.1
                } else {
                    0.0
                };
            }
            let mut second_pass = points.clone();
            for point in &mut second_pass {
                point[0] += offset;
            }
            points.extend(second_pass);
            let scan = PointCloud {
                points,
                normals: None,
                source_format: "test",
                declared_count: None,
                rejected_non_finite: 0,
                invalid_e57_points: 0,
                warnings: Vec::new(),
            };
            let result =
                analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1.0, 0.05, 0.1).unwrap();
            assert_eq!(result.clusters.len(), 1);
            assert_eq!(result.clusters[0].point_count, 2000);
            assert!(
                (7.0..=13.0).contains(&result.clusters[0].area_mm2),
                "offset {offset}: {}",
                result.clusters[0].area_mm2
            );
        }
    }

    #[test]
    fn jittered_scan_spacing_keeps_nominal_cluster_area() {
        for jitter in [0.02, 0.03] {
            let mut state = 0xabc_u32;
            let points = (0..100)
                .flat_map(|y| {
                    (0..100).map(move |x| {
                        let mut next = || {
                            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            (f64::from(state >> 8) / f64::from(1_u32 << 24) * 2.0 - 1.0) * jitter
                        };
                        let px = (x as f64 + 0.5) * 0.1 + next();
                        let py = (y as f64 + 0.5) * 0.1 + next();
                        [
                            px,
                            py,
                            if px > 2.0 && px < 7.0 && py > 4.0 && py < 6.0 {
                                0.1
                            } else {
                                0.0
                            },
                        ]
                    })
                })
                .collect();
            let scan = PointCloud {
                points,
                normals: None,
                source_format: "test",
                declared_count: None,
                rejected_non_finite: 0,
                invalid_e57_points: 0,
                warnings: Vec::new(),
            };
            let result =
                analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1.0, 0.05, 0.1).unwrap();
            assert_eq!(result.clusters.len(), 1, "jitter {jitter}");
            assert!(
                (7.0..=13.0).contains(&result.clusters[0].area_mm2),
                "jitter {jitter}: {}",
                result.clusters[0].area_mm2
            );
        }
    }

    #[test]
    fn separated_flagged_patches_remain_distinct_clusters() {
        // Gap 0.5 mm = 5·s (s = 0.1): fails if the linkage radius grows past 5·s.
        let mut points = Vec::new();
        for y in 0..100 {
            for x in 0..100 {
                let bump =
                    ((10..20).contains(&x) || (24..34).contains(&x)) && (40..50).contains(&y);
                points.push([
                    (x as f64 + 0.5) * 0.1,
                    (y as f64 + 0.5) * 0.1,
                    if bump { 0.1 } else { 0.0 },
                ]);
            }
        }
        let scan = PointCloud {
            points,
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let result = analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1.0, 0.05, 0.1).unwrap();
        assert_eq!(result.clusters.len(), 2);
        assert!(
            result
                .clusters
                .iter()
                .all(|cluster| (0.7..=1.3).contains(&cluster.area_mm2))
        );
    }

    #[test]
    fn random_scan_cluster_area_uses_local_density() {
        let mut state = 0x5eed_u32;
        let mut points = Vec::new();
        for _ in 0..10_000 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = f64::from(state >> 8) / f64::from(1_u32 << 24) * 10.0;
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let y = f64::from(state >> 8) / f64::from(1_u32 << 24) * 10.0;
            points.push([x, y, if x < 1.0 && y < 1.0 { 0.1 } else { 0.0 }]);
        }
        let scan = PointCloud {
            points,
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let result = analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1.0, 0.05, 0.1).unwrap();
        assert_eq!(result.clusters.len(), 1, "clusters: {:?}", result.clusters);
        assert!((0.7..=1.3).contains(&result.clusters[0].area_mm2));
    }

    #[test]
    fn two_triangle_plate_reports_removed_ten_square_mm_scan_patch() {
        let points = (0..100)
            .flat_map(|y| {
                (0..100).filter_map(move |x| {
                    (!(45..55).contains(&x)).then_some([
                        (x as f64 + 0.5) * 0.1,
                        (y as f64 + 0.5) * 0.1,
                        0.,
                    ])
                })
            })
            .collect();
        let scan = PointCloud {
            points,
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let result = analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1., 0.05, 0.1).unwrap();
        assert!(
            (7.0..=13.0).contains(&result.uncovered_area_mm2),
            "{} mm²",
            result.uncovered_area_mm2
        );
    }

    #[test]
    fn fine_tessellated_plate_with_full_scan_has_negligible_uncovered_area() {
        let scan = PointCloud {
            points: flagged_plate_points(100, 100..100),
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let result = analyze(&scan, &plate_mesh(100), Transform::IDENTITY, 1., 0.05, 0.1).unwrap();
        assert!(
            result.uncovered_area_mm2 < 0.1,
            "{} mm²",
            result.uncovered_area_mm2
        );
    }

    #[test]
    #[ignore = "release performance benchmark: 1,000,000 scan points against about 50,000 triangles"]
    fn million_point_scan_against_fifty_thousand_triangles_under_ten_seconds() {
        let mesh = plate_mesh(158);
        let points = (0..1000)
            .flat_map(|y| {
                (0..1000).map(move |x| [(x as f64 + 0.5) * 0.01, (y as f64 + 0.5) * 0.01, 0.2])
            })
            .collect();
        let scan = PointCloud {
            points,
            normals: None,
            source_format: "benchmark",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        assert_eq!(mesh.faces.len(), 49_928);
        let started = std::time::Instant::now();
        let result = analyze(&scan, &mesh, Transform::IDENTITY, 0.3, 0.1, 0.01).unwrap();
        assert_eq!(result.clusters.len(), 1);
        assert_eq!(result.clusters[0].point_count, 1_000_000);
        let elapsed = started.elapsed();
        eprintln!(
            "1,000,000 points / {} triangles: {:.3}s",
            mesh.faces.len(),
            elapsed.as_secs_f64()
        );
        assert_eq!((result.matched, result.unmatched), (1_000_000, 0));
        assert!(
            elapsed.as_secs_f64() < 10.0,
            "elapsed {:.3}s exceeds 10 s",
            elapsed.as_secs_f64()
        );
    }

    #[test]
    #[ignore = "release partial-coverage performance benchmark"]
    fn million_point_partial_scan_uses_local_index_under_ten_seconds() {
        let mut mesh = plate_mesh(158);
        for vertex in &mut mesh.vertices {
            vertex[0] *= 100.0;
            vertex[1] *= 100.0;
        }
        let points = (0..1000)
            .flat_map(|y| {
                (0..1000).map(move |x| [(x as f64 + 0.5) * 0.01, (y as f64 + 0.5) * 0.01, 0.2])
            })
            .collect();
        let scan = PointCloud {
            points,
            normals: None,
            source_format: "partial benchmark",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let started = std::time::Instant::now();
        let result = analyze(&scan, &mesh, Transform::IDENTITY, 0.3, 1.0, 1.0).unwrap();
        let elapsed = started.elapsed();
        eprintln!(
            "1,000,000 partial points / {} triangles: {:.3}s",
            mesh.faces.len(),
            elapsed.as_secs_f64()
        );
        assert_eq!((result.matched, result.unmatched), (1_000_000, 0));
        assert!(result.clusters.is_empty());
        assert!(
            elapsed.as_secs_f64() < 10.0,
            "elapsed {:.3}s",
            elapsed.as_secs_f64()
        );
    }

    fn h4_cloud(points: Vec<[f64; 3]>) -> PointCloud {
        PointCloud {
            points,
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn h4_each_non_finite_parameter_is_rejected() {
        let c = h4_cloud(vec![[1., 1., 0.]]);
        for (m, t, s) in [
            (f64::NAN, 0.1, 1.),
            (f64::INFINITY, 0.1, 1.),
            (1., f64::NAN, 1.),
            (1., f64::INFINITY, 1.),
            (1., 0.1, f64::NAN),
            (1., 0.1, f64::INFINITY),
            (1., 0.1, -1.),
        ] {
            let r = analyze(&c, &plane(), Transform::IDENTITY, m, t, s);
            assert!(r.is_err(), "max_match {m} tolerance {t} radius {s}: {r:?}");
        }
    }

    #[test]
    fn h4_summary_statistics_unmatched_count_and_cluster_peak() {
        let mut points: Vec<_> = [0.1, 0.2, 0.3, 0.4]
            .iter()
            .enumerate()
            .map(|(i, z)| [2. + i as f64, 1., *z])
            .collect();
        points.extend([[50., 50., 0.], [60., 60., 0.]]);
        let r = analyze(
            &h4_cloud(points),
            &plane(),
            Transform::IDENTITY,
            1.,
            0.25,
            1.,
        )
        .unwrap();
        assert_eq!((r.matched, r.unmatched), (4, 2));
        let close = |got: Option<f64>, want: f64| got.is_some_and(|g| (g - want).abs() < 1e-12);
        assert!(close(r.mean_mm, 0.25), "{:?}", r.mean_mm);
        assert!(close(r.std_mm, 0.0125f64.sqrt()), "{:?}", r.std_mm);
        // Nearest rank of 4 values: P1, P5 -> 1st, P50 -> 2nd, P95, P99 -> 4th.
        for (got, want) in r.percentiles_mm.iter().zip([0.1, 0.1, 0.2, 0.4, 0.4]) {
            assert!(close(*got, want), "{:?}", r.percentiles_mm);
        }
        // 0.3 and 0.4 are flagged, 1 mm apart: one cluster whose peak is the larger one.
        assert_eq!(r.clusters.len(), 1, "{:?}", r.clusters);
        assert_eq!(r.clusters[0].point_count, 2);
        assert!(
            (r.clusters[0].peak_deviation_mm - 0.4).abs() < 1e-12,
            "{:?}",
            r.clusters
        );
    }

    #[test]
    fn h4_coverage_uses_stratum_midpoints_and_percent_of_nominal_area() {
        // Radius 10 on the 10 mm plate: 2x2 strata of 12.5 mm² per triangle. Seen from corner
        // (10, 0), only the (a, d, c) strata centred at (1.25, 5) and (2.165, 8.66) are farther
        // than 10 mm.
        let r = analyze(
            &h4_cloud(vec![[10., 0., 0.]]),
            &plate_mesh(1),
            Transform::IDENTITY,
            1.,
            0.1,
            10.,
        )
        .unwrap();
        assert!((r.uncovered_area_mm2 - 25.).abs() < 1e-9, "{r:?}");
        assert!((r.uncovered_percent - 25.).abs() < 1e-9, "{r:?}");
    }

    #[test]
    fn h4_flagged_points_in_adjacent_z_cells_form_one_cluster() {
        // A wall in y = 0 up to z = 20; z 9.9 and 10.1 fall in cluster cells 4 and 5 (2 mm).
        let wall = Mesh {
            vertices: vec![[0., 0., 0.], [10., 0., 0.], [10., 0., 20.], [0., 0., 20.]],
            faces: vec![[0, 1, 2], [0, 2, 3]],
        };
        let cloud = h4_cloud(vec![[5., 0.5, 9.9], [5., 0.5, 10.1]]);
        let r = analyze(&cloud, &wall, Transform::IDENTITY, 1., 0.1, 1.).unwrap();
        assert!(r.points.iter().all(|p| p.flagged));
        assert_eq!(r.clusters.len(), 1, "{:?}", r.clusters);
        assert_eq!(r.clusters[0].point_count, 2);
    }
}
