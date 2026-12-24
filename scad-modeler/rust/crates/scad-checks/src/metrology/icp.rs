//! Point-to-plane iterative closest point registration against a nominal STL mesh.
use crate::metrology::scan::PointCloud;
use faer::Mat;
use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose},
};

/// Largest over smallest eigenvalue of the centred, size-normalised 6x6 normal matrix above
/// which the weakest direction is reported as unobservable (and is not moved by the solve).
/// Rotation columns are scaled by the RMS radius of the matched points about their centroid,
/// so the number does not depend on part size or on where the part sits in the frame.
pub const DEGENERACY_CONDITION_LIMIT: f64 = 1.0e4;
/// Adjacent facets meeting at less than this angle are treated as one smooth surface.
pub const SMOOTH_ANGLE_DEG: f64 = 30.;
const MAX_ITERATIONS: usize = 100;
const DEFAULT_TRIM_FRACTION: f64 = 0.8;
/// 1 um: below the noise of any scanner, so a match this close to the cutoff is not an outlier.
const OUTLIER_FLOOR_MM: f64 = 1e-3;
/// Larger scans are subsampled with a fixed stride while iterating; final statistics use all points.
const MAX_SOLVE_POINTS: usize = 50_000;

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn keep_count(count: usize, fraction: f64) -> usize {
    ((count as f64 * fraction).ceil() as usize).max(6)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Row-major rotation mapping scan coordinates into nominal coordinates.
    pub rotation: [[f64; 3]; 3],
    pub translation_mm: [f64; 3],
}

impl Transform {
    pub const IDENTITY: Self = Self {
        rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        translation_mm: [0.; 3],
    };
    pub fn apply(&self, p: Point) -> Point {
        add(mul(self.rotation, p), self.translation_mm)
    }
}

#[derive(Clone, Debug)]
pub struct IcpOptions {
    pub max_match_mm: f64,
    /// Fraction of all scan points expected to lie on the nominal (trimmed ICP overlap):
    /// the solve uses the closest `overlap_fraction * N` matches, and fewer matches than
    /// that within `max_match_mm` is a failed registration.
    pub overlap_fraction: f64,
    pub initial: Option<Transform>,
    pub multi_start: bool,
}

