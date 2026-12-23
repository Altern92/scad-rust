//! Mesh-only discovery of faceted cylindrical surface patches.
//!
//! This is deliberately a candidate finder: it reports geometric measurements and
//! confidence, and makes no manufacturing or acceptance claim.

use crate::{Mesh, Point};

#[derive(Clone, Debug, PartialEq)]
pub struct FeatureCandidate {
    pub kind: &'static str,
    pub axis_point: Point,
    pub axis_direction: Point,
    pub diameter_mm: f64,
    pub depth_mm: f64,
    pub through: bool,
    pub angular_coverage_deg: f64,
    pub triangle_count: usize,
    pub fit_residual_mm: f64,
    pub confidence: f64,
    /// Larger diameter for stepped bores, or floor X extent for pockets.
    pub size_x_mm: Option<f64>,
    /// Smaller diameter for stepped bores, or floor Y extent for pockets.
    pub size_y_mm: Option<f64>,
    /// Number of open sides for a pocket.
    pub open_sides: Option<usize>,
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: Point, s: f64) -> Point {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: Point) -> Option<Point> {
    let n = dot(a, a).sqrt();
    (n > 1e-10).then(|| mul(a, 1.0 / n))
}

fn triangle_area(vertices: [Point; 3]) -> f64 {
    dot(
        cross(sub(vertices[1], vertices[0]), sub(vertices[2], vertices[0])),
        cross(sub(vertices[1], vertices[0]), sub(vertices[2], vertices[0])),
    )
    .sqrt()
        * 0.5
}

#[derive(Clone)]
struct Face {
    n: Point,
    center: Point,
    vertices: [Point; 3],
}

fn faces(mesh: &Mesh) -> Vec<Face> {
    mesh.faces
        .iter()
        .filter_map(|f| {
            let p = f
                .map(|i| mesh.vertices.get(i as usize).copied())
                .into_iter()
                .collect::<Option<Vec<_>>>()?;
            let [a, b, c] = [p[0], p[1], p[2]];
            let n = unit(cross(sub(b, a), sub(c, a)))?;
            Some(Face {
                n,
                center: mul(add(add(a, b), c), 1.0 / 3.0),
                vertices: [a, b, c],
            })
        })
        .collect()
}

fn circle_fit(points: &[Point], axis: Point) -> Option<(Point, f64, f64, Point, Point)> {
    if points.len() < 6 {
        return None;
    }
    let refv = if axis[0].abs() < 0.8 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(cross(axis, refv))?;
    let v = cross(axis, u);
    let origin = points.iter().copied().fold([0.0; 3], add);
    let origin = mul(origin, 1.0 / points.len() as f64);
    // Algebraic least squares: x²+y² + A*x+B*y+C=0.
    let mut m = [[0.0; 4]; 3];
    for &p in points {
        let q = sub(p, origin);
        let x = dot(q, u);
        let y = dot(q, v);
        let z = -(x * x + y * y);
        for (r, val) in [x, y, 1.0].into_iter().enumerate() {
            m[r][0] += val * x;
            m[r][1] += val * y;
            m[r][2] += val;
            m[r][3] += val * z;
        }
    }
    for col in 0..3 {
        let pivot = (col..3).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))?;
        if m[pivot][col].abs() < 1e-12 {
            return None;
        }
        m.swap(col, pivot);
        let d = m[col][col];
        for value in m[col].iter_mut().skip(col) {
            *value /= d;
        }
        for r in 0..3 {
            if r != col {
                let f = m[r][col];
                for j in col..4 {
                    m[r][j] -= f * m[col][j]
                }
            }
        }
    }
    let x = -m[0][3] / 2.0;
    let y = -m[1][3] / 2.0;
    let r2 = x * x + y * y - m[2][3];
    if r2 <= 0.0 {
        return None;
    }
    let radius = r2.sqrt();
    let center = add(origin, add(mul(u, x), mul(v, y)));
    let residual = (points
        .iter()
        .map(|p| {
            let q = sub(*p, center);
            (dot(q, q) - dot(q, axis).powi(2)).sqrt() - radius
        })
        .map(|e| e * e)
        .sum::<f64>()
        / points.len() as f64)
        .sqrt();
    Some((center, radius, residual, u, v))
}

/// Cosine of the largest turn between neighbouring facets of a circle: 45 degrees (8 facets), with a margin.
const COARSE_TURN_COS: f64 = 0.70;

