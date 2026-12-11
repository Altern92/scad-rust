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
    let pseudo_normals = PseudoNormalIndex::new(mesh);
    let orientation_warning = (!is_closed(mesh)).then(|| {
        "nominal mesh is open; outward orientation cannot be checked, so signed deviations depend on face winding".to_owned()
    });
    let mut pts = Vec::with_capacity(scan.points.len());
    let mut values = Vec::new();
    let mut matched_positions = Vec::new();
    let mut matched_scan_points = Vec::new();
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
            let pseudo = feature_pseudo_normal(mesh, face, weights, &pseudo_normals);
            let signed = norm(delta) * if dot(delta, pseudo) < 0.0 { -1.0 } else { 1.0 };
            // Coverage asks whether nominal surface locations were sampled; project each
            // matched scan point to its nominal foot so a normal deviation is not a coverage hole.
            matched_positions.push(hit.point);
            matched_scan_points.push(p);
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
    let coverage_cell = sampling_radius * 0.5;
    let mut scan_min = [f64::INFINITY; 3];
    let mut scan_max = [f64::NEG_INFINITY; 3];
    for p in &matched_positions {
        for axis in 0..3 {
            scan_min[axis] = scan_min[axis].min(p[axis]);
            scan_max[axis] = scan_max[axis].max(p[axis]);
        }
        let key = grid_key(*p, coverage_cell);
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
                if !grid_has_nearby(
                    &scan_grid,
                    q,
                    coverage_cell,
                    sampling_radius,
                    scan_min,
                    scan_max,
                ) {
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
    let (representatives, represented_areas, spacing_hint) =
        flagged_sample_areas(&pts, &flagged, &matched_scan_points);
    let cluster_cell = 4.0 * spacing_hint;
    let mut parent: Vec<usize> = (0..flagged.len()).collect();
    let mut rank = vec![0u8; flagged.len()];
    for (local, &rep) in representatives.iter().enumerate() {
        if local != rep {
            union(&mut parent, &mut rank, local, rep);
        }
    }
    let mut grid = std::collections::HashMap::<(i64, i64, i64), Vec<usize>>::new();
    for (local, &point_index) in flagged.iter().enumerate() {
        if representatives[local] != local {
            continue;
        }
        let p = pts[point_index].point;
        if cluster_cell <= 0.0 {
            continue;
        }
        let key = grid_key(p, cluster_cell);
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
                            let pair_radius = cluster_cell;
                            if a.is_sign_positive() == b.is_sign_positive()
                                && norm(sub(p, pts[flagged[other]].point)) <= pair_radius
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
        if representatives[local] == local {
            cluster.area_mm2 += represented_areas[local];
        }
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

/// Estimate local surface area from the nearest-neighbour radius. The scale comes from the
/// scan's own footprint, never the nominal mesh area, so partial scans keep a useful index.
/// Near-coincident returns are collapsed before estimating density; repeated passes must not
/// multiply the represented area or shrink the cluster-link radius.
fn flagged_sample_areas(
    points: &[DeviationPoint],
    flagged: &[usize],
    matched_points: &[[f64; 3]],
) -> (Vec<usize>, Vec<f64>, f64) {
    let mut representative = (0..flagged.len()).collect::<Vec<_>>();
    let mut areas = vec![0.0; flagged.len()];
    if flagged.is_empty() {
        return (representative, areas, 0.0);
    }
    let pitch = footprint_pitch(matched_points).max(1e-9);
    let duplicate_radius = (pitch * 0.02).clamp(1e-6, 0.0015);
    let duplicate_cell = duplicate_radius;
    let mut cells = std::collections::HashMap::<(i64, i64, i64), Vec<usize>>::new();
    let mut unique = Vec::<usize>::new();
    for (local, &point_index) in flagged.iter().enumerate() {
        let p = points[point_index].point;
        let key = grid_key(p, duplicate_cell);
        let prior = (-1..=1)
            .flat_map(|dx| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| (dx, dy, dz))))
            .filter_map(|(dx, dy, dz)| cells.get(&(key.0 + dx, key.1 + dy, key.2 + dz)))
            .flatten()
            .copied()
            .find(|&other| norm(sub(p, points[flagged[other]].point)) <= duplicate_radius);
        if let Some(other) = prior {
            representative[local] = representative[other];
        } else {
            unique.push(local);
            cells.entry(key).or_default().push(local);
        }
    }
    let mut grid = std::collections::HashMap::<(i64, i64, i64), Vec<[f64; 3]>>::new();
    let search_cell = pitch * 2.0;
    for point in matched_points {
        grid.entry(grid_key(*point, search_cell))
            .or_default()
            .push(*point);
    }
    let mut nearest = Vec::with_capacity(unique.len());
    for &local in &unique {
        let p = points[flagged[local]].point;
        let key = grid_key(p, search_cell);
        let distance = (-1..=1)
            .flat_map(|dx| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| (dx, dy, dz))))
            .filter_map(|(dx, dy, dz)| grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)))
            .flatten()
            .map(|other| norm(sub(p, *other)))
            .filter(|distance| *distance > duplicate_radius)
            .min_by(f64::total_cmp)
            .unwrap_or(pitch);
        nearest.push((local, distance));
    }
    let mean = nearest.iter().map(|(_, d)| d).sum::<f64>() / nearest.len() as f64;
    let variance =
        nearest.iter().map(|(_, d)| (d - mean).powi(2)).sum::<f64>() / nearest.len() as f64;
    let regular = mean > 0.0 && variance.sqrt() / mean < 0.2;
    let factor = if regular { 1.0 } else { std::f64::consts::PI };
    let typical = {
        let mut values = nearest.iter().map(|(_, d)| *d).collect::<Vec<_>>();
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    for (local, distance) in nearest {
        areas[local] = factor * distance * distance;
    }
    (representative, areas, typical)
}

