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
    /// Signed extreme deviation; positive means material outside nominal.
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
            // Coverage asks whether nominal surface locations were sampled; project each
            // matched scan point to its nominal foot so a normal deviation is not a coverage hole.
            matched_positions.push(hit.point);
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
    let mut uncovered = 0.0;
    let mut total = 0.;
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
                if !grid_has_nearby(&scan_grid, q, sampling_radius) {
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
        cluster.area_mm2 += sampling_radius * sampling_radius;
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
        clusters,
        points: pts,
    })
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
        assert_eq!(r.clusters.len(), 2, "opposite signs form separate clusters");
        assert!(r.clusters.iter().all(|c| c.point_count == 1));
        assert!(r.clusters.iter().all(|c| (c.area_mm2 - 0.04).abs() < 1e-8));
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
        };
        let result = analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1., 0.05, 0.5).unwrap();
        assert_eq!(result.clusters.len(), 1);
        assert_eq!(result.clusters[0].point_count, 4);
        assert!((result.clusters[0].area_mm2 - 1.).abs() < 1e-9);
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
        };
        let result = analyze(&scan, &plate_mesh(100), Transform::IDENTITY, 1., 0.05, 0.1).unwrap();
        assert_eq!(result.clusters.len(), 1);
        assert_eq!(result.clusters[0].point_count, 100);
        assert!((result.clusters[0].area_mm2 - 1.).abs() < 1e-9);
        assert!((result.clusters[0].peak_deviation_mm - 0.1).abs() < 1e-9);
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
                (0..1000).map(move |x| [(x as f64 + 0.5) * 0.01, (y as f64 + 0.5) * 0.01, 0.01])
            })
            .collect();
        let scan = PointCloud {
            points,
            normals: None,
            source_format: "benchmark",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
        };
        assert_eq!(mesh.faces.len(), 49_928);
        let started = std::time::Instant::now();
        let result = analyze(&scan, &mesh, Transform::IDENTITY, 0.1, 0.1, 0.01).unwrap();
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
}