impl Default for IcpOptions {
    fn default() -> Self {
        Self {
            max_match_mm: 2.0,
            overlap_fraction: DEFAULT_TRIM_FRACTION,
            initial: None,
            multi_start: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct IcpResult {
    pub transform: Transform,
    /// RMS point-to-surface distance of the trimmed matches.
    pub rms_mm: f64,
    /// Matched scan points within `max_match_mm` over all scan points.
    pub overlap_fraction: f64,
    pub matched_points: usize,
    pub unmatched_points: usize,
    pub iterations: usize,
    pub converged: bool,
    pub condition_number: f64,
    /// Unit twist (rotation X/Y/Z in rad, translation X/Y/Z in mm, about the origin) of the
    /// weakest direction, present when `condition_number > DEGENERACY_CONDITION_LIMIT`.
    pub weak_direction: Option<[f64; 6]>,
}

struct Surface<'a> {
    mesh: &'a Mesh,
    query: QueryMesh,
    corner_normals: Vec<[Point; 3]>,
}

#[derive(Clone)]
struct Pair {
    distance: f64,
    point: Point,
    foot: Point,
    /// Facet normal: exact point-to-plane geometry for the solve.
    facet: Point,
    /// Smoothed normal of the surface the facets approximate: used for observability only.
    smooth: Point,
}

pub fn register(
    scan: &PointCloud,
    nominal: &Mesh,
    options: &IcpOptions,
) -> Result<IcpResult, String> {
    if scan.points.len() < 6 {
        return Err("ICP needs at least six scan points".into());
    }
    if !options.max_match_mm.is_finite() || options.max_match_mm <= 0. {
        return Err("max_match_mm must be positive and finite".into());
    }
    if !options.overlap_fraction.is_finite() || !(0.1..=1.0).contains(&options.overlap_fraction) {
        return Err("overlap_fraction must be in [0.1, 1]".into());
    }
    if scan.points.iter().flatten().any(|x| !x.is_finite()) {
        return Err("scan points must be finite".into());
    }
    let surface = Surface {
        mesh: nominal,
        query: QueryMesh::new(nominal).map_err(|e| e.to_string())?,
        corner_normals: corner_normals(nominal),
    };
    let stride = scan.points.len().div_ceil(MAX_SOLVE_POINTS);
    let sample: Vec<Point> = scan.points.iter().step_by(stride).copied().collect();
    let starts = if let Some(t) = options.initial {
        vec![t]
    } else if options.multi_start {
        let mut starts = vec![Transform::IDENTITY];
        starts.extend(axis_starts(&sample, nominal));
        starts
    } else {
        vec![Transform::IDENTITY]
    };
    let mut best: Option<IcpResult> = None;
    let mut errors = Vec::new();
    for start in starts {
        let result = iterate(&sample, &surface, start, options)
            .and_then(|(t, iterations)| diagnose(&scan.points, &surface, t, iterations, options));
        match result {
            Ok(r)
                if best.as_ref().is_none_or(|b| {
                    (r.matched_points, -r.rms_mm)
                        .partial_cmp(&(b.matched_points, -b.rms_mm))
                        .is_some_and(|order| order.is_gt())
                }) =>
            {
                best = Some(r)
            }
            Ok(_) => {}
            Err(e) => errors.push(e),
        }
    }
    best.ok_or_else(|| {
        errors.dedup();
        format!("ICP did not converge: {}", errors.join("; "))
    })
}

fn iterate(
    points: &[Point],
    surface: &Surface,
    mut transform: Transform,
    options: &IcpOptions,
) -> Result<(Transform, usize), String> {
    let mut last_rms = f64::INFINITY;
    for iteration in 1..=MAX_ITERATIONS {
        // Early iterations may match less than the declared overlap; only the final pose is held to it.
        let mut pairs = matches(points, surface, &transform, options.max_match_mm)?;
        if pairs.len() < 6 {
            return Err(format!(
                "only {} scan points lie within max_match_mm {} of the nominal",
                pairs.len(),
                options.max_match_mm
            ));
        }
        pairs.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        // The farthest matches can be the only walls that see a small shift: without them the shift stays and looks
        // unobservable. When all matches constrain more directions, this step uses them all. `diagnose` still trims,
        // so an outlier alone never makes the final pose look observable.
        let kept = pairs
            .get(..keep_count(points.len(), options.overlap_fraction))
            .unwrap_or(&pairs);
        let weak = weak_directions(system(kept, true).2)?;
        let (used, weak) = if weak.is_empty() {
            (kept, weak)
        } else {
            let all = weak_directions(system(&pairs, true).2)?;
            if all.len() < weak.len() {
                (pairs.as_slice(), all)
            } else {
                (kept, weak)
            }
        };
        let rms = rms(used);
        let (centre, scale, a, b) = system(used, false);
        let svd = a.thin_svd().map_err(|e| format!("ICP SVD failed: {e:?}"))?;
        let (s, u, v) = (svd.S(), svd.U(), svd.V());
        let s_max = (0..6).map(|k| s[k]).fold(0., f64::max);
        let mut step = [0.; 6];
        for k in 0..6 {
            if s[k] * s[k] * DEGENERACY_CONDITION_LIMIT < s_max * s_max {
                continue;
            }
            let ub = (0..b.nrows()).map(|i| u[(i, k)] * b[(i, 0)]).sum::<f64>() / s[k];
            for (j, x) in step.iter_mut().enumerate() {
                *x += v[(j, k)] * ub;
            }
        }
        // Directions the true (smoothed) surface does not constrain stay where the start put
        // them; otherwise facet noise drags a free rotation around and the solve never settles.
        for weak in weak {
            let along = (0..6).map(|j| step[j] * weak[j]).sum::<f64>();
            for (x, w) in step.iter_mut().zip(weak) {
                *x -= along * w;
            }
        }
        if step.iter().any(|x| !x.is_finite()) {
            return Err("ICP solve produced a non-finite step".into());
        }
        let w = mulv([step[0], step[1], step[2]], 1. / scale);
        transform = update_about(transform, w, [step[3], step[4], step[5]], centre);
        let motion_mm = norm(w) * scale + norm([step[3], step[4], step[5]]);
        if motion_mm < 1e-9 || (last_rms - rms).abs() < 1e-11 {
            return Ok((transform, iteration));
        }
        last_rms = rms;
    }
    Err(format!("ICP exceeded {MAX_ITERATIONS} iterations"))
}

fn diagnose(
    points: &[Point],
    surface: &Surface,
    transform: Transform,
    iterations: usize,
    options: &IcpOptions,
) -> Result<IcpResult, String> {
    let all = matches(points, surface, &transform, options.max_match_mm)?;
    let matched = all.len();
    let pairs = trim(all.clone(), points.len(), options)?;
    // On a near-exact scan the farthest 20 % can be every point of one wall, off by nanometres. Without them a well
    // constrained translation looks unobservable, so matches within OUTLIER_FLOOR_MM of the cutoff count here.
    let cutoff = pairs.last().map_or(0.0, |pair| pair.distance) + OUTLIER_FLOOR_MM;
    let seen: Vec<Pair> = all
        .into_iter()
        .filter(|pair| pair.distance <= cutoff)
        .collect();
    let (centre, scale, a, _) = system(&seen, true);
    let (condition_number, weakest) = condition(a)?;
    let weak_direction = (condition_number > DEGENERACY_CONDITION_LIMIT).then(|| {
        // Undo the size scaling and move the twist from the centroid to the origin.
        let w = mulv([weakest[0], weakest[1], weakest[2]], 1. / scale);
        let t = sub([weakest[3], weakest[4], weakest[5]], cross(w, centre));
        let twist = [w[0], w[1], w[2], t[0], t[1], t[2]];
        let n = twist.iter().map(|x| x * x).sum::<f64>().sqrt();
        twist.map(|x| x / n)
    });
    Ok(IcpResult {
        transform,
        rms_mm: rms(&pairs),
        overlap_fraction: matched as f64 / points.len() as f64,
        matched_points: matched,
        unmatched_points: points.len() - matched,
        iterations,
        converged: true,
        condition_number,
        weak_direction,
    })
}

/// Condition number of the normal matrix (squared singular-value ratio) and the weakest
/// right singular vector, in the scaled coordinates of `system`.
fn condition(a: Mat<f64>) -> Result<(f64, [f64; 6]), String> {
    let svd = a.thin_svd().map_err(|e| format!("ICP SVD failed: {e:?}"))?;
    let (s, v) = (svd.S(), svd.V());
    let k_min = (0..6).min_by(|x, y| s[*x].total_cmp(&s[*y])).unwrap_or(0);
    let s_max = (0..6).map(|k| s[k]).fold(0., f64::max);
    let condition = if s[k_min] > 0. {
        (s_max / s[k_min]).powi(2)
    } else {
        f64::INFINITY
    };
    Ok((condition, std::array::from_fn(|j| v[(j, k_min)])))
}

fn weak_directions(a: Mat<f64>) -> Result<Vec<[f64; 6]>, String> {
    let svd = a.thin_svd().map_err(|e| format!("ICP SVD failed: {e:?}"))?;
    let (s, v) = (svd.S(), svd.V());
    let s_max = (0..6).map(|k| s[k]).fold(0., f64::max);
    Ok((0..6)
        .filter(|k| s[*k] * s[*k] * DEGENERACY_CONDITION_LIMIT < s_max * s_max)
        .map(|k| std::array::from_fn(|j| v[(j, k)]))
        .collect())
}

/// Keep the closest `overlap_fraction` of all scan points; fewer matches means the pose
/// (or the declared overlap) is wrong, not that the remaining points are a good fit.
fn trim(mut pairs: Vec<Pair>, total: usize, options: &IcpOptions) -> Result<Vec<Pair>, String> {
    let keep = keep_count(total, options.overlap_fraction).min(total);
    if pairs.len() < keep {
        return Err(format!(
            "only {} of {total} scan points ({:.1}%) lie within max_match_mm {} of the nominal; \
             overlap fraction {} needs {keep}",
            pairs.len(),
            100. * pairs.len() as f64 / total as f64,
            options.max_match_mm,
            options.overlap_fraction,
        ));
    }
    pairs.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    pairs.truncate(keep);
    Ok(pairs)
}

fn rms(pairs: &[Pair]) -> f64 {
    (pairs.iter().map(|p| p.distance * p.distance).sum::<f64>() / pairs.len() as f64).sqrt()
}

/// Point-to-plane rows linearised about the matched centroid, rotation columns scaled by the
/// RMS radius: unknowns are (rotation * scale, translation).
fn system(pairs: &[Pair], smooth: bool) -> (Point, f64, Mat<f64>, Mat<f64>) {
    let centre = centroid(&pairs.iter().map(|p| p.point).collect::<Vec<_>>());
    let scale = (pairs
        .iter()
        .map(|p| dot(sub(p.point, centre), sub(p.point, centre)))
        .sum::<f64>()
        / pairs.len() as f64)
        .sqrt()
        .max(1e-9);
    let mut a = Mat::zeros(pairs.len(), 6);
    let mut b = Mat::zeros(pairs.len(), 1);
    for (i, pair) in pairs.iter().enumerate() {
        let n = if smooth { pair.smooth } else { pair.facet };
        let r = mulv(cross(sub(pair.point, centre), n), 1. / scale);
        let row = [r[0], r[1], r[2], n[0], n[1], n[2]];
        for (j, x) in row.into_iter().enumerate() {
            a[(i, j)] = x;
        }
        b[(i, 0)] = -dot(sub(pair.point, pair.foot), n);
    }
    (centre, scale, a, b)
}

fn matches(
    points: &[Point],
    surface: &Surface,
    t: &Transform,
    limit: f64,
) -> Result<Vec<Pair>, String> {
    let pose = QueryPose::identity();
    let mut out = Vec::new();
    for point in points {
        let p = t.apply(*point);
        let Some(hit) = surface
            .query
            .closest_point(&pose, p, false, Some(limit))
            .map_err(|e| e.to_string())?
        else {
            continue;
        };
        let distance = norm(sub(p, hit.point));
        let (Some(face), Some(corners)) = (
            surface.mesh.faces.get(hit.face_index),
            surface.corner_normals.get(hit.face_index),
        ) else {
            continue;
        };
        let [a, b, c] = face.map(|i| surface.mesh.vertices[i as usize]);
        let w = barycentric(a, b, c, hit.point);
        let smooth = unit(add(
            add(mulv(corners[0], w[0]), mulv(corners[1], w[1])),
            mulv(corners[2], w[2]),
        ));
        let facet = unit(cross(sub(b, a), sub(c, a)));
        if distance <= limit && facet.iter().chain(&smooth).all(|x| x.is_finite()) {
            out.push(Pair {
                distance,
                point: p,
                foot: hit.point,
                facet,
                smooth,
            });
        }
    }
    Ok(out)
}

/// Per face corner, the angle-weighted normal of the facets around that vertex that meet the
/// face within `SMOOTH_ANGLE_DEG`: a tessellated cylinder or sphere gets its true (radial)
/// normals, so its free rotation is seen as free, while sharp box edges stay sharp.
pub(crate) fn corner_normals(mesh: &Mesh) -> Vec<[Point; 3]> {
    let face_normals: Vec<Point> = mesh
        .faces
        .iter()
        .map(|f| {
            let [a, b, c] = f.map(|i| mesh.vertices[i as usize]);
            unit(cross(sub(b, a), sub(c, a)))
        })
        .collect();
    // Weighting by the corner angle keeps the result independent of how quads were split.
    let mut around = vec![Vec::new(); mesh.vertices.len()];
    for (i, f) in mesh.faces.iter().enumerate() {
        for k in 0..3 {
            let [o, p, q] =
                [f[k], f[(k + 1) % 3], f[(k + 2) % 3]].map(|v| mesh.vertices[v as usize]);
            let angle = dot(unit(sub(p, o)), unit(sub(q, o))).clamp(-1., 1.).acos();
            around[f[k] as usize].push((i, angle));
        }
    }
    let cos = SMOOTH_ANGLE_DEG.to_radians().cos();
    mesh.faces
        .iter()
        .zip(&face_normals)
        .map(|(f, own)| {
            f.map(|v| {
                unit(
                    around[v as usize]
                        .iter()
                        .filter(|(g, _)| dot(face_normals[*g], *own) >= cos)
                        .map(|(g, angle)| mulv(face_normals[*g], *angle))
                        .fold([0.; 3], add),
                )
            })
        })
        .collect()
}

pub(crate) fn barycentric(a: Point, b: Point, c: Point, q: Point) -> [f64; 3] {
    let (v0, v1, v2) = (sub(b, a), sub(c, a), sub(q, a));
    let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
    let (d20, d21) = (dot(v2, v0), dot(v2, v1));
    let den = d00 * d11 - d01 * d01;
    if den.abs() <= f64::EPSILON * d00 * d11 {
        return [1. / 3.; 3];
    }
    let v = (d11 * d20 - d01 * d21) / den;
    let w = (d00 * d21 - d01 * d20) / den;
    [1. - v - w, v, w]
}

fn axis_starts(points: &[Point], mesh: &Mesh) -> Vec<Transform> {
    let sc = centroid(points);
    let mc = area_centroid(mesh);
    let mut out = Vec::new();
    for perm in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        for sx in [-1., 1.] {
            for sy in [-1., 1.] {
                for sz in [-1., 1.] {
                    let signs = [sx, sy, sz];
                    let mut r = [[0.; 3]; 3];
                    for i in 0..3 {
                        r[i][perm[i]] = signs[i];
                    }
                    if det(r) > 0. {
                        out.push(Transform {
                            rotation: r,
                            translation_mm: sub(mc, mul(r, sc)),
                        });
                    }
                }
            }
        }
    }
    out
}

fn area_centroid(mesh: &Mesh) -> Point {
    let mut weighted = [0.0; 3];
    let mut total = 0.0;
    for face in &mesh.faces {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        let area = norm(cross(sub(b, a), sub(c, a))) * 0.5;
        let centre = mulv(add(add(a, b), c), 1.0 / 3.0);
        weighted = add(weighted, mulv(centre, area));
        total += area;
    }
    if total > 0.0 {
        mulv(weighted, 1.0 / total)
    } else {
        centroid(&mesh.vertices)
    }
}

/// Apply rotation `w` (rad) about `centre`, then translation `v`, after `t`.
fn update_about(t: Transform, w: Point, v: Point, centre: Point) -> Transform {
    let r = rotation(w);
    Transform {
        rotation: mulm(r, t.rotation),
        translation_mm: add(add(mul(r, sub(t.translation_mm, centre)), centre), v),
    }
}

fn rotation(w: Point) -> [[f64; 3]; 3] {
    let angle = norm(w);
    if angle < 1e-15 {
        return [[1., -w[2], w[1]], [w[2], 1., -w[0]], [-w[1], w[0], 1.]];
    }
    let u = mulv(w, 1. / angle);
    let (c, s) = (angle.cos(), angle.sin());
    [
        [
            c + u[0] * u[0] * (1. - c),
            u[0] * u[1] * (1. - c) - u[2] * s,
            u[0] * u[2] * (1. - c) + u[1] * s,
        ],
        [
            u[1] * u[0] * (1. - c) + u[2] * s,
            c + u[1] * u[1] * (1. - c),
            u[1] * u[2] * (1. - c) - u[0] * s,
        ],
        [
            u[2] * u[0] * (1. - c) - u[1] * s,
            u[2] * u[1] * (1. - c) + u[0] * s,
            c + u[2] * u[2] * (1. - c),
        ],
    ]
}

fn centroid(p: &[Point]) -> Point {
    let mut c = [0.; 3];
    for x in p {
        c = add(c, *x);
    }
    mulv(c, 1. / p.len() as f64)
}
fn det(m: [[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}
fn mulm(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
fn mul(a: [[f64; 3]; 3], p: Point) -> Point {
    std::array::from_fn(|i| dot(a[i], p))
}
fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mulv(a: Point, s: f64) -> Point {
    a.map(|x| x * s)
}
fn dot(a: Point, b: Point) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: Point) -> Point {
    mulv(a, 1. / norm(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_mesh() -> Mesh {
        let vertices = vec![
            [-50., -40., -30.],
            [50., -40., -30.],
            [50., 40., -30.],
            [-50., 40., -30.],
            [-50., -40., 30.],
            [50., -40., 30.],
            [50., 40., 30.],
            [-50., 40., 30.],
        ];
        let faces = vec![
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
        ];
        Mesh { vertices, faces }
    }
    fn cloud(points: Vec<Point>) -> PointCloud {
        PointCloud {
            points,
            normals: None,
            source_format: "XYZ",
            declared_count: None,
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        }
    }
    fn box_surface() -> Vec<Point> {
        let mut p = Vec::new();
        for i in 1..25 {
            for j in 1..20 {
                let (x, y, z) = (
                    -50. + 100. * i as f64 / 25.,
                    -40. + 80. * j as f64 / 20.,
                    -30. + 60. * j as f64 / 20.,
                );
                p.extend([
                    [x, y, -30.],
                    [x, y, 30.],
                    [-50., y, z],
                    [50., y, z],
                    [x, -40., z],
                    [x, 40., z],
                ]);
            }
        }
        p
    }
    fn transform(axis: Point, angle: f64, t: Point) -> Transform {
        let u = unit(axis);
        let (c, s) = (angle.cos(), angle.sin());
        Transform {
            rotation: [
                [
                    c + u[0] * u[0] * (1. - c),
                    u[0] * u[1] * (1. - c) - u[2] * s,
                    u[0] * u[2] * (1. - c) + u[1] * s,
                ],
                [
                    u[1] * u[0] * (1. - c) + u[2] * s,
                    c + u[1] * u[1] * (1. - c),
                    u[1] * u[2] * (1. - c) - u[0] * s,
                ],
                [
                    u[2] * u[0] * (1. - c) - u[1] * s,
                    u[2] * u[1] * (1. - c) + u[0] * s,
                    c + u[2] * u[2] * (1. - c),
                ],
            ],
            translation_mm: t,
        }
    }
    fn inverse(t: Transform, p: Point) -> Point {
        let v = sub(p, t.translation_mm);
        [
            dot([t.rotation[0][0], t.rotation[1][0], t.rotation[2][0]], v),
            dot([t.rotation[0][1], t.rotation[1][1], t.rotation[2][1]], v),
            dot([t.rotation[0][2], t.rotation[1][2], t.rotation[2][2]], v),
        ]
    }
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((self.0 >> 11) as f64) / (1_u64 << 53) as f64
        }
        fn normal(&mut self) -> f64 {
            let u1 = self.next().max(1e-15);
            let u2 = self.next();
            (-2. * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
        }
    }

    #[test]
    fn recovers_skew_five_degree_two_mm_pose_with_seeded_noise_and_rejects_outliers() {
        let mesh = box_mesh();
        let truth = transform([1., 2., 3.], 5_f64.to_radians(), [1.2, -0.8, 1.4]);
        let mut rng = Rng(0x108_u64);
        let mut points = box_surface()
            .into_iter()
            .map(|p| inverse(truth, p).map(|v| v + 0.02 * rng.normal()))
            .collect::<Vec<_>>();
        let inliers = points.len();
        for i in 0..(inliers * 3 / 7) {
            points.push([100. + i as f64, 80., 60.]);
        }
        let result = register(
            &cloud(points),
            &mesh,
            &IcpOptions {
                max_match_mm: 20.,
                overlap_fraction: 0.6,
                ..Default::default()
            },
        )
        .unwrap();
        let (deg, mm) = pose_error(result.transform, truth, centroid(&mesh.vertices));
        assert!(deg < 0.01 && mm < 0.005, "{deg} deg, {mm} mm");
        assert!(result.rms_mm < 0.04);
        assert_eq!(result.unmatched_points, inliers * 3 / 7);
        assert!(result.weak_direction.is_none());
        assert!(result.overlap_fraction > 0.65 && result.overlap_fraction < 0.75);
    }

    #[test]
    fn a_direction_no_scan_point_constrains_stays_weak_when_every_match_is_exact() {
        let mesh = box_mesh();
        let ends = |p: &Point| mesh.vertices.iter().any(|v| (v[0] - p[0]).abs() < 1e-9);
        let all = box_surface();
        let tube: Vec<Point> = all.iter().copied().filter(|p| !ends(p)).collect();
        assert!(tube.len() > 6 && tube.len() < all.len());
        let result = register(&cloud(all), &mesh, &IcpOptions::default()).unwrap();
        assert!(result.weak_direction.is_none());
        let result = register(&cloud(tube), &mesh, &IcpOptions::default()).unwrap();
        let weak = result.weak_direction.expect("nothing constrains x");
        assert!(weak[3].abs() > 0.99, "{weak:?}");
    }

    #[test]
    fn invalid_overlap_is_rejected_instead_of_silently_disabling_trim() {
        let error = register(
            &cloud(vec![[0.; 3]; 6]),
            &box_mesh(),
            &IcpOptions {
                overlap_fraction: 0.05,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("overlap_fraction"));
    }

    #[test]
    fn multi_start_enumerates_exactly_the_24_proper_axis_rotations_and_centres_them() {
        let mesh = box_mesh();
        let points = box_surface();
        let starts = axis_starts(&points, &mesh);
        assert_eq!(starts.len(), 24);
        let target = centroid(&mesh.vertices);
        let source = centroid(&points);
        for start in starts {
            assert!((det(start.rotation) - 1.).abs() < 1e-12);
            let aligned = add(mul(start.rotation, source), start.translation_mm);
            assert!(norm(sub(aligned, target)) < 1e-10);
        }
    }

    #[allow(clippy::cast_possible_truncation)] // These synthetic test meshes are fixed at a few thousand vertices.
    fn sphere_mesh(rings: usize, segments: usize) -> Mesh {
        let mut vertices = vec![[0., 0., 20.]];
        for ring in 1..rings {
            let phi = std::f64::consts::PI * ring as f64 / rings as f64;
            for segment in 0..segments {
                let theta = std::f64::consts::TAU * segment as f64 / segments as f64;
                vertices.push([
                    20. * phi.sin() * theta.cos(),
                    20. * phi.sin() * theta.sin(),
                    20. * phi.cos(),
                ]);
            }
        }
        let bottom = vertices.len() as u32;
        vertices.push([0., 0., -20.]);
        let mut faces = Vec::new();
        for s in 0..segments {
            faces.push([0, (1 + s) as u32, (1 + (s + 1) % segments) as u32]);
        }
        for ring in 0..rings - 2 {
            let a = 1 + ring * segments;
            let b = a + segments;
            for s in 0..segments {
                let n = (s + 1) % segments;
                faces.extend([
                    [
                        a as u32 + s as u32,
                        b as u32 + s as u32,
                        b as u32 + n as u32,
                    ],
                    [
                        a as u32 + s as u32,
                        b as u32 + n as u32,
                        a as u32 + n as u32,
                    ],
                ]);
            }
        }
        let last = 1 + (rings - 2) * segments;
        for s in 0..segments {
            faces.push([
                bottom,
                last as u32 + ((s + 1) % segments) as u32,
                last as u32 + s as u32,
            ]);
        }
        Mesh { vertices, faces }
    }

    #[allow(clippy::cast_possible_truncation)] // This synthetic test mesh has only 2 * segments vertices.
    fn open_cylinder_mesh(segments: usize) -> Mesh {
        let mut vertices = Vec::new();
        for z in [-20., 20.] {
            for s in 0..segments {
                let angle = std::f64::consts::TAU * s as f64 / segments as f64;
                vertices.push([10. * angle.cos(), 10. * angle.sin(), z]);
            }
        }
        let mut faces = Vec::new();
        for s in 0..segments {
            let n = (s + 1) % segments;
            faces.extend([
                [s as u32, n as u32, (segments + n) as u32],
                [s as u32, (segments + n) as u32, (segments + s) as u32],
            ]);
        }
        Mesh { vertices, faces }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn closed_cylinder_mesh(segments: usize, radius: f64, half: f64) -> Mesh {
        let mut vertices = vec![[0., 0., -half], [0., 0., half]];
        for z in [-half, half] {
            for s in 0..segments {
                let angle = std::f64::consts::TAU * s as f64 / segments as f64;
                vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
            }
        }
        let mut faces = Vec::new();
        for s in 0..segments {
            let n = (s + 1) % segments;
            let (b0, b1, t0, t1) = (2 + s, 2 + n, 2 + segments + s, 2 + segments + n);
            faces.extend([
                [b0 as u32, b1 as u32, t1 as u32],
                [b0 as u32, t1 as u32, t0 as u32],
                [0, b1 as u32, b0 as u32],
                [1, t0 as u32, t1 as u32],
            ]);
        }
        Mesh { vertices, faces }
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn sample_surface(mesh: &Mesh, count: usize, rng: &mut Rng) -> Vec<Point> {
        let tri = |f: &[u32; 3]| {
            let [a, b, c] = f.map(|i| mesh.vertices[i as usize]);
            (a, b, c, norm(cross(sub(b, a), sub(c, a))) / 2.)
        };
        let total: f64 = mesh.faces.iter().map(|f| tri(f).3).sum();
        let mut out = Vec::new();
        for f in &mesh.faces {
            let (a, b, c, area) = tri(f);
            let k = (count as f64 * area / total).round() as usize;
            for _ in 0..k {
                let (mut u, mut v) = (rng.next(), rng.next());
                if u + v > 1. {
                    (u, v) = (1. - u, 1. - v);
                }
                out.push(add(a, add(mulv(sub(b, a), u), mulv(sub(c, a), v))));
            }
        }
        out
    }
    fn moved(mesh: &Mesh, truth: Transform, count: usize, noise: f64, seed: u64) -> Vec<Point> {
        let mut rng = Rng(seed);
        sample_surface(mesh, count, &mut rng)
            .into_iter()
            .map(|p| inverse(truth, p).map(|v| v + noise * rng.normal()))
            .collect()
    }
    fn translated(mut mesh: Mesh, by: Point) -> Mesh {
        for v in &mut mesh.vertices {
            *v = add(*v, by);
        }
        mesh
    }

    fn about(mesh: &Mesh, axis: Point, degrees: f64, t: Point) -> Transform {
        let r = transform(axis, degrees.to_radians(), t);
        let c = centroid(&mesh.vertices);
        Transform {
            rotation: r.rotation,
            translation_mm: add(t, sub(c, mul(r.rotation, c))),
        }
    }
    /// Rotation error in degrees and, in mm, how far the two poses put the scan point that
    /// truly lies at the nominal centroid (an origin-frame translation would mix in the
    /// rotation error times the distance of the part from the origin).
    fn pose_error(found: Transform, truth: Transform, centre: Point) -> (f64, f64) {
        let trace = (0..3)
            .map(|i| {
                (0..3)
                    .map(|k| found.rotation[i][k] * truth.rotation[i][k])
                    .sum::<f64>()
            })
            .sum::<f64>();
        let at = inverse(truth, centre);
        (
            ((trace - 1.) / 2.).clamp(-1., 1.).acos().to_degrees(),
            norm(sub(found.apply(at), truth.apply(at))),
        )
    }
    fn plate_mesh() -> Mesh {
        let mut mesh = box_mesh();
        for v in &mut mesh.vertices {
            *v = [v[0], v[1] / 4., v[2] / 20.];
        }
        mesh
    }

    #[test]
    fn part_far_from_origin_is_registered_within_tolerance() {
        // Linearising about the origin produced a non-finite step here.
        let mesh = translated(box_mesh(), [800., -600., 400.]);
        let truth = about(&mesh, [1., 2., 3.], 5., [1.2, -0.8, 1.4]);
        let result = register(
            &cloud(moved(&mesh, truth, 4000, 0.02, 7)),
            &mesh,
            &IcpOptions::default(),
        )
        .unwrap();
        let (deg, mm) = pose_error(result.transform, truth, centroid(&mesh.vertices));
        assert!(deg < 0.01 && mm < 0.005, "{deg} deg, {mm} mm");
        assert!(result.weak_direction.is_none());
    }

    #[test]
    fn wrong_local_minimum_is_an_error_not_a_pass() {
        // 40 deg off with an identity start used to "converge" with 47 % overlap and exit PASS.
        let truth = transform([0., 0., 1.], 40_f64.to_radians(), [0.; 3]);
        let error = register(
            &cloud(moved(&box_mesh(), truth, 4000, 0.02, 9)),
            &box_mesh(),
            &IcpOptions::default(),
        )
        .unwrap_err();
        assert!(error.contains("did not converge"), "{error}");
    }

    #[test]
    fn multi_start_recovers_a_quarter_turn_that_identity_cannot() {
        let mesh = box_mesh();
        let truth = about(&mesh, [0.1, 0.2, 1.], 95., [2., -1., 0.5]);
        let scan = cloud(moved(&mesh, truth, 4000, 0.02, 11));
        assert!(register(&scan, &mesh, &IcpOptions::default()).is_err());
        let result = register(
            &scan,
            &mesh,
            &IcpOptions {
                max_match_mm: 10.,
                multi_start: true,
                ..Default::default()
            },
        )
        .unwrap();
        // The box is symmetric under half turns about its axes, so any of those poses is right.
        let (deg, mm) = [[1., 1., 1.], [1., -1., -1.], [-1., 1., -1.], [-1., -1., 1.]]
            .into_iter()
            .map(|d| {
                let flip = |p: Point| [p[0] * d[0], p[1] * d[1], p[2] * d[2]];
                let equivalent = Transform {
                    rotation: std::array::from_fn(|i| truth.rotation[i].map(|x| x * d[i])),
                    translation_mm: flip(truth.translation_mm),
                };
                pose_error(result.transform, equivalent, centroid(&mesh.vertices))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        assert!(deg < 0.01 && mm < 0.005, "{deg} deg, {mm} mm");
    }

    #[test]
    fn cylinders_and_spheres_are_degenerate_about_their_axis_box_and_plate_are_not() {
        let truth = |m: &Mesh| about(m, [1., 2., 3.], 5., [1.2, -0.8, 1.4]);
        for (name, mesh, axis) in [
            (
                "capped cylinder 30",
                closed_cylinder_mesh(30, 10., 20.),
                Some([0., 0., 1.]),
            ),
            (
                "capped cylinder 128",
                closed_cylinder_mesh(128, 10., 20.),
                Some([0., 0., 1.]),
            ),
            (
                "open cylinder 128",
                open_cylinder_mesh(128),
                Some([0., 0., 1.]),
            ),
            ("sphere", sphere_mesh(24, 48), None),
            ("box", box_mesh(), None),
            ("plate", plate_mesh(), None),
        ] {
            let degenerate = name.contains("cylinder") || name == "sphere";
            let result = register(
                &cloud(moved(&mesh, truth(&mesh), 4000, 0.02, 7)),
                &mesh,
                &IcpOptions {
                    max_match_mm: 5.,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(
                result.weak_direction.is_some(),
                degenerate,
                "{name}: condition {}",
                result.condition_number
            );
            if degenerate {
                assert!(
                    result.condition_number > 1e2 * DEGENERACY_CONDITION_LIMIT,
                    "{name}"
                );
                let w = result.weak_direction.unwrap();
                let rotation = unit([w[0], w[1], w[2]]);
                if name.starts_with("open") {
                    // An open tube also slides freely along its axis: either free twist may be weakest.
                    assert!(w[2].hypot(w[5]) > 0.999, "{name}: {w:?}");
                } else if let Some(axis) = axis {
                    assert!(dot(rotation, axis).abs() > 0.999, "{name}: {w:?}");
                }
            } else {
                assert!(
                    result.condition_number < 1e-2 * DEGENERACY_CONDITION_LIMIT,
                    "{name}"
                );
                let (deg, mm) =
                    pose_error(result.transform, truth(&mesh), centroid(&mesh.vertices));
                assert!(deg < 0.01 && mm < 0.005, "{name}: {deg} deg, {mm} mm");
            }
        }
    }

    #[test]
    fn large_scan_is_subsampled_for_the_solve_but_every_point_is_reported() {
        let mesh = box_mesh();
        let truth = about(&mesh, [1., 2., 3.], 5., [1.2, -0.8, 1.4]);
        let points = moved(&mesh, truth, 2 * MAX_SOLVE_POINTS + 10, 0.02, 13);
        let total = points.len();
        let result = register(&cloud(points), &mesh, &IcpOptions::default()).unwrap();
        assert_eq!(result.matched_points + result.unmatched_points, total);
        let (deg, mm) = pose_error(result.transform, truth, centroid(&mesh.vertices));
        assert!(deg < 0.01 && mm < 0.005, "{deg} deg, {mm} mm");
    }

    #[test]
    fn non_finite_points_and_empty_nominal_are_errors_not_panics() {
        let mut points = box_surface();
        points[3] = [f64::NAN, 0., 0.];
        assert!(register(&cloud(points), &box_mesh(), &IcpOptions::default()).is_err());
        let empty = Mesh {
            vertices: Vec::new(),
            faces: Vec::new(),
        };
        assert!(register(&cloud(box_surface()), &empty, &IcpOptions::default()).is_err());
    }

    fn six_face_points() -> Vec<Point> {
        // One point inside each face of `box_mesh`: an exact, fully constrained fit.
        vec![
            [50., 10., 5.],
            [-50., -20., 7.],
            [15., 40., -9.],
            [-25., -40., 12.],
            [20., -15., 30.],
            [-10., 25., -30.],
        ]
    }

    #[test]
    fn h4_each_invalid_max_match_is_rejected() {
        // Zero would otherwise still register these six exact surface points.
        for max_match_mm in [0., -1., f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let error = register(
                &cloud(six_face_points()),
                &box_mesh(),
                &IcpOptions {
                    max_match_mm,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert!(
                error.contains("max_match_mm must be positive and finite"),
                "{max_match_mm}: {error}"
            );
        }
    }

    #[test]
    fn h4_six_exact_points_register_in_one_iteration() {
        let result = register(
            &cloud(six_face_points()),
            &box_mesh(),
            &IcpOptions::default(),
        )
        .unwrap();
        assert_eq!(result.iterations, 1);
        assert_eq!(result.matched_points, 6);
        assert!(result.rms_mm < 1e-12, "{}", result.rms_mm);
        assert_eq!(result.transform, Transform::IDENTITY);
    }

    #[test]
    fn h4_fewer_than_six_matches_is_an_error_naming_the_count() {
        let mut points = six_face_points()[..3].to_vec();
        points.extend((0..7).map(|i| [500. + f64::from(i), 0., 0.]));
        let error = register(&cloud(points), &box_mesh(), &IcpOptions::default()).unwrap_err();
        assert!(
            error.contains("only 3 scan points lie within max_match_mm 2"),
            "{error}"
        );
    }

    #[test]
    fn h4_pure_translation_takes_a_second_iteration_to_confirm() {
        // One point-to-plane step removes a pure 1 mm shift of the symmetric grid exactly;
        // a step that moved 1 mm is not itself the converged step.
        let shifted = box_surface()
            .into_iter()
            .map(|p| sub(p, [1., 0., 0.]))
            .collect();
        let result = register(&cloud(shifted), &box_mesh(), &IcpOptions::default()).unwrap();
        assert_eq!(result.iterations, 2);
        assert!(norm(sub(result.transform.translation_mm, [1., 0., 0.])) < 1e-12);
        assert!(result.rms_mm < 1e-12);
    }

    #[test]
    fn h4_multi_start_keeps_the_start_with_the_lowest_rms() {
        // The box has four equivalent poses, so starts 8-11 and 16-19 converge to two pose
        // groups whose rms differ by ~1e-7. Seed 11: the first successful start (8) is in the
        // worse group; seed 14: the last successful start (19) is.
        let mesh = box_mesh();
        let truth = about(&mesh, [0.1, 0.2, 1.], 95., [2., -1., 0.5]);
        for (seed, worse) in [(11, 8), (14, 19)] {
            let points = moved(&mesh, truth, 4000, 0.02, seed);
            let options = IcpOptions {
                max_match_mm: 10.,
                multi_start: true,
                ..Default::default()
            };
            let best = register(&cloud(points.clone()), &mesh, &options).unwrap();
            let starts = axis_starts(&points, &mesh);
            let rms = |k: usize| {
                register(
                    &cloud(points.clone()),
                    &mesh,
                    &IcpOptions {
                        initial: Some(starts[k]),
                        multi_start: false,
                        ..options.clone()
                    },
                )
                .unwrap()
                .rms_mm
            };
            let (a, b) = (rms(8), rms(19));
            assert!(
                best.rms_mm <= a.min(b) + 1e-12,
                "seed {seed}: {} vs {a} {b}",
                best.rms_mm
            );
            let worse_rms = if worse == 8 { a } else { b };
            assert!(
                worse_rms > best.rms_mm + 1e-9,
                "seed {seed}: start {worse} is not worse"
            );
        }
    }

    #[test]
    fn h4_long_rod_roll_is_solved_when_conditioned_below_the_limit() {
        // An 800 x 8 x 6 rod: roll is weakly conditioned (about 7e3 < 1e4) but observable, so a
        // 1 degree roll must be removed; the facet-solve skip threshold must not depend on N.
        let mut rod = box_mesh();
        for v in &mut rod.vertices {
            *v = [v[0] * 8., v[1] / 10., v[2] / 10.];
        }
        let truth = about(&rod, [1., 0.02, 0.01], 1., [0.3, 0.1, -0.1]);
        let result = register(
            &cloud(moved(&rod, truth, 60_000, 0.002, 5)),
            &rod,
            &IcpOptions {
                overlap_fraction: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            result.weak_direction.is_none(),
            "{}",
            result.condition_number
        );
        let (deg, mm) = pose_error(result.transform, truth, centroid(&rod.vertices));
        assert!(deg < 0.01 && mm < 0.005, "{deg} deg, {mm} mm");
    }

    #[test]
    fn h4_noisy_box_iteration_count_is_pinned() {
        // `iterations` is reported in the scan record; the stop rule (motion in mm, rotation
        // times the RMS radius) fixes it at 21 for this seeded scan.
        let mesh = box_mesh();
        let truth = about(&mesh, [1., 2., 3.], 5., [1.2, -0.8, 1.4]);
        let result = register(
            &cloud(moved(&mesh, truth, 4000, 0.02, 7)),
            &mesh,
            &IcpOptions::default(),
        )
        .unwrap();
        assert_eq!(result.iterations, 21);
    }

    #[test]
    fn h4_weak_direction_of_an_offset_cylinder_is_a_unit_twist_about_its_axis() {
        // Rotation about the z axis through (100, 0, 0): twist (0, 0, 1, 0, -100, 0) up to sign.
        let mesh = translated(closed_cylinder_mesh(128, 10., 20.), [100., 0., 0.]);
        let truth = about(&mesh, [1., 2., 3.], 5., [1.2, -0.8, 1.4]);
        let result = register(
            &cloud(moved(&mesh, truth, 4000, 0.02, 7)),
            &mesh,
            &IcpOptions {
                max_match_mm: 5.,
                ..Default::default()
            },
        )
        .unwrap();
        let w = result.weak_direction.unwrap();
        let length = w.iter().map(|x| x * x).sum::<f64>().sqrt();
        assert!((length - 1.).abs() < 1e-12, "{w:?}");
        let expected = [0., 0., 1., 0., -100., 0.].map(|x| x / 10001_f64.sqrt());
        let along = (0..6).map(|i| w[i] * expected[i]).sum::<f64>().abs();
        assert!(along > 0.99999, "{w:?}");
    }

    #[test]
    fn h4_part_far_from_origin_stops_when_rms_stops_changing() {
        // At 1e8 mm from the origin, rounding keeps every step above 1e-9 mm, so only the
        // rms-change rule ends the solve; without it the registration exceeds 100 iterations.
        let mesh = translated(box_mesh(), [1e8, -0.6e8, 0.4e8]);
        let truth = about(&mesh, [1., 2., 3.], 5., [1.2, -0.8, 1.4]);
        let result = register(
            &cloud(moved(&mesh, truth, 4000, 0.02, 7)),
            &mesh,
            &IcpOptions::default(),
        )
        .unwrap();
        let (deg, mm) = pose_error(result.transform, truth, centroid(&mesh.vertices));
        assert!(deg < 0.01 && mm < 0.005, "{deg} deg, {mm} mm");
        assert!(result.iterations < 100);
    }

    fn tapered_rod_mesh() -> Mesh {
        // x -100..90 with an 8 x 6 section, then a 15 degree taper to x = 100: the side and
        // taper facets meet within SMOOTH_ANGLE_DEG, so smoothed side normals lean along x.
        let shrink = 10. * 15_f64.to_radians().tan();
        let ring = |x: f64, y: f64, z: f64| [[x, -y, -z], [x, y, -z], [x, y, z], [x, -y, z]];
        let mut vertices = Vec::new();
        vertices.extend(ring(-100., 4., 3.));
        vertices.extend(ring(90., 4., 3.));
        vertices.extend(ring(100., 4. - shrink, 3. - shrink));
        let mut faces = Vec::new();
        let mut quad = |q: [u32; 4]| {
            let [a, b, c, d] = q.map(|i| vertices[i as usize]);
            let centre = mulv(add(add(a, b), add(c, d)), 0.25);
            let tri = if dot(cross(sub(b, a), sub(c, a)), centre) > 0. {
                [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]
            } else {
                [[q[0], q[2], q[1]], [q[0], q[3], q[2]]]
            };
            faces.extend(tri);
        };
        quad([0, 1, 2, 3]);
        quad([8, 9, 10, 11]);
        for ring_start in [0, 4] {
            for k in 0..4 {
                let (i, j) = (ring_start + k, ring_start + (k + 1) % 4);
                quad([i, j, j + 4, i + 4]);
            }
        }
        Mesh { vertices, faces }
    }

    #[test]
    fn h4_facet_weak_direction_is_not_moved_even_when_smooth_normals_see_it() {
        // 10 000 exact points on the four straight sides plus two on the +-y taper facets,
        // all shifted 0.5 mm along x. Only the taper points see x in the facet solve
        // (condition far above 1e4), so the solve must leave x where the start put it,
        // although the smoothed side normals make x observable in the diagnosis.
        let mesh = tapered_rod_mesh();
        let mut points = Vec::new();
        for i in 0..2500 {
            let x = -95. + 180. * f64::from(i) / 2499.;
            let t = f64::from(i % 50) / 49. * 2. - 1.;
            points.extend([
                [x, 4., 3. * t],
                [x, -4., 3. * t],
                [x, 4. * t, 3.],
                [x, 4. * t, -3.],
            ]);
        }
        let half = 4. - 5. * 15_f64.to_radians().tan();
        points.extend([[95., half, 0.], [95., -half, 0.]]);
        let shifted = points.into_iter().map(|p| add(p, [0.5, 0., 0.])).collect();
        let result = register(
            &cloud(shifted),
            &mesh,
            &IcpOptions {
                overlap_fraction: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            result.transform.translation_mm[0].abs() < 0.01,
            "{:?}",
            result.transform
        );
        assert!(
            result.weak_direction.is_none(),
            "{}",
            result.condition_number
        );
    }
}
