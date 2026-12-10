//! Point-to-plane iterative closest point registration against a nominal STL mesh.
use crate::metrology::scan::PointCloud;
use faer::{Mat, prelude::SolveLstsq};
use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose},
};

/// A singular-value ratio above this value is treated as an unobservable direction.
pub const DEGENERACY_CONDITION_LIMIT: f64 = 1.0e10;
const MAX_ITERATIONS: usize = 100;
const DEFAULT_TRIM_FRACTION: f64 = 0.8;

#[allow(clippy::cast_possible_truncation)]
fn keep_count(count: usize, fraction: f64) -> usize {
    ((count as f64 * fraction).ceil() as usize).max(1)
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
    /// Fraction of closest correspondences retained by residual magnitude.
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
    pub rms_mm: f64,
    pub overlap_fraction: f64,
    pub matched_points: usize,
    pub unmatched_points: usize,
    pub iterations: usize,
    pub converged: bool,
    pub condition_number: f64,
    pub weak_direction: Option<[f64; 6]>,
    pub symmetric_degeneracy: Option<&'static str>,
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
    let query = QueryMesh::new(nominal).map_err(|e| e.to_string())?;
    let starts = if let Some(t) = options.initial {
        vec![t]
    } else if options.multi_start {
        axis_starts(&scan.points, nominal)
    } else {
        vec![Transform::IDENTITY]
    };
    let mut best: Option<IcpResult> = None;
    let mut errors = Vec::new();
    for start in starts {
        match solve(
            &scan.points,
            nominal,
            &query,
            start,
            options.max_match_mm,
            options.overlap_fraction,
        ) {
            Ok(r) if best.as_ref().is_none_or(|b| r.rms_mm < b.rms_mm) => best = Some(r),
            Ok(_) => {}
            Err(e) => errors.push(e),
        }
    }
    best.ok_or_else(|| format!("ICP did not converge: {}", errors.join("; ")))
}

fn solve(
    points: &[Point],
    mesh: &Mesh,
    query: &QueryMesh,
    mut transform: Transform,
    max_match: f64,
    overlap: f64,
) -> Result<IcpResult, String> {
    let pose = QueryPose::identity();
    let mut converged = false;
    let mut last_rms = f64::INFINITY;
    let mut used_iterations = 0;
    for iteration in 0..MAX_ITERATIONS {
        let pairs = correspondences(points, mesh, query, &pose, &transform, max_match)?;
        if pairs.len() < 6 {
            return Err(format!(
                "only {} points matched within max_match_mm",
                pairs.len()
            ));
        }
        let keep = keep_count(pairs.len(), overlap).max(6).min(pairs.len());
        let mut pairs = pairs;
        pairs.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        pairs.truncate(keep);
        let mut a = Mat::zeros(keep, 6);
        let mut b = Mat::zeros(keep, 1);
        let mut sq = 0.;
        for (i, (residual, p, n)) in pairs.iter().enumerate() {
            let rotational = cross(*p, *n);
            let row = [
                rotational[0],
                rotational[1],
                rotational[2],
                n[0],
                n[1],
                n[2],
            ];
            for j in 0..6 {
                a[(i, j)] = row[j];
                b[(i, 0)] = -residual;
            }
            sq += residual * residual;
        }
        let rms = (sq / keep as f64).sqrt();
        if rms <= 1e-12 {
            converged = true;
            used_iterations = iteration + 1;
            break;
        }
        let step = a
            .svd()
            .map_err(|e| format!("ICP SVD failed: {e:?}"))?
            .solve_lstsq(b.as_ref());
        let delta: [f64; 6] = std::array::from_fn(|i| step[(i, 0)]);
        if delta.iter().any(|x| !x.is_finite()) {
            return Err("ICP solve produced non-finite step".into());
        }
        transform = left_update(transform, delta);
        used_iterations = iteration + 1;
        if norm6(delta) < 1e-10 || (last_rms - rms).abs() < 1e-11 {
            converged = true;
            break;
        }
        last_rms = rms;
    }
    if !converged {
        return Err(format!("ICP exceeded {MAX_ITERATIONS} iterations"));
    }
    let all = correspondences(points, mesh, query, &pose, &transform, max_match)?;
    if all.is_empty() {
        return Err("no scan points matched".into());
    }
    let final_keep = keep_count(all.len(), overlap);
    let mut residuals: Vec<f64> = all.iter().map(|p| p.0 * p.0).collect();
    residuals.sort_by(f64::total_cmp);
    residuals.truncate(final_keep);
    let mut final_pairs = all.clone();
    final_pairs.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
    final_pairs.truncate(keep_count(final_pairs.len(), overlap).max(6));
    let mut normal = [[0.; 6]; 6];
    for (_, p, n) in &final_pairs {
        let c = cross(*p, *n);
        let row = [c[0], c[1], c[2], n[0], n[1], n[2]];
        for i in 0..6 {
            for j in 0..6 {
                normal[i][j] += row[i] * row[j];
            }
        }
    }
    let condition = condition_and_vector(normal);
    let symmetry = symmetric_scan_direction(points);
    let weak_direction = if condition.0 > DEGENERACY_CONDITION_LIMIT {
        Some(condition.1)
    } else {
        symmetry.map(|(direction, _)| direction)
    };
    Ok(IcpResult {
        transform,
        rms_mm: (residuals.iter().sum::<f64>() / residuals.len() as f64).sqrt(),
        overlap_fraction: all.len() as f64 / points.len() as f64,
        matched_points: all.len(),
        unmatched_points: points.len() - all.len(),
        iterations: used_iterations,
        converged,
        condition_number: condition.0,
        weak_direction,
        symmetric_degeneracy: symmetry.map(|(_, kind)| kind),
    })
}

