//! Orthogonal-distance least-squares fits for the NIST ATS geometries.
//!
//! Lines and planes are closed-form (thin SVD of centred points). Circles, spheres,
//! cylinders and cones use Levenberg-Marquardt on orthogonal distances with analytic
//! Jacobians in a frame re-aligned with the current axis every iteration (Forbes, NPL
//! DITC 140/89), in centred unit-scale coordinates. 3D circles follow the NIST ATS
//! definition: least-squares plane, then the least-squares circle in that plane.
use faer::{Mat, prelude::SolveLstsq};
use std::path::Path;

pub type Point = [f64; 3];
type NonlinearFit = (Vec<f64>, usize, f64, Option<f64>, usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Geometry {
    /// Alias for `Line3d`; fits unrestricted 3D points.
    Line2d,
    Line3d,
    Plane,
    /// Alias for `Circle3d`; fits unrestricted 3D points.
    Circle2d,
    Circle3d,
    Sphere,
    Cylinder,
    /// Fits orthogonal distance to the cone equation; it does not classify points by nappe.
    /// Callers must ensure inputs belong to the intended nappe.
    Cone,
}

#[derive(Clone, Debug)]
pub struct FitResult {
    pub geometry: Geometry,
    /// Point/center, direction/normal where applicable, then size. Sizes are radii;
    /// the cone radius is at the reported axis point, followed by half-angle in radians.
    pub parameters: Vec<f64>,
    pub residual_rms: f64,
    pub iterations: usize,
    /// Jacobian condition number at the solution, or direction-separation ratio for a
    /// line/plane (sigma1/(sigma1-sigma2) for lines, sigma2/(sigma2-sigma3) for planes). Values are >= 1;
    /// larger values indicate worse separation and conditioning.
    pub condition_number: Option<f64>,
    /// Multi-start axial solutions rejected during refinement.
    pub rejected_starts: usize,
}

/// Gauss-Newton step norm (unit-scale coordinates) at which a fit counts as converged.
const STEP_TOL: f64 = 1e-14;
/// Larger step floor accepted only once Gauss-Newton steps stop shrinking (rounding noise).
const STALL_TOL: f64 = 1e-10;
const MAX_ITERATIONS: usize = 500;
/// Axis directions tried as algebraic starts for cylinders and cones (one hemisphere).
const AXIS_CANDIDATES: usize = 400;
/// Best algebraic starts refined with LM; the lowest converged cost wins.
const REFINED_STARTS: usize = 8;

/// Fits a geometry using at least 2 points for lines, 3 for planes/circles, 4 for
/// spheres, and 6 for cylinders/cones. These are algebraic minima, not guarantees of
/// uniqueness; `condition_number` reports direction separation for lines/planes and
/// local Jacobian conditioning for nonlinear fits.
pub fn fit(points: &[Point], geometry: Geometry) -> Result<FitResult, String> {
    let min = match geometry {
        Geometry::Line2d => 2,
        Geometry::Line3d => 2,
        Geometry::Plane => 3,
        Geometry::Circle2d | Geometry::Circle3d => 3,
        Geometry::Sphere => 4,
        Geometry::Cylinder | Geometry::Cone => 6,
    };
    if points.len() < min {
        return Err(format!("{:?} needs at least {min} points", geometry));
    }
    if points.iter().flatten().any(|v| !v.is_finite()) {
        return Err("points must be finite".into());
    }
    let distinct_count = points
        .iter()
        .map(|p| p.map(|v| if v == 0.0 { 0 } else { v.to_bits() }))
        .collect::<std::collections::HashSet<_>>()
        .len();
    if distinct_count < min {
        return Err(format!("{geometry:?} needs at least {min} distinct points"));
    }
    let mean = centroid(points);
    let (vectors, values) = point_svd(points, mean)?;
    let scale = values[0];
    // values are normalized (unitless); point_svd already applied the relative 1e-12 size test and returns zeros.
    if scale == 0. {
        return Err("points are coincident".into());
    }
    let closed_condition = match geometry {
        Geometry::Line2d | Geometry::Line3d => {
            if scale - values[1] <= scale * 1e-15 {
                return Err("line direction is not unique".into());
            }
            Some(scale / (scale - values[1]))
        }
        Geometry::Plane => {
            if values[1] <= scale * 1e-14 {
                return Err("collinear points cannot define a plane".into());
            }
            if values[1] - values[2] <= scale * 1e-15 {
                return Err("plane normal is not unique".into());
            }
            Some(values[1] / (values[1] - values[2]))
        }
        _ => None,
    };
    let (params, iterations, rms, condition_number, rejected_starts) = match geometry {
        Geometry::Line2d | Geometry::Line3d | Geometry::Plane => {
            let d = if geometry == Geometry::Plane {
                vectors[2]
            } else {
                vectors[0]
            };
            let params = vec![mean[0], mean[1], mean[2], d[0], d[1], d[2]];
            let r = points.iter().map(|q| {
                let v = sub(*q, mean);
                if geometry == Geometry::Plane {
                    dot(v, d)
                } else {
                    norm(cross(v, d))
                }
            });
            let rms = (r.map(|e| e * e).sum::<f64>() / points.len() as f64).sqrt();
            (params, 0, rms, closed_condition, 0)
        }
        _ => fit_nonlinear(points, geometry, mean, vectors[2])?,
    };
    if !rms.is_finite() || params.iter().any(|p| !p.is_finite()) {
        return Err("fit produced non-finite result".into());
    }
    Ok(FitResult {
        geometry,
        parameters: params,
        residual_rms: rms,
        iterations,
        condition_number,
        rejected_starts,
    })
}

fn fit_nonlinear(
    points: &[Point],
    geometry: Geometry,
    mean: Point,
    plane_normal: Point,
) -> Result<NonlinearFit, String> {
    // Centred unit-scale coordinates: lengths and angles share one step tolerance.
    let size = points
        .iter()
        .map(|p| norm(sub(*p, mean)))
        .fold(0., f64::max);
    let coordinate_scale = points
        .iter()
        .flat_map(|p| p.iter().map(|v| v.abs()))
        .fold(0.0_f64, f64::max);
    if !size.is_finite() || size <= 1e-12 * coordinate_scale {
        return Err("coincident points".into());
    }
    let local = points
        .iter()
        .map(|p| mul(sub(*p, mean), 1. / size))
        .collect::<Vec<_>>();
    let (mut x, iterations, rejected_starts) = match geometry {
        Geometry::Sphere => {
            let (x, it) = lm(&local, geometry, sphere_guess(&local)?).map_err(|e| e.0)?;
            (x, it, 0)
        }
        Geometry::Circle2d | Geometry::Circle3d => {
            // NIST ATS 3D circle: least-squares plane first, then the least-squares
            // circle of the points projected into that plane.
            let n = plane_normal;
            let projected = local
                .iter()
                .map(|q| sub(*q, mul(n, dot(*q, n))))
                .collect::<Vec<_>>();
            let (x, it) =
                lm(&projected, geometry, circle_guess(&projected, n)?).map_err(|e| e.0)?;
            (x, it, 0)
        }
        _ => best_axial_fit(&local, geometry)?,
    };
    let (r, j) = eval(&local, geometry, &x);
    let rms = size * (dot_slice(&r, &r) / local.len() as f64).sqrt();
    let (rank, condition) = jacobian_condition(&j)?;
    if rank < j.ncols() || !condition.is_finite() || condition > 1e12 {
        return Err(format!(
            "{geometry:?} fit is underdetermined / degenerate (Jacobian rank {rank}/{}, condition {condition:e})",
            j.ncols()
        ));
    }
    if matches!(geometry, Geometry::Sphere | Geometry::Cylinder)
        && (plane_rms(points, mean) <= rms
            || x[if geometry == Geometry::Sphere { 3 } else { 6 }] * size > 1e6 * size * 2.)
    {
        return Err("data is planar within noise".into());
    }
    if matches!(geometry, Geometry::Cylinder | Geometry::Cone) {
        // Report the centroid (local origin) projected onto the axis.
        x = reproject_axial_parameters(&x, geometry)
            .ok_or_else(|| "rejected (invalid after reprojection)".to_owned())?;
        if geometry == Geometry::Cone {
            // Internal size is the orthogonal distance s; the API reports the radius.
            x[6] /= x[7].cos();
        }
    }
    let c = add(mean, mul([x[0], x[1], x[2]], size));
    x[..3].copy_from_slice(&c);
    let size_index = if geometry == Geometry::Sphere { 3 } else { 6 };
    x[size_index] *= size;
    Ok((x, iterations, rms, Some(condition), rejected_starts))
}

fn jacobian_condition(j: &Mat<f64>) -> Result<(usize, f64), String> {
    let svd = j
        .thin_svd()
        .map_err(|e| format!("Jacobian SVD failed: {e:?}"))?;
    let s = svd.S();
    let largest = (0..j.ncols()).map(|i| s[i]).fold(0.0_f64, f64::max);
    if largest == 0.0 || !largest.is_finite() {
        return Ok((0, f64::INFINITY));
    }
    let threshold = largest * 1e-12;
    let smallest = (0..j.ncols())
        .map(|i| s[i])
        .filter(|v| *v >= threshold)
        .fold(f64::INFINITY, f64::min);
    let rank = (0..j.ncols()).filter(|&i| s[i] >= threshold).count();
    Ok((rank, largest / smallest))
}

fn plane_rms(points: &[Point], mean: Point) -> f64 {
    let Ok((vectors, _)) = point_svd(points, mean) else {
        return f64::INFINITY;
    };
    let n = vectors[2];
    (points
        .iter()
        .map(|p| dot(sub(*p, mean), n).powi(2))
        .sum::<f64>()
        / points.len() as f64)
        .sqrt()
}

/// Multi-start cylinder/cone fit: algebraic starts over a hemisphere of axis directions,
/// LM refinement of the best few, lowest converged cost kept.
fn best_axial_fit(points: &[Point], g: Geometry) -> Result<(Vec<f64>, usize, usize), String> {
    let golden = std::f64::consts::PI * (3. - 5f64.sqrt());
    let mut starts = (0..AXIS_CANDIDATES)
        .filter_map(|i| {
            let z = (i as f64 + 0.5) / AXIS_CANDIDATES as f64;
            let (s, c) = (i as f64 * golden).sin_cos();
            let w = (1. - z * z).sqrt();
            axial_start(points, g, [w * c, w * s, z])
        })
        .collect::<Vec<_>>();
    // Include the data's principal directions. Symmetric exact surfaces can have
    // an algebraic optimum that a spherical direction grid approaches too slowly.
    let mean = centroid(points);
    if let Ok((directions, _)) = point_svd(points, mean) {
        for mut direction in directions {
            if direction[2] < 0.0
                || (direction[2] == 0.0
                    && (direction[1] < 0.0 || (direction[1] == 0.0 && direction[0] < 0.0)))
            {
                direction = mul(direction, -1.0);
            }
            if norm(direction) > 0.0
                && let Some(start) = axial_start(points, g, unit(direction))
            {
                starts.push(start);
            }
        }
    }
    starts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best: Option<(f64, Vec<f64>, usize)> = None;
    let mut errors = Vec::new();
    let mut lowest_failed = f64::INFINITY;
    for (_, start) in starts.into_iter().take(REFINED_STARTS) {
        // Algebraic starts can already solve exact, symmetric data to floating-point
        // precision. In that case LM has no representable cost improvement to make.
        let (initial_residual, _) = eval(points, g, &start);
        let initial_cost = dot_slice(&initial_residual, &initial_residual);
        if initial_cost <= 1e-24 {
            if let Some(projected) = reproject_axial_parameters(&start, g) {
                let (r, _) = eval(points, g, &projected);
                let cost = dot_slice(&r, &r);
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((cost, projected, 0));
                }
                continue;
            }
            lowest_failed = lowest_failed.min(initial_cost);
            errors.push("rejected (invalid after reprojection) algebraic start".into());
            continue;
        }
        match lm(points, g, start) {
            Ok((mut x, iterations)) => {
                if g == Geometry::Cone && x[7] < 0. {
                    // Same surface with the opening direction reversed.
                    for v in &mut x[3..6] {
                        *v = -*v;
                    }
                    x[7] = -x[7];
                }
                // Canonicalize the axis point before deciding whether this converged start
                // is usable; for cones this also changes the surface offset.
                let projected = reproject_axial_parameters(&x, g);
                let Some(projected) = projected else {
                    let (r, _) = eval(points, g, &x);
                    lowest_failed = lowest_failed.min(dot_slice(&r, &r));
                    errors.push(format!("rejected (invalid after reprojection): {x:?}"));
                    continue;
                };
                let (r, _) = eval(points, g, &projected);
                let cost = dot_slice(&r, &r);
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((cost, projected, iterations));
                }
            }
            Err((e, cost)) => {
                lowest_failed = lowest_failed.min(cost);
                errors.push(e);
            }
        }
    }
    finish_axial_starts(g, best, lowest_failed, errors)
}