fn footprint_pitch(points: &[[f64; 3]]) -> f64 {
    if points.len() < 2 {
        return 1.0;
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for point in points {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    let extent = std::array::from_fn::<_, 3, _>(|axis| max[axis] - min[axis]);
    let area = (extent[0] * extent[1])
        .max(extent[0] * extent[2])
        .max(extent[1] * extent[2]);
    if area > 1e-18 {
        (area / points.len() as f64).sqrt().max(1e-9)
    } else {
        extent.into_iter().fold(0.0, f64::max) / (points.len() as f64).sqrt().max(1.0)
    }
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
    cell: f64,
    radius: f64,
    scan_min: [f64; 3],
    scan_max: [f64; 3],
) -> bool {
    if (0..3).any(|axis| q[axis] < scan_min[axis] - radius || q[axis] > scan_max[axis] + radius) {
        return false;
    }
    let (x, y, z) = grid_key(q, cell);
    if grid.contains_key(&(x, y, z)) {
        // A cell's diagonal is √3 * cell, below the query radius (cell = radius / 2).
        return true;
    }
    for dx in -3..=3 {
        for dy in -3..=3 {
            for dz in -3..=3 {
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
                    let farthest_delta = std::array::from_fn(|axis| {
                        (q[axis] - min[axis]).abs().max((q[axis] - max[axis]).abs())
                    });
                    if norm(farthest_delta) <= radius
                        || points.iter().any(|p| norm(sub(*p, q)) <= radius)
                    {
                        return true;
                    }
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
        assert!(
            r.clusters.iter().all(|c| (c.area_mm2 - 0.04).abs() < 1e-8),
            "cluster areas: {:?}",
            r.clusters.iter().map(|c| c.area_mm2).collect::<Vec<_>>()
        );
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
    fn dense_coverage_cells_use_bounds_and_keep_the_radius_check() {
        let grid = std::collections::HashMap::from([(
            (0, 0, 0),
            (0..10_000)
                .map(|i| [0.2 + i as f64 * 1e-8, 0.2, 0.0])
                .collect::<Vec<_>>(),
        )]);
        assert!(grid_has_nearby(
            &grid,
            [0.5, 0.5, 0.0],
            0.5,
            1.0,
            [0.2, 0.2, 0.0],
            [0.3, 0.2, 0.0]
        ));
        assert!(!grid_has_nearby(
            &grid,
            [3.0, 0.5, 0.0],
            0.5,
            1.0,
            [0.2, 0.2, 0.0],
            [0.3, 0.2, 0.0]
        ));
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
        let result = analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1., 0.05, 0.1).unwrap();
        assert_eq!(result.clusters.len(), 1);
        assert_eq!(result.clusters[0].point_count, 4);
        assert!(
            (result.clusters[0].area_mm2 - 1.).abs() < 1e-9,
            "{}",
            result.clusters[0].area_mm2
        );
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
        assert!(
            (result.clusters[0].area_mm2 - 1.).abs() < 1e-9,
            "{}",
            result.clusters[0].area_mm2
        );
        assert!((result.clusters[0].peak_deviation_mm - 0.1).abs() < 1e-9);
    }

    #[test]
    fn cluster_area_and_connectivity_follow_scan_spacing_not_sampling_radius() {
        for divisions in [20, 40] {
            let width = divisions / 10;
            let scan = PointCloud {
                points: flagged_plate_points(divisions, (divisions / 2)..(divisions / 2 + width)),
                normals: None,
                source_format: "test",
                declared_count: None,
                rejected_non_finite: 0,
                invalid_e57_points: 0,
            };
            let result =
                analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1.0, 0.05, 0.1).unwrap();
            assert_eq!(result.clusters.len(), 1);
            assert!((result.clusters[0].area_mm2 - 1.0).abs() < 0.1);
        }
    }

    #[test]
    fn duplicate_and_near_duplicate_passes_do_not_inflate_cluster_area() {
        let mut points = flagged_plate_points(100, 40..50);
        for (index, point) in points.iter_mut().enumerate() {
            let x = index % 100;
            point[2] = if (40..50).contains(&x) { 0.1 } else { 0.0 };
        }
        let mut second_pass = points.clone();
        for point in &mut second_pass {
            point[0] += 0.001;
        }
        points.extend(second_pass);
        let scan = PointCloud {
            points,
            normals: None,
            source_format: "test",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
        };
        let result = analyze(&scan, &plate_mesh(1), Transform::IDENTITY, 1.0, 0.05, 0.1).unwrap();
        assert_eq!(result.clusters.len(), 1);
        assert_eq!(result.clusters[0].point_count, 2000);
        assert!((7.0..=13.0).contains(&result.clusters[0].area_mm2));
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
}