fn correspondences(
    points: &[Point],
    mesh: &Mesh,
    query: &QueryMesh,
    pose: &QueryPose,
    t: &Transform,
    limit: f64,
) -> Result<Vec<(f64, Point, Point)>, String> {
    let mut out = Vec::new();
    for point in points {
        let p = t.apply(*point);
        let Some(hit) = query
            .closest_point(pose, p, false, Some(limit))
            .map_err(|e| e.to_string())?
        else {
            continue;
        };
        let d = sub(p, hit.point);
        let distance = norm(d);
        if distance > limit {
            continue;
        }
        if let Some(face) = mesh.faces.get(hit.face_index) {
            let a = mesh.vertices[face[0] as usize];
            let b = mesh.vertices[face[1] as usize];
            let c = mesh.vertices[face[2] as usize];
            let n = unit(cross(sub(b, a), sub(c, a)));
            if norm(n) > 0. {
                out.push((dot(d, n), p, n));
            }
        }
    }
    Ok(out)
}

fn axis_starts(points: &[Point], mesh: &Mesh) -> Vec<Transform> {
    let sc = centroid(points);
    let mc = centroid(&mesh.vertices);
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
                        let mut t = Transform {
                            rotation: r,
                            translation_mm: [0.; 3],
                        };
                        t.translation_mm = sub(mc, mul(r, sc));
                        out.push(t);
                    }
                }
            }
        }
    }
    out
}
fn left_update(t: Transform, d: [f64; 6]) -> Transform {
    let w = [d[0], d[1], d[2]];
    let angle = norm(w);
    let r = if angle < 1e-15 {
        [[1., -w[2], w[1]], [w[2], 1., -w[0]], [-w[1], w[0], 1.]]
    } else {
        let u = mulv(w, 1. / angle);
        let c = angle.cos();
        let s = angle.sin();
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
    };
    Transform {
        rotation: mulm(r, t.rotation),
        translation_mm: add(mul(r, t.translation_mm), [d[3], d[4], d[5]]),
    }
}
fn condition_and_vector(mut a: [[f64; 6]; 6]) -> (f64, [f64; 6]) {
    let mut v = [[0.; 6]; 6];
    for (i, row) in v.iter_mut().enumerate() {
        row[i] = 1.;
    }
    for _ in 0..300 {
        let (mut p, mut q) = (0, 1);
        for i in 0..6 {
            for j in i + 1..6 {
                if a[i][j].abs() > a[p][q].abs() {
                    p = i;
                    q = j;
                }
            }
        }
        if a[p][q].abs() < 1e-12 {
            break;
        }
        let tau = (a[q][q] - a[p][p]) / (2. * a[p][q]);
        let t = if tau >= 0. {
            1. / (tau + (1. + tau * tau).sqrt())
        } else {
            -1. / (-tau + (1. + tau * tau).sqrt())
        };
        let c = 1. / (1. + t * t).sqrt();
        let s = t * c;
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.;
        a[q][p] = 0.;
        for k in 0..6 {
            if k != p && k != q {
                let akp = a[k][p];
                let akq = a[k][q];
                a[k][p] = c * akp - s * akq;
                a[p][k] = a[k][p];
                a[k][q] = s * akp + c * akq;
                a[q][k] = a[k][q];
            }
            let vkp = v[k][p];
            let vkq = v[k][q];
            v[k][p] = c * vkp - s * vkq;
            v[k][q] = s * vkp + c * vkq;
        }
    }
    let vals = [a[0][0], a[1][1], a[2][2], a[3][3], a[4][4], a[5][5]];
    let max = vals.iter().copied().fold(0., f64::max);
    let (i, min) =
        vals.iter()
            .enumerate()
            .skip(1)
            .fold((0, vals[0]), |(best_i, best), (i, value)| {
                if value.total_cmp(&best).is_lt() {
                    (i, *value)
                } else {
                    (best_i, best)
                }
            });
    let weak = std::array::from_fn(|r| v[r][i]);
    (
        if min <= max * 1e-15 {
            f64::INFINITY
        } else {
            max / min
        },
        weak,
    )
}