fn finish_axial_starts(
    g: Geometry,
    best: Option<(f64, Vec<f64>, usize)>,
    lowest_failed: f64,
    errors: Vec<String>,
) -> Result<(Vec<f64>, usize, usize), String> {
    match best {
        // A stalled start at the same minimum differs only by rounding (con9 on Linux CI: 1 ulp-scale);
        // only a clearly lower non-converged cost means a better minimum was missed.
        Some((cost, x, it)) if cost <= lowest_failed * (1.0 + 1e-6) => Ok((x, it, errors.len())),
        Some(_) => Err(format!(
            "a rejected {g:?} start reached a lower cost than the best converged one: {}",
            errors.join("; ")
        )),
        None => Err(format!("all {g:?} starts failed: {}", errors.join("; "))),
    }
}

/// Move an axial fit's point to the centroid projection and return `None` if the
/// resulting radius/surface offset or cone half-angle is invalid.
fn reproject_axial_parameters(x: &[f64], g: Geometry) -> Option<Vec<f64>> {
    let mut projected = x.to_vec();
    let d = [projected[3], projected[4], projected[5]];
    let shift = -dot([projected[0], projected[1], projected[2]], d);
    let p = add([projected[0], projected[1], projected[2]], mul(d, shift));
    projected[..3].copy_from_slice(&p);
    if g == Geometry::Cone {
        projected[6] += shift * projected[7].sin();
        if projected[6] <= 0. || projected[7] <= 0. || projected[7] >= std::f64::consts::FRAC_PI_2 {
            return None;
        }
    } else if projected[6] <= 0. {
        return None;
    }
    Some(projected)
}

