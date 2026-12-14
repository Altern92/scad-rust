//! Flatness measured as the minimum separation of two parallel planes.
//!
//! Lengths use the input point unit. The mathematical convention is minimum-zone ≤ LSQ.
use super::fit::{Geometry, Point, fit};
use parry3d_f64::{math::Vector3, transformation::try_convex_hull};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlatnessCase {
    FaceVertex,
    EdgeEdge,
    Planar,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flatness {
    pub width: f64,
    /// Unit normal from the low-offset plane toward the high-offset plane.
    pub normal: Point,
    /// Plane equations are `dot(normal, point) = offset`.
    pub low_offset: f64,
    pub high_offset: f64,
    pub case: FlatnessCase,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatnessValues {
    pub min_zone: Flatness,
    pub lsq: f64,
}

/// Return the width and contact planes of the minimum-zone flatness.
pub fn min_zone_flatness(points: &[Point]) -> Result<Flatness, String> {
    validate_points(points)?;
    // The LSQ plane only picks the frame for rescaling. An isotropic cloud (e.g. a regular
    // tetrahedron) has no unique LSQ normal but is not thin either, so any frame works there.
    let (mean, normal) = match fit(points, Geometry::Plane) {
        Ok(fit) => (
            [fit.parameters[0], fit.parameters[1], fit.parameters[2]],
            normalize([fit.parameters[3], fit.parameters[4], fit.parameters[5]])?,
        ),
        Err(e) if e == "plane normal is not unique" => {
            let n = points.len() as f64;
            let mut mean = [0.0; 3];
            for p in points {
                for i in 0..3 {
                    mean[i] += p[i] / n;
                }
            }
            (mean, [0.0, 0.0, 1.0])
        }
        Err(e) => return Err(e),
    };
    let residuals = points
        .iter()
        .map(|&p| dot(sub(p, mean), normal))
        .collect::<Vec<_>>();
    if residuals
        .iter()
        .all(|&r| r.abs().to_bits() == 0.0_f64.to_bits())
    {
        let offset = dot(mean, normal);
        return Ok(Flatness {
            width: 0.0,
            normal,
            low_offset: offset,
            high_offset: offset,
            case: FlatnessCase::Planar,
        });
    }
    let max_normal = residuals.iter().map(|r| r.abs()).fold(0.0, f64::max);
    if max_normal == 0.0 {
        return Err("non-zero plane residual range could not be scaled".into());
    }
    let extent = points
        .iter()
        .map(|p| norm(sub(*p, mean)))
        .fold(0.0, f64::max);
    let (u, v) = frame(normal);
    // Parry uses an absolute covariance threshold when choosing its hull dimension. Stretch
    // the thin direction to the cloud's scale first, then perform all reported distances on
    // the untouched input coordinates.
    let scale = extent / max_normal;
    let transformed = points
        .iter()
        .zip(&residuals)
        .map(|(&p, &r)| {
            let d = sub(p, mean);
            Vector3::new(dot(d, u), dot(d, v), r * scale)
        })
        .collect::<Vec<_>>();
    let (hull_vertices, faces) = try_convex_hull(&transformed).map_err(|e| e.to_string())?;
    let hull = hull_vertices
        .iter()
        .map(|vertex| {
            points
                .iter()
                .zip(&transformed)
                .find(|(_, candidate)| vector_bits(vertex) == vector_bits(candidate))
                .map(|(&point, _)| point)
                .ok_or_else(|| "convex hull returned a vertex absent from its input".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let extent = hull.iter().map(|p| norm(sub(*p, mean))).fold(0.0, f64::max);
    let between_tolerance = 1e-9 * extent;
    let mut best: Option<Flatness> = None;

    for face in &faces {
        let [a, b, c] = face.map(|i| hull[i as usize]);
        let raw_normal = cross(sub(b, a), sub(c, a));
        let area_twice = norm(raw_normal);
        if !area_twice.is_finite() || area_twice == 0.0 {
            return Err("convex hull contains a degenerate face".into());
        }
        let n = mul(raw_normal, 1.0 / area_twice);
        if n.iter().any(|v| !v.is_finite()) {
            return Err("convex hull contains a non-finite face normal".into());
        }
        let projections = hull.iter().map(|p| dot(n, *p));
        let low = projections.clone().fold(f64::INFINITY, f64::min);
        let high = projections.fold(f64::NEG_INFINITY, f64::max);
        let candidate = Flatness {
            width: high - low,
            normal: n,
            low_offset: low,
            high_offset: high,
            case: FlatnessCase::FaceVertex,
        };
        keep_better(&mut best, candidate);
    }

    let mut edges = BTreeSet::new();
    for face in &faces {
        for (a, b) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
            edges.insert((a.min(b) as usize, a.max(b) as usize));
        }
    }
    let edges = edges
        .into_iter()
        .map(|(a, b)| (hull[a], sub(hull[b], hull[a])))
        .collect::<Vec<_>>();
    // Brute force is O(E²V): each edge pair checks all hull vertices. No subsampling is used.
    for i in 0..edges.len() {
        for j in i + 1..edges.len() {
            let (p1, e1) = edges[i];
            let (p2, e2) = edges[j];
            let crossed = cross(e1, e2);
            let crossed_norm = norm(crossed);
            if crossed_norm <= 1e-12 * norm(e1) * norm(e2) {
                continue;
            }
            let mut n = mul(crossed, 1.0 / crossed_norm);
            let mut o1 = dot(n, p1);
            let mut o2 = dot(n, p2);
            if o1 > o2 {
                // Flipping n negates every projection; o1 and o2 keep their roles.
                n = mul(n, -1.0);
                o1 = -o1;
                o2 = -o2;
            }
            let projections = hull.iter().map(|p| dot(n, *p)).collect::<Vec<_>>();
            let support_low = projections.iter().copied().fold(f64::INFINITY, f64::min);
            let support_high = projections
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            let all_between = projections.iter().all(|projection| {
                *projection >= o1 - between_tolerance && *projection <= o2 + between_tolerance
            });
            let contact = (o1 - support_low).abs() <= between_tolerance
                && (o2 - support_high).abs() <= between_tolerance;
            if !all_between || !contact {
                continue;
            }
            let candidate = Flatness {
                width: support_high - support_low,
                normal: n,
                low_offset: support_low,
                high_offset: support_high,
                case: FlatnessCase::EdgeEdge,
            };
            keep_better(&mut best, candidate);
        }
    }
    best.ok_or_else(|| "convex hull has no valid width candidates".into())
}

/// Return both minimum-zone and LSQ flatness for a point set.
pub fn flatness_values(points: &[Point]) -> Result<FlatnessValues, String> {
    let min_zone = min_zone_flatness(points)?;
    let fit = fit(points, Geometry::Plane)?;
    let mean = [fit.parameters[0], fit.parameters[1], fit.parameters[2]];
    let normal = normalize([fit.parameters[3], fit.parameters[4], fit.parameters[5]])?;
    let (low, high) = points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            let residual = dot(sub(*p, mean), normal);
            (lo.min(residual), hi.max(residual))
        });
    Ok(FlatnessValues {
        min_zone,
        lsq: high - low,
    })
}

fn validate_points(points: &[Point]) -> Result<(), String> {
    if points.len() < 4 {
        return Err("flatness needs at least 4 distinct points".into());
    }
    if points.iter().flatten().any(|x| !x.is_finite()) {
        return Err("points must be finite".into());
    }
    let distinct = points
        .iter()
        .enumerate()
        .filter(|(i, p)| !points[..*i].contains(p))
        .count();
    if distinct < 4 {
        return Err("flatness needs at least 4 distinct points".into());
    }
    Ok(())
}

fn keep_better(best: &mut Option<Flatness>, candidate: Flatness) {
    if candidate.width.is_finite() && best.is_none_or(|current| candidate.width < current.width) {
        *best = Some(candidate);
    }
}

fn normalize(mut p: Point) -> Result<Point, String> {
    let length = norm(p);
    if !length.is_finite() || length == 0.0 {
        return Err("plane fit returned an invalid normal".into());
    }
    for x in &mut p {
        *x /= length;
    }
    Ok(p)
}

fn frame(n: Point) -> (Point, Point) {
    let axis = if n[0].abs() < 0.8 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let raw_u = cross(n, axis);
    let u = mul(raw_u, 1.0 / norm(raw_u));
    (u, cross(n, u))
}
fn vector_bits(v: &Vector3) -> [u64; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rotate_x(y: f64, z: f64, angle: f64) -> Point {
        [
            0.0,
            y * angle.cos() - z * angle.sin(),
            y * angle.sin() + z * angle.cos(),
        ]
    }

    fn seeded_noise(i: usize, j: usize, pv: f64) -> f64 {
        // Deterministic irrational-phase sequence, strictly inside ±PV/4.
        let phase = (i as f64 * 12.9898 + j as f64 * 78.233 + 0.123).sin() * 43_758.545_3;
        (phase.rem_euclid(1.0) - 0.5) * (pv / 2.0)
    }

    fn grid_with_contacts(angle: f64, pv: f64) -> Vec<Point> {
        let mut points = Vec::new();
        for i in 0..20 {
            for j in 0..20 {
                let x = -50.0 + 100.0 * i as f64 / 19.0;
                let y = -50.0 + 100.0 * j as f64 / 19.0;
                points.push([x, y, 0.0]);
                let q = points.last_mut().expect("just pushed");
                *q = rotate_x(y, seeded_noise(i, j, pv), angle);
                q[0] = x;
            }
        }
        // Triangle side is at least 50; its centroid is strictly inside.
        for (x, y) in [(-35.0, -30.0), (35.0, -30.0), (0.0, 40.0)] {
            points.push([
                x,
                rotate_x(y, pv / 2.0, angle)[1],
                rotate_x(y, pv / 2.0, angle)[2],
            ]);
        }
        let bottom = rotate_x(-20.0 / 3.0, -pv / 2.0, angle);
        points.push([0.0, bottom[1], bottom[2]]);
        points
    }

    #[test]
    fn seeded_tilted_grids_recover_minimum_zone_pv() {
        for angle in [0.0_f64, 10.0_f64.to_radians(), 45.0_f64.to_radians()] {
            for pv in [0.010, 0.1, 2.0] {
                // PV=0.010 must be rescaled before try_convex_hull: without this, Parry
                // can choose its 2-D branch and return a flat outline for this thin cloud.
                let values = flatness_values(&grid_with_contacts(angle, pv));
                assert!(values.is_ok(), "angle={angle}, pv={pv}: {values:?}");
                let values = values.expect("checked Ok above");
                assert!(
                    (values.min_zone.width - pv).abs() <= 1e-6,
                    "{values:?}, expected {pv}"
                );
                assert!(values.min_zone.width <= values.lsq + 1e-12, "{values:?}");
            }
        }
    }

    #[test]
    fn lowered_contact_makes_the_old_pv_expectation_fail() {
        let pv = 0.010;
        let mut points = grid_with_contacts(0.0, pv);
        points.last_mut().expect("bottom contact")[2] -= 1e-3;
        let values = flatness_values(&points);
        assert!(values.is_ok(), "{values:?}");
        assert!((values.expect("checked Ok above").min_zone.width - pv).abs() > 1e-6);
    }

    #[test]
    fn skewed_distribution_can_have_larger_lsq_range() {
        let mut points = Vec::new();
        for i in 0..100 {
            let x = (i % 10) as f64 * 0.1;
            let y = (i / 10) as f64 * 0.1;
            points.push([x, y, 0.002 * (x - 0.45) * (y - 0.45)]);
        }
        points.extend([[0.5, 0.5, 1.0], [0.5, 0.0, 0.8], [0.0, 0.5, 0.8]]);
        let values = flatness_values(&points).expect("valid cloud");
        assert!(values.min_zone.width < values.lsq, "{values:?}");
    }

    #[test]
    fn tetrahedron_minimum_is_between_opposite_edges() {
        let a = 10.0;
        let points = [
            [0.0, 0.0, 0.0],
            [a, 0.0, 0.0],
            [a / 2.0, a * 3.0_f64.sqrt() / 2.0, 0.0],
            [
                a / 2.0,
                a * 3.0_f64.sqrt() / 6.0,
                a * (2.0_f64 / 3.0).sqrt(),
            ],
        ];
        let flatness = min_zone_flatness(&points).expect("tetrahedron");
        assert_eq!(flatness.case, FlatnessCase::EdgeEdge);
        assert!(
            (flatness.width - a / 2.0_f64.sqrt()).abs() <= 1e-9,
            "{flatness:?}"
        );
        assert!(flatness.width < a * (2.0_f64 / 3.0).sqrt());
    }

    #[test]
    fn rejects_degenerate_and_non_finite_clouds_and_accepts_planar_cloud() {
        assert!(min_zone_flatness(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]).is_err());
        assert!(
            flatness_values(&[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [3.0, 0.0, 0.0]
            ])
            .is_err()
        );
        assert!(
            min_zone_flatness(&[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [f64::NAN, 1.0, 0.0]
            ])
            .is_err()
        );
        let flat = min_zone_flatness(&[
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ])
        .expect("planar");
        assert_eq!(flat.width.to_bits(), 0.0_f64.to_bits());
        assert_eq!(flat.case, FlatnessCase::Planar);
    }

    #[test]
    fn h4_collinear_points_are_not_reported_flat() {
        let line = [[0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [3., 0., 0.]];
        assert!(min_zone_flatness(&line).is_err());
    }

    /// A thin tetrahedron in all 24 point orders, plain and mirrored in z: edge
    /// (0,0,0)-(10,0,0) under edge (5,±5,1), so the minimum zone is z in [0, 1] (edge-edge);
    /// every face-vertex height is 10/sqrt(26) = 1.96. Coordinates are (c + offset) * scale.
    fn h4_thin_tetrahedra(scale: f64, offset: f64) -> Vec<(String, Vec<Point>)> {
        let base = [[0., 0., 0.], [10., 0., 0.], [5., -5., 1.], [5., 5., 1.]];
        let mut orders = vec![vec![0usize, 1, 2, 3]];
        for k in 1..4 {
            orders = orders
                .into_iter()
                .flat_map(|o| {
                    (0..=k).map(move |i| {
                        let mut o = o.clone();
                        o.swap(i, k);
                        o
                    })
                })
                .collect();
        }
        let mut out = Vec::new();
        for mirror in [1., -1.] {
            for order in &orders {
                let points = order
                    .iter()
                    .map(|&i| base[i])
                    .map(|[x, y, z]| [x, y, mirror * z].map(|c| (c + offset) * scale))
                    .collect();
                out.push((format!("mirror {mirror} order {order:?}"), points));
            }
        }
        out
    }

    #[test]
    fn h4_thin_tetrahedron_zone_scales_and_shifts_with_the_points() {
        let unit = h4_thin_tetrahedra(1., 0.);
        assert_eq!(unit.len(), 48);
        let reference = unit
            .iter()
            .map(|(_, p)| min_zone_flatness(p).unwrap())
            .collect::<Vec<_>>();
        // Every order finds the edge-edge zone of width 1.
        let edge_edge = reference
            .iter()
            .filter(|f| f.case == FlatnessCase::EdgeEdge && (f.width - 1.).abs() < 1e-12)
            .count();
        assert_eq!(edge_edge, 48, "{reference:?}");
        for scale in [1e-7, 0.5, 1., 1e6] {
            for offset in [0., 100.] {
                for ((name, points), want) in
                    h4_thin_tetrahedra(scale, offset).iter().zip(&reference)
                {
                    let f = min_zone_flatness(points).unwrap();
                    let at = format!("scale {scale} offset {offset} {name}: {f:?} vs {want:?}");
                    assert_eq!(f.case, want.case, "{at}");
                    assert!((f.width / scale - want.width).abs() < 1e-9, "{at}");
                    assert!(
                        (f.high_offset - f.low_offset - f.width).abs() <= 1e-9 * scale,
                        "{at}"
                    );
                    for p in points {
                        let d = dot(f.normal, *p);
                        assert!(
                            d >= f.low_offset - 1e-9 * scale && d <= f.high_offset + 1e-9 * scale,
                            "{at}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn h4_thin_tetrahedron_zone_does_not_depend_on_point_order() {
        for (name, points) in h4_thin_tetrahedra(1., 0.) {
            let f = min_zone_flatness(&points).unwrap();
            assert_eq!(f.case, FlatnessCase::EdgeEdge, "{name}: {f:?}");
            assert!((f.width - 1.).abs() < 1e-12, "{name}: {f:?}");
        }
    }
    #[test]
    fn h4_rotated_thin_tetrahedron_keeps_its_edge_edge_zone_at_large_scale() {
        // Rotated off the axes the contact checks see rounding error; the tolerance must grow
        // with the extent or the true edge-edge zone (width 1) is lost to the face-vertex 1.96.
        let (a, b) = (0.3_f64, 0.7_f64);
        let rotate = |[x, y, z]: Point| {
            let (x1, y1) = (x * a.cos() - y * a.sin(), x * a.sin() + y * a.cos());
            [x1, y1 * b.cos() - z * b.sin(), y1 * b.sin() + z * b.cos()]
        };
        for scale in [1e-6, 1., 1e3, 1e6] {
            let points: Vec<Point> = h4_thin_tetrahedra(1., 0.)[0]
                .1
                .iter()
                .map(|&p| rotate(p).map(|c| c * scale))
                .collect();
            let f = min_zone_flatness(&points).unwrap();
            assert_eq!(f.case, FlatnessCase::EdgeEdge, "scale {scale}: {f:?}");
            assert!((f.width / scale - 1.).abs() < 1e-9, "scale {scale}: {f:?}");
        }
    }
}