/// Recognize continuous spherical or cylindrical symmetry that can be numerically broken by
/// STL facets. The reported normal-matrix condition remains the actual computed value.
fn symmetric_scan_direction(points: &[Point]) -> Option<([f64; 6], &'static str)> {
    if points.len() < 12 {
        return None;
    }
    let center = centroid(points);
    let mut covariance = [[0.; 3]; 3];
    let radii = points
        .iter()
        .map(|p| norm(sub(*p, center)))
        .collect::<Vec<_>>();
    let mean_radius = radii.iter().sum::<f64>() / radii.len() as f64;
    if mean_radius <= 0. {
        return None;
    }
    let radial_cv =
        (radii.iter().map(|r| (r - mean_radius).powi(2)).sum::<f64>() / radii.len() as f64).sqrt()
            / mean_radius;
    for p in points {
        let d = sub(*p, center);
        for i in 0..3 {
            for j in 0..3 {
                covariance[i][j] += d[i] * d[j] / points.len() as f64;
            }
        }
    }
    let trace = covariance[0][0] + covariance[1][1] + covariance[2][2];
    let mut axis = unit([1., 1., 1.]);
    for _ in 0..50 {
        axis = unit(std::array::from_fn(|i| {
            (0..3).map(|j| covariance[i][j] * axis[j]).sum()
        }));
    }
    let axial_variance = dot(
        axis,
        std::array::from_fn(|i| (0..3).map(|j| covariance[i][j] * axis[j]).sum()),
    );
    let radial_variance = (trace - axial_variance) / 2.;
    if radial_cv < 0.02 && axial_variance / radial_variance.max(1e-300) < 3. {
        let axis = [1., 0., 0.];
        return Some((twist_about(axis, center), "spherical rotational symmetry"));
    }
    let axial = points
        .iter()
        .map(|p| dot(sub(*p, center), axis).abs())
        .fold(0., f64::max)
        * 2.;
    let radial = points
        .iter()
        .map(|p| {
            let d = sub(*p, center);
            norm(sub(d, mulv(axis, dot(d, axis))))
        })
        .collect::<Vec<_>>();
    let mr = radial.iter().sum::<f64>() / radial.len() as f64;
    let cv = (radial.iter().map(|r| (r - mr).powi(2)).sum::<f64>() / radial.len() as f64).sqrt()
        / mr.max(1e-300);
    if cv < 0.02 && axial > mr {
        Some((twist_about(axis, center), "cylindrical rotational symmetry"))
    } else {
        None
    }
}