/// Algebraic start for a given axis direction: in the plane through the centroid,
/// `X^2+Y^2 = 2 cx X + 2 cy Y + A (+ B Z + C Z^2)`. Returns (geometric RMS, params).
fn axial_start(points: &[Point], g: Geometry, axis: Point) -> Option<(f64, Vec<f64>)> {
    let cone = g == Geometry::Cone;
    let (u, v) = frame(axis);
    let cols = if cone { 5 } else { 3 };
    let mut a = Mat::zeros(points.len(), cols);
    let mut b = Mat::zeros(points.len(), 1);
    for (i, q) in points.iter().enumerate() {
        let (x, y, z) = (dot(*q, u), dot(*q, v), dot(*q, axis));
        a[(i, 0)] = 2. * x;
        a[(i, 1)] = 2. * y;
        a[(i, 2)] = 1.;
        if cone {
            a[(i, 3)] = z;
            a[(i, 4)] = z * z;
        }
        b[(i, 0)] = x * x + y * y;
    }
    let s = a.thin_svd().ok()?.solve_lstsq(b.as_ref());
    let (cx, cy) = (s[(0, 0)], s[(1, 0)]);
    let r2 = s[(2, 0)] + cx * cx + cy * cy;
    if r2.is_nan() || r2 <= 0. {
        return None;
    }
    let r0 = r2.sqrt();
    let p = add(mul(u, cx), mul(v, cy));
    let mut x = vec![p[0], p[1], p[2], axis[0], axis[1], axis[2], r0];
    if cone {
        let t = s[(3, 0)] / (2. * r0);
        if t < 0. {
            for v in &mut x[3..6] {
                *v = -*v;
            }
        }
        let psi = t.abs().max(1e-6).atan();
        x[6] = r0 * psi.cos();
        x.push(psi);
    }
    let (r, _) = eval(points, g, &x);
    let cost = dot_slice(&r, &r);
    cost.is_finite().then_some((cost, x))
}

/// Levenberg-Marquardt with analytic Jacobians. Converges when the Gauss-Newton step is
/// below `STEP_TOL`, or below `STALL_TOL` once successive steps stop shrinking (rounding floor).
/// Anything else is an error, never a silent result.
/// Errors carry the cost reached, so a multi-start caller can tell whether a failed start
/// had got lower than the best converged one.
fn lm(points: &[Point], g: Geometry, mut x: Vec<f64>) -> Result<(Vec<f64>, usize), (String, f64)> {
    let (mut r, mut j) = eval(points, g, &x);
    let mut cost = dot_slice(&r, &r);
    let mut lambda = 0.;
    let mut previous_gn = f64::INFINITY;
    for it in 0..MAX_ITERATIONS {
        let gn = solve_step(&j, &r, 0.).map_err(|e| (e, cost))?;
        let gn_norm = norm_vec(&gn);
        let x_norm = 1. + norm_vec(&x);
        if gn_norm <= STEP_TOL * x_norm {
            return Ok((x, it));
        }
        // Gauss-Newton steps shrink geometrically near the optimum; once they stop
        // shrinking at this size they are rounding noise.
        if gn_norm <= STALL_TOL * x_norm && gn_norm >= 0.5 * previous_gn {
            return Ok((x, it));
        }
        previous_gn = gn_norm;
        let delta = if lambda == 0. {
            gn
        } else {
            solve_step(&j, &r, lambda).map_err(|e| (e, cost))?
        };
        let jd = (0..j.nrows())
            .map(|i| (0..j.ncols()).map(|k| j[(i, k)] * delta[k]).sum::<f64>())
            .collect::<Vec<_>>();
        let predicted = -2. * dot_slice(&r, &jd) - dot_slice(&jd, &jd);
        let trial = step(g, &x, &delta);
        let (rt, jt) = eval(points, g, &trial);
        let ct = dot_slice(&rt, &rt);
        // A step whose predicted gain is below the rounding of the cost cannot be
        // judged by comparing costs; accept it unless the cost visibly rises.
        let tiny_gn = predicted <= 1e-12 * cost && ct <= cost * (1. + 1e-12);
        if ct.is_finite() && (ct < cost || tiny_gn) {
            x = trial;
            r = rt;
            j = jt;
            cost = ct;
            lambda = if lambda < 1e-9 { 0. } else { lambda * 0.1 };
        } else {
            lambda = if lambda == 0. { 1e-6 } else { lambda * 10. };
            if lambda > 1e12 {
                return Err((
                    format!("{g:?} LM stalled: cost {cost:e}, Gauss-Newton step {gn_norm:e}"),
                    cost,
                ));
            }
        }
    }
    // Keep the main branch's LM iteration and acceptance rules intact. At the hard
    // iteration limit, accept only a numerically stationary residual under the
    // scale-free first-order condition; this handles exact, rank-deficient starts
    // such as a cone apex without introducing an earlier stopping path.
    let gradient = (0..j.ncols())
        .map(|k| {
            (0..j.nrows())
                .map(|i| j[(i, k)] * r[i])
                .sum::<f64>()
                .powi(2)
        })
        .sum::<f64>()
        .sqrt();
    let jacobian_norm = (0..j.ncols())
        .map(|k| (0..j.nrows()).map(|i| j[(i, k)].powi(2)).sum::<f64>())
        .sum::<f64>()
        .sqrt();
    if gradient <= 1e-12 * jacobian_norm * cost.sqrt() || cost <= 1e-24 {
        return Ok((x, MAX_ITERATIONS));
    }
    Err((
        format!("{g:?} LM exceeded {MAX_ITERATIONS} iterations (cost {cost:e})"),
        cost,
    ))
}

/// Solves `min |J d + r|^2 + lambda |diag(col norms) d|^2` via SVD (no normal equations).
fn solve_step(j: &Mat<f64>, r: &[f64], lambda: f64) -> Result<Vec<f64>, String> {
    let (m, n) = (j.nrows(), j.ncols());
    let rows = if lambda > 0. { m + n } else { m };
    let mut a = Mat::zeros(rows, n);
    let mut b = Mat::zeros(rows, 1);
    for i in 0..m {
        b[(i, 0)] = -r[i];
        for k in 0..n {
            a[(i, k)] = j[(i, k)];
        }
    }
    if lambda > 0. {
        for k in 0..n {
            let col = (0..m).map(|i| j[(i, k)] * j[(i, k)]).sum::<f64>();
            a[(m + k, k)] = (lambda * col.max(1e-300)).sqrt();
        }
    }
    let svd = a.thin_svd().map_err(|e| format!("LM SVD failed: {e:?}"))?;
    // Keep the SVD thin (the augmented LM system has only n columns). faer 0.24.4's
    // least-squares solve does not truncate small singular values, so rank is checked
    // separately on the fitted Jacobian.
    let solution = svd.solve_lstsq(b.as_ref());
    let d = (0..n).map(|k| solution[(k, 0)]).collect::<Vec<_>>();
    if d.iter().all(|v| v.is_finite()) {
        Ok(d)
    } else {
        Err("non-finite LM step".into())
    }
}