/// Find cylindrical patches from mesh facet normals and vertex distances.
/// Planar facets are excluded by requiring their normals to be perpendicular to the fitted axis.
#[allow(
    clippy::cast_possible_truncation,
    clippy::iter_over_hash_type,
    clippy::unwrap_used,
    clippy::needless_range_loop
)]
pub fn discover(mesh: &Mesh) -> Vec<FeatureCandidate> {
    let fs = faces(mesh);
    if fs.len() < 8 {
        return Vec::new();
    }
    use std::collections::{HashMap, VecDeque};
    // Build deterministic face adjacency after welding coordinates to 1 micron.
    let mut edges: HashMap<[[i64; 3]; 2], Vec<usize>> = HashMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for k in 0..3 {
            let a = mesh.vertices[f[k] as usize].map(|x| (x * 1_000_000.0).round() as i64);
            let b =
                mesh.vertices[f[(k + 1) % 3] as usize].map(|x| (x * 1_000_000.0).round() as i64);
            let key = if a <= b { [a, b] } else { [b, a] };
            edges.entry(key).or_default().push(fi);
        }
    }
    let mut adjacent = vec![Vec::new(); fs.len()];
    for linked in edges.values() {
        for &a in linked {
            for &b in linked {
                if a != b && !adjacent[a].contains(&b) {
                    adjacent[a].push(b);
                }
            }
        }
    }
    // Region grow across smooth normal transitions. Cylinder facets are
    // connected even though their normals rotate around the fitted axis.
    let mut seen = vec![false; fs.len()];
    let mut regions = Vec::<(Vec<usize>, bool)>::new();
    for seed in 0..fs.len() {
        if seen[seed] {
            continue;
        }
        seen[seed] = true;
        let mut q = VecDeque::from([seed]);
        let mut region = Vec::new();
        while let Some(i) = q.pop_front() {
            region.push(i);
            for &j in &adjacent[i] {
                if !seen[j] && dot(fs[i].n, fs[j].n).abs() >= 0.94 {
                    seen[j] = true;
                    q.push_back(j);
                }
            }
        }
        if region.len() >= 6 {
            regions.push((region, false));
        }
    }
    // Circles of 8 to 18 facets turn 20 to 45 degrees per facet, as much as a chamfer does. Two such facets
    // already fix the axis, so grow only over faces parallel to it: a countersink or a chamfer stays out.
    let mut coarse_axes = vec![Vec::<Point>::new(); fs.len()];
    for seed in 0..fs.len() {
        for &next in &adjacent[seed] {
            let turn = dot(fs[seed].n, fs[next].n);
            if !(COARSE_TURN_COS..0.94).contains(&turn) {
                continue;
            }
            let Some(axis) = unit(cross(fs[seed].n, fs[next].n)) else {
                continue;
            };
            if coarse_axes[seed]
                .iter()
                .any(|a| dot(*a, axis).abs() > 0.999)
            {
                continue;
            }
            coarse_axes[seed].push(axis);
            let mut inside = std::collections::HashSet::from([seed]);
            let mut region = vec![seed];
            let mut at = 0;
            while at < region.len() {
                let i = region[at];
                at += 1;
                for &j in &adjacent[i] {
                    if dot(fs[j].n, axis).abs() < 0.02
                        && dot(fs[i].n, fs[j].n) >= COARSE_TURN_COS
                        && inside.insert(j)
                    {
                        coarse_axes[j].push(axis);
                        region.push(j);
                    }
                }
            }
            if region.len() >= 16 {
                regions.push((region, true));
            }
        }
    }
    let mut out = Vec::new();
    for (region, coarse) in regions {
        // The smallest eigenvector of sum(n*n^T), found by inverse iteration
        // on a positive shift of the covariance matrix.
        let mut cov = [[0.0; 3]; 3];
        for &i in &region {
            for r in 0..3 {
                for c in 0..3 {
                    cov[r][c] += fs[i].n[r] * fs[i].n[c];
                }
            }
        }
        let mut axis = unit([0.71, 0.53, 0.46]).unwrap();
        for _ in 0..32 {
            let mut a = [[0.0; 4]; 3];
            for r in 0..3 {
                for c in 0..3 {
                    a[r][c] = cov[r][c] + if r == c { 1.0 } else { 0.0 };
                }
                a[r][3] = axis[r];
            }
            for c in 0..3 {
                let p = (c..3)
                    .max_by(|&x, &y| a[x][c].abs().total_cmp(&a[y][c].abs()))
                    .unwrap();
                a.swap(c, p);
                let d = a[c][c];
                if d.abs() < 1e-14 {
                    break;
                }
                for k in c..4 {
                    a[c][k] /= d;
                }
                for r in 0..3 {
                    if r != c {
                        let v = a[r][c];
                        for k in c..4 {
                            a[r][k] -= v * a[c][k];
                        }
                    }
                }
            }
            axis = unit([a[0][3], a[1][3], a[2][3]]).unwrap_or(axis);
        }
        if region.iter().any(|&i| dot(fs[i].n, axis).abs() > 0.02) {
            continue;
        }
        let selected: Vec<&Face> = region.iter().map(|&i| &fs[i]).collect();
        if selected.len() < 6 {
            continue;
        }
        let points: Vec<Point> = selected.iter().flat_map(|f| f.vertices).collect();
        let Some((center, radius, residual, u, v)) = circle_fit(&points, axis) else {
            continue;
        };
        if radius < 0.25 || residual > radius * 0.08 {
            continue;
        }
        let mut group = Vec::new();
        let mut signs = Vec::new();
        for f in &selected {
            let q = sub(f.center, center);
            let radial = sub(q, mul(axis, dot(q, axis)));
            let d = dot(radial, radial).sqrt();
            // The middle of a facet lies inside the circle through its corners, by up to 7.6 % for 8 facets.
            let sagitta = if coarse { 0.08 } else { 0.025 };
            if (d - radius).abs() <= residual.max(radius * sagitta) + 0.02 {
                group.push(*f);
                signs.push(dot(f.n, radial));
            }
        }
        if group.len() < 6 {
            continue;
        }
        let inward = signs.iter().filter(|&&s| s < 0.0).count();
        if inward != 0 && inward != signs.len() {
            continue;
        }
        let mut axial = Vec::new();
        let mut angles = Vec::new();
        for f in &group {
            for p in f.vertices {
                let q = sub(p, center);
                axial.push(dot(q, axis));
                let radial = sub(q, mul(axis, dot(q, axis)));
                angles.push(dot(radial, v).atan2(dot(radial, u)));
            }
        }
        let lo = axial.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = axial.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        // shortcut: a hole that opens onto the inner face of a pocket is reported as blind;
        // through is reserved for walls that reach both part-wide axial bounding planes.
        let mesh_axial = mesh
            .vertices
            .iter()
            .map(|p| dot(sub(*p, center), axis))
            .collect::<Vec<_>>();
        let mesh_lo = mesh_axial.iter().copied().fold(f64::INFINITY, f64::min);
        let mesh_hi = mesh_axial.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let through = (lo - mesh_lo).abs() <= 1e-3 && (hi - mesh_hi).abs() <= 1e-3;
        angles.sort_by(f64::total_cmp);
        angles.dedup_by(|a, b| (*a - *b).abs() < 0.015);
        let largest = (0..angles.len())
            .map(|i| {
                let next = if i + 1 == angles.len() {
                    angles[0] + std::f64::consts::TAU
                } else {
                    angles[i + 1]
                };
                next - angles[i]
            })
            .fold(0.0, f64::max);
        // Only a full, evenly divided inner wall counts as a coarse circle, not a pocket with chamfered corners.
        if coarse && (inward == 0 || largest > 46.0_f64.to_radians()) {
            continue;
        }
        let coverage = (360.0 - largest.to_degrees()).clamp(0.0, 360.0);
        let direction = if axis
            .iter()
            .find(|x| x.abs() > 1e-8)
            .is_some_and(|x| *x < 0.0)
        {
            mul(axis, -1.0)
        } else {
            axis
        };
        let confidence = (coverage / 360.0) * (1.0 - residual / (radius * 0.08)).clamp(0.0, 1.0);
        let candidate = FeatureCandidate {
            kind: if inward * 2 >= group.len() {
                "hole"
            } else {
                "shaft"
            },
            axis_point: center,
            axis_direction: direction,
            diameter_mm: radius * 2.0,
            depth_mm: hi - lo,
            through,
            angular_coverage_deg: coverage,
            triangle_count: group.len(),
            fit_residual_mm: residual,
            confidence,
            size_x_mm: None,
            size_y_mm: None,
            open_sides: None,
        };
        // shortcut: arcs under 90 deg (gear tooth flanks, fillets) are dropped; partial bores need a lower limit later.
        if candidate.diameter_mm < 0.5 || candidate.angular_coverage_deg < 90.0 {
            continue;
        }
        // Same feature only when the axis lines coincide; equal parallel holes elsewhere are separate candidates.
        if !out.iter().any(|f: &FeatureCandidate| {
            let offset = sub(candidate.axis_point, f.axis_point);
            let along = dot(offset, f.axis_direction);
            f.kind == candidate.kind
                && (f.diameter_mm - candidate.diameter_mm).abs() < 0.1
                && dot(f.axis_direction, candidate.axis_direction).abs() > 0.999
                && (dot(offset, offset) - along * along).max(0.0).sqrt() < 0.1
        }) {
            out.push(candidate)
        }
    }
    out.sort_by(|a, b| a.diameter_mm.total_cmp(&b.diameter_mm));
    // Detect coaxial, distinct-diameter hole walls joined by a planar step.
    let holes = out
        .iter()
        .filter(|f| f.kind == "hole")
        .cloned()
        .collect::<Vec<_>>();
    let mut additions = Vec::new();
    for (i, a) in holes.iter().enumerate() {
        for b in holes.iter().skip(i + 1) {
            if (a.diameter_mm - b.diameter_mm).abs() < 0.1 {
                continue;
            }
            let (large, small) = if a.diameter_mm > b.diameter_mm {
                (a, b)
            } else {
                (b, a)
            };
            let delta = sub(large.axis_point, small.axis_point);
            let along = dot(delta, small.axis_direction);
            let offset = sub(delta, mul(small.axis_direction, along));
            let angle = dot(large.axis_direction, small.axis_direction)
                .abs()
                .clamp(0.0, 1.0)
                .acos()
                .to_degrees();
            if dot(offset, offset).sqrt() > 0.05 || angle > 1.0 {
                continue;
            }
            let step = (large.depth_mm - small.depth_mm).abs();
            if step <= 0.01 {
                continue;
            }
            // Require mesh evidence for the planar shoulder between the two bores.
            // The common shoulder is the end of the shorter cylindrical wall.
            let large_half = large.depth_mm * 0.5;
            let small_half = small.depth_mm * 0.5;
            let large_ends = [
                dot(large.axis_point, small.axis_direction) - large_half,
                dot(large.axis_point, small.axis_direction) + large_half,
            ];
            let small_ends = [
                dot(small.axis_point, small.axis_direction) - small_half,
                dot(small.axis_point, small.axis_direction) + small_half,
            ];
            let small_lo = small_ends[0].min(small_ends[1]);
            let small_hi = small_ends[0].max(small_ends[1]);
            let shoulder = large_ends
                .into_iter()
                .filter(|end| *end >= small_lo - 0.05 && *end <= small_hi + 0.05)
                .max_by(|x, y| {
                    let clearance = |end: f64| {
                        small_ends
                            .iter()
                            .map(|s| (end - s).abs())
                            .fold(f64::INFINITY, f64::min)
                    };
                    clearance(*x).total_cmp(&clearance(*y))
                })
                .unwrap_or(large_ends[0]);
            let annulus_area = fs
                .iter()
                .filter(|face| {
                    dot(face.n, small.axis_direction).abs() > 0.99
                        && (dot(face.center, small.axis_direction) - shoulder).abs() <= 0.05
                        && {
                            let q = sub(face.center, small.axis_point);
                            let radial =
                                sub(q, mul(small.axis_direction, dot(q, small.axis_direction)));
                            let radius = dot(radial, radial).sqrt();
                            radius >= small.diameter_mm * 0.5 && radius <= large.diameter_mm * 0.5
                        }
                })
                .map(|face| triangle_area(face.vertices))
                .sum::<f64>();
            let expected_annulus = std::f64::consts::PI
                * (large.diameter_mm.powi(2) - small.diameter_mm.powi(2))
                / 4.0;
            if annulus_area < expected_annulus * 0.5 {
                continue;
            }
            // The bore exits when its walls together span the part along the axis; on a real mesh the
            // small wall starts at the shoulder, so small.through alone is false.
            let along_axis = |p: &Point| dot(*p, small.axis_direction);
            let part_lo = mesh
                .vertices
                .iter()
                .map(along_axis)
                .fold(f64::INFINITY, f64::min);
            let part_hi = mesh
                .vertices
                .iter()
                .map(along_axis)
                .fold(f64::NEG_INFINITY, f64::max);
            let bore_lo = large_ends[0].min(large_ends[1]).min(small_lo);
            let bore_hi = large_ends[0].max(large_ends[1]).max(small_hi);
            let bore_through = small.through
                || ((bore_lo - part_lo).abs() <= 1e-3 && (bore_hi - part_hi).abs() <= 1e-3);
            let mut candidate = large.clone();
            candidate.kind =
                if bore_through && (1.5..=2.2).contains(&(large.diameter_mm / small.diameter_mm)) {
                    "counterbore"
                } else if !large.through && bore_through {
                    "bearing_seat_candidate"
                } else {
                    "stepped_bore"
                };
            candidate.depth_mm = large.depth_mm;
            candidate.size_x_mm = Some(large.diameter_mm);
            candidate.size_y_mm = Some(small.diameter_mm);
            candidate.confidence = candidate.confidence.min(0.6);
            additions.push(candidate);
        }
    }
    out.extend(additions);
    // Group coplanar triangles into candidate floors; axis-aligned inward walls
    // provide the pocket boundary evidence.
    let bounds = (0..3)
        .map(|k| {
            (
                mesh.vertices
                    .iter()
                    .map(|p| p[k])
                    .fold(f64::INFINITY, f64::min),
                mesh.vertices
                    .iter()
                    .map(|p| p[k])
                    .fold(f64::NEG_INFINITY, f64::max),
            )
        })
        .collect::<Vec<_>>();
    let mut used = vec![false; fs.len()];
    for seed in 0..fs.len() {
        if used[seed] {
            continue;
        }
        let axis_index = (0..3).find(|&k| fs[seed].n[k] > 0.999);
        let Some(axis_index) = axis_index else {
            continue;
        };
        let seed_offset = dot(fs[seed].center, fs[seed].n);
        let mut group = Vec::new();
        for i in seed..fs.len() {
            if dot(fs[i].n, fs[seed].n) >= (1.0_f64.to_radians()).cos()
                && (dot(fs[i].center, fs[seed].n) - seed_offset).abs() <= 0.01
            {
                used[i] = true;
                group.push(i);
            }
        }
        let points = group
            .iter()
            .flat_map(|&i| fs[i].vertices)
            .collect::<Vec<_>>();
        if points.len() < 6 {
            continue;
        }
        let mut ext = [
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        let other = (0..3).filter(|&k| k != axis_index).collect::<Vec<_>>();
        for p in &points {
            ext[0] = ext[0].min(p[other[0]]);
            ext[1] = ext[1].max(p[other[0]]);
            ext[2] = ext[2].min(p[other[1]]);
            ext[3] = ext[3].max(p[other[1]]);
        }
        let area = (ext[1] - ext[0]) * (ext[3] - ext[2]);
        if area < 1.0 {
            continue;
        }
        let floor = points.iter().copied().fold([0.0; 3], add);
        let floor = mul(floor, 1.0 / points.len() as f64);
        let top = bounds[axis_index].1;
        if (floor[axis_index] - top).abs() < 1e-5 {
            continue;
        }
        // The exterior bottom face can also have inward-facing side walls;
        // it is not a pocket floor because it lies on the part's lower bound.
        if (floor[axis_index] - bounds[axis_index].0).abs() <= 0.01 {
            continue;
        }
        // Require long, straight wall runs: short polygon facets can touch a circular bore's
        // bounding box, while rounded rectangular pockets retain substantial straight sides.
        let walls = fs
            .iter()
            .filter(|f| {
                f.n[axis_index].abs() < 0.01
                    && dot(f.n, sub(floor, f.center)) > 1e-5
                    && f.center[axis_index] > floor[axis_index].min(top) - 1e-5
                    && f.center[axis_index] < floor[axis_index].max(top) + 1e-5
                    && f.vertices.iter().any(|p| {
                        (p[axis_index] - floor[axis_index]).abs() <= 0.01
                            && ((p[other[0]] - ext[0]).abs() <= 0.01
                                || (p[other[0]] - ext[1]).abs() <= 0.01
                                || (p[other[1]] - ext[2]).abs() <= 0.01
                                || (p[other[1]] - ext[3]).abs() <= 0.01)
                    })
                    && other.iter().any(|&k| {
                        let (lo, hi) = f
                            .vertices
                            .iter()
                            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                                (lo.min(p[k]), hi.max(p[k]))
                            });
                        hi - lo
                            >= 0.25
                                * (ext[if k == other[0] { 1 } else { 3 }]
                                    - ext[if k == other[0] { 0 } else { 2 }])
                    })
                    && f.vertices
                        .iter()
                        .any(|p| (p[axis_index] - top).abs() <= 0.01)
            })
            .count();
        if walls < 3 {
            continue;
        }
        let mut c = FeatureCandidate {
            kind: "pocket",
            axis_point: floor,
            axis_direction: fs[seed].n,
            diameter_mm: 0.0,
            depth_mm: (top - floor[axis_index]).abs(),
            through: false,
            angular_coverage_deg: 0.0,
            triangle_count: group.len(),
            fit_residual_mm: 0.0,
            confidence: 0.5,
            size_x_mm: Some(ext[1] - ext[0]),
            size_y_mm: Some(ext[3] - ext[2]),
            open_sides: Some(0),
        };
        c.confidence = (0.5 + (walls.min(4) as f64 - 3.0) * 0.1).min(0.6);
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle(mesh: &mut Mesh, points: [Point; 3]) {
        let start = u32::try_from(mesh.vertices.len()).expect("small fixed test mesh");
        mesh.vertices.extend(points);
        mesh.faces.push([start, start + 1, start + 2]);
    }

    fn quad(mesh: &mut Mesh, a: Point, b: Point, c: Point, d: Point) {
        triangle(mesh, [a, b, c]);
        triangle(mesh, [a, c, d]);
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn box_with_holes(size: Point, holes: &[(f64, Option<f64>)], segments: usize) -> Mesh {
        let [sx, sy, sz] = size;
        let (xmin, xmax, ymin, ymax, zmin, zmax) = (
            -sx / 2.0,
            sx / 2.0,
            -sy / 2.0,
            sy / 2.0,
            -sz / 2.0,
            sz / 2.0,
        );
        let mut mesh = Mesh::default();
        // Four outer box walls. The two end faces are formed as n-gon rings below.
        quad(
            &mut mesh,
            [xmin, ymin, zmin],
            [xmin, ymin, zmax],
            [xmax, ymin, zmax],
            [xmax, ymin, zmin],
        );
        quad(
            &mut mesh,
            [xmax, ymax, zmin],
            [xmax, ymax, zmax],
            [xmin, ymax, zmax],
            [xmin, ymax, zmin],
        );
        quad(
            &mut mesh,
            [xmin, ymax, zmin],
            [xmin, ymax, zmax],
            [xmin, ymin, zmax],
            [xmin, ymin, zmin],
        );
        quad(
            &mut mesh,
            [xmax, ymin, zmin],
            [xmax, ymin, zmax],
            [xmax, ymax, zmax],
            [xmax, ymax, zmin],
        );

        let count = holes.len();
        for (hole_index, &(diameter, depth)) in holes.iter().enumerate() {
            let radius = diameter / 2.0;
            let center_x = if count == 1 {
                0.0
            } else {
                (hole_index as f64 - (count - 1) as f64 / 2.0) * (sx / count as f64)
            };
            let wall_lo = depth.map_or(zmin, |d| zmax - d);
            let mut bottom = Vec::with_capacity(segments);
            let mut top = Vec::with_capacity(segments);
            for i in 0..segments {
                let angle = std::f64::consts::TAU * i as f64 / segments as f64;
                let x = center_x + radius * angle.cos();
                let y = radius * angle.sin();
                bottom.push([x, y, wall_lo]);
                top.push([x, y, zmax]);
            }
            for i in 0..segments {
                let j = (i + 1) % segments;
                // Inward normals mark a concave cylindrical wall (a hole).
                triangle(&mut mesh, [bottom[i], top[i], bottom[j]]);
                triangle(&mut mesh, [bottom[j], top[i], top[j]]);
            }
            if depth.is_some() {
                let center = [center_x, 0.0, wall_lo];
                for i in 0..segments {
                    let j = (i + 1) % segments;
                    triangle(&mut mesh, [center, bottom[j], bottom[i]]);
                }
            }

            // End-face material ring: each polygon edge is joined radially to the
            // rectangular bounding plane, preserving the n-gon hole boundary.
            let bottom_end = if depth.is_none() {
                (0..segments)
                    .map(|i| {
                        let angle = std::f64::consts::TAU * i as f64 / segments as f64;
                        [center_x + radius * angle.cos(), radius * angle.sin(), zmin]
                    })
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            for (ring, z, reverse, is_bottom) in
                [(&top, zmax, false, false), (&bottom_end, zmin, true, true)]
            {
                if depth.is_some() && is_bottom {
                    continue;
                }
                for i in 0..segments {
                    let j = (i + 1) % segments;
                    let angle = std::f64::consts::TAU * i as f64 / segments as f64;
                    let next_angle = std::f64::consts::TAU * j as f64 / segments as f64;
                    let outer = |a: f64| {
                        let dx = a.cos();
                        let dy = a.sin();
                        let tx = if dx > 1e-9 {
                            (xmax - center_x) / dx
                        } else if dx < -1e-9 {
                            (xmin - center_x) / dx
                        } else {
                            f64::INFINITY
                        };
                        let ty = if dy > 1e-9 {
                            ymax / dy
                        } else if dy < -1e-9 {
                            ymin / dy
                        } else {
                            f64::INFINITY
                        };
                        let r = tx.min(ty);
                        [center_x + r * dx, r * dy, z]
                    };
                    let oa = outer(angle);
                    let ob = outer(next_angle);
                    if reverse {
                        triangle(&mut mesh, [ring[i], ob, oa]);
                        triangle(&mut mesh, [ring[i], ring[j], ob]);
                    } else {
                        triangle(&mut mesh, [ring[i], oa, ob]);
                        triangle(&mut mesh, [ring[i], ob, ring[j]]);
                    }
                }
            }
        }
        mesh
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn box_with_hole(
        size: Point,
        hole_d: f64,
        depth_or_through: Option<f64>,
        segments: usize,
    ) -> Mesh {
        box_with_holes(size, &[(hole_d, depth_or_through)], segments)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn tube(radius: f64, height: f64, inward: bool) -> Mesh {
        let n = 48usize;
        let mut mesh = Mesh::default();
        for z in [0.0, height] {
            for i in 0..n {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                mesh.vertices.push([radius * a.cos(), radius * a.sin(), z]);
            }
        }
        for i in 0..n {
            let j = (i + 1) % n;
            let a = i as u32;
            let b = j as u32;
            let c = (n + i) as u32;
            let d = (n + j) as u32;
            let pair = if inward {
                [[a, c, b], [b, c, d]]
            } else {
                [[a, b, c], [b, d, c]]
            };
            mesh.faces.extend(pair);
        }
        mesh
    }

    fn transformed_tube(
        radius: f64,
        height: f64,
        inward: bool,
        axis: Point,
        center: Point,
    ) -> Mesh {
        let axis = unit(axis).expect("nonzero test axis");
        let reference = if axis[0].abs() < 0.8 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let u = unit(cross(axis, reference)).expect("orthogonal test basis");
        let v = cross(axis, u);
        let mut mesh = tube(radius, height, inward);
        for point in &mut mesh.vertices {
            let angle = point[1].atan2(point[0]);
            let axial = point[2];
            let radial = radius;
            *point = add(
                center,
                add(
                    add(mul(u, radial * angle.cos()), mul(v, radial * angle.sin())),
                    mul(axis, axial),
                ),
            );
        }
        mesh
    }

    #[allow(clippy::cast_precision_loss)]
    fn tube_arc(radius: f64, height: f64, span_deg: f64, segments: usize) -> Mesh {
        let mut mesh = Mesh::default();
        for z in [0.0, height] {
            for i in 0..=segments {
                let angle = (-span_deg / 2.0 + span_deg * i as f64 / segments as f64).to_radians();
                mesh.vertices
                    .push([radius * angle.cos(), radius * angle.sin(), z]);
            }
        }
        let count = u32::try_from(segments + 1).expect("small fixed test mesh");
        for i in 0..count - 1 {
            let j = i + 1;
            mesh.faces
                .extend([[i, count + i, j], [j, count + i, count + j]]);
        }
        mesh
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn stepped_hole_mesh(small_d: f64, large_d: f64, large_depth: f64, height: f64) -> Mesh {
        stepped_hole_mesh_from(small_d, large_d, large_depth, height, 0.0)
    }

    // small_z0 = large_depth is what OpenSCAD produces: the small wall starts at the shoulder.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn stepped_hole_mesh_from(
        small_d: f64,
        large_d: f64,
        large_depth: f64,
        height: f64,
        small_z0: f64,
    ) -> Mesh {
        let n = 96usize;
        let mut mesh = Mesh::default();
        let ring = |radius: f64, z: f64| -> Vec<Point> {
            (0..n)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / n as f64;
                    [radius * a.cos(), radius * a.sin(), z]
                })
                .collect()
        };
        let wall = |r: f64, z0: f64, z1: f64, inward: bool, mesh: &mut Mesh| {
            let lo = ring(r, z0);
            let hi = ring(r, z1);
            for i in 0..n {
                let j = (i + 1) % n;
                let points = if inward {
                    [[lo[i], hi[i], lo[j]], [lo[j], hi[i], hi[j]]]
                } else {
                    [[lo[i], lo[j], hi[i]], [lo[j], hi[j], hi[i]]]
                };
                for tri in points {
                    triangle(mesh, tri);
                }
            }
        };
        wall(large_d / 2.0, 0.0, large_depth, true, &mut mesh);
        wall(small_d / 2.0, small_z0, height, true, &mut mesh);
        let outer = ring(large_d / 2.0, large_depth);
        let inner = ring(small_d / 2.0, large_depth);
        for i in 0..n {
            let j = (i + 1) % n;
            triangle(&mut mesh, [inner[i], outer[i], outer[j]]);
            triangle(&mut mesh, [inner[i], outer[j], inner[j]]);
        }
        mesh
    }

    fn pocket_plate() -> Mesh {
        let mut m = Mesh::default();
        // A 40 x 30 x 8 plate, with a 20 x 10 pocket whose floor is 3 mm below the top.
        let (x0, x1, y0, y1, zb, zt, zf) = (-20.0, 20.0, -15.0, 15.0, 0.0, 8.0, 5.0);
        let (px0, px1, py0, py1) = (-10.0, 10.0, -5.0, 5.0);
        let quad = |m: &mut Mesh, a, b, c, d| {
            triangle(m, [a, b, c]);
            triangle(m, [a, c, d]);
        };
        // Exterior walls and bottom.
        quad(
            &mut m,
            [x0, y0, zb],
            [x0, y1, zb],
            [x1, y1, zb],
            [x1, y0, zb],
        );
        quad(
            &mut m,
            [x0, y0, zb],
            [x1, y0, zb],
            [x1, y0, zt],
            [x0, y0, zt],
        );
        quad(
            &mut m,
            [x1, y0, zb],
            [x1, y1, zb],
            [x1, y1, zt],
            [x1, y0, zt],
        );
        quad(
            &mut m,
            [x1, y1, zb],
            [x0, y1, zb],
            [x0, y1, zt],
            [x1, y1, zt],
        );
        quad(
            &mut m,
            [x0, y1, zb],
            [x0, y0, zb],
            [x0, y0, zt],
            [x0, y1, zt],
        );
        // Top material ring, four strips around the pocket.
        quad(
            &mut m,
            [x0, y0, zt],
            [x1, y0, zt],
            [x1, py0, zt],
            [x0, py0, zt],
        );
        quad(
            &mut m,
            [x0, py1, zt],
            [x1, py1, zt],
            [x1, y1, zt],
            [x0, y1, zt],
        );
        quad(
            &mut m,
            [x0, py0, zt],
            [px0, py0, zt],
            [px0, py1, zt],
            [x0, py1, zt],
        );
        quad(
            &mut m,
            [px1, py0, zt],
            [x1, py0, zt],
            [x1, py1, zt],
            [px1, py1, zt],
        );
        // Four inward-facing walls and the pocket floor.
        quad(
            &mut m,
            [px0, py0, zf],
            [px0, py0, zt],
            [px1, py0, zt],
            [px1, py0, zf],
        );
        quad(
            &mut m,
            [px1, py1, zf],
            [px1, py1, zt],
            [px0, py1, zt],
            [px0, py1, zf],
        );
        quad(
            &mut m,
            [px0, py1, zf],
            [px0, py1, zt],
            [px0, py0, zt],
            [px0, py0, zf],
        );
        quad(
            &mut m,
            [px1, py0, zf],
            [px1, py0, zt],
            [px1, py1, zt],
            [px1, py1, zf],
        );
        quad(
            &mut m,
            [px0, py0, zf],
            [px1, py0, zf],
            [px1, py1, zf],
            [px0, py1, zf],
        );
        m
    }

    fn round_seat_in_block() -> Mesh {
        let mut mesh = box_with_hole([40.0, 40.0, 12.0], 12.0, None, 160);
        let mut seat = stepped_hole_mesh_from(12.0, 22.02, 7.0, 12.0, 0.0);
        // Align the helper's top to the block top; its through wall shares the existing bore.
        let offset = u32::try_from(mesh.vertices.len()).unwrap();
        for p in &mut seat.vertices {
            p[2] -= 6.0;
        }
        mesh.vertices.append(&mut seat.vertices);
        mesh.faces
            .extend(seat.faces.into_iter().map(|f| f.map(|i| i + offset)));
        mesh
    }

    fn pocket_plate_without_floor() -> Mesh {
        let mut mesh = pocket_plate();
        mesh.faces.truncate(mesh.faces.len() - 2);
        mesh
    }

    #[test]
    fn counterbore_is_reported_with_both_hole_candidates() {
        let features = discover(&stepped_hole_mesh(3.4, 6.0, 2.0, 12.0));
        assert_eq!(
            features.iter().filter(|f| f.kind == "hole").count(),
            2,
            "{features:?}"
        );
        assert!(
            features.iter().any(|f| f.kind == "counterbore"),
            "{features:?}"
        );
    }

    #[test]
    fn blind_large_step_is_a_bearing_seat_candidate() {
        let features = discover(&stepped_hole_mesh(8.0, 22.0, 7.0, 20.0));
        assert!(
            features.iter().any(|f| f.kind == "bearing_seat_candidate"),
            "{features:?}"
        );
    }

    #[test]
    fn seat_over_a_shoulder_to_far_face_bore_is_a_bearing_seat_and_a_blind_one_is_not() {
        // Real meshes: the small wall runs from the shoulder only, so it alone never spans the part.
        let open = discover(&stepped_hole_mesh_from(12.0, 22.0, 7.0, 12.0, 7.0));
        // 22/12 is also a counterbore ratio; scad-checks names the bearing either way.
        assert!(
            open.iter()
                .any(|f| f.kind == "bearing_seat_candidate" || f.kind == "counterbore"),
            "{open:?}"
        );
        let wide = discover(&stepped_hole_mesh_from(8.0, 22.0, 7.0, 12.0, 7.0));
        assert!(
            wide.iter().any(|f| f.kind == "bearing_seat_candidate"),
            "{wide:?}"
        );
        let mut blind = stepped_hole_mesh_from(12.0, 22.0, 7.0, 12.0, 7.0);
        // Extend the part 5 mm past the small bore: the stepped bore no longer exits.
        triangle(
            &mut blind,
            [[30.0, 0.0, 17.0], [31.0, 0.0, 17.0], [30.0, 1.0, 17.0]],
        );
        let blind = discover(&blind);
        assert!(
            !blind
                .iter()
                .any(|f| f.kind == "bearing_seat_candidate" || f.kind == "counterbore"),
            "{blind:?}"
        );
        assert!(blind.iter().any(|f| f.kind == "stepped_bore"), "{blind:?}");
    }

    #[test]
    fn rectangular_pocket_reports_measured_floor_and_depth() {
        let features = discover(&pocket_plate());
        let pocket = features
            .iter()
            .find(|f| f.kind == "pocket")
            .expect("pocket candidate");
        assert!(
            (pocket.size_x_mm.unwrap() - 20.0).abs() <= 0.05,
            "{pocket:?}"
        );
        assert!(
            (pocket.size_y_mm.unwrap() - 10.0).abs() <= 0.05,
            "{pocket:?}"
        );
        assert!((pocket.depth_mm - 3.0).abs() <= 0.05, "{pocket:?}");
        assert_eq!(pocket.open_sides, Some(0));
    }

    #[test]
    fn round_bearing_seat_floor_is_not_a_pocket() {
        let features = discover(&round_seat_in_block());
        assert!(!features.iter().any(|f| f.kind == "pocket"), "{features:?}");
        assert!(
            features
                .iter()
                .any(|f| f.kind == "bearing_seat_candidate" || f.kind == "counterbore"),
            "{features:?}"
        );
    }

    fn fixture_mesh(name: &str) -> Mesh {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        crate::load(path).expect("load committed STL fixture")
    }

    #[test]
    fn openscad_round_bearing_seat_fixture_is_not_a_pocket() {
        let features = discover(&fixture_mesh("bearing_seat_housing.stl"));
        assert!(
            !features.iter().any(|f| f.kind == "pocket"),
            "round seat annulus must not be reported as a pocket: {features:?}"
        );
        assert!(
            features.iter().any(|f| {
                matches!(f.kind, "counterbore" | "bearing_seat_candidate")
                    && (f.diameter_mm - 22.02).abs() <= 0.15
            }),
            "expected Ø22.02 seat candidate: {features:?}"
        );
    }

    #[test]
    fn openscad_rounded_rectangle_fixture_is_one_pocket() {
        let features = discover(&fixture_mesh("rounded_pocket_plate.stl"));
        let pockets = features
            .iter()
            .filter(|feature| feature.kind == "pocket")
            .collect::<Vec<_>>();
        assert_eq!(pockets.len(), 1, "{features:?}");
        let pocket = pockets[0];
        // 0.1 mm covers float32 STL coordinates and faceted corner tessellation while
        // remaining small relative to the 2 mm corner radius.
        assert!(
            (pocket.size_x_mm.unwrap() - 20.0).abs() <= 0.1,
            "{pocket:?}"
        );
        assert!(
            (pocket.size_y_mm.unwrap() - 10.0).abs() <= 0.1,
            "{pocket:?}"
        );
        assert!((pocket.depth_mm - 3.0).abs() <= 0.05, "{pocket:?}");
    }

    #[test]
    fn cube_and_through_slot_do_not_report_pockets() {
        assert!(
            !discover(&pocket_plate_without_floor())
                .iter()
                .any(|f| f.kind == "pocket")
        );
        let cube = box_with_holes([20.0, 20.0, 10.0], &[], 32);
        assert!(
            !discover(&cube).iter().any(|f| f.kind == "pocket"),
            "plain cube must not produce a pocket"
        );
    }

    #[test]
    fn mesh_only_discovery_measures_a_cylindrical_wall() {
        let mesh = tube(4.0, 12.0, false);
        let candidates = discover(&mesh);
        let shaft = candidates
            .iter()
            .find(|f| f.kind == "shaft")
            .expect("shaft candidate");
        assert!(
            (shaft.diameter_mm - 8.0).abs() < 0.05,
            "{}",
            shaft.diameter_mm
        );
        assert!((shaft.depth_mm - 12.0).abs() < 1e-6);
        assert_eq!(shaft.triangle_count, 96);
        assert!(shaft.fit_residual_mm < 0.01);
    }

    fn find_hole(mesh: &Mesh, diameter: f64) -> FeatureCandidate {
        discover(mesh)
            .into_iter()
            .find(|candidate| {
                candidate.kind == "hole" && (candidate.diameter_mm - diameter).abs() < 0.1
            })
            .unwrap_or_else(|| panic!("missing Ø{diameter} hole candidate: {:?}", discover(mesh)))
    }

    #[test]
    fn mesh_only_box_has_a_measured_through_hole() {
        let mesh = box_with_hole([20.0, 20.0, 10.0], 5.0, None, 32);
        let hole = find_hole(&mesh, 5.0);
        let polygon_inscribed = 5.0 * (std::f64::consts::PI / 32.0).cos();
        let polygon_circumscribed = 5.0 / (std::f64::consts::PI / 32.0).cos();
        assert!(hole.diameter_mm >= polygon_inscribed && hole.diameter_mm <= polygon_circumscribed);
        assert!(hole.through);
        assert!((hole.depth_mm - 10.0).abs() <= 0.01);
    }

    #[test]
    fn mesh_only_box_discovers_coarse_eight_to_eighteen_facet_holes() {
        for facets in 8..=18 {
            for diameter in [3.4, 11.0] {
                let mesh = box_with_hole([40.0, 40.0, 6.0], diameter, None, facets);
                let hole = find_hole(&mesh, diameter);
                assert!(hole.through, "facets={facets}");
                assert!((hole.depth_mm - 6.0).abs() <= 0.01, "facets={facets}");
                assert_eq!(discover(&mesh).len(), 1, "facets={facets}");
            }
        }
    }

    #[test]
    fn square_and_hexagon_holes_are_not_circular_holes() {
        for facets in [4, 6] {
            let mesh = box_with_hole([40.0, 40.0, 6.0], 8.0, None, facets);
            assert!(discover(&mesh).iter().all(|f| f.kind != "hole"));
        }
    }

    #[test]
    fn rectangles_with_chamfered_corners_are_not_circular_holes() {
        // Corners of a square with 45 degree chamfers lie on one circle, but not evenly.
        let ring = [
            [5.0, -3.0],
            [5.0, 3.0],
            [3.0, 5.0],
            [-3.0, 5.0],
            [-5.0, 3.0],
            [-5.0, -3.0],
            [-3.0, -5.0],
            [3.0, -5.0],
        ];
        let pocket = closed_wall(&ring, 6.0);
        let mut boss = pocket.clone();
        for face in &mut boss.faces {
            face.swap(0, 1);
        }
        for mesh in [boss, pocket] {
            assert!(discover(&mesh).iter().all(|f| f.kind != "hole"));
        }
    }

    #[test]
    fn a_countersink_does_not_hide_a_hole() {
        // A 45 degree countersink turns as much at the rim of the hole as an 8-facet hole does per facet.
        for facets in [8, 12, 32] {
            let mut mesh = box_with_hole([40.0, 40.0, 6.0], 4.0, None, facets);
            let ring = |r: f64, z: f64, i: usize| {
                let a = std::f64::consts::TAU * (i % facets) as f64 / facets as f64;
                [r * a.cos(), r * a.sin(), z]
            };
            for i in 0..facets {
                quad(
                    &mut mesh,
                    ring(2.0, 3.0, i),
                    ring(4.0, 5.0, i),
                    ring(4.0, 5.0, i + 1),
                    ring(2.0, 3.0, i + 1),
                );
            }
            assert!((find_hole(&mesh, 4.0).depth_mm - 6.0).abs() <= 0.01);
        }
    }

    #[test]
    fn mesh_only_box_has_a_blind_hole() {
        let mesh = box_with_hole([20.0, 20.0, 10.0], 3.0, Some(4.0), 32);
        let hole = find_hole(&mesh, 3.0);
        assert!(!hole.through);
        assert!((hole.depth_mm - 4.0).abs() <= 0.01);
    }

    #[test]
    fn plain_through_hole_does_not_create_a_stepped_bore() {
        let mesh = box_with_hole([20.0, 20.0, 10.0], 3.4, None, 48);
        let candidates = discover(&mesh);
        assert_eq!(candidates.iter().filter(|c| c.kind == "hole").count(), 1);
        assert!(!candidates.iter().any(|c| matches!(
            c.kind,
            "stepped_bore" | "counterbore" | "bearing_seat_candidate"
        )));
    }

    #[test]
    fn equal_parallel_holes_at_different_places_are_both_reported() {
        let mesh = box_with_holes([20.0, 20.0, 10.0], &[(5.0, None), (5.0, None)], 32);
        let holes = discover(&mesh)
            .into_iter()
            .filter(|candidate| candidate.kind == "hole")
            .count();
        assert_eq!(holes, 2);
    }

    #[test]
    fn mesh_only_box_discovers_both_through_and_blind_holes() {
        let mesh = box_with_holes([20.0, 20.0, 10.0], &[(5.0, None), (3.0, Some(4.0))], 32);
        let holes = discover(&mesh)
            .into_iter()
            .filter(|candidate| candidate.kind == "hole")
            .collect::<Vec<_>>();
        assert_eq!(holes.len(), 2, "{holes:?}");
        let through = holes
            .iter()
            .find(|candidate| candidate.through)
            .expect("through hole");
        let blind = holes
            .iter()
            .find(|candidate| !candidate.through)
            .expect("blind hole");
        assert!((through.diameter_mm - 5.0).abs() < 0.05);
        assert!((through.depth_mm - 10.0).abs() <= 0.01);
        assert!((blind.diameter_mm - 3.0).abs() < 0.05);
        assert!((blind.depth_mm - 4.0).abs() <= 0.01);
    }

    #[test]
    fn h4_hole_discovery_returns_the_complete_candidate_inventory() {
        let mesh = box_with_holes([20.0, 20.0, 10.0], &[(5.0, None), (3.0, Some(4.0))], 32);
        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 2, "{candidates:?}");
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| (
                    candidate.kind,
                    candidate.through,
                    candidate.size_x_mm,
                    candidate.size_y_mm,
                    candidate.open_sides,
                ))
                .collect::<Vec<_>>(),
            vec![
                ("hole", false, None, None, None),
                ("hole", true, None, None, None)
            ],
            "{candidates:?}"
        );
        assert!(
            (candidates[0].diameter_mm - 3.0).abs() < 0.05,
            "{candidates:?}"
        );
        assert!(
            (candidates[0].depth_mm - 4.0).abs() <= 0.01,
            "{candidates:?}"
        );
        assert!(
            (candidates[1].diameter_mm - 5.0).abs() < 0.05,
            "{candidates:?}"
        );
        assert!(
            (candidates[1].depth_mm - 10.0).abs() <= 0.01,
            "{candidates:?}"
        );
    }

    #[test]
    fn h4_stepped_bore_reports_both_walls_and_one_measured_step() {
        // The small wall starts at the shoulder, as it does in OpenSCAD meshes.
        let candidates = discover(&stepped_hole_mesh_from(3.4, 6.0, 2.0, 12.0, 2.0));
        assert_eq!(candidates.len(), 3, "{candidates:?}");
        let holes = candidates
            .iter()
            .filter(|candidate| candidate.kind == "hole")
            .collect::<Vec<_>>();
        assert_eq!(holes.len(), 2, "{candidates:?}");
        assert!(
            (holes[0].diameter_mm - 3.4).abs() < 0.05
                && (holes[0].depth_mm - 10.0).abs() <= 0.01
                && !holes[0].through,
            "{candidates:?}"
        );
        assert!(
            (holes[1].diameter_mm - 6.0).abs() < 0.05
                && (holes[1].depth_mm - 2.0).abs() <= 0.01
                && !holes[1].through,
            "{candidates:?}"
        );
        let step = candidates
            .iter()
            .find(|candidate| candidate.kind == "counterbore")
            .expect("counterbore candidate");
        assert!((step.size_x_mm.unwrap() - 6.0).abs() < 0.05, "{step:?}");
        assert!((step.size_y_mm.unwrap() - 3.4).abs() < 0.05, "{step:?}");
        assert!((step.depth_mm - 2.0).abs() <= 0.01, "{step:?}");
    }

    #[test]
    fn h4_pocket_inventory_keeps_floor_dimensions_and_depth() {
        let candidates = discover(&pocket_plate());
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        let pocket = &candidates[0];
        assert_eq!(pocket.kind, "pocket");
        assert!(
            (pocket.size_x_mm.unwrap() - 20.0).abs() <= 0.05,
            "{pocket:?}"
        );
        assert!(
            (pocket.size_y_mm.unwrap() - 10.0).abs() <= 0.05,
            "{pocket:?}"
        );
        assert!((pocket.depth_mm - 3.0).abs() <= 0.05, "{pocket:?}");
        assert_eq!(pocket.open_sides, Some(0));
    }

    #[test]
    fn h4_vector_and_triangle_primitives_preserve_scale() {
        assert_eq!(unit([0.0, 0.0, 0.0]), None);
        assert_eq!(unit([1e-10, 0.0, 0.0]), None);
        assert_eq!(unit([3.0, 0.0, 0.0]), Some([1.0, 0.0, 0.0]));
        assert!(
            (triangle_area([[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 3.0, 0.0]]) - 6.0).abs()
                < 1e-12
        );
    }

    #[test]
    fn h4_circle_fit_recovers_offset_five_and_six_point_rings() {
        let ring = |angles: &[f64]| {
            angles
                .iter()
                .map(|angle| [4.0 + 2.75 * angle.cos(), -3.0 + 2.75 * angle.sin(), 1.5])
                .collect::<Vec<_>>()
        };
        let five = [0.0, 0.7, 1.5, 2.8, 4.1];
        assert!(circle_fit(&ring(&five), [0.0, 0.0, 1.0]).is_none());
        let six = [0.0, 0.3, 1.0, 1.9, 3.8, 5.4];
        let (center, radius, residual, _, _) =
            circle_fit(&ring(&six), [0.0, 0.0, 1.0]).expect("six point circle");
        assert!((center[0] - 4.0).abs() < 1e-10, "{center:?}");
        assert!((center[1] + 3.0).abs() < 1e-10, "{center:?}");
        assert!((center[2] - 1.5).abs() < 1e-10, "{center:?}");
        assert!((radius - 2.75).abs() < 1e-10, "{radius}");
        assert!(residual < 1e-10, "{residual}");
    }

    #[test]
    fn h4_cylindrical_candidate_reports_measured_geometry_and_classification() {
        let mut mesh = tube(2.5, 7.0, true);
        for point in &mut mesh.vertices {
            point[0] += 4.0;
            point[1] -= 3.0;
            point[2] += 2.0;
        }
        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        let hole = &candidates[0];
        assert_eq!(hole.kind, "hole");
        assert!(hole.through);
        assert!((hole.axis_point[0] - 4.0).abs() < 1e-8, "{hole:?}");
        assert!((hole.axis_point[1] + 3.0).abs() < 1e-8, "{hole:?}");
        assert!((hole.diameter_mm - 5.0).abs() < 0.05, "{hole:?}");
        assert!((hole.depth_mm - 7.0).abs() < 1e-8, "{hole:?}");
        assert!(hole.angular_coverage_deg > 350.0, "{hole:?}");
        assert!(hole.confidence > 0.9, "{hole:?}");
    }

    #[test]
    fn h4_tilted_cylinder_reports_axis_point_direction_and_confidence() {
        let axis = unit([-1.0, 2.0, 3.0]).unwrap();
        let center = [4.0, -3.0, 2.0];
        let height = 8.0;
        let mesh = transformed_tube(2.5, height, true, axis, center);
        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        let candidate = &candidates[0];
        assert_eq!(candidate.kind, "hole");
        assert!(
            dot(candidate.axis_direction, mul(axis, -1.0)) > 0.999_999,
            "{candidate:?}"
        );
        let expected_point = add(center, mul(axis, height * 0.5));
        for k in 0..3 {
            assert!(
                (candidate.axis_point[k] - expected_point[k]).abs() < 1e-7,
                "{candidate:?}"
            );
        }
        assert!((candidate.depth_mm - height).abs() < 1e-7, "{candidate:?}");
        assert!(
            (candidate.angular_coverage_deg - 352.5).abs() < 1e-7,
            "{candidate:?}"
        );
        assert!(candidate.fit_residual_mm < 1e-8, "{candidate:?}");
        assert!(
            (candidate.confidence - 352.5 / 360.0).abs() < 1e-7,
            "{candidate:?}"
        );
    }

    #[test]
    fn h4_sub_ninety_degree_cylinder_arc_is_not_a_candidate() {
        let mesh = tube_arc(2.0, 5.0, 75.0, 8);
        assert!(
            discover(&mesh).is_empty(),
            "partial arc: {:?}",
            discover(&mesh)
        );
    }

    #[test]
    fn h4_stepped_and_pocket_candidates_report_sizes_confidence_and_wall_count() {
        let stepped = discover(&stepped_hole_mesh_from(4.0, 9.0, 2.5, 10.0, 2.5));
        let step = stepped
            .iter()
            .find(|candidate| candidate.kind == "bearing_seat_candidate")
            .expect("stepped bore");
        assert!((step.size_x_mm.unwrap() - 9.0).abs() < 0.05, "{step:?}");
        assert!((step.size_y_mm.unwrap() - 4.0).abs() < 0.05, "{step:?}");
        assert!((step.depth_mm - 2.5).abs() < 0.05, "{step:?}");
        assert!(step.confidence <= 0.6, "{step:?}");

        let candidates = discover(&pocket_plate());
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        let pocket = &candidates[0];
        assert_eq!(pocket.open_sides, Some(0));
        assert!(
            (pocket.size_x_mm.unwrap() - 20.0).abs() < 0.05,
            "{pocket:?}"
        );
        assert!(
            (pocket.size_y_mm.unwrap() - 10.0).abs() < 0.05,
            "{pocket:?}"
        );
        assert!((pocket.depth_mm - 3.0).abs() < 0.05, "{pocket:?}");
        assert!((pocket.confidence - 0.6).abs() < 1e-12, "{pocket:?}");
    }

    #[test]
    fn h4_equal_diameter_parallel_holes_remain_separate_candidates() {
        let mesh = box_with_holes([24.0, 20.0, 10.0], &[(4.0, None), (4.0, None)], 48);
        let holes = discover(&mesh)
            .into_iter()
            .filter(|candidate| candidate.kind == "hole")
            .collect::<Vec<_>>();
        assert_eq!(holes.len(), 2, "{holes:?}");
        assert!((holes[0].diameter_mm - 4.0).abs() < 0.05, "{holes:?}");
        assert!((holes[1].diameter_mm - 4.0).abs() < 0.05, "{holes:?}");
        assert!((holes[1].axis_point[0] - holes[0].axis_point[0]).abs() > 10.0);
    }

    #[test]
    fn h4_collinear_cylinder_fragments_are_one_candidate() {
        let mut mesh = tube(2.0, 6.0, false);
        let mut second = tube(2.0, 6.0, false);
        for point in &mut second.vertices {
            point[0] += 0.05;
            point[2] += 4.0;
        }
        let offset = u32::try_from(mesh.vertices.len()).expect("small fixed test mesh");
        mesh.vertices.extend(second.vertices);
        mesh.faces.extend(
            second
                .faces
                .into_iter()
                .map(|face| face.map(|index| index + offset)),
        );

        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert_eq!(candidates[0].kind, "shaft");
        assert!(
            (candidates[0].diameter_mm - 4.0).abs() < 0.05,
            "{candidates:?}"
        );
    }

    #[test]
    fn h4_three_wall_pockets_are_reported_with_lower_confidence() {
        for missing_wall in 0..4 {
            let mut mesh = pocket_plate();
            mesh.faces = mesh
                .faces
                .into_iter()
                .enumerate()
                // pocket_plate appends its four two-triangle walls after 18 exterior and top triangles.
                .filter_map(|(index, face)| (!(18..26).contains(&index)).then_some(face))
                .collect();
            let walls = [
                [[0.0, -5.0, 5.0], [-10.0, -5.0, 8.0], [10.0, -5.0, 8.0]],
                [[0.0, 5.0, 5.0], [10.0, 5.0, 8.0], [-10.0, 5.0, 8.0]],
                [[-10.0, 0.0, 5.0], [-10.0, 5.0, 8.0], [-10.0, -5.0, 8.0]],
                [[10.0, 0.0, 5.0], [10.0, -5.0, 8.0], [10.0, 5.0, 8.0]],
            ];
            for (index, wall) in walls.into_iter().enumerate() {
                if index != missing_wall {
                    triangle(&mut mesh, wall);
                }
            }

            let features = discover(&mesh);
            let pocket = features
                .iter()
                .find(|candidate| candidate.kind == "pocket")
                .unwrap_or_else(|| panic!("missing-wall {missing_wall}: {features:?}"));
            assert_eq!(pocket.size_x_mm, Some(20.0), "{pocket:?}");
            assert_eq!(pocket.size_y_mm, Some(10.0), "{pocket:?}");
            assert_eq!(pocket.open_sides, Some(0), "{pocket:?}");
            assert!((pocket.confidence - 0.5).abs() < 1e-12, "{pocket:?}");
        }
    }

    #[test]
    fn h4_rectangular_pocket_walls_scale_against_their_own_floor_extent() {
        let mut mesh = pocket_plate();
        mesh.faces = mesh
            .faces
            .into_iter()
            .enumerate()
            .filter_map(|(index, face)| (!(18..26).contains(&index)).then_some(face))
            .collect();
        for point in &mut mesh.vertices {
            point[1] *= 0.3;
        }
        for wall in [
            [[0.0, -1.5, 5.0], [-10.0, -1.5, 8.0], [10.0, -1.5, 8.0]],
            [[0.0, 1.5, 5.0], [10.0, 1.5, 8.0], [-10.0, 1.5, 8.0]],
            [[-10.0, 0.0, 5.0], [-10.0, 1.5, 8.0], [-10.0, -1.5, 8.0]],
            [[10.0, 0.0, 5.0], [10.0, -1.5, 8.0], [10.0, 1.5, 8.0]],
        ] {
            triangle(&mut mesh, wall);
        }

        let features = discover(&mesh);
        let pocket = features
            .iter()
            .find(|candidate| candidate.kind == "pocket")
            .expect("non-square pocket candidate");
        assert!(
            (pocket.size_x_mm.unwrap() - 20.0).abs() < 1e-12,
            "{pocket:?}"
        );
        assert!(
            (pocket.size_y_mm.unwrap() - 3.0).abs() < 1e-12,
            "{pocket:?}"
        );
        assert!((pocket.confidence - 0.6).abs() < 1e-12, "{pocket:?}");
    }

    #[test]
    fn h4_one_square_millimetre_pocket_floor_is_kept() {
        let mut mesh = pocket_plate();
        for point in &mut mesh.vertices {
            point[0] *= 0.05;
            point[1] *= 0.1;
        }
        let features = discover(&mesh);
        let pockets = features
            .iter()
            .filter(|candidate| candidate.kind == "pocket")
            .collect::<Vec<_>>();
        assert_eq!(pockets.len(), 1, "{features:?}");
        assert!((pockets[0].size_x_mm.unwrap() - 1.0).abs() < 1e-12);
        assert!((pockets[0].size_y_mm.unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn h4_subsquare_millimetre_floor_is_not_a_pocket() {
        let mut mesh = pocket_plate();
        for point in &mut mesh.vertices {
            point[0] *= 0.04;
            point[1] *= 0.08;
        }
        assert!(
            !discover(&mesh)
                .iter()
                .any(|candidate| candidate.kind == "pocket"),
            "floor bounding area below one square millimetre must be excluded"
        );
    }

    #[test]
    fn h4_circle_fit_reports_nonzero_radial_residual() {
        let points = (0..32)
            .map(|index| {
                let angle = std::f64::consts::TAU * f64::from(index) / 32.0;
                let radius = 3.0 * (1.0 + 0.025 * (3.0 * angle).sin());
                [2.0 + radius * angle.cos(), -1.0 + radius * angle.sin(), 4.0]
            })
            .collect::<Vec<_>>();
        let (center, radius, residual, _, _) =
            circle_fit(&points, [0.0, 0.0, 1.0]).expect("noisy circular sample");
        assert!((center[0] - 2.0).abs() < 0.01, "{center:?}");
        assert!((center[1] + 1.0).abs() < 0.01, "{center:?}");
        assert!((radius - 3.0).abs() < 0.02, "{radius}");
        assert!((0.02..0.08).contains(&residual), "{residual}");
    }

    #[test]
    fn h4_parallel_offset_bore_walls_do_not_form_a_stepped_candidate() {
        let mut mesh = stepped_hole_mesh(4.0, 8.0, 2.0, 10.0);
        // The small wall occupies the vertices after the large wall's 192 triangles.
        for point in &mut mesh.vertices[576..1152] {
            point[0] += 0.2;
        }
        let candidates = discover(&mesh);
        assert_eq!(
            candidates
                .iter()
                .filter(|candidate| candidate.kind == "hole")
                .count(),
            2,
            "{candidates:?}"
        );
        assert!(
            !candidates.iter().any(|candidate| {
                matches!(
                    candidate.kind,
                    "counterbore" | "bearing_seat_candidate" | "stepped_bore"
                )
            }),
            "offset walls have no coaxial step: {candidates:?}"
        );
    }

    #[test]
    fn h4_angled_bore_walls_do_not_form_a_stepped_candidate() {
        let mut mesh = stepped_hole_mesh(4.0, 8.0, 2.0, 10.0);
        let slope = 2.0_f64.to_radians().tan();
        for point in &mut mesh.vertices[576..1152] {
            point[0] += (point[2] - 2.0) * slope;
        }
        let candidates = discover(&mesh);
        assert_eq!(
            candidates
                .iter()
                .filter(|candidate| candidate.kind == "hole")
                .count(),
            2,
            "{candidates:?}"
        );
        assert!(
            !candidates.iter().any(|candidate| {
                matches!(
                    candidate.kind,
                    "counterbore" | "bearing_seat_candidate" | "stepped_bore"
                )
            }),
            "angled walls have no coaxial step: {candidates:?}"
        );
    }

    #[test]
    fn h4_wide_cylinder_arc_reports_its_measured_coverage() {
        let mesh = tube_arc(2.0, 5.0, 120.0, 16);
        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert_eq!(candidates[0].kind, "hole");
        assert!((candidates[0].angular_coverage_deg - 120.0).abs() < 1e-8);
        assert!((candidates[0].diameter_mm - 4.0).abs() < 0.05);
    }

    #[test]
    fn h4_axis_aligned_holes_keep_measured_direction_depth_and_through_state() {
        for axis in [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]] {
            let mesh = transformed_tube(2.5, 9.0, true, axis, [3.0, -4.0, 2.0]);
            let candidates = discover(&mesh);
            assert_eq!(candidates.len(), 1, "{candidates:?}");
            let hole = &candidates[0];
            assert_eq!(hole.kind, "hole");
            assert!(hole.through);
            assert!((hole.diameter_mm - 5.0).abs() < 0.05, "{hole:?}");
            assert!((hole.depth_mm - 9.0).abs() < 1e-8, "{hole:?}");
            let mut expected = unit(axis).unwrap();
            if expected
                .iter()
                .find(|component| component.abs() > 1e-8)
                .unwrap()
                < &0.0
            {
                expected = mul(expected, -1.0);
            }
            assert!(dot(hole.axis_direction, expected) > 0.999_999, "{hole:?}");
        }
    }

    #[test]
    fn mesh_only_discovery_does_not_report_planar_cube_faces() {
        let mut mesh = Mesh::default();
        let v = [
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [1.0, 1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, 1.0],
            [-1.0, 1.0, 1.0],
        ];
        mesh.vertices.extend(v);
        mesh.faces.extend([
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
        ]);
        assert!(discover(&mesh).is_empty());
        assert!(
            !discover(&mesh).iter().any(|f| f.kind == "pocket"),
            "plain cube must not produce a pocket"
        );
    }

    fn append(mesh: &mut Mesh, other: Mesh) {
        let offset = u32::try_from(mesh.vertices.len()).expect("small fixed test mesh");
        mesh.vertices.extend(other.vertices);
        mesh.faces
            .extend(other.faces.into_iter().map(|f| f.map(|i| i + offset)));
    }

    fn stepped_kinds(candidates: &[FeatureCandidate]) -> Vec<&'static str> {
        candidates
            .iter()
            .map(|c| c.kind)
            .filter(|kind| {
                matches!(
                    *kind,
                    "counterbore" | "bearing_seat_candidate" | "stepped_bore"
                )
            })
            .collect()
    }

    #[test]
    fn h4_circle_fit_reference_basis_and_degenerate_samples() {
        // |axis.x| == 0.8 exactly selects the Y reference vector, so u = axis x Y = +Z.
        let axis = [0.8, 0.6, 0.0];
        let e2 = [-0.6, 0.8, 0.0];
        let points = (0..8)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 8.0;
                add(
                    [1.0, 2.0, 3.0],
                    add(mul([0.0, 0.0, 1.0], 2.0 * a.cos()), mul(e2, 2.0 * a.sin())),
                )
            })
            .collect::<Vec<_>>();
        let (_, radius, _, u, _) = circle_fit(&points, axis).expect("circle in the tilted plane");
        assert!((radius - 2.0).abs() < 1e-9, "{radius}");
        assert!(u[2] > 0.999_999, "{u:?}");
        // Coincident samples leave a zero pivot: no circle.
        assert!(circle_fit(&[[1.0, 2.0, 3.0]; 6], [0.0, 0.0, 1.0]).is_none());
    }

    fn mini_pocket(walls: usize, bases: usize) -> Mesh {
        let mut mesh = Mesh::default();
        quad(
            &mut mesh,
            [-10.0, -5.0, 5.0],
            [10.0, -5.0, 5.0],
            [10.0, 5.0, 5.0],
            [-10.0, 5.0, 5.0],
        );
        for wall in [
            [[0.0, -5.0, 5.0], [-10.0, -5.0, 8.0], [10.0, -5.0, 8.0]],
            [[0.0, 5.0, 5.0], [10.0, 5.0, 8.0], [-10.0, 5.0, 8.0]],
            [[-10.0, 0.0, 5.0], [-10.0, 5.0, 8.0], [-10.0, -5.0, 8.0]],
            [[10.0, 0.0, 5.0], [10.0, -5.0, 8.0], [10.0, 5.0, 8.0]],
        ]
        .into_iter()
        .take(walls)
        {
            triangle(&mut mesh, wall);
        }
        for i in 0..bases {
            let x = 30.0 + 10.0 * f64::from(u32::try_from(i).unwrap());
            triangle(
                &mut mesh,
                [[x, 0.0, 0.0], [x, 1.0, 0.0], [x + 1.0, 0.0, 0.0]],
            );
        }
        mesh
    }

    #[test]
    fn h4_discovery_needs_at_least_eight_mesh_faces() {
        let seven = mini_pocket(4, 1);
        assert_eq!(seven.faces.len(), 7);
        assert!(discover(&seven).is_empty(), "{:?}", discover(&seven));
        let eight = mini_pocket(4, 2);
        let pockets = discover(&eight);
        assert_eq!(pockets.len(), 1, "{pockets:?}");
        assert_eq!(pockets[0].kind, "pocket");
        assert!((pockets[0].depth_mm - 3.0).abs() < 1e-12, "{pockets:?}");
    }

    #[test]
    fn h4_vertex_only_contact_does_not_join_a_cylinder_region() {
        let mut mesh = tube(4.0, 12.0, false);
        // Tangent plane x = 4 touches the tube only at its top vertex (4, 0, 12).
        triangle(
            &mut mesh,
            [[4.0, 0.0, 12.0], [4.0, 50.0, 12.0], [4.0, 50.0, 17.0]],
        );
        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert_eq!(candidates[0].kind, "shaft");
        assert_eq!(candidates[0].triangle_count, 96, "{candidates:?}");
        assert!(
            (candidates[0].diameter_mm - 8.0).abs() < 0.05,
            "{candidates:?}"
        );
    }

    #[test]
    fn h4_short_arc_with_one_small_normal_eigenvalue_keeps_its_axis() {
        // Five 18.5 degree segments: the in-plane eigenvalue of sum(n n^T) is about 1.85,
        // so only the shifted (cov + I) inverse iteration converges to the cylinder axis.
        let candidates = discover(&tube_arc(2.0, 5.0, 92.5, 5));
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert!(
            (candidates[0].angular_coverage_deg - 92.5).abs() < 1e-8,
            "{candidates:?}"
        );
        assert!(
            dot(candidates[0].axis_direction, [0.0, 0.0, 1.0]).abs() > 0.999_999,
            "{candidates:?}"
        );
    }

    #[test]
    fn h4_cone_and_elliptical_walls_are_not_cylinders() {
        // Frustum: facet normals have an axial component of about 0.05.
        let mut cone = tube(4.0, 1.0, true);
        for point in &mut cone.vertices[48..] {
            point[0] *= 4.05 / 4.0;
            point[1] *= 4.05 / 4.0;
        }
        assert!(discover(&cone).is_empty(), "{:?}", discover(&cone));
        // Ellipse 1.2 x 0.8: circle-fit residual is above 8 % of the radius.
        let mut ellipse = tube(1.0, 4.0, true);
        for point in &mut ellipse.vertices {
            point[0] *= 1.2;
            point[1] *= 0.8;
        }
        assert!(discover(&ellipse).is_empty(), "{:?}", discover(&ellipse));
    }

    /// Closed inward wall through the given XY vertices, from z = 0 to `height`.
    fn closed_wall(xy: &[[f64; 2]], height: f64) -> Mesh {
        let mut mesh = Mesh::default();
        for z in [0.0, height] {
            mesh.vertices.extend(xy.iter().map(|p| [p[0], p[1], z]));
        }
        let n = u32::try_from(xy.len()).unwrap();
        for i in 0..n {
            let j = (i + 1) % n;
            mesh.faces.extend([[i, n + i, j], [j, n + i, n + j]]);
        }
        mesh
    }

    #[test]
    fn h4_cylinder_group_keeps_faces_within_radial_tolerance() {
        // Radius 3: the group tolerance is 0.025 * 3 + 0.02 = 0.095 mm. A 30 degree chord's
        // triangle centroids sit 0.0906 mm inside the circle (kept); a 32 degree chord's sit
        // 0.103 mm inside (dropped). The other 40 chords are 7.45 degrees.
        let mut angles = vec![0.0, 32.0];
        angles.extend((1..=20).map(|i| 32.0 + 7.45 * f64::from(i)));
        angles.push(angles[angles.len() - 1] + 30.0);
        angles.extend((1..20).map(|i| 211.0 + 7.45 * f64::from(i)));
        assert_eq!(angles.len(), 42);
        let xy = angles
            .iter()
            .map(|a: &f64| [3.0 * a.to_radians().cos(), 3.0 * a.to_radians().sin()])
            .collect::<Vec<_>>();
        let candidates = discover(&closed_wall(&xy, 6.0));
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        let hole = &candidates[0];
        assert_eq!(hole.kind, "hole");
        assert_eq!(hole.triangle_count, 82, "{hole:?}");
        assert!((hole.diameter_mm - 6.0).abs() < 1e-9, "{hole:?}");
    }

    #[test]
    fn h4_confidence_scales_coverage_by_the_residual_margin() {
        let xy = (0..48)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 48.0;
                let r = 3.0 * (1.0 + 0.02 * (3.0 * a).sin());
                [r * a.cos(), r * a.sin()]
            })
            .collect::<Vec<_>>();
        let candidates = discover(&closed_wall(&xy, 6.0));
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        let hole = &candidates[0];
        let radius = hole.diameter_mm * 0.5;
        assert!(hole.fit_residual_mm > 0.01, "{hole:?}");
        let expected =
            hole.angular_coverage_deg / 360.0 * (1.0 - hole.fit_residual_mm / (radius * 0.08));
        assert!((hole.confidence - expected).abs() < 1e-12, "{hole:?}");
        assert!(hole.confidence < 0.9, "{hole:?}");
    }

    #[test]
    fn h4_coverage_drops_near_duplicate_arc_angles() {
        // Angles -60..60 degrees in 7.5 degree steps plus a column 0.5 degree past the end.
        let mut angles = (0..=16)
            .map(|i| -60.0 + 7.5 * f64::from(i))
            .collect::<Vec<_>>();
        angles.push(60.5);
        let mut mesh = Mesh::default();
        for z in [0.0, 5.0] {
            for a in &angles {
                let a = f64::to_radians(*a);
                mesh.vertices.push([2.0 * a.cos(), 2.0 * a.sin(), z]);
            }
        }
        let count = u32::try_from(angles.len()).unwrap();
        for i in 0..count - 1 {
            let j = i + 1;
            mesh.faces
                .extend([[i, count + i, j], [j, count + i, count + j]]);
        }
        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert!(
            (candidates[0].angular_coverage_deg - 120.0).abs() < 1e-8,
            "{candidates:?}"
        );
    }

    #[test]
    fn h4_middle_diameter_hole_does_not_hide_a_counterbore() {
        let mut mesh = stepped_hole_mesh_from(3.4, 6.0, 2.0, 12.0, 2.0);
        let mut other = tube(2.5, 12.0, true);
        for point in &mut other.vertices {
            point[0] += 20.0;
        }
        append(&mut mesh, other);
        let candidates = discover(&mesh);
        assert_eq!(
            candidates.iter().filter(|c| c.kind == "hole").count(),
            3,
            "{candidates:?}"
        );
        assert_eq!(
            stepped_kinds(&candidates),
            vec!["counterbore"],
            "{candidates:?}"
        );
    }

    #[test]
    fn h4_very_small_coaxial_bore_still_forms_a_step() {
        let candidates = discover(&stepped_hole_mesh_from(0.8, 10.0, 2.0, 12.0, 2.0));
        assert_eq!(
            stepped_kinds(&candidates),
            vec!["bearing_seat_candidate"],
            "{candidates:?}"
        );
    }

    #[test]
    fn h4_tilted_small_bore_through_the_large_bore_centre_is_not_a_step() {
        let mut mesh = stepped_hole_mesh(1.0, 2.0, 2.0, 10.0);
        // Tilt the small wall 1.5 degrees about the large wall's axis point (0, 0, 1).
        let slope = 1.5_f64.to_radians().tan();
        for point in &mut mesh.vertices[576..1152] {
            point[0] += (point[2] - 1.0) * slope;
        }
        let candidates = discover(&mesh);
        assert_eq!(
            candidates.iter().filter(|c| c.kind == "hole").count(),
            2,
            "{candidates:?}"
        );
        assert!(stepped_kinds(&candidates).is_empty(), "{candidates:?}");
    }

    #[test]
    fn h4_equal_depth_coaxial_walls_are_not_a_stepped_candidate() {
        let candidates = discover(&stepped_hole_mesh_from(4.0, 8.0, 5.0, 10.0, 5.0));
        assert_eq!(
            candidates.iter().filter(|c| c.kind == "hole").count(),
            2,
            "{candidates:?}"
        );
        assert!(stepped_kinds(&candidates).is_empty(), "{candidates:?}");
    }

    #[test]
    fn h4_shoulder_is_the_large_wall_end_inside_the_small_wall_span() {
        // Large wall 0..10, small wall 7..10, annulus at z = 10 (the small wall's upper end).
        let upper = discover(&stepped_hole_mesh_from(3.0, 6.0, 10.0, 10.0, 7.0));
        assert_eq!(stepped_kinds(&upper).len(), 1, "{upper:?}");
        // Mirrored in z: large wall 7..10, small wall 0..10, annulus at z = 7. Both large
        // ends lie in the small span; the shoulder is the one farther from the small ends.
        let mut mirrored = stepped_hole_mesh_from(3.0, 6.0, 3.0, 10.0, 0.0);
        for point in &mut mirrored.vertices {
            point[2] = 10.0 - point[2];
        }
        for face in &mut mirrored.faces {
            face.swap(1, 2);
        }
        let lower = discover(&mirrored);
        assert_eq!(stepped_kinds(&lower).len(), 1, "{lower:?}");
    }

    #[test]
    fn h4_shoulder_annulus_area_counts_only_axial_faces_in_the_ring() {
        let mut mesh = stepped_hole_mesh_from(3.4, 6.0, 2.0, 12.0, 2.0);
        // Drop the 192 annulus triangles and add a 12 mm² axial face at shoulder height
        // whose centroid (radius 5.4) lies outside the 1.7..3.0 mm ring.
        let len = mesh.faces.len();
        mesh.faces.truncate(len - 192);
        triangle(
            &mut mesh,
            [[4.0, -6.0, 2.0], [6.0, -6.0, 2.0], [5.0, 6.0, 2.0]],
        );
        let candidates = discover(&mesh);
        assert_eq!(
            candidates.iter().filter(|c| c.kind == "hole").count(),
            2,
            "{candidates:?}"
        );
        assert!(stepped_kinds(&candidates).is_empty(), "{candidates:?}");
    }

    #[test]
    fn h4_partial_shoulder_annulus_is_judged_against_half_the_ring_area() {
        for (quads, expected) in [(38, 0), (58, 1)] {
            let mut mesh = stepped_hole_mesh_from(3.4, 6.0, 2.0, 12.0, 2.0);
            let len = mesh.faces.len();
            mesh.faces.truncate(len - 192 + 2 * quads);
            let candidates = discover(&mesh);
            assert_eq!(
                stepped_kinds(&candidates).len(),
                expected,
                "{quads} of 96 annulus quads: {candidates:?}"
            );
        }
    }

    #[test]
    fn h4_shifted_stepped_bore_still_exits_both_faces() {
        let mut mesh = stepped_hole_mesh_from(3.4, 6.0, 2.0, 12.0, 2.0);
        for point in &mut mesh.vertices {
            point[2] += 5.0;
        }
        let candidates = discover(&mesh);
        assert_eq!(
            stepped_kinds(&candidates),
            vec!["counterbore"],
            "{candidates:?}"
        );
    }

    fn lip_pocket(floor_z: f64, walls: [[Point; 3]; 3]) -> Mesh {
        let mut mesh = Mesh::default();
        quad(
            &mut mesh,
            [-5.0, -5.0, floor_z],
            [5.0, -5.0, floor_z],
            [5.0, 5.0, floor_z],
            [-5.0, 5.0, floor_z],
        );
        for wall in walls {
            triangle(&mut mesh, wall);
        }
        for x in [30.0, 40.0, 50.0] {
            triangle(
                &mut mesh,
                [[x, 0.0, 0.0], [x, 1.0, 0.0], [x + 1.0, 0.0, 0.0]],
            );
        }
        mesh
    }

    #[test]
    fn h4_floor_on_the_top_plane_is_not_a_pocket() {
        // Three inward sliver walls 24 nm tall make every other pocket test pass.
        let low = 8.0 - 2.4e-5;
        let mesh = lip_pocket(
            8.0,
            [
                [[-5.0, -5.0, 8.0], [5.0, -5.0, 8.0], [0.0, -5.0, low]],
                [[5.0, 5.0, 8.0], [-5.0, 5.0, 8.0], [0.0, 5.0, low]],
                [[-5.0, 5.0, 8.0], [-5.0, -5.0, 8.0], [-5.0, 0.0, low]],
            ],
        );
        assert!(
            !discover(&mesh).iter().any(|c| c.kind == "pocket"),
            "{:?}",
            discover(&mesh)
        );
    }

    #[test]
    fn h4_pocket_walls_may_sit_within_micrometres_of_floor_and_top() {
        // Floor 20 nm below the top: wall centroids lie 6.7 nm above the floor or below the top.
        let f = 8.0 - 2e-5;
        let mesh = lip_pocket(
            f,
            [
                [[-5.0, -5.0, f], [0.0, -5.0, 8.0], [5.0, -5.0, f]],
                [[5.0, 5.0, 8.0], [-5.0, 5.0, 8.0], [0.0, 5.0, f]],
                [[-5.0, 5.0, 8.0], [-5.0, -5.0, 8.0], [-5.0, 0.0, f]],
            ],
        );
        let pockets = discover(&mesh)
            .into_iter()
            .filter(|c| c.kind == "pocket")
            .collect::<Vec<_>>();
        assert_eq!(pockets.len(), 1, "{pockets:?}");
        assert!((pockets[0].confidence - 0.5).abs() < 1e-12, "{pockets:?}");
    }

    #[test]
    fn h4_short_wall_on_an_offset_pocket_floor_is_not_counted() {
        let build = |first_wall_half_length: f64| {
            let mut mesh = pocket_plate();
            mesh.faces = mesh
                .faces
                .into_iter()
                .enumerate()
                .filter_map(|(index, face)| (!(18..26).contains(&index)).then_some(face))
                .collect();
            let h = first_wall_half_length;
            for wall in [
                [[0.0, -5.0, 5.0], [-h, -5.0, 8.0], [h, -5.0, 8.0]],
                [[0.0, 5.0, 5.0], [10.0, 5.0, 8.0], [-10.0, 5.0, 8.0]],
                [[-10.0, 0.0, 5.0], [-10.0, 5.0, 8.0], [-10.0, -5.0, 8.0]],
            ] {
                triangle(&mut mesh, wall);
            }
            // Offset the floor so its X and Y extents are not interchangeable.
            for point in &mut mesh.vertices {
                point[0] += 110.0;
            }
            discover(&mesh)
                .into_iter()
                .filter(|c| c.kind == "pocket")
                .count()
        };
        assert_eq!(build(10.0), 1);
        // A 2 mm wall is under 25 % of the 20 mm floor side.
        assert_eq!(build(1.0), 0);
    }

    #[test]
    fn h4_six_triangle_region_can_be_a_ninety_degree_candidate() {
        // Vertical edges at -19.5, 0 and 19.5 degrees on radius 0.3, plus one far vertex at
        // radius 0.336 and +-57.5 degrees: two one-triangle end chords and two two-triangle
        // chords, every normal step under 19.9 degrees. All six triangles fit one circle and
        // cover just over 90 degrees, so a region and group of exactly six faces is kept.
        let p = |r: f64, deg: f64, z: f64| {
            let a = deg.to_radians();
            [r * a.cos(), r * a.sin(), z]
        };
        let h = 2.0;
        let (b, t) = (|d| p(0.3, d, 0.0), |d| p(0.3, d, h));
        let mut mesh = Mesh::default();
        for tri in [
            [b(-19.5), t(-19.5), p(0.336, -57.5, 0.0)],
            [b(-19.5), t(-19.5), b(0.0)],
            [b(0.0), t(-19.5), t(0.0)],
            [b(0.0), t(0.0), b(19.5)],
            [b(19.5), t(0.0), t(19.5)],
            [b(19.5), t(19.5), p(0.336, 57.5, 0.0)],
        ] {
            // Orient every facet towards the axis so all six are hole walls.
            let n = cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]));
            let centre = mul(add(add(tri[0], tri[1]), tri[2]), 1.0 / 3.0);
            if dot(n, centre) > 0.0 {
                triangle(&mut mesh, [tri[0], tri[2], tri[1]]);
            } else {
                triangle(&mut mesh, tri);
            }
        }
        // Two unrelated facets bring the mesh to the eight-face minimum.
        for x in [30.0, 40.0] {
            triangle(
                &mut mesh,
                [[x, 0.0, 0.0], [x, 1.0, 0.0], [x + 1.0, 0.0, 0.0]],
            );
        }
        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert_eq!(candidates[0].kind, "hole");
        assert_eq!(candidates[0].triangle_count, 6, "{candidates:?}");
        assert!(candidates[0].angular_coverage_deg >= 90.0, "{candidates:?}");
    }

    #[test]
    fn h4_three_chord_group_bridged_by_long_chords_is_kept() {
        // Radius 20, chords 11 | 28.8 | 11 | 28.8 | 11 degrees. The 28.8 degree chords stay in
        // the region (normal step 19.9 degrees) but their centroids sit 0.558 mm inside the
        // circle, beyond the 0.52 mm group tolerance, so the group is exactly six faces.
        let mut angles = vec![0.0];
        for step in [11.0, 28.8, 11.0, 28.8, 11.0] {
            angles.push(angles[angles.len() - 1] + step);
        }
        let mut mesh = Mesh::default();
        for z in [0.0, 5.0] {
            for a in &angles {
                let a = f64::to_radians(*a);
                mesh.vertices.push([20.0 * a.cos(), 20.0 * a.sin(), z]);
            }
        }
        let count = u32::try_from(angles.len()).unwrap();
        for i in 0..count - 1 {
            let j = i + 1;
            mesh.faces
                .extend([[i, count + i, j], [j, count + i, count + j]]);
        }
        let candidates = discover(&mesh);
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert_eq!(candidates[0].triangle_count, 6, "{candidates:?}");
        assert!(
            (candidates[0].angular_coverage_deg - 90.6).abs() < 1e-8,
            "{candidates:?}"
        );
    }

    #[test]
    fn h4_near_equal_diameter_skewed_walls_are_not_a_stepped_bore() {
        // Two hole walls 0.05 mm apart in diameter: the 10.05 mm wall (z 15..35, centre z 25)
        // is skewed 0.8 degrees, so its axis passes 10 * sin(0.8 deg) = 0.14 mm from the
        // 10 mm wall's centre (z 0..30): too far to merge as one hole, yet the 10 mm wall's own
        // axis meets the skewed wall's centre and a 3 mm² axial face sits in the 5..5.025 mm
        // ring at the z 15 shoulder. Walls of (nearly) one diameter are never a step.
        let tilt = 0.8_f64.to_radians();
        let large_axis = [0.0, tilt.sin(), tilt.cos()];
        let mut mesh = transformed_tube(
            5.025,
            20.0,
            true,
            large_axis,
            sub([0.0, 0.0, 25.0], mul(large_axis, 10.0)),
        );
        append(&mut mesh, tube(5.0, 30.0, true));
        let x = 5.0125;
        triangle(
            &mut mesh,
            [[x - 1.0, -1.0, 15.0], [x + 1.0, -1.0, 15.0], [x, 2.0, 15.0]],
        );
        let candidates = discover(&mesh);
        assert_eq!(
            candidates.iter().filter(|c| c.kind == "hole").count(),
            2,
            "{candidates:?}"
        );
        assert!(stepped_kinds(&candidates).is_empty(), "{candidates:?}");
    }
}