fn twist_about(axis: Point, center: Point) -> [f64; 6] {
    let rotation = unit(axis);
    let translation = mulv(cross(rotation, center), -1.);
    [
        rotation[0],
        rotation[1],
        rotation[2],
        translation[0],
        translation[1],
        translation[2],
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
fn norm6(a: [f64; 6]) -> f64 {
    a.iter().map(|x| x * x).sum::<f64>().sqrt()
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
                overlap_fraction: 0.8,
                ..Default::default()
            },
        )
        .unwrap();
        let rotation_error = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| (result.transform.rotation[i][j] - truth.rotation[i][j]).powi(2))
                    .sum::<f64>()
            })
            .sum::<f64>()
            .sqrt();
        assert!(rotation_error < 0.00025, "rotation error {rotation_error}");
        let translation_error = norm(sub(result.transform.translation_mm, truth.translation_mm));
        assert!(
            translation_error < 0.005,
            "translation error {translation_error}"
        );
        assert!(result.rms_mm < 0.04);
        assert!(result.unmatched_points >= inliers * 3 / 7);
        assert!(!result.weak_direction.is_some());
        assert!(result.overlap_fraction > 0.65 && result.overlap_fraction < 0.75);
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
    fn singular_normal_matrix_reports_an_explicit_weak_direction() {
        let mut normal = [[0.; 6]; 6];
        for (i, row) in normal.iter_mut().enumerate().take(5) {
            row[i] = 1.;
        }
        let (condition, weak) = condition_and_vector(normal);
        assert!(condition > DEGENERACY_CONDITION_LIMIT);
        assert!(weak[5].abs() > 0.99);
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

    fn normal_for(samples: &[(Point, Point)]) -> [[f64; 6]; 6] {
        let mut a = [[0.; 6]; 6];
        for (p, n) in samples {
            let c = cross(*p, *n);
            let row = [c[0], c[1], c[2], n[0], n[1], n[2]];
            for i in 0..6 {
                for j in 0..6 {
                    a[i][j] += row[i] * row[j];
                }
            }
        }
        a
    }

    #[test]
    fn sphere_and_plain_cylinder_are_degenerate_but_box_is_observable() {
        let mut sphere = Vec::new();
        let mut cylinder = Vec::new();
        let mut box_samples = Vec::new();
        for i in 0..128 {
            let z = -1. + 2. * (i as f64 + 0.5) / 128.;
            let angle = i as f64 * 2.399_963_229_728_653;
            let radial = (1. - z * z).sqrt();
            let n = [radial * angle.cos(), radial * angle.sin(), z];
            sphere.push((mulv(n, 50.), n));
            let cn = [angle.cos(), angle.sin(), 0.];
            cylinder.push(([20. * cn[0], 20. * cn[1], (i as f64 % 17.) - 8.], cn));
            box_samples.push(([50., angle.sin() * 40., z * 30.], [1., 0., 0.]));
            box_samples.push(([-50., angle.sin() * 40., z * 30.], [-1., 0., 0.]));
            box_samples.push(([angle.sin() * 50., 40., z * 30.], [0., 1., 0.]));
            box_samples.push(([angle.sin() * 50., -40., z * 30.], [0., -1., 0.]));
            box_samples.push(([angle.sin() * 50., z * 40., 30.], [0., 0., 1.]));
            box_samples.push(([angle.sin() * 50., z * 40., -30.], [0., 0., -1.]));
        }
        assert!(condition_and_vector(normal_for(&sphere)).0 > DEGENERACY_CONDITION_LIMIT);
        assert!(condition_and_vector(normal_for(&cylinder)).0 > DEGENERACY_CONDITION_LIMIT);
        assert!(condition_and_vector(normal_for(&box_samples)).0 <= DEGENERACY_CONDITION_LIMIT);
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

    #[test]
    fn spherical_and_cylindrical_mesh_scans_return_degenerate_registration_diagnostics() {
        for (mesh, expected) in [
            (sphere_mesh(24, 48), "spherical rotational symmetry"),
            (open_cylinder_mesh(128), "cylindrical rotational symmetry"),
        ] {
            let result = register(
                &cloud(mesh.vertices.clone()),
                &mesh,
                &IcpOptions {
                    max_match_mm: 0.1,
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(result.converged);
            assert!(
                result.weak_direction.is_some(),
                "condition number {}",
                result.condition_number
            );
            assert_eq!(result.symmetric_degeneracy, Some(expected));
        }
    }
}