/// Parameter layouts: sphere [c, r]; circle [c, n, r]; cylinder [p, d, r];
/// cone [p, d, s, psi] with s the orthogonal distance from p to the surface.
/// Increments: sphere [dc(3), dr]; circle [du, dv, dn, a, b, dr];
/// cylinder [du, dv, a, b, dr]; cone [du, dv, a, b, ds, dpsi], where (u, v, d) is
/// `frame(d)` and the new axis is unit(d + a u + b v).
fn step(g: Geometry, x: &[f64], delta: &[f64]) -> Vec<f64> {
    let mut y = x.to_vec();
    if g == Geometry::Sphere {
        for k in 0..4 {
            y[k] += delta[k];
        }
        return y;
    }
    let d = [x[3], x[4], x[5]];
    let (u, v) = frame(d);
    let circle = matches!(g, Geometry::Circle2d | Geometry::Circle3d);
    let (dn, tilt, rest) = if circle { (delta[2], 3, 5) } else { (0., 2, 4) };
    let shift = add(mul(u, delta[0]), add(mul(v, delta[1]), mul(d, dn)));
    let c = add([x[0], x[1], x[2]], shift);
    let n = unit(add(d, add(mul(u, delta[tilt]), mul(v, delta[tilt + 1]))));
    y[..3].copy_from_slice(&c);
    y[3..6].copy_from_slice(&n);
    for (k, dk) in delta[rest..].iter().enumerate() {
        y[6 + k] += dk;
    }
    y
}

/// Orthogonal-distance residuals and their Jacobian with respect to `step` increments.
/// Circles use two residuals per point (in-plane radial, out-of-plane) whose squares sum
/// to the squared 3D distance to the circle.
fn eval(points: &[Point], g: Geometry, x: &[f64]) -> (Vec<f64>, Mat<f64>) {
    let c = [x[0], x[1], x[2]];
    let circle = matches!(g, Geometry::Circle2d | Geometry::Circle3d);
    let (rows, cols) = match g {
        Geometry::Sphere => (points.len(), 4),
        Geometry::Cylinder => (points.len(), 5),
        Geometry::Cone => (points.len(), 6),
        _ => (2 * points.len(), 6),
    };
    let mut r = Vec::with_capacity(rows);
    let mut j = Mat::zeros(rows, cols);
    if g == Geometry::Sphere {
        for (i, q) in points.iter().enumerate() {
            let w = sub(*q, c);
            let dist = norm(w);
            r.push(dist - x[3]);
            if dist > 0. {
                for k in 0..3 {
                    j[(i, k)] = -w[k] / dist;
                }
            }
            j[(i, 3)] = -1.;
        }
        return (r, j);
    }
    let d = [x[3], x[4], x[5]];
    let (u, v) = frame(d);
    for (i, q) in points.iter().enumerate() {
        let w = sub(*q, c);
        let (px, py, pz) = (dot(w, u), dot(w, v), dot(w, d));
        let rho = px.hypot(py);
        // The radial direction is undefined on the axis. Choose a finite deterministic
        // subgradient there; the fit's Jacobian rank check rejects underdetermined results.
        let (ex, ey) = if rho > 1e-14 {
            (px / rho, py / rho)
        } else {
            (1., 0.)
        };
        if circle {
            r.push(rho - x[6]);
            r.push(pz);
            let (a, b) = (2 * i, 2 * i + 1);
            j[(a, 0)] = -ex;
            j[(a, 1)] = -ey;
            j[(a, 3)] = -ex * pz;
            j[(a, 4)] = -ey * pz;
            j[(a, 5)] = -1.;
            j[(b, 2)] = -1.;
            j[(b, 3)] = px;
            j[(b, 4)] = py;
        } else if g == Geometry::Cylinder {
            r.push(rho - x[6]);
            j[(i, 0)] = -ex;
            j[(i, 1)] = -ey;
            j[(i, 2)] = -ex * pz;
            j[(i, 3)] = -ey * pz;
            j[(i, 4)] = -1.;
        } else {
            let (sn, cs) = x[7].sin_cos();
            r.push(rho * cs - pz * sn - x[6]);
            j[(i, 0)] = -ex * cs;
            j[(i, 1)] = -ey * cs;
            j[(i, 2)] = -ex * pz * cs - px * sn;
            j[(i, 3)] = -ey * pz * cs - py * sn;
            j[(i, 4)] = -1.;
            j[(i, 5)] = -rho * sn - pz * cs;
        }
    }
    (r, j)
}

/// Comparison tolerance for lengths, relative to the data extent. Every NIST ATS geometry
/// meets it (measured worst 2.6e-11, cones); see the fixture README.
pub const LENGTH_TOLERANCE: f64 = 1e-9;
/// Comparison tolerance for directions and the cone half-angle, in radians (measured worst 2.7e-11).
pub const ANGLE_TOLERANCE: f64 = 1e-9;

/// Geometric deviations from a NIST reference: (label, value, is_angle). Lengths are
/// absolute; angles in radians.
pub fn deviations(
    result: &FitResult,
    reference: &[f64],
) -> Result<Vec<(&'static str, f64, bool)>, String> {
    if result.parameters.len() != reference.len() {
        return Err(format!(
            "parameter count {} != {}",
            result.parameters.len(),
            reference.len()
        ));
    }
    let p = &result.parameters;
    let angle = |a: Point, b: Point, signed: bool| {
        let (a, b) = (unit(a), unit(b));
        let d = dot(a, b);
        let sine = norm(cross(a, b));
        if signed {
            sine.atan2(d).abs()
        } else {
            sine.atan2(d.abs())
        }
    };
    let rp = [reference[0], reference[1], reference[2]];
    let c = [p[0], p[1], p[2]];
    // Spheres have no direction; the axis terms are unused for them.
    let (d, rd) = if p.len() >= 6 {
        (
            [p[3], p[4], p[5]],
            [reference[3], reference[4], reference[5]],
        )
    } else {
        ([0., 0., 1.], [0., 0., 1.])
    };
    let axis_distance = norm(cross(sub(rp, c), unit(d)));
    Ok(match result.geometry {
        Geometry::Line2d | Geometry::Line3d => vec![
            ("line distance", axis_distance, false),
            ("line direction", angle(d, rd, false), true),
        ],
        Geometry::Plane => vec![
            ("plane distance", dot(sub(rp, c), unit(d)).abs(), false),
            ("plane normal", angle(d, rd, false), true),
        ],
        Geometry::Circle2d | Geometry::Circle3d => {
            let mut out = vec![("circle center", norm(sub(rp, c)), false)];
            if result.geometry == Geometry::Circle3d {
                out.push(("circle normal", angle(d, rd, false), true));
            }
            out.push(("circle radius", (p[6] - reference[6] * 0.5).abs(), false));
            out
        }
        Geometry::Sphere => vec![
            ("sphere center", norm(sub(rp, c)), false),
            ("sphere radius", (p[3] - reference[3] * 0.5).abs(), false),
        ],
        Geometry::Cylinder => vec![
            ("cylinder axis distance", axis_distance, false),
            ("cylinder axis", angle(d, rd, false), true),
            ("cylinder radius", (p[6] - reference[6] * 0.5).abs(), false),
        ],
        Geometry::Cone => {
            let half = reference[7].to_radians() * 0.5;
            // NIST s1 is the orthogonal distance from its axis point to the surface;
            // both axis points are centroid projections, so they coincide up to fit error.
            let s1 = p[6] * p[7].cos();
            vec![
                ("cone axis distance", axis_distance, false),
                ("cone opening direction", angle(d, rd, true), true),
                ("cone half-angle", (p[7] - half).abs(), true),
                (
                    "cone orthogonal surface distance",
                    (s1 - reference[6]).abs(),
                    false,
                ),
            ]
        }
    })
}

pub fn compare_to_reference(
    result: &FitResult,
    reference: &[f64],
    position_scale: f64,
) -> Result<(), String> {
    for (label, value, is_angle) in deviations(result, reference)? {
        let tol = if is_angle {
            ANGLE_TOLERANCE
        } else {
            LENGTH_TOLERANCE * position_scale
        };
        if value.is_nan() || value > tol {
            return Err(format!("{label}: deviation {value:.6e} exceeds {tol:.3e}"));
        }
    }
    Ok(())
}

pub fn read_dataset(ds: &Path) -> Result<(Vec<Point>, Vec<f64>), String> {
    let stem = ds
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("invalid dataset filename")?;
    let fit_path = ds.with_file_name(format!("{stem}.fit"));
    let data = std::fs::read_to_string(ds).map_err(|e| format!("{}: {e}", ds.display()))?;
    let mut lines = data.lines();
    let n: usize = lines
        .next()
        .ok_or("missing point count")?
        .trim()
        .parse()
        .map_err(|_| "invalid point count")?;
    let mut points = Vec::with_capacity(n);
    for line in lines.filter(|l| !l.trim().is_empty()) {
        let values = line
            .split_whitespace()
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid coordinate")?;
        if values.len() != 3 {
            return Err(format!("expected 3 coordinates, got {}", values.len()));
        }
        points.push([values[0], values[1], values[2]]);
    }
    if points.len() != n {
        return Err(format!("declared {n} points but read {}", points.len()));
    }
    let fit_text = std::fs::read_to_string(fit_path).map_err(|e| e.to_string())?;
    let reference = fit_text
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "invalid reference number")?;
    Ok((points, reference))
}

fn centroid(p: &[Point]) -> Point {
    let mut m = [0.; 3];
    for q in p {
        for i in 0..3 {
            m[i] += q[i] / p.len() as f64;
        }
    }
    m
}
/// Thin SVD of centred n-by-3 data, scaled before decomposition to avoid covariance
/// underflow and loss of precision on narrow strips. Singular values are normalized.
fn point_svd(p: &[Point], mean: Point) -> Result<([Point; 3], [f64; 3]), String> {
    let scale = p
        .iter()
        .flat_map(|q| (0..3).map(move |i| (q[i] - mean[i]).abs()))
        .fold(0.0_f64, f64::max);
    let coordinate_scale = p
        .iter()
        .flat_map(|q| q.iter().map(|v| v.abs()))
        .fold(0.0_f64, f64::max);
    if scale <= 1e-12 * coordinate_scale || !scale.is_finite() {
        return Ok(([[0.; 3]; 3], [0.; 3]));
    }
    let m = Mat::from_fn(p.len(), 3, |i, j| (p[i][j] - mean[j]) / scale);
    let svd = m.thin_svd().map_err(|e| format!("SVD failed: {e:?}"))?;
    let v = svd.V();
    let s = svd.S();
    let mut vecs = [[0.; 3]; 3];
    let mut vals = [0.; 3];
    for k in 0..p.len().min(3) {
        vals[k] = s[k] / (p.len() as f64).sqrt();
        for i in 0..3 {
            vecs[k][i] = v[(i, k)];
        }
        normalize(&mut vecs[k]);
    }
    Ok((vecs, vals))
}
/// Algebraic (Kasa) circle in the plane through the origin with normal `n`.
fn circle_guess(p: &[Point], n: Point) -> Result<Vec<f64>, String> {
    let (u, v) = frame(n);
    let mut a = Mat::zeros(p.len(), 3);
    let mut b = Mat::zeros(p.len(), 1);
    for (i, q) in p.iter().enumerate() {
        let x = dot(*q, u);
        let y = dot(*q, v);
        a[(i, 0)] = 2. * x;
        a[(i, 1)] = 2. * y;
        a[(i, 2)] = 1.;
        b[(i, 0)] = x * x + y * y;
    }
    let svd = a
        .thin_svd()
        .map_err(|e| format!("circle SVD failed: {e:?}"))?;
    let coeff = svd.solve_lstsq(b.as_ref());
    let cu = coeff[(0, 0)];
    let cv = coeff[(1, 0)];
    let r2 = coeff[(2, 0)] + cu * cu + cv * cv;
    if r2.is_nan() || r2 <= 0. {
        return Err("invalid circle initial radius".into());
    }
    let center = add(mul(u, cu), mul(v, cv));
    Ok(vec![
        center[0],
        center[1],
        center[2],
        n[0],
        n[1],
        n[2],
        r2.sqrt(),
    ])
}
/// Algebraic (Kasa) sphere.
fn sphere_guess(p: &[Point]) -> Result<Vec<f64>, String> {
    let mut a = Mat::zeros(p.len(), 4);
    let mut b = Mat::zeros(p.len(), 1);
    for (i, q) in p.iter().enumerate() {
        a[(i, 0)] = 2. * q[0];
        a[(i, 1)] = 2. * q[1];
        a[(i, 2)] = 2. * q[2];
        a[(i, 3)] = 1.;
        b[(i, 0)] = dot(*q, *q);
    }
    let svd = a
        .thin_svd()
        .map_err(|e| format!("sphere SVD failed: {e:?}"))?;
    let x = svd.solve_lstsq(b.as_ref());
    let c = [x[(0, 0)], x[(1, 0)], x[(2, 0)]];
    let r2 = x[(3, 0)] + dot(c, c);
    if r2.is_nan() || r2 <= 0. {
        return Err("invalid sphere initial radius".into());
    }
    Ok(vec![c[0], c[1], c[2], r2.sqrt()])
}

fn normalize(v: &mut Point) {
    let n = norm(*v);
    if n > 0. {
        for x in v {
            *x /= n;
        }
    }
}
fn unit(v: Point) -> Point {
    let mut u = v;
    normalize(&mut u);
    u
}
/// Orthonormal (u, v) with (u, v, n) right-handed.
fn frame(n: Point) -> (Point, Point) {
    let axis = if n[0].abs() < 0.8 {
        [1., 0., 0.]
    } else {
        [0., 1., 0.]
    };
    let u = unit(cross(n, axis));
    (u, cross(n, u))
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}
fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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
fn dot_slice(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn norm_vec(a: &[f64]) -> f64 {
    dot_slice(a, a).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/nist_ats");

    fn geometry(name: &str) -> Geometry {
        match name {
            "Line2d" => Geometry::Line2d,
            "Line3d" => Geometry::Line3d,
            "Plane" => Geometry::Plane,
            "Circle2d" => Geometry::Circle2d,
            "Circle3d" => Geometry::Circle3d,
            "Sphere" => Geometry::Sphere,
            "Cylinder" => Geometry::Cylinder,
            _ => Geometry::Cone,
        }
    }
    /// Bounding-box diagonal: the length scale for relative tolerances.
    fn extent(points: &[Point]) -> f64 {
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for point in points {
            for axis in 0..3 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
        norm(sub(high, low))
    }
    #[test]
    fn every_nist_reference_pair_matches() {
        let root = Path::new(ROOT);
        let mut count = 0;
        let mut failures = Vec::new();
        // Worst (relative length, angle) deviation per geometry folder.
        let mut worst = std::collections::BTreeMap::<String, (f64, f64, usize)>::new();
        for entry in std::fs::read_dir(root)
            .unwrap_or_else(|e| panic!("fixture root: {e}"))
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().to_string();
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            for ds in std::fs::read_dir(dir)
                .unwrap_or_else(|e| panic!("fixture directory: {e}"))
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "ds"))
            {
                count += 1;
                let (points, reference) =
                    read_dataset(&ds).unwrap_or_else(|e| panic!("{}: {e}", ds.display()));
                let result = match fit(&points, geometry(&name)) {
                    Ok(result) => result,
                    Err(e) => {
                        failures.push(format!("{}: fit error: {e}", ds.display()));
                        continue;
                    }
                };
                let scale = extent(&points);
                let entry = worst.entry(name.clone()).or_insert((0., 0., 0));
                entry.2 += 1;
                for (_, value, is_angle) in deviations(&result, &reference)
                    .unwrap_or_else(|e| panic!("{}: {e}", ds.display()))
                {
                    if is_angle {
                        entry.1 = entry.1.max(value);
                    } else {
                        entry.0 = entry.0.max(value / scale);
                    }
                }
                if let Err(e) = compare_to_reference(&result, &reference, scale) {
                    failures.push(format!(
                        "{}: {e}; RMS {}; iterations {}; parameters {:?}",
                        ds.display(),
                        result.residual_rms,
                        result.iterations,
                        result.parameters
                    ));
                }
            }
        }
        for (name, (length, angle, sets)) in &worst {
            eprintln!(
                "{name}: {sets} sets, worst relative length {length:.3e}, worst angle {angle:.3e} rad"
            );
        }
        assert_eq!(count, 240, "every NIST reference pair must be compared");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        assert_eq!(worst.values().map(|w| w.2).sum::<usize>(), 240);
    }
    #[test]
    fn perturbed_point_fails_reference_comparison() {
        let ds = Path::new(ROOT).join("Line3d/lin1.ds");
        let (mut p, r) = read_dataset(&ds).unwrap_or_else(|e| panic!("{e}"));
        p[0][0] += 10.;
        let f = fit(&p, Geometry::Line3d).unwrap_or_else(|e| panic!("{e}"));
        assert!(compare_to_reference(&f, &r, 1000.).is_err());
    }
    #[test]
    fn perturbed_reference_fails_for_every_curved_geometry() {
        // Shifting the reference size by ten tolerances must fail every comparison gate.
        for (path, g, size) in [
            ("Circle2d/cir2d1.ds", Geometry::Circle2d, 6),
            ("Circle3d/cir1.ds", Geometry::Circle3d, 6),
            ("Sphere/sph1.ds", Geometry::Sphere, 3),
            ("Cylinder/cyl1.ds", Geometry::Cylinder, 6),
            ("Cone/con1.ds", Geometry::Cone, 6),
        ] {
            let (p, mut r) =
                read_dataset(&Path::new(ROOT).join(path)).unwrap_or_else(|e| panic!("{e}"));
            let f = fit(&p, g).unwrap_or_else(|e| panic!("{path}: {e}"));
            let scale = extent(&p);
            assert!(compare_to_reference(&f, &r, scale).is_ok(), "{path}");
            // Diameters for circle/sphere/cylinder (radius moves by half), s1 for the cone.
            r[size] += 20. * LENGTH_TOLERANCE * scale;
            let err = compare_to_reference(&f, &r, scale).expect_err(path);
            assert!(
                err.contains("radius") || err.contains("surface"),
                "{path}: {err}"
            );
        }
    }

    #[test]
    fn degenerate_plane_and_too_few_points_are_errors() {
        let line = [[0., 0., 0.], [1., 1., 1.], [2., 2., 2.], [3., 3., 3.]];
        assert!(fit(&line, Geometry::Plane).is_err());
        assert!(fit(&line[..2], Geometry::Sphere).is_err());
    }

    #[test]
    fn degenerate_and_duplicate_inputs_fail_closed() {
        let repeated = [[1., 2., 3.]; 8];
        for g in [
            Geometry::Line3d,
            Geometry::Plane,
            Geometry::Sphere,
            Geometry::Cylinder,
            Geometry::Cone,
        ] {
            assert!(fit(&repeated, g).is_err(), "{g:?}");
        }
        let five = [
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
        ];
        assert!(fit(&five, Geometry::Cone).is_err());
        let non_planar = [[1., 0., 0.], [0., 1., 0.], [-1., 0., 1.]];
        assert!(fit(&non_planar, Geometry::Circle2d).is_ok());

        let collinear = (0..12).map(|i| [i as f64, 0., 0.]).collect::<Vec<_>>();
        assert!(fit(&collinear, Geometry::Cylinder).is_err());
        let parallel_lines = (0..8)
            .flat_map(|i| [[i as f64, 0., 0.], [i as f64, 2., 0.]])
            .collect::<Vec<_>>();
        assert!(fit(&parallel_lines, Geometry::Cylinder).is_err());
        let duplicated = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .into_iter()
            .cycle()
            .take(30)
            .collect::<Vec<_>>();
        assert!(fit(&duplicated, Geometry::Cylinder).is_err());
    }

    #[test]
    fn closed_form_fits_reject_non_unique_directions_and_normals() {
        let square = [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]];
        assert!(fit(&square, Geometry::Line2d).is_err());
        let cube = [
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., 1., -1.],
            [-1., 1., -1.],
            [-1., -1., 1.],
            [1., -1., 1.],
            [1., 1., 1.],
            [-1., 1., 1.],
        ];
        assert!(fit(&cube, Geometry::Plane).is_err());
    }

    #[test]
    fn closed_form_condition_numbers_measure_direction_separation() {
        let line = [[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]];
        let result = fit(&line, Geometry::Line3d).unwrap();
        assert!((result.condition_number.unwrap() - 1.0).abs() < 1e-12);

        let almost_square = [
            [-1., -1. + 1e-9, 0.],
            [1., -1., 0.],
            [1., 1., 0.],
            [-1., 1., 0.],
        ];
        assert!(
            fit(&almost_square, Geometry::Line3d)
                .unwrap()
                .condition_number
                .unwrap()
                > 1e8
        );
    }

    #[test]
    fn sphere_rejects_coordinate_scale_degeneracy_but_accepts_small_origin_cube() {
        let side = 2.0_f64.powi(-52);
        let translated = (0..8)
            .map(|bits| {
                [0, 1, 2].map(|axis| 1.0 + if bits & (1 << axis) == 0 { 0.0 } else { side })
            })
            .collect::<Vec<_>>();
        assert!(fit(&translated, Geometry::Sphere).is_err());

        let small = (0..8)
            .map(|bits| [0, 1, 2].map(|axis| if bits & (1 << axis) == 0 { 0.0 } else { 1e-6 }))
            .collect::<Vec<_>>();
        assert!(fit(&small, Geometry::Sphere).is_ok());

        // Scale invariance: the size test must not compare normalized values with absolute coordinates.
        let huge = (0..8)
            .map(|bits| [0, 1, 2].map(|axis| if bits & (1 << axis) == 0 { 0.0 } else { 2e13 }))
            .collect::<Vec<_>>();
        let r = fit(&huge, Geometry::Sphere).unwrap().parameters[3];
        assert!((r / (3.0_f64.sqrt() * 1e13) - 1.).abs() < 1e-9, "r = {r}");
        let far = (0..8)
            .map(|bits| {
                [0, 1, 2].map(|axis| 1e11 + if bits & (1 << axis) == 0 { 0.0 } else { 1.0 })
            })
            .collect::<Vec<_>>();
        assert!(fit(&far, Geometry::Sphere).is_ok());
    }

    #[test]
    fn lower_cost_start_rejected_after_reprojection_fails_closed() {
        // The centroid projection moves this cone's surface offset below zero.
        let invalid = [
            0.0,
            0.0,
            10.0,
            0.0,
            0.0,
            1.0,
            0.1,
            std::f64::consts::FRAC_PI_4,
        ];
        assert!(reproject_axial_parameters(&invalid, Geometry::Cone).is_none());

        let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 1.0, 2.0]];
        let (residual, _) = eval(&points, Geometry::Cone, &invalid);
        let rejected_cost = dot_slice(&residual, &residual);
        assert!(rejected_cost.is_finite() && rejected_cost > 0.0);
        let best_cost = rejected_cost * 2.0;
        let error = finish_axial_starts(
            Geometry::Cone,
            Some((best_cost, vec![0.0; 8], 4)),
            rejected_cost,
            vec!["rejected (invalid after reprojection) algebraic start".into()],
        )
        .unwrap_err();
        assert!(error.contains("rejected Cone start reached a lower cost"));
        assert!(error.contains("rejected (invalid after reprojection)"));
    }

    #[test]
    fn successful_axial_fit_reports_rejected_start_count() {
        let parameters = vec![0.0; 8];
        let (result, iterations, rejected) = finish_axial_starts(
            Geometry::Cone,
            Some((1.0, parameters, 3)),
            2.0,
            vec![
                "one start did not converge".into(),
                "one start was invalid".into(),
            ],
        )
        .unwrap();
        assert_eq!(result.len(), 8);
        assert_eq!(iterations, 3);
        assert_eq!(rejected, 2);
    }

    #[test]
    #[ignore = "performance bound is meaningful in release builds only"]
    fn eight_thousand_point_cylinder_fit_finishes_under_two_seconds() {
        let points = (0..8_000)
            .map(|i| {
                let z = i as f64 / 500.0;
                let a = i as f64 * 0.618_033_988_749_894_8;
                [3.0 * a.cos(), 3.0 * a.sin(), z]
            })
            .collect::<Vec<_>>();
        let start = std::time::Instant::now();
        let result = fit(&points, Geometry::Cylinder).unwrap();
        assert!(result.residual_rms < 1e-8);
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn fit_keeps_the_best_axial_start_after_reprojection() {
        let mut points = Vec::new();
        for z in [0.0, 1.0, 2.0] {
            for i in 0..24 {
                let a = std::f64::consts::TAU * f64::from(i) / 24.0;
                points.push([2.0 * a.cos(), 2.0 * a.sin(), z]);
            }
        }
        let result = fit(&points, Geometry::Cone).unwrap();
        assert!(result.residual_rms < 1e-8);
        assert!(result.rejected_starts <= REFINED_STARTS);
    }

    #[test]
    fn thin_plane_svd_preserves_normal_of_a_long_narrow_strip() {
        let tilt: f64 = 0.123;
        let mut points = Vec::new();
        for i in 0..101 {
            let x = -500. + 10. * i as f64;
            for y in [-0.005, 0.005] {
                points.push([x, y, tilt * y]);
            }
        }
        let result = fit(&points, Geometry::Plane).unwrap();
        let n = &result.parameters[3..6];
        let expected = [
            0.,
            -tilt / (1. + tilt * tilt).sqrt(),
            1. / (1. + tilt * tilt).sqrt(),
        ];
        let error = norm(cross([n[0], n[1], n[2]], expected));
        assert!(error < 1e-9);
    }

    #[test]
    fn tiny_scaled_line_and_plane_do_not_underflow_their_degeneracy_checks() {
        let line = [[0., 0., 0.], [1e-170, 0., 0.], [2e-170, 0., 0.]];
        assert!(fit(&line, Geometry::Line3d).is_ok());
        let plane = [
            [0., 0., 0.],
            [1e-170, 0., 0.],
            [0., 1e-170, 0.],
            [1e-170, 1e-170, 0.],
        ];
        assert!(fit(&plane, Geometry::Plane).is_ok());
    }

    #[test]
    fn axis_points_keep_finite_cone_jacobian_and_double_nappe_fit_is_documented() {
        let x = [0., 0., 0., 0., 0., 1., 0.5, 0.4];
        let (r, j) = eval(&[[0., 0., 0.], [0.2, 0., 1.]], Geometry::Cone, &x);
        assert!(r.iter().all(|v| v.is_finite()));
        assert!((0..j.nrows()).all(|i| (0..j.ncols()).all(|k| j[(i, k)].is_finite())));

        let mut points = Vec::new();
        for z in [-2.0_f64, 2.0] {
            for i in 0..16 {
                let a = std::f64::consts::TAU * i as f64 / 16.;
                let radius = z.abs() * 0.5;
                points.push([radius * a.cos(), radius * a.sin(), z]);
            }
        }
        // Cone's residual equation does not classify nappe membership; callers own that check.
        let result = fit(&points, Geometry::Cone).unwrap();
        assert!(result.residual_rms.is_finite());
    }

    #[test]
    fn cone_start_is_rejected_when_reprojection_moves_its_surface_behind_the_axis_point() {
        // The pre-projection surface offset is positive, but moving the axis point
        // two units back along the axis makes the reported offset non-positive.
        let converged = [0., 0., 2., 0., 0., 1., 0.1, 0.2];
        assert!(converged[6] > 0.);
        assert!(reproject_axial_parameters(&converged, Geometry::Cone).is_none());

        let valid = [0., 0., 0.5, 0., 0., 1., 0.5, 0.2];
        assert!(reproject_axial_parameters(&valid, Geometry::Cone).is_some());
    }

    #[test]
    fn small_point_counts_never_panic() {
        let points = [
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 1., 1.],
            [2., 1., 0.],
        ];
        for g in [
            Geometry::Line2d,
            Geometry::Line3d,
            Geometry::Plane,
            Geometry::Circle2d,
            Geometry::Circle3d,
            Geometry::Sphere,
            Geometry::Cylinder,
            Geometry::Cone,
        ] {
            for n in 0..=points.len() {
                assert!(
                    std::panic::catch_unwind(|| fit(&points[..n], g)).is_ok(),
                    "{g:?} n={n}"
                );
            }
        }
    }

    #[test]
    fn line_comparison_uses_axis_geometry_not_arbitrary_point_coordinates() {
        let points = [[0., 0., 0.], [1., 2., 3.], [2., 4., 6.]];
        let result = fit(&points, Geometry::Line3d).unwrap();
        let mut reference = result.parameters.clone();
        for i in 0..3 {
            reference[i] += 17. * reference[i + 3];
        }
        assert!(compare_to_reference(&result, &reference, 10.).is_ok());
        reference[0] += 0.01;
        assert!(compare_to_reference(&result, &reference, 10.).is_err());
    }

    #[test]
    fn circle_reference_size_is_diameter() {
        let points = (0..16)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 16.;
                [4. + 2. * a.cos(), -3. + 2. * a.sin(), 0.]
            })
            .collect::<Vec<_>>();
        let result = fit(&points, Geometry::Circle2d).unwrap();
        let mut reference = result.parameters.clone();
        reference[6] *= 2.;
        assert!(compare_to_reference(&result, &reference, 10.).is_ok());
        reference[6] += 0.1;
        assert!(compare_to_reference(&result, &reference, 10.).is_err());
    }

    #[test]
    fn cylinder_and_cone_axis_points_follow_centroid_projection() {
        let mut cylinder_points = Vec::new();
        let mut cone_points = Vec::new();
        for z in [-3., -1., 1., 3.] {
            for i in 0..24 {
                let a = std::f64::consts::TAU * f64::from(i) / 24.;
                cylinder_points.push([3. * a.cos(), 3. * a.sin(), z]);
                let radius = 4. + 0.25 * z;
                cone_points.push([radius * a.cos(), radius * a.sin(), z]);
            }
        }
        let cylinder = fit(&cylinder_points, Geometry::Cylinder).unwrap();
        let cone = fit(&cone_points, Geometry::Cone).unwrap();
        for result in [&cylinder, &cone] {
            let d = [
                result.parameters[3],
                result.parameters[4],
                result.parameters[5],
            ];
            let p = [
                result.parameters[0],
                result.parameters[1],
                result.parameters[2],
            ];
            assert!(norm(cross(p, d)) < 1e-10);
        }
        assert!(cone.parameters[5] > 0.);
        assert!((cone.parameters[7].tan() - 0.25).abs() < 1e-9);
    }

    #[test]
    fn planar_clouds_fail_closed_for_sphere_and_cylinder_at_multiple_noise_levels() {
        for noise in [0.0, 1e-8, 1e-4] {
            let mut points = Vec::new();
            for i in 0..24 {
                let a = std::f64::consts::TAU * f64::from(i) / 24.;
                for radius in [1.0, 2.0] {
                    points.push([
                        radius * a.cos(),
                        radius * a.sin(),
                        noise * (i as f64 % 3.0 - 1.0),
                    ]);
                }
            }
            assert!(
                fit(&points, Geometry::Sphere).is_err(),
                "sphere noise={noise}"
            );
            assert!(
                fit(&points, Geometry::Cylinder).is_err(),
                "cylinder noise={noise}"
            );
        }
    }

    #[test]
    fn tiny_exact_circle_arc_converges_and_reports_jacobian_condition() {
        let points = (0..12)
            .map(|i| {
                let a = 0.1_f64.to_radians() * f64::from(i) / 11.0;
                [10.0 * a.cos(), 10.0 * a.sin(), 0.0]
            })
            .collect::<Vec<_>>();
        let result = fit(&points, Geometry::Circle2d).unwrap();
        assert!((result.parameters[6] - 10.0).abs() < 1e-6);
        assert!(
            result
                .condition_number
                .is_some_and(|c| c.is_finite() && c > 1.0)
        );
    }

    #[test]
    fn apex_and_ring_cone_converges_to_expected_half_angle() {
        let mut points = vec![[0.0, 0.0, 0.0]];
        for i in 0..24 {
            let a = std::f64::consts::TAU * f64::from(i) / 24.0;
            points.push([a.cos(), a.sin(), 2.0]);
        }
        let result = fit(&points, Geometry::Cone).unwrap();
        assert!(
            (result.parameters[7].to_degrees() - 26.565051177).abs() < 1e-4,
            "angle {} deg, params {:?}",
            result.parameters[7].to_degrees(),
            result.parameters
        );
        assert!(result.rejected_starts <= REFINED_STARTS);
    }

    #[test]
    fn h4_line_and_plane_report_their_own_residual_rms_and_separation() {
        // Semi-axes 3, 2, 1: singular values in ratio 3:2:1.
        let points = [
            [3., 0., 0.],
            [-3., 0., 0.],
            [0., 2., 0.],
            [0., -2., 0.],
            [0., 0., 1.],
            [0., 0., -1.],
        ];
        let plane = fit(&points, Geometry::Plane).unwrap();
        // Plane residuals are the z offsets (±1 twice); line residuals the distances to x.
        assert!(
            (plane.residual_rms - (2f64 / 6.).sqrt()).abs() < 1e-12,
            "{plane:?}"
        );
        assert!(
            (plane.condition_number.unwrap() - 2.).abs() < 1e-9,
            "{plane:?}"
        );
        let line = fit(&points, Geometry::Line3d).unwrap();
        assert!(
            (line.residual_rms - (10f64 / 6.).sqrt()).abs() < 1e-12,
            "{line:?}"
        );
        assert!(
            (line.condition_number.unwrap() - 3.).abs() < 1e-9,
            "{line:?}"
        );
    }

    #[test]
    fn h4_overflowing_residual_rms_is_an_error_not_infinity() {
        let points = [
            [3., 0., 0.],
            [-3., 0., 0.],
            [0., 2., 0.],
            [0., -2., 0.],
            [0., 0., 1.],
            [0., 0., -1.],
        ]
        .map(|p| p.map(|v| v * 1e200));
        let r = fit(&points, Geometry::Plane);
        assert!(r.is_err(), "{r:?}");
    }

    #[test]
    fn h4_circle3d_comparison_checks_the_normal_and_circle2d_does_not() {
        let result = |geometry| FitResult {
            geometry,
            parameters: vec![0., 0., 0., 0., 0., 1., 5.],
            residual_rms: 0.,
            iterations: 0,
            condition_number: None,
            rejected_starts: 0,
        };
        // Same centre and radius, normal tilted by atan(0.1).
        let reference = [0., 0., 0., 0., 0.1, 1., 10.];
        let labels = |g| {
            deviations(&result(g), &reference)
                .unwrap()
                .into_iter()
                .map(|(label, _, _)| label)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(Geometry::Circle3d),
            ["circle center", "circle normal", "circle radius"]
        );
        assert_eq!(
            labels(Geometry::Circle2d),
            ["circle center", "circle radius"]
        );
        let err = compare_to_reference(&result(Geometry::Circle3d), &reference, 1.).unwrap_err();
        assert!(err.starts_with("circle normal"), "{err}");
    }
}
