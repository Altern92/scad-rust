mod analytic;

use scad_core::model::{Model, ResolveError};
use scad_core::record::{EvidenceClass, Judged, Record, Source};
use scad_core::units::{Force, Length, Stress};
use scad_core::{Checked, ExitMap, Outcome, Verdict, formula, num};
use scad_geom2d::{Point as PlanePoint, Ring};
use scad_mesh::{Containment, Mesh, Point};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    f64::consts::TAU,
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 2), ("gauge", 5), ("record-inconclusive", 5)],
};

fn minus(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

fn scale(a: Point, value: f64) -> Point {
    a.map(|coordinate| coordinate * value)
}

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross([a, b, c]: Point, [p, q, r]: Point) -> Point {
    [b * r - c * q, c * p - a * r, a * q - b * p]
}

fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: Point) -> Option<Point> {
    let length = norm(a);
    (length.is_finite() && length > 0.0).then(|| scale(a, 1.0 / length))
}

struct Plane {
    centre: Point,
    normal: Point,
    u: Point,
    v: Point,
}

impl Plane {
    fn new(centre: Point, normal: Point) -> Option<Self> {
        let reference = if normal[2].abs() < 0.9 {
            [0., 0., 1.]
        } else {
            [1., 0., 0.]
        };
        let u = unit(cross(normal, reference))?;
        let v = cross(normal, u);
        Some(Self {
            centre,
            normal,
            u,
            v,
        })
    }

    fn project(&self, point: Point) -> PlanePoint {
        let relative = minus(point, self.centre);
        [dot(relative, self.u), dot(relative, self.v)]
    }

    fn lift(&self, [x, y]: PlanePoint) -> Point {
        add(self.centre, add(scale(self.u, x), scale(self.v, y)))
    }

    fn ring<const N: usize>(&self, radius: f64) -> [Point; N] {
        std::array::from_fn(|index| {
            let (sin, cos) = (TAU * index as f64 / N as f64).sin_cos();
            self.lift([radius * cos, radius * sin])
        })
    }
}

struct Insert {
    start: Point,
    axis: Point,
    from: f64,
    length: f64,
    outer: f64,
    drill: f64,
    wall: f64,
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[(values.len() - 1) / 2].midpoint(values[values.len() / 2])
}

fn hole_radius(index: &Containment, plane: &Plane, max: f64) -> f64 {
    let mut first = [max; 12];
    let mut pending = [true; 12];
    let mut previous = 0.0_f64;
    for step in 0.. {
        let radius = 0.3 + f64::from(step) * 0.025;
        if radius >= max || pending.iter().all(|value| !value) {
            break;
        }
        for (ray, point) in plane.ring::<12>(radius).into_iter().enumerate() {
            if pending[ray] && index.contains(point) {
                let (mut lo, mut hi) = (previous, radius);
                for _ in 0..4 {
                    let mid = lo.midpoint(hi);
                    let angle = TAU * ray as f64 / 12.0;
                    if index.contains(plane.lift([mid * angle.cos(), mid * angle.sin()])) {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                first[ray] = hi;
                pending[ray] = false;
            }
        }
        previous = radius;
    }
    median(&mut first)
}

fn check_insert(
    spec: &Insert,
    index: &Containment,
) -> Result<(f64, Option<f64>, Vec<String>), String> {
    let Insert {
        start,
        axis,
        from,
        length,
        outer,
        drill,
        wall,
    } = *spec;
    let plane = |offset| {
        Plane::new(add(start, scale(axis, offset)), axis)
            .ok_or_else(|| "insert axis must be non-zero".to_owned())
    };
    let depths: [f64; 5] =
        std::array::from_fn(|step| from + 0.6 + step as f64 * (length - 1.2) / 4.0);
    let mut diameters = [0.0; 5];
    for (measured, depth) in diameters.iter_mut().zip(depths) {
        *measured = 2.0 * hole_radius(index, &plane(depth)?, outer / 2.0 + wall + 1.0);
    }
    let low = drill - 0.05;
    let high = drill + 0.35;
    let mut worst = 0;
    let deviation = |value: f64| ((low - value).max(value - high) * 100.0).round_ties_even();
    for sample in 1..diameters.len() {
        if deviation(diameters[sample]) > deviation(diameters[worst]) {
            worst = sample;
        }
    }
    let diameter = if diameters.iter().all(|value| (low..=high).contains(value)) {
        median(&mut diameters.clone())
    } else {
        diameters[worst]
    };
    let mut failures = Vec::new();
    if !(low..=high).contains(&diameter) {
        let hint = if diameter >= outer - 0.15 {
            " -- a hole at the knurl OD leaves the knurls nothing to grip"
        } else {
            ""
        };
        let depth = depths[worst] - from;
        failures.push(format!(
            "hole Ø{diameter:.2} at depth {depth:.1} mm of the insert outside [{low:.2}, {high:.2}] (datasheet {drill:?}, knurl OD {outer:?}){hint} -- Hint: set the hole diameter to the datasheet {drill:?} mm in the part's .scad"
        ));
    }
    let ring = |offset, radius| -> Result<[Point; 360], String> { Ok(plane(offset)?.ring(radius)) };
    let solid = |offset, radius| -> Result<bool, String> {
        Ok(ring(offset, radius)?
            .into_iter()
            .all(|point| index.contains(point)))
    };
    let mut bottom = None;
    let mut step = 1;
    while f64::from(step) * 0.25 < length + 3.0 {
        let depth = from + f64::from(step) * 0.25;
        let radius = drill / 2.0 - 0.15;
        if solid(depth, radius)? {
            let (mut lo, mut hi) = (depth - 0.25, depth);
            while hi - lo > 0.01 {
                let mid = lo.midpoint(hi);
                if solid(mid, radius)? {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            bottom = Some(hi - from);
            break;
        }
        step += 1;
    }
    if let Some(depth) = bottom.filter(|depth| *depth < length + 1.0 - 0.05) {
        failures.push(format!("blind depth {depth:.2} mm < L + 1 = {:.1} mm (insert bottoms out, melt has nowhere to go) -- Hint: drill the blind hole deeper, to at least L + 1", length + 1.0));
    }
    let outer_radius = drill / 2.0 + wall;
    let mut radius = diameters.into_iter().fold(0.0, f64::max) / 2.0 + 0.15;
    let mut gap = None;
    'rings: while radius < outer_radius + 1e-9 {
        for step in 0..5 {
            let depth = from + 0.3 + f64::from(step) * (length - 0.6) / 4.0;
            if !solid(depth, radius)? {
                let open = ring(depth, outer_radius)?
                    .into_iter()
                    .filter(|&point| !index.contains(point))
                    .count();
                gap = Some((radius, depth - from, open));
                break 'rings;
            }
        }
        radius += 0.25;
    }
    match gap {
        Some((radius, depth, open)) if open < 36 => failures.push(format!(
            "the wall is cut around the hole (a gap at r {radius:.2} mm, depth {depth:.1} mm, within the {wall:?} mm wall) -- a split boss does not hold an insert -- Hint: close the slit or move the insert away from it"
        )),
        Some(_) => failures.push(format!(
            "wall under {wall:?} mm around the hole (ring at r {outer_radius:.2} mm leaves the part) -- Hint: thicken the wall around the insert hole to at least {wall:?} mm"
        )),
        None if !solid(from + length - 0.3, outer / 2.0 + 0.3)? => failures.push(format!(
            "material ends before the insert does (no wall at {:.1} mm of its {length:?} mm length): it sticks out -- Hint: extend the material over the whole insert length or shorten the insert", length - 0.3
        )),
        None => {}
    }
    Ok((diameter, bottom, failures))
}

struct Contour {
    points: Vec<PlanePoint>,
    ring: Ring,
}

struct SectionPiece<'a> {
    exterior: &'a Contour,
    holes: Vec<&'a Contour>,
}

fn contour_terms(contour: &Contour) -> [f64; 6] {
    let mut terms = [0.0; 6];
    for &[[x, y], [x1, y1]] in contour
        .points
        .windows(2)
        .filter_map(|pair| <&[PlanePoint; 2]>::try_from(pair).ok())
    {
        let cr = x * y1 - x1 * y;
        for (term, value) in terms.iter_mut().zip([
            cr,
            (x + x1) * cr,
            (y + y1) * cr,
            (x * x + x * x1 + x1 * x1) * cr,
            (y * y + y * y1 + y1 * y1) * cr,
            (x * y1 + 2. * x * y + 2. * x1 * y1 + x1 * y) * cr,
        ]) {
            *term += value;
        }
    }
    let sign = terms[0].signum();
    std::array::from_fn(|i| sign * (terms[i] / [2.0, 6.0, 6.0, 12.0, 12.0, 24.0][i]))
}

impl SectionPiece<'_> {
    fn terms(&self) -> [f64; 6] {
        let mut terms = contour_terms(self.exterior);
        for hole in &self.holes {
            for (value, hole_value) in terms.iter_mut().zip(contour_terms(hole)) {
                *value -= hole_value;
            }
        }
        terms
    }

    fn distance_to_line(&self) -> f64 {
        let origin = [0.0, 0.0];
        if !self.exterior.ring.contains(origin) {
            self.exterior.ring.edge_distance(origin)
        } else if let Some(hole) = self.holes.iter().find(|hole| hole.ring.contains(origin)) {
            hole.ring.edge_distance(origin)
        } else {
            0.0
        }
    }
}

/// Largest `|Q| / b` of a section cut across `axis`: Q is the first moment of the area on one side of the cut about
/// the centroid, b the material width there. Every height where the width changes is judged with the width on both
/// sides of it, so the narrower one governs a step; the neutral axis is a cut too. `None`: no usable width.
fn peak_moment_per_width(
    piece: &SectionPiece,
    centre: PlanePoint,
    axis: PlanePoint,
) -> Option<f64> {
    struct Edge {
        from: PlanePoint,
        to: PlanePoint,
        sign: f64,
    }
    // shortcut: the peak between two such heights is sampled at 8 points, raise if a verdict turns on under 1 %.
    const STEPS: u32 = 8;
    // (width, height) in a right-handed frame, so an edge's direction tells which side is solid.
    let place = |&[x, y]: &PlanePoint| {
        let [x, y] = [x - centre[0], y - centre[1]];
        [x * axis[1] - y * axis[0], x * axis[0] + y * axis[1]]
    };
    let mut edges = Vec::new();
    let mut heights = vec![0.0];
    for (contour, solid) in
        std::iter::once((piece.exterior, 1.0)).chain(piece.holes.iter().map(|hole| (*hole, -1.0)))
    {
        let points: Vec<_> = contour.points.iter().map(place).collect();
        let pairs = || points.iter().zip(points.iter().skip(1));
        let turn = pairs()
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum::<f64>()
            .signum();
        for (&a, &b) in pairs().filter(|(a, b)| (b[1] - a[1]).abs() > 0.0) {
            let (from, to, up) = if a[1] < b[1] {
                (a, b, 1.0)
            } else {
                (b, a, -1.0)
            };
            edges.push(Edge {
                from,
                to,
                sign: solid * turn * up,
            });
        }
        heights.extend(points.iter().map(|point| point[1]));
    }
    edges.sort_by(|a, b| a.from[1].total_cmp(&b.from[1]));
    heights.sort_by(f64::total_cmp);
    heights.dedup();
    let no_width = 1e-5 * (heights.last()? - heights.first()?);
    let mut edges = edges.into_iter().peekable();
    let mut active: Vec<Edge> = Vec::new();
    let (mut moment, mut largest, mut pinched, mut peak) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for (&low, &high) in heights.iter().zip(heights.iter().skip(1)) {
        active.retain(|edge| edge.to[1] > low);
        while let Some(edge) = edges.next_if(|edge| edge.from[1] <= low) {
            active.push(edge);
        }
        let width = |height: f64| {
            active
                .iter()
                .map(|Edge { from, to, sign }| {
                    let part = (height - from[1]) / (to[1] - from[1]);
                    sign * (from[0] + part * (to[0] - from[0]))
                })
                .sum::<f64>()
        };
        let mut judge = |moment: f64, width: f64| {
            largest = largest.max(moment.abs());
            if width > no_width {
                peak = peak.max(moment.abs() / width);
            } else {
                pinched = pinched.max(moment.abs());
            }
        };
        let step = (high - low) / f64::from(STEPS);
        for index in 0..STEPS {
            let [a, b] = [index, index + 1].map(|i| low + f64::from(i) * step);
            let [at_a, at_b] = [width(a), width(b)];
            judge(moment, at_a);
            // Simpson's rule is exact here: height times a linear width.
            moment += step / 6.0 * (a * at_a + (a + b) * (at_a + at_b) + b * at_b);
            judge(moment, at_b);
        }
    }
    // The whole section has no first moment about its centroid; a rest means the contours do not describe it.
    (peak.is_finite() && pinched <= 1e-6 * largest && moment.abs() <= 1e-6 * largest)
        .then_some(peak)
}

/// Peak transverse shear stress `V Q / (I b)`; the load is split along the principal axes.
fn section_shear(
    piece: &SectionPiece,
    centre: PlanePoint,
    [sxx, syy, sxy]: [f64; 3],
    force: PlanePoint,
) -> Option<f64> {
    let spread = ((sxx - syy) / 2.0).hypot(sxy);
    let angle = if spread > 1e-4 * (sxx + syy) {
        0.5 * (2.0 * sxy).atan2(sxx - syy)
    } else {
        // Every axis is principal (square, round): take the longest edge, so that the cuts cross flat walls squarely.
        let points = &piece.exterior.points;
        points
            .iter()
            .zip(points.iter().skip(1))
            .map(|(a, b)| [b[0] - a[0], b[1] - a[1]])
            .max_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])))
            .map(|[x, y]| y.atan2(x))?
    };
    let (sin, cos) = angle.sin_cos();
    let load = force[0].hypot(force[1]);
    let mut stress = 0.0_f64;
    for axis in [[cos, sin], [-sin, cos]] {
        let part = (force[0] * axis[0] + force[1] * axis[1]).abs();
        if part > 1e-9 * load {
            let inertia =
                axis[0] * axis[0] * sxx + 2.0 * axis[0] * axis[1] * sxy + axis[1] * axis[1] * syy;
            stress = stress.hypot(part * peak_moment_per_width(piece, centre, axis)? / inertia);
        }
    }
    stress.is_finite().then_some(stress)
}

/// Normal stress, area, weaker second moment and peak `V Q / (I b)` (`None`: the contours do not give it).
fn section_stress(
    mesh: &Mesh,
    plane: &Plane,
    at: Point,
    force: Point,
    reach: f64,
) -> Option<(f64, f64, f64, Option<f64>)> {
    let section = mesh.section(plane.centre, plane.normal)?;
    let contours: Vec<_> = section
        .closed
        .into_iter()
        .filter_map(|path| {
            let points: Vec<_> = path.into_iter().map(|point| plane.project(point)).collect();
            let ring = Ring::new(points.clone())?;
            Some(Contour { ring, points })
        })
        .collect();
    let parents: Vec<_> = contours
        .iter()
        .map(|item| {
            let point = item.ring.interior_point()?;
            let area = item.ring.area();
            contours
                .iter()
                .enumerate()
                .filter(|(_, candidate)| {
                    candidate.ring.area() > area && candidate.ring.contains(point)
                })
                .min_by(|(_, a), (_, b)| a.ring.area().total_cmp(&b.ring.area()))
                .map(|(index, _)| index)
        })
        .collect();

    let candidates: Vec<_> = contours
        .iter()
        .enumerate()
        .filter_map(|(index, exterior)| {
            let mut depth = 0;
            let mut parent = parents[index];
            while let Some(ancestor) = parent {
                depth += 1;
                parent = parents[ancestor];
            }
            if depth % 2 == 1 {
                return None;
            }
            let holes = contours
                .iter()
                .enumerate()
                .filter_map(|(child, ring)| (parents[child] == Some(index)).then_some(ring))
                .collect();
            let piece = SectionPiece { exterior, holes };
            let terms @ [area, mx, my, ..] = piece.terms();
            let centre = [mx / area, my / area];
            (area > 0.0 && centre[0].hypot(centre[1]) <= reach).then_some((piece, terms))
        })
        .collect();
    let selected = candidates
        .iter()
        .min_by(|(a, _), (b, _)| a.distance_to_line().total_cmp(&b.distance_to_line()))?;
    let loaded = std::slice::from_ref(selected);
    let [area, mx, my, ixx, iyy, ixy] = loaded.iter().fold([0.0; 6], |total, (_, terms)| {
        std::array::from_fn(|index| total[index] + terms[index])
    });
    let [cx, cy] = [mx / area, my / area];
    let moment = cross(minus(at, plane.lift([cx, cy])), force);
    let mx = dot(moment, plane.u);
    let my = dot(moment, plane.v);
    let axial = dot(force, plane.normal).abs() / area;
    let sxx = ixx - area * cx * cx;
    let syy = iyy - area * cy * cy;
    let sxy = ixy - area * cx * cy;
    let weaker = (sxx + syy) / 2.0 - ((sxx - syy) / 2.0).hypot(sxy);
    let shear = section_shear(
        &selected.0,
        [cx, cy],
        [sxx, syy, sxy],
        [dot(force, plane.u), dot(force, plane.v)],
    );
    if mx.hypot(my) <= 1e-9 {
        return Some((axial, area, weaker, shear));
    }
    let determinant = sxy * sxy - sxx * syy;
    if !determinant.is_finite() || determinant == 0.0 {
        return None;
    }
    let (a, b) = if sxy == 0.0 {
        // The uncoupled solve divides each bending moment by its section moment.
        (-my / sxx, mx / syy)
    } else {
        (
            (mx * sxy + my * syy) / determinant,
            (-my * sxy - mx * sxx) / determinant,
        )
    };
    let bending = loaded
        .iter()
        .flat_map(|(piece, _)| &piece.exterior.points)
        .map(|[x, y]| ((x - cx) * a + (y - cy) * b).abs())
        .fold(0.0, f64::max);
    Some((axial + bending, area, weaker, shear))
}

const OPTIONAL_NUMBERS: [&str; 10] = [
    "id_mm",
    "moment_Nmm",
    "margin_c",
    "shear_mpa",
    "max_shear_mpa",
    "min_force_N",
    "lead_angle_deg",
    "friction",
    "max_strain",
    "max_mate_force_N",
];
// shortcut: sampling stations are capped so a huge span cannot hang; raise if real parts exceed 10 m.
const MAX_STATIONS: usize = 10_000;

struct LoadCase {
    support: [Length; 3],
    at: [Length; 3],
    force: [Force; 3],
    up: Point,
    safety: f64,
    reach: f64,
    xy_mpa: Stress,
    z_mpa: Stress,
    shear: Stress,
    explicit_shear: Option<f64>,
}

#[allow(clippy::cast_possible_truncation)]
fn check_load(case: &LoadCase, mesh: &Mesh) -> Result<CaseReport, String> {
    let support = case.support.map(Length::get);
    let at = case.at.map(Length::get);
    let force = case.force.map(Force::get);
    let span = minus(at, support);
    let length = norm(span);
    let axis = unit(span).ok_or_else(|| "support and load point must differ".to_owned())?;
    let z_dir = dot(axis, case.up).abs() >= 30_f64.to_radians().cos();
    let strength = if z_dir {
        case.z_mpa.get()
    } else {
        case.xy_mpa.get()
    };
    let allow = strength / case.safety;
    let layer = if z_dir { "Z" } else { "X-Y" };
    let nst = ((length - 1e-6).ceil() as usize).clamp(10, MAX_STATIONS);
    let inset = (0.2 / length).min(0.05);
    let mut worst = None::<(f64, usize, f64)>;
    let mut gaps = 0;
    let mut first_gap = None;
    let transverse = norm(minus(force, scale(axis, dot(force, axis))));
    let mut shear: f64 = 0.0;
    let mut shear_unresolved = 0;
    // Bending is largest at the support itself. A plane through the end face of the part cuts it only partly after a
    // rotation, so cut just inside and move the load point by the same distance: the lever arm is the root's.
    let offset = inset * length;
    let root = Plane::new(add(support, scale(axis, offset)), axis).and_then(|plane| {
        section_stress(
            mesh,
            &plane,
            add(at, scale(axis, offset)),
            force,
            case.reach,
        )
    });
    if let Some((stress, area, _, _)) = root {
        worst = Some((stress, 0, area));
    }
    for station in 0..nst {
        let fraction = inset + station as f64 * ((1.0 - inset) - inset) / (nst - 1) as f64;
        let centre = add(support, scale(span, fraction));
        let measured = Plane::new(centre, axis)
            .and_then(|plane| section_stress(mesh, &plane, at, force, case.reach));
        if let Some((stress, area, _, section_shear)) = measured {
            // 1.5 V/A is the floor: a cut across a rotated solid section averages below its real peak.
            shear = shear.max(1.5 * transverse / area);
            if let Some(peak) = section_shear {
                shear = shear.max(peak);
            } else {
                shear_unresolved += 1;
            }
            if worst.is_none_or(|row| stress > row.0) {
                worst = Some((stress, station + 1, area));
            }
        } else {
            gaps += 1;
            first_gap.get_or_insert(centre);
        }
    }
    analytic::finite(&[
        ("stress", worst.map_or(0.0, |row| row.0)),
        ("shear", shear),
        ("allow", allow),
    ])?;
    let mut failures = Vec::new();
    if let Some(point @ [x, y, z]) = first_gap {
        failures.push(format!(
            "no material at {gaps}/{nst} station(s), first {:.1} mm from the support [{x:.1}, {y:.1}, {z:.1}] -- the part does not connect the support to the load -- Hint: join the part so material runs from the support to the load point, or correct their coordinates in loads.json",
            norm(minus(point, support))
        ));
    }
    if let Some((stress, station, area)) = worst.filter(|row| row.0 > allow) {
        let direction = if z_dir {
            "Z (layers pulled apart)"
        } else {
            layer
        };
        let place = if station == 0 {
            "at the support".to_owned()
        } else {
            format!("at station {station}")
        };
        failures.push(format!(
            "stress {stress:.1} MPa {place} (section {area:.1} mm2) > {allow:.1} MPa = {direction} {strength} / safety {:?} -- Hint: enlarge the section at that station, or lower the load or change the material in loads.json",
            case.safety
        ));
    }
    let description = worst.map_or_else(
        || "no section".to_owned(),
        |(stress, _, _)| format!("{stress:.1} MPa (allow {allow:.1}, {layer})"),
    );
    let mut report = CaseReport::new(format!(
        "{description}, shear {shear:.1} MPa (allow {:.1})",
        case.shear.get()
    ));
    report.failures = failures;
    if let Some((stress, _, _)) = worst {
        report.governing = Some((stress, allow, "MPa"));
    }
    if shear_unresolved > 0 {
        report.inconclusive = true;
        report.warnings.push(format!("shear V Q / (I b) could not be computed from the section contours at {shear_unresolved}/{nst} station(s) -- Hint: repair the mesh so every section is a clean closed outline"));
    }
    if shear > case.shear.get() {
        let rule = if let Some(given) = case.explicit_shear {
            format!("shear_mpa {given} / safety {:?}", case.safety)
        } else {
            report.inconclusive = true;
            format!(
                "{} / safety {:?}, not a datasheet value",
                analytic::SHEAR_RULE,
                case.safety
            )
        };
        if case.explicit_shear.is_some() {
            report.add(true, format!("shear {shear:.1} MPa > {:.1} MPa = {rule} -- Hint: enlarge the web/section, or lower the shear load in loads.json", case.shear.get()));
        } else {
            report.warnings.push(format!("shear {shear:.1} MPa exceeds default allowable {:.1} MPa = {rule} -- Hint: enlarge the web/section, or lower the shear load in loads.json", case.shear.get()));
        }
    }
    Ok(report)
}

#[allow(clippy::cast_possible_truncation)]
fn column(entry: &Value, material: &Value, mesh: &Mesh) -> Result<CaseReport, String> {
    let start = read_vec(entry, "from")?;
    let end = read_vec(entry, "to")?;
    let span = minus(end, start);
    let length = norm(span);
    let [fixity, modulus, force] = analytic::values(entry, ["K", "E_mpa", "force_N"])?;
    if fixity <= 0.0 || modulus <= 0.0 || force <= 0.0 || length <= 0.0 {
        return Err("K, E_mpa, force_N and the from-to length must be > 0".into());
    }
    let safety = number(entry, "safety", 2.0);
    let reach = number(entry, "reach", 30.0);
    let axis = scale(span, 1.0 / length);
    let upright = analytic::along_vector(entry, axis)?;
    let strength = required_number(material, if upright { "z_mpa" } else { "xy_mpa" })?;
    let stations = ((length - 1e-6).ceil() as usize).clamp(10, MAX_STATIONS);
    let inset = (0.2 / length).min(0.05);
    let mut weakest = None::<(f64, f64)>;
    let mut gaps = 0;
    for station in 0..stations {
        let fraction = inset + station as f64 * ((1.0 - inset) - inset) / (stations - 1) as f64;
        let centre = add(start, scale(span, fraction));
        let measured = Plane::new(centre, axis)
            .and_then(|plane| section_stress(mesh, &plane, centre, [0.0; 3], reach));
        if let Some((_, area, inertia, _)) = measured {
            if weakest.is_none_or(|(weak, _)| inertia < weak) {
                weakest = Some((inertia, area));
            }
        } else {
            gaps += 1;
        }
    }
    let mut report = CaseReport::new(format!("L {length:.1}, no section"));
    if gaps > 0 {
        report.add(true, format!("no material at {gaps}/{stations} station(s) -- the part does not connect the column ends -- Hint: join the part from end to end, or correct from/to in loads.json"));
    }
    if let Some((inertia, area)) = weakest {
        let effective = fixity * length;
        let lambda = effective / (inertia / area).sqrt();
        let pi_squared = std::f64::consts::PI.powi(2);
        let critical = (2.0 * pi_squared * modulus / strength).sqrt();
        let (regime, capacity) = if lambda >= critical {
            ("Euler", pi_squared * modulus * inertia / effective.powi(2))
        } else {
            (
                "Johnson",
                area * (strength
                    - strength.powi(2) * lambda.powi(2) / (4.0 * pi_squared * modulus)),
            )
        };
        let allow = capacity / safety;
        analytic::finite(&[("lambda", lambda), ("capacity", capacity), ("allow", allow)])?;
        report.description = format!(
            "L {length:.1}, I_min {inertia:.2} mm4, A {area:.2} mm2, lambda {lambda:.1} (crit {critical:.1}), {regime} P {capacity:.1} N, allow {allow:.1} N, force {force} N (solid section assumed: infill lowers I)"
        );
        if force > allow {
            report.add(true, format!("force {force} N > {regime} {capacity:.1} N / safety {safety} -- Hint: a thicker section (P grows with I), a shorter column, or stiffer end fixing (smaller K)"));
        }
    }
    Ok(report)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let mut body = Vec::new();
    scad_mesh::open_regular(path)
        .and_then(|mut file| std::io::Read::read_to_end(&mut file, &mut body))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_slice(&body).map_err(|error| format!("{}: {error}", path.display()))
}

fn optional_json(project: &Path, path: &Path) -> Result<Value, String> {
    let absolute = project.join(path);
    if absolute.is_file() {
        read_json(&absolute)
    } else {
        Ok(Value::Null)
    }
}

fn read_vec(entry: &Value, name: &str) -> Result<Point, String> {
    let problem = || format!("{name} must be [x, y, z]");
    let values = entry
        .get(name)
        .and_then(Value::as_array)
        .ok_or_else(problem)?;
    let [x, y, z]: &[Value; 3] = values.as_slice().try_into().map_err(|_| problem())?;
    let real = |value: &Value| num::finite(value, name).map_err(|e| format!("{}: {e}", problem()));
    Ok([real(x)?, real(y)?, real(z)?])
}

fn read_lengths(entry: &Value, name: &str) -> Result<[Length; 3], String> {
    read_vec(entry, name)?
        .map(Length::new)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| format!("{name} must be [x, y, z]"))
}

fn read_forces(entry: &Value, name: &str) -> Result<[Force; 3], String> {
    read_vec(entry, name)?
        .map(Force::new)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| format!("{name} must be [x, y, z]"))
}

/// Defaulted read; a present but bad value is rejected earlier (`OPTIONAL_NUMBERS`, safety, reach).
fn number(entry: &Value, key: &str, default: f64) -> f64 {
    num::optional(entry.get(key), key)
        .ok()
        .flatten()
        .unwrap_or(default)
}

fn required_number(entry: &Value, key: &str) -> Result<f64, String> {
    num::finite(&entry[key], key).map_err(|e| format!("missing numeric {key}: {e}"))
}

fn keys(table: &Value) -> String {
    let mut names: Vec<_> = table
        .as_object()
        .into_iter()
        .flat_map(|object| object.keys())
        .filter(|key| !key.starts_with('_'))
        .map(|key| format!("'{key}'"))
        .collect();
    names.sort();
    format!("[{}]", names.join(", "))
}

pub(crate) fn skill_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("SCAD_MODELER_SKILL_ROOT") {
        return Some(PathBuf::from(root));
    }
    let exe = std::env::current_exe().ok()?;
    let installed = exe.parent()?.parent()?;
    if installed.join("references/materials.json").is_file() {
        Some(installed.to_path_buf())
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .map(Path::to_owned)
    }
}

fn positioned(project: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(project.join("build/positioned"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "stl"))
        .collect();
    files.sort();
    files
}

fn selected_mesh<'a>(
    model: &Model,
    meshes: &'a BTreeMap<String, Mesh>,
    name: &str,
    field: &str,
) -> Result<&'a Mesh, String> {
    let matches = |found: &[String]| {
        format!(
            "{field} '{name}' matches {} positioned STL(s) [{}] -- want exactly one",
            found.len(),
            found.join(", ")
        )
    };
    match model.resolve(name) {
        Ok(instance) => meshes.get(&instance.id.0).ok_or_else(|| matches(&[])),
        Err(ResolveError::Ambiguous(_, found)) => Err(matches(&found)),
        Err(ResolveError::Missing(_)) => Err(matches(&[])),
    }
}

/// A case's `part` must name a positioned STL or a `parts/*.scad`, even when the formula
/// ignores the mesh: a load on a part that does not exist never passes.
fn declared_part(model: &Model, entry: &Value, name: &str) -> Result<(), String> {
    let Some(part) = entry.get("part").and_then(Value::as_str) else {
        return Ok(());
    };
    match model.resolve(part) {
        Ok(_) => Ok(()),
        Err(ResolveError::Missing(_)) if model.resolve_part(part).is_ok() => Ok(()),
        Err(error) => Err(format!("load {name}: part: {error}")),
    }
}

struct CaseReport {
    description: String,
    failures: Vec<String>,
    warnings: Vec<String>,
    governing: Option<(f64, f64, &'static str)>,
    unjudged: bool,
    inconclusive: bool,
}

impl CaseReport {
    fn new(description: String) -> Self {
        Self {
            description,
            failures: Vec::new(),
            warnings: Vec::new(),
            governing: None,
            unjudged: false,
            inconclusive: false,
        }
    }

    fn add(&mut self, fail: bool, detail: String) {
        if fail {
            self.failures.push(detail);
        } else {
            self.warnings.push(detail);
        }
    }

    fn append(self, lines: &mut Vec<String>, subject: &str) -> usize {
        let status = if !self.failures.is_empty() {
            "FAIL"
        } else if !self.warnings.is_empty() {
            "WARN"
        } else {
            "OK  "
        };
        lines.push(format!("{status} {subject}: {}", self.description));
        let count = self.failures.len();
        lines.extend(
            self.failures
                .into_iter()
                .chain(self.warnings)
                .map(|detail| format!("       {detail}")),
        );
        count
    }
}

/// Validation Record of one analytic load case: an ESTIMATED engineering model, no geometry.
fn case_record(
    kind: &str,
    entry: &Value,
    report: &CaseReport,
    loads: &Source,
    materials: &Source,
) -> Record {
    let verdict = if !report.failures.is_empty() {
        Judged::Fail
    } else if report.inconclusive {
        Judged::Inconclusive
    } else if report.unjudged {
        Judged::NotApplicable
    } else if !report.warnings.is_empty() {
        Judged::Advisory
    } else {
        Judged::Pass
    };
    let mut record = Record::new(
        crate::model::case_key("loads.json", entry),
        "strength",
        env!("CARGO_PKG_VERSION"),
        verdict,
        EvidenceClass::Estimated,
    );
    let shear_rule = analytic::real(entry, "shear_mpa").is_none();
    let snap_material = analytic::real(entry, "max_strain").is_some()
        && analytic::along_layers_normal(entry, "beam_axis", [1.0, 0.0, 0.0]).unwrap_or(false);
    let (formulas, assumption, uses_materials): (&[&'static str], &str, bool) = match kind {
        "screw_pullout" => (
            &[formula::BOLT_010],
            "thread-stripping shear area = min(NBS H28 App. 5, NASA RP-1228 p. 21 pi d_m L / 3); the true area depends on the thread profile (docs/formulas.md BOLT-010)",
            shear_rule,
        ),
        "shaft" => (&[formula::BEAM_012], "round solid or hollow section", true),
        "spring" => (
            &[formula::SPR_003, formula::SPR_004],
            "helical compression spring; wire data and limits from loads.json",
            false,
        ),
        "snap" => (
            &[formula::SNAP_001, formula::SNAP_002],
            "small deformations, constant-section cantilever (docs/formulas.md SNAP-001/002)",
            snap_material,
        ),
        "press_fit" => (
            &[],
            "thick-walled cylinders (Lame); no formula registry entry yet",
            true,
        ),
        _ => (
            &[],
            "heat deflection temperature from references/materials.json",
            true,
        ),
    };
    record.formulas = formulas.to_vec();
    if let Some((value, limit, unit)) = report.governing {
        record.measured = Some(scad_core::record::Measured {
            value,
            unit: unit.into(),
            uncertainty: None,
            limit,
            sense: scad_core::record::Sense::AtMost,
        });
    }
    record.assumptions = vec![assumption.into(), "nominal temperature".into()];
    let rule = uses_materials && shear_rule && matches!(kind, "screw_pullout" | "shaft");
    if rule {
        record.assumptions.push(format!(
            "allowable shear: default rule {}, not a datasheet value",
            analytic::SHEAR_RULE
        ));
    }
    record.derived_from.solver = Some("analytic".into());
    record.derived_from.requirement_source = Some(loads.clone());
    record.derived_from.material_source = Some(if !uses_materials {
        Source {
            name: "loads.json (case values)".into(),
            sha256: loads.sha256.clone(),
        }
    } else if rule {
        Source {
            name: format!(
                "default rule: {} ({})",
                analytic::SHEAR_RULE,
                materials.name
            ),
            sha256: materials.sha256.clone(),
        }
    } else {
        materials.clone()
    });
    record
}

fn measure(
    project: &Path,
    fasteners: &Path,
    loads: &Path,
    paths: Option<&[PathBuf]>,
    model: &Model,
    lines: &mut Vec<String>,
    records: &mut Vec<Record>,
) -> Result<Verdict, String> {
    let loads_source = Source {
        name: loads.to_string_lossy().into_owned(),
        sha256: crate::validate::hash(&project.join(loads)),
    };
    let fasteners = optional_json(project, fasteners)?;
    let loads = optional_json(project, loads)?;
    let insert_entries: Vec<_> = fasteners
        .as_array()
        .or_else(|| fasteners.get("fasteners")?.as_array())
        .into_iter()
        .flatten()
        .filter(|entry| {
            entry
                .get("insert")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty())
        })
        .collect();
    let cases = loads
        .get("cases")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if insert_entries.is_empty() && cases.is_empty() {
        lines.push(
            "STRENGTH: nothing declared (no fasteners with \"insert\", no loads.json)".into(),
        );
        return Ok(Verdict::NotApplicable("none".into()));
    }
    let explicit = paths.is_some();
    let paths: Vec<_> = paths.map_or_else(
        || positioned(project),
        |paths| paths.iter().map(|path| project.join(path)).collect(),
    );
    let needs_mesh = !insert_entries.is_empty()
        || cases
            .iter()
            .any(|entry| entry.get("type").is_none_or(Value::is_null) || entry["type"] == "column");
    if paths.is_empty() && needs_mesh {
        if explicit {
            lines.push("INCONCLUSIVE strength: this run produced no positioned STLs".into());
            return Ok(Verdict::Degraded("positioned meshes".into()));
        }
        lines.push(
            "FAIL strength: no positioned STLs (build/positioned) -- nothing could be measured -- Hint: run validate_scad.sh --all to build the positioned STLs first"
                .into(),
        );
        return Ok(Verdict::Fail);
    }
    let mut meshes = BTreeMap::new();
    for path in paths {
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mesh = scad_mesh::load(&path)
            .map_err(|error| format!("cannot load {}: {error}", path.display()))?;
        meshes.insert(name, mesh);
    }
    let skill =
        skill_root().ok_or_else(|| "could not locate strength reference tables".to_owned())?;
    let table = read_json(&skill.join("references/inserts.json"))?;
    let materials = read_json(&skill.join("references/materials.json"))?;
    let materials_source = Source {
        name: "references/materials.json".into(),
        sha256: crate::validate::hash(&skill.join("references/materials.json")),
    };
    let mut total = 0;
    let mut judged = 0;
    let mut inconclusive = false;
    let mut unjudged = false;
    let mut indices = BTreeMap::new();
    for entry in &insert_entries {
        judged += 1;
        let id = entry["insert"].as_str().unwrap_or_default();
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("?");
        let spec = table.get(id).ok_or_else(|| {
            format!(
                "{name}: unknown insert '{id}' (references/inserts.json: {})",
                keys(&table)
            )
        })?;
        let host = entry
            .get("insert_in")
            .and_then(Value::as_str)
            .filter(|host| !host.is_empty())
            .ok_or_else(|| {
                format!(
                    "{name}: \"insert\" needs \"insert_in\" (the part the insert is melted into)"
                )
            })?;
        let mesh = selected_mesh(model, &meshes, host, "insert_in")?;
        let index = indices
            .entry(host)
            .or_insert_with(|| Containment::new(mesh))
            .as_ref()
            .ok_or_else(|| format!("{host}: missing mesh geometry"))?;
        let insert = Insert {
            start: read_vec(entry, "start")?,
            axis: unit(read_vec(entry, "axis")?)
                .ok_or_else(|| "insert axis must be non-zero".to_owned())?,
            from: match num::optional(entry.get("insert_from"), "insert_from")? {
                Some(from) => from,
                None => num::optional(entry.get("thread_from"), "thread_from")?.unwrap_or(0.0),
            },
            length: required_number(spec, "L")?,
            outer: required_number(spec, "D1")?,
            drill: required_number(spec, "D3")?,
            wall: required_number(spec, "W")?,
        };
        let (diameter, bottom, failures) = check_insert(&insert, index)?;
        let depth = bottom.map_or_else(|| "through".into(), |value| format!("{value:.2}"));
        let mut report = CaseReport::new(format!("Ø{diameter:.2}, depth {depth}"));
        report.failures = failures;
        total += report.append(lines, &format!("insert {id} {name}"));
    }
    for entry in cases {
        judged += 1;
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("?");
        // A present but non-finite or non-positive limit must not fall back to the default.
        for field in ["safety", "reach"] {
            if entry.get(field).is_some() {
                let value = required_number(entry, field)
                    .map_err(|error| format!("case {name}: {error}"))?;
                if value <= 0.0 {
                    return Err(format!("case {name}: {field} must be positive"));
                }
            }
        }
        // Optional fields read with a default (number/real) must not silently drop a "nan".
        for field in OPTIONAL_NUMBERS {
            if entry.get(field).is_some_and(|value| !value.is_null()) {
                required_number(entry, field).map_err(|error| format!("case {name}: {error}"))?;
            }
        }
        let kind = entry.get("type").and_then(Value::as_str);
        if !matches!(kind, None | Some("column")) {
            declared_part(model, entry, name)?;
        }
        let material = entry
            .get("material")
            .and_then(Value::as_str)
            .unwrap_or("PETG Basic");
        let spec = || {
            materials.get(material).ok_or_else(|| {
                format!(
                    "load {name}: unknown material '{material}' (references/materials.json: {})",
                    keys(&materials)
                )
            })
        };
        let analytic = |result: Result<CaseReport, String>| {
            result.map_err(|error| {
                let name = if error.starts_with("missing field") {
                    name
                } else {
                    entry.get("name").and_then(Value::as_str).unwrap_or("None")
                };
                format!("case {name}: {error}")
            })
        };
        let (label, mut report) = match kind {
            Some("screw_pullout") => (
                format!("screw_pullout {name}"),
                analytic(analytic::pullout(entry, spec()?))?,
            ),
            Some("press_fit") => (
                format!("press_fit {name}"),
                analytic(analytic::press_fit(entry, spec()?))?,
            ),
            Some("shaft") => (
                format!("shaft {name}"),
                analytic(analytic::shaft(entry, spec()?))?,
            ),
            Some("spring") => (format!("spring {name}"), analytic(analytic::spring(entry))?),
            Some("snap") => {
                let material = if analytic::real(entry, "max_strain").is_some()
                    && analytic::along_layers_normal(entry, "beam_axis", [1.0, 0.0, 0.0])?
                {
                    spec()?
                } else {
                    &Value::Null
                };
                (
                    format!("snap {name}"),
                    analytic(analytic::snap(entry, material))?,
                )
            }
            Some("thermal") => (
                format!("thermal {name}"),
                analytic(analytic::thermal(entry, spec()?))?,
            ),
            Some("column") | None => {
                let part = entry
                    .get("part")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("case {name}: missing field 'part'"))?;
                let mesh = selected_mesh(model, &meshes, part, &format!("load {name}: part"))?;
                let mat = spec()?;
                if kind == Some("column") {
                    (
                        format!("column {name} on {part}"),
                        analytic(column(entry, mat, mesh))?,
                    )
                } else {
                    let up = if entry.get("print_up").is_some() {
                        read_vec(entry, "print_up")?
                    } else {
                        [0.0, 0.0, 1.0]
                    };
                    let safety = number(entry, "safety", 2.0);
                    let (shear, _) = analytic::shear_limit(entry, mat, safety)?;
                    let case = LoadCase {
                        support: read_lengths(entry, "support")?,
                        at: read_lengths(entry, "at")?,
                        force: read_forces(entry, "force_N")?,
                        up: unit(up).ok_or("print_up cannot be zero")?,
                        safety,
                        reach: number(entry, "reach", 30.0),
                        xy_mpa: Stress::new(required_number(mat, "xy_mpa")?)?,
                        z_mpa: Stress::new(required_number(mat, "z_mpa")?)?,
                        shear: Stress::new(shear)?,
                        explicit_shear: analytic::real(entry, "shear_mpa"),
                    };
                    (
                        format!("load {name} on {part}"),
                        analytic(check_load(&case, mesh))?,
                    )
                }
            }
            Some(kind) => {
                return Err(format!(
                    "case {name}: unknown type '{kind}' (screw_pullout, press_fit, shaft, spring, snap, column, thermal, or none = beam)"
                ));
            }
        };
        if kind != Some("column") {
            if (kind == Some("spring") && analytic::real(entry, "max_shear_mpa").is_none())
                || (kind == Some("snap") && analytic::real(entry, "max_strain").is_none())
            {
                report.unjudged = true;
            }
            records.push(case_record(
                kind.unwrap_or("beam"),
                entry,
                &report,
                &loads_source,
                &materials_source,
            ));
        }
        inconclusive |= report.inconclusive;
        unjudged |= report.unjudged;
        total += report.append(lines, &label);
    }
    lines.push(format!(
        "STRENGTH: {} insert(s), {} load case(s), {total} failure(s)",
        insert_entries.len(),
        cases.len()
    ));
    Ok(if total != 0 {
        Verdict::Fail
    } else if inconclusive {
        Verdict::Inconclusive("record-inconclusive".into())
    } else if unjudged {
        Verdict::NotApplicable("none".into())
    } else {
        Checked::new(judged).map_or(Verdict::Done, Verdict::Passed)
    })
}

pub fn run(project: &Path, fasteners: &Path, loads: &Path, paths: &[PathBuf]) -> Outcome {
    run_positioned(
        project,
        fasteners,
        loads,
        (!paths.is_empty()).then_some(paths),
    )
}

pub(crate) fn run_positioned(
    project: &Path,
    fasteners: &Path,
    loads: &Path,
    paths: Option<&[PathBuf]>,
) -> Outcome {
    let paths = paths.map(|paths| {
        paths
            .iter()
            .map(|path| project.join(path))
            .collect::<Vec<_>>()
    });
    let model = crate::model::instances(project, paths.as_deref());
    run_positioned_with_model(project, fasteners, loads, paths.as_deref(), &model)
}

pub(crate) fn run_positioned_with_model(
    project: &Path,
    fasteners: &Path,
    loads: &Path,
    paths: Option<&[PathBuf]>,
    model: &Model,
) -> Outcome {
    let mut lines = Vec::new();
    let mut records = Vec::new();
    match measure(
        project,
        fasteners,
        loads,
        paths,
        model,
        &mut lines,
        &mut records,
    ) {
        Ok(verdict) => {
            let mut record_values = Vec::new();
            let mut record_error = false;
            for record in &records {
                if scad_core::record::push(record, &mut record_values).is_err() {
                    record_error = true;
                }
            }
            let verdict = scad_core::record::apply_readback(
                verdict,
                &record_values,
                record_error,
                "record-inconclusive",
            );
            Outcome {
                json: Some(serde_json::json!({ "records": record_values })),
                ..Outcome::new(verdict, lines)
            }
        }
        Err(error) => Outcome::new(Verdict::Usage(error.clone()), lines)
            .with_stderr(vec![format!("ERROR: {error}")]),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn shaft_over_default_shear_rule_is_inconclusive() {
        use super::analytic;
        // PETG Basic has 43 MPa in-plane strength; at safety 2 the 20.3 MPa
        // von Mises stress is below 21.5 MPa, while tau=11.71 MPa exceeds
        // the default shear screen of 10.8 MPa.
        let material = serde_json::json!({"xy_mpa":43.0,"z_mpa":36.0});
        let entry = serde_json::json!({"od_mm":10.0,"torque_Nmm":2300.0,"axis":[1,0,0]});
        let report = analytic::shaft(&entry, &material).expect("valid shaft");
        assert!(report.inconclusive);
        assert!(report.failures.is_empty());
    }

    #[test]
    fn case_record_carries_governing_stress_and_limit_including_failures() {
        use super::*;
        let entry = serde_json::json!({"name":"known"});
        let loads = Source {
            name: "loads.json".into(),
            sha256: Some("a".repeat(64)),
        };
        let materials = Source {
            name: "materials.json".into(),
            sha256: Some("b".repeat(64)),
        };
        for (stress, allow, failed) in [(12.5, 20.0, false), (22.0, 20.0, true)] {
            let mut report = CaseReport::new(format!("{stress:.1} MPa (allow {allow:.1})"));
            report.governing = Some((stress, allow, "MPa"));
            if failed {
                report
                    .failures
                    .push(format!("stress {stress:.1} MPa > {allow:.1} MPa"));
            }
            let record = case_record("shaft", &entry, &report, &loads, &materials);
            let mut values = Vec::new();
            scad_core::record::push(&record, &mut values).unwrap();
            assert_eq!(
                scad_core::num::produced(&values[0]["measured"]["value"]),
                Some(stress)
            );
            assert_eq!(
                scad_core::num::produced(&values[0]["measured"]["limit"]),
                Some(allow)
            );
            assert_eq!(values[0]["evidence_class"], "ESTIMATED");
            assert_eq!(values[0]["verdict"], if failed { "FAIL" } else { "PASS" });
            assert_eq!(stress > allow, failed);
        }
    }

    use super::{Contour, EXIT_MAP, SectionPiece, contour_terms, read_vec, run};
    use scad_geom2d::Ring;
    use serde_json::json;
    use std::f64::consts::PI;
    use std::path::Path;

    fn transformed_contour(points: &[[f64; 2]], angle: f64, offset: [f64; 2]) -> Contour {
        let (sin, cos) = angle.sin_cos();
        let mut points: Vec<_> = points
            .iter()
            .map(|[x, y]| [x * cos - y * sin + offset[0], x * sin + y * cos + offset[1]])
            .collect();
        if points.first() != points.last()
            && let Some(first) = points.first().copied()
        {
            points.push(first);
        }
        let ring = Ring::new(points.clone()).expect("closed section ring");
        Contour { points, ring }
    }

    fn principal_moments(terms: [f64; 6]) -> [f64; 2] {
        let [area, mx, my, ixx, iyy, ixy] = terms;
        let sxx = ixx - mx * mx / area;
        let syy = iyy - my * my / area;
        let sxy = ixy - mx * my / area;
        let radius = ((sxx - syy) / 2.0).hypot(sxy);
        let mean = (sxx + syy) / 2.0;
        [mean - radius, mean + radius]
    }

    #[test]
    fn invalid_load_vector_is_a_usage_error() {
        assert!(read_vec(&json!({"force_N": [1, 2]}), "force_N").is_err());
        let outcome = run(
            Path::new("unavailable"),
            Path::new("fasteners.json"),
            Path::new("loads.json"),
            &[],
        );
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 2);
    }

    #[test]
    fn out_of_range_analytic_inputs_never_pass() {
        let snap = json!({"name":"a","type":"snap","length_mm":10,"thickness_mm":1,"width_mm":5,"deflection_mm":1,"E_mpa":2000,"lead_angle_deg":80,"friction":0.5,"max_strain":0.05,"max_mate_force_N":10});
        let report = super::analytic::snap(&snap, &serde_json::Value::Null).expect("snap");
        assert!(
            report
                .failures
                .iter()
                .any(|line| line.contains("self-locking"))
        );
        let pull =
            json!({"thread_d_mm":3,"pitch_mm":0,"engagement_mm":6,"force_N":100,"shear_mpa":10});
        assert!(super::analytic::pullout(&pull, &serde_json::Value::Null).is_err());
        let shaft = json!({"od_mm":1e-200,"torque_Nmm":1,"shear_mpa":10});
        assert!(super::analytic::shaft(&shaft, &json!({"xy_mpa":43,"z_mpa":36})).is_err());
    }

    #[test]
    fn measured_section_area_and_principal_moments_match_closed_forms_after_rigid_poses() {
        // Keep 20 deterministic shape/pose cases for both rectangles and annuli.
        for i in 0..20 {
            let width = 1.0 + f64::from((i * 719 % 2900) as u16) / 100.0;
            let height = 1.0 + f64::from((i * 1103 % 2900) as u16) / 100.0;
            let angle = f64::from(i * 47 % 180) * PI / 180.0;
            let dx = f64::from(i * 37 % 101) - 50.0;
            let dy = f64::from(i * 61 % 101) - 50.0;
            let rect = transformed_contour(
                &[[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]],
                angle,
                [dx, dy],
            );
            let terms = contour_terms(&rect);
            assert!((terms[0] - width * height).abs() <= 0.02 * width * height);
            let mut expected = [width * height.powi(3) / 12.0, height * width.powi(3) / 12.0];
            expected.sort_by(f64::total_cmp);
            let got = principal_moments(terms);
            for (measured, closed_form) in got.into_iter().zip(expected) {
                assert!((measured - closed_form).abs() <= 0.02 * closed_form);
            }

            let outer_d = 4.0 + f64::from(i * 173 % 3600) / 100.0;
            let inner_d = outer_d * (0.2 + 0.6 * f64::from(i * 13 % 100) / 100.0);
            let circle = |diameter: f64| {
                let points: Vec<_> = (0..=512)
                    .map(|step| {
                        let theta = 2.0 * PI * f64::from(step) / 512.0;
                        [diameter * 0.5 * theta.cos(), diameter * 0.5 * theta.sin()]
                    })
                    .collect();
                transformed_contour(&points, angle, [dx, dy])
            };
            let outer = circle(outer_d);
            let inner = circle(inner_d);
            let piece = SectionPiece {
                exterior: &outer,
                holes: vec![&inner],
            };
            let terms = piece.terms();
            let expected_area = PI * (outer_d.powi(2) - inner_d.powi(2)) / 4.0;
            let expected_moment = PI * (outer_d.powi(4) - inner_d.powi(4)) / 64.0;
            assert!((terms[0] - expected_area).abs() <= 0.02 * expected_area);
            for measured in principal_moments(terms) {
                assert!((measured - expected_moment).abs() <= 0.02 * expected_moment);
            }
        }
    }

    // Formula registry reference and negative tests. Expected values are the hand-computed
    // references in the strength_formulas, strength_shaft_spring and strength_snap_column fixtures.
    /// Peak `V Q / (I b)` for 1 N along `load` degrees, in units of V / A, with the section turned by `turn` degrees.
    fn shear_factor(rings: &[&[[f64; 2]]], load: f64, turn: f64) -> Option<f64> {
        let contours: Vec<_> = rings
            .iter()
            .map(|ring| transformed_contour(ring, turn * PI / 180.0, [3.0, -7.0]))
            .collect();
        let piece = SectionPiece {
            exterior: &contours[0],
            holes: contours[1..].iter().collect(),
        };
        let [area, mx, my, ixx, iyy, ixy] = piece.terms();
        let centre = [mx / area, my / area];
        let inertia = [
            ixx - mx * centre[0],
            iyy - my * centre[1],
            ixy - mx * centre[1],
        ];
        let (sin, cos) = ((load + turn) * PI / 180.0).sin_cos();
        super::section_shear(&piece, centre, inertia, [cos, sin]).map(|stress| stress * area)
    }

    fn rectangle(width: f64, height: f64) -> [[f64; 2]; 4] {
        let [x, y] = [width / 2.0, height / 2.0];
        [[-x, -y], [x, -y], [x, y], [-x, y]]
    }

    fn polygon(radius: f64) -> Vec<[f64; 2]> {
        (0..360)
            .map(|i| (f64::from(i) * PI / 180.0).sin_cos())
            .map(|(sin, cos)| [radius * cos, radius * sin])
            .collect()
    }

    #[test]
    fn peak_shear_factor_matches_hand_values_in_every_pose() {
        let near = |got: Option<f64>, hand: f64| {
            assert!(
                got.is_some_and(|got| (got / hand - 1.0).abs() < 2e-3),
                "{got:?} against {hand}"
            );
        };
        for turn in [0.0, 17.0, 45.0, 90.0] {
            // Solid rectangle: Q / (I b) = (b h^2 / 8) / (b h^3 / 12 x b) = 1.5 / A, along either side.
            near(shear_factor(&[&rectangle(6.0, 15.0)], 90.0, turn), 1.5);
            near(shear_factor(&[&rectangle(6.0, 15.0)], 0.0, turn), 1.5);
            // 20 x 20 with an 18 wide, 10 high hole, load along the height: A = 220,
            // I = (20^4 - 18 x 10^3) / 12 = 11833.3, Q = 20 x 5 x 7.5 + 2 x 5 x 2.5 = 775, b = 2:
            // 775 x 220 / (11833.3 x 2) = 7.204.
            near(
                shear_factor(
                    &[&rectangle(20.0, 20.0), &rectangle(18.0, 10.0)],
                    90.0,
                    turn,
                ),
                7.204,
            );
            // Square tube 20 / 18 (equal principal moments): A = 76, I = (20^4 - 18^4) / 12 = 4585.33,
            // Q = 20 x 10 x 5 - 18 x 9 x 4.5 = 271, b = 2: 271 x 76 / (4585.33 x 2) = 2.2458.
            near(
                shear_factor(
                    &[&rectangle(20.0, 20.0), &rectangle(18.0, 18.0)],
                    90.0,
                    turn,
                ),
                2.2458,
            );
            // Thin round tube, R 10, r 9.9: (4 / 3)(R^2 + R r + r^2) / (R^2 + r^2) = 1.99997, tends to 2.
            near(
                shear_factor(&[&polygon(10.0), &polygon(9.9)], 90.0, turn),
                2.0,
            );
        }
    }

    #[test]
    fn peak_shear_is_judged_at_a_width_step_away_from_the_neutral_axis() {
        // T section, load along its height: web 2 x 10 (y 0..10) on a flange 20 x 10 (y -10..0). A = 220,
        // centroid y = (20 x 5 - 200 x 5) / 220 = -4.0909, inside the flange, so the neutral axis has b = 20.
        // I = 2 x 10^3 / 12 + 20 x 9.0909^2 + 20 x 10^3 / 12 + 200 x 0.90909^2 = 3651.52.
        // Neutral axis: Q = 20 x 5.9091^2 / 2 = 349.17, Q / b = 17.46. Step at y = 0: Q = 20 x 9.0909 = 181.82,
        // narrower b = 2, Q / b = 90.91. Peak: 90.91 x 220 / 3651.52 = 5.477 V / A.
        let tee = [
            [-10.0, -10.0],
            [10.0, -10.0],
            [10.0, 0.0],
            [1.0, 0.0],
            [1.0, 10.0],
            [-1.0, 10.0],
            [-1.0, 0.0],
            [-10.0, 0.0],
        ];
        let got = shear_factor(&[&tee], 90.0, 0.0).expect("shear");
        assert!((got - 5.477).abs() < 0.005, "{got}");
    }

    #[test]
    fn peak_shear_is_unknown_where_the_contour_has_no_width() {
        // Two halves that touch in a point: V Q / (I b) has no value at the neck.
        let neck = 1e-7;
        let pinched = [
            [-5.0, -10.0],
            [5.0, -10.0],
            [neck, 0.0],
            [5.0, 10.0],
            [-5.0, 10.0],
            [-neck, 0.0],
        ];
        assert_eq!(shear_factor(&[&pinched], 90.0, 0.0), None);
    }

    fn described(report: &Result<super::CaseReport, String>, text: &str) -> bool {
        report.as_ref().is_ok_and(|r| r.description.contains(text))
    }
    fn failed(report: &Result<super::CaseReport, String>) -> bool {
        report.as_ref().is_ok_and(|r| !r.failures.is_empty())
    }

    #[test]
    fn formula_bolt_010_reference_m3_pullout() {
        // M3x0.5, Le 6: min(H28 49.480, RP-1228 pi * 2.675240 * 6 / 3 = 16.809) mm2, 600 N -> 35.695 MPa.
        let case =
            json!({"thread_d_mm":3,"pitch_mm":0.5,"engagement_mm":6,"force_N":600,"shear_mpa":100});
        let report = super::analytic::pullout(&case, &serde_json::Value::Null);
        assert!(
            described(&report, "tau 35.70 MPa"),
            "{:?}",
            report.map(|r| r.description)
        );
    }

    #[test]
    fn formula_bolt_010_negative_overload_fails() {
        let case =
            json!({"thread_d_mm":3,"pitch_mm":0.5,"engagement_mm":6,"force_N":300,"shear_mpa":10});
        assert!(failed(&super::analytic::pullout(
            &case,
            &serde_json::Value::Null
        )));
    }

    #[test]
    fn formula_bolt_010_fails_between_the_h28_and_rp1228_capacities() {
        // Allow 10 / 2 = 5 MPa. H28 area 49.48 mm2 -> 2.02 MPa (old PASS); RP-1228 area
        // pi * 2.6752 * 6 / 3 = 16.81 mm2 -> 5.95 MPa, so the lower capacity must FAIL.
        let case =
            json!({"thread_d_mm":3,"pitch_mm":0.5,"engagement_mm":6,"force_N":100,"shear_mpa":10});
        let report = super::analytic::pullout(&case, &serde_json::Value::Null);
        assert!(failed(&report), "{:?}", report.map(|r| r.description));
    }

    #[test]
    fn formula_bolt_010_pitch_too_coarse_for_the_diameter_is_an_error() {
        // Pitch diameter 1 - 0.6495 * 2 < 0: the RP-1228 area would be negative, never a pass.
        let case =
            json!({"thread_d_mm":1,"pitch_mm":2,"engagement_mm":6,"force_N":100,"shear_mpa":10});
        assert!(super::analytic::pullout(&case, &serde_json::Value::Null).is_err());
    }

    #[test]
    fn formula_beam_012_reference_hollow_shaft() {
        let case = json!({"od_mm":10,"id_mm":6,"torque_Nmm":2000,"axis":[1,0,0],"shear_mpa":30});
        let report = super::analytic::shaft(&case, &json!({"xy_mpa":43,"z_mpa":36}));
        assert!(
            described(&report, "tau 11.70 MPa"),
            "{:?}",
            report.map(|r| r.description)
        );
    }

    #[test]
    fn formula_beam_012_negative_torque_over_shear_allow_fails() {
        // 3000 N mm -> tau 17.55 MPa > shear allow 30 / 2.
        let case = json!({"od_mm":10,"id_mm":6,"torque_Nmm":3000,"axis":[1,0,0],"shear_mpa":30});
        let report = super::analytic::shaft(&case, &json!({"xy_mpa":43,"z_mpa":36}));
        assert!(report.is_ok_and(|r| r.failures.iter().any(|f| f.contains("shear allow"))));
    }

    fn spring(max_shear: u32) -> Result<super::CaseReport, String> {
        super::analytic::spring(
            &json!({"wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"G_mpa":79300,"free_length_mm":30,"installed_length_mm":25,"working_length_mm":15,"max_shear_mpa":max_shear}),
        )
    }

    #[test]
    fn formula_spr_003_004_reference_spring() {
        // C 8: Wahl 31/28 + 0.615/8 = 1.1840; tau = 875.6 MPa at F2 36.30 N.
        let report = spring(900);
        assert!(
            described(&report, "tau 875.6 MPa (Wahl 1.184"),
            "{:?}",
            report.map(|r| r.description)
        );
        assert!(!failed(&spring(900)));
    }

    #[test]
    fn formula_spr_003_004_negative_stress_over_limit_fails() {
        assert!(failed(&spring(800)));
    }

    /// 10 total coils of 1 mm wire: solid 10 mm with ground ends, 11 mm with plain or closed ends.
    fn spring_ends(ends: Option<&str>, working: f64) -> Result<super::CaseReport, String> {
        let mut case = json!({"wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"G_mpa":79300,"free_length_mm":30,"installed_length_mm":25,"working_length_mm":working,"max_shear_mpa":5000});
        if let Some(ends) = ends {
            case["ends"] = json!(ends);
        }
        super::analytic::spring(&case)
    }

    fn binds(report: &Result<super::CaseReport, String>) -> bool {
        report
            .as_ref()
            .is_ok_and(|r| r.failures.iter().any(|f| f.starts_with("coil bind")))
    }

    #[test]
    fn spring_ends_set_the_solid_length() {
        // Working length 10.5 mm sits between N_t d = 10 and (N_t + 1) d = 11.
        assert!(!binds(&spring_ends(Some("ground"), 10.5)));
        assert!(binds(&spring_ends(Some("plain"), 10.5)));
        assert!(binds(&spring_ends(Some("closed"), 10.5)));
        // Control: above both solid lengths nothing binds, whatever the ends.
        for ends in [Some("ground"), Some("plain"), Some("closed"), None] {
            assert!(!binds(&spring_ends(ends, 12.0)), "{ends:?}");
        }
        // Ground ends still bind at or under N_t d.
        assert!(binds(&spring_ends(Some("ground"), 9.5)));
    }

    #[test]
    fn spring_without_ends_uses_the_longer_value_and_says_so() {
        let report = spring_ends(None, 10.5);
        assert!(binds(&report));
        let text = report.unwrap().description;
        assert!(text.contains("solid 11.00 mm"), "{text}");
        assert!(text.contains("ends not declared"), "{text}");
    }

    #[test]
    fn spring_with_an_unknown_ends_value_is_a_usage_error() {
        let error = spring_ends(Some("squared"), 12.0).err().unwrap();
        assert!(error.contains("'ends'"), "{error}");
        let mut case = json!({"wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"G_mpa":79300,"free_length_mm":30,"installed_length_mm":25,"working_length_mm":12,"max_shear_mpa":5000});
        case["ends"] = json!(3);
        assert!(super::analytic::spring(&case).is_err());
    }

    fn snap(length: f64) -> Result<super::CaseReport, String> {
        super::analytic::snap(
            &json!({"length_mm":length,"thickness_mm":1.5,"width_mm":5,"deflection_mm":1.2,"E_mpa":2000,"max_strain":0.02}),
            &serde_json::Value::Null,
        )
    }

    #[test]
    fn formula_snap_001_002_reference_cantilever() {
        // L 15: eps = 1.5 y h / L^2 = 0.0120; P = b h^2 E eps / (6 L) = 3.00 N.
        let report = snap(15.0);
        assert!(
            described(&report, "strain 0.0120 (allow 0.0200), force 3.00 N"),
            "{:?}",
            report.map(|r| r.description)
        );
    }

    #[test]
    fn formula_snap_001_002_negative_short_arm_fails() {
        // L 8: eps 0.0422 > 0.02.
        assert!(failed(&snap(8.0)));
    }

    fn column(force: f64) -> Result<super::CaseReport, String> {
        // 4 x 4 x 120 mm bar along Z: I 21.33 mm4, A 16 mm2, Euler P = pi^2 E I / L^2 = 51.2 N.
        let v = |x: f64, y: f64, z: f64| [x * 4.0 - 2.0, y * 4.0 - 2.0, z * 120.0];
        let mesh = scad_mesh::Mesh {
            vertices: vec![
                v(0., 0., 0.),
                v(1., 0., 0.),
                v(1., 1., 0.),
                v(0., 1., 0.),
                v(0., 0., 1.),
                v(1., 0., 1.),
                v(1., 1., 1.),
                v(0., 1., 1.),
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
        let case =
            json!({"from":[0,0,0],"to":[0,0,120],"force_N":force,"K":1,"E_mpa":3500,"safety":1});
        super::column(&case, &json!({"xy_mpa":33,"z_mpa":28}), &mesh)
    }

    #[test]
    fn formula_beam_015_reference_euler_column() {
        let report = column(40.0);
        assert!(
            described(&report, "Euler P 51.2 N"),
            "{:?}",
            report.map(|r| r.description)
        );
        assert!(!failed(&column(40.0)));
    }

    #[test]
    fn formula_beam_015_negative_overload_fails() {
        assert!(failed(&column(60.0)));
    }

    /// Records of an analytic loads.json in a scratch project.
    fn records_for(cases: serde_json::Value) -> (super::Verdict, Vec<super::Record>) {
        let root =
            std::env::temp_dir().join(format!("scad-strength-rec-{}", scad_core::unique_suffix()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("loads.json"),
            json!({ "cases": cases }).to_string(),
        )
        .unwrap();
        let (mut lines, mut records) = (Vec::new(), Vec::new());
        let verdict = super::measure(
            &root,
            Path::new("fasteners.json"),
            Path::new("loads.json"),
            None,
            &scad_core::model::Model::default(),
            &mut lines,
            &mut records,
        );
        let _ = std::fs::remove_dir_all(&root);
        (
            verdict.unwrap_or(super::Verdict::Usage(lines.join("\n"))),
            records,
        )
    }

    // AC-8: two analytic results that share references/materials.json are not independent.
    #[test]
    fn strength_records_sharing_materials_json_are_not_independent() {
        let press = |name: &str, delta: f64| json!({"name": name, "type": "press_fit", "shaft_d_mm": 10, "hub_od_mm": 20, "hub_E_mpa": 2000, "shaft_E_mpa": 200000, "interference_mm": delta, "hub_nu": 0.35, "shaft_nu": 0.3, "axis": [0, 0, 1]});
        let (verdict, records) = records_for(json!([press("a", 0.1), press("b", 0.2)]));
        assert_eq!(verdict, super::Verdict::Fail);
        assert_eq!(records.len(), 2);
        let values: Vec<_> = records
            .iter()
            .map(|r| r.to_value().unwrap_or_default())
            .collect();
        assert_eq!(values[0]["evidence_class"], "ESTIMATED");
        assert_eq!(
            (values[0]["verdict"].as_str(), values[1]["verdict"].as_str()),
            (Some("PASS"), Some("FAIL"))
        );
        assert_eq!(values[0]["id"], "loads.json cases[a]");
        let material = &values[0]["derived_from"]["material_source"];
        assert_eq!(material["name"], "references/materials.json");
        assert_eq!(material["sha256"].as_str().map(str::len), Some(64));
        assert!(!scad_core::record::independent(&records[0], &records[1]));
    }

    #[test]
    fn strength_pass_count_is_number_of_load_cases_judged() {
        let press = |name: &str| json!({"name":name,"type":"press_fit","shaft_d_mm":10,"hub_od_mm":20,"hub_E_mpa":2000,"shaft_E_mpa":200000,"interference_mm":0.1,"hub_nu":0.35,"shaft_nu":0.3,"axis":[0,0,1]});
        let (verdict, _) = records_for(json!([press("a"), press("b")]));
        assert_eq!(
            verdict,
            scad_core::Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
    }

    #[test]
    fn strength_pass_and_fail_records_carry_requirement_and_material_sources() {
        let press = |name: &str, delta: f64| json!({"name": name, "type": "press_fit", "shaft_d_mm": 10, "hub_od_mm": 20, "hub_E_mpa": 2000, "shaft_E_mpa": 200000, "interference_mm": delta, "hub_nu": 0.35, "shaft_nu": 0.3, "axis": [0, 0, 1]});
        let (_, records) = records_for(json!([press("pass", 0.1), press("fail", 0.2)]));
        let values: Vec<_> = records
            .iter()
            .map(|record| record.to_value().unwrap_or_default())
            .collect();
        assert_eq!(values[0]["verdict"], "PASS");
        assert_eq!(values[1]["verdict"], "FAIL");
        for value in &values {
            assert_eq!(
                value["derived_from"]["requirement_source"]["name"],
                "loads.json"
            );
            assert_eq!(
                value["derived_from"]["requirement_source"]["sha256"]
                    .as_str()
                    .map(str::len),
                Some(64)
            );
            assert_eq!(
                value["derived_from"]["material_source"]["name"],
                "references/materials.json"
            );
            assert_eq!(
                value["derived_from"]["material_source"]["sha256"]
                    .as_str()
                    .map(str::len),
                Some(64)
            );
            // These analytic calculations are ESTIMATED and have no mesh interval.
            assert_eq!(value["evidence_class"], "ESTIMATED");
            assert!(value["measured"]["uncertainty"].is_null());
        }
    }

    #[test]
    fn strength_pass_without_source_hash_is_inconclusive() {
        let case = json!({"name":"press","type":"press_fit","shaft_d_mm":10,"hub_od_mm":20,"hub_E_mpa":2000,"shaft_E_mpa":200000,"interference_mm":0.1,"hub_nu":0.35,"shaft_nu":0.3,"axis":[0,0,1]});
        let (_, mut records) = records_for(json!([case]));
        let record = &mut records[0];
        record
            .derived_from
            .requirement_source
            .as_mut()
            .unwrap()
            .sha256 = None;
        record.derived_from.material_source.as_mut().unwrap().sha256 = None;
        let mut values = Vec::new();
        assert_eq!(scad_core::record::push(record, &mut values), Ok(()));
        assert_ne!(values[0]["verdict"], "PASS");
        let verdict = scad_core::record::apply_readback(
            scad_core::Verdict::Passed(scad_core::Checked::new(1).unwrap()),
            &values,
            false,
            "record-inconclusive",
        );
        assert_eq!(
            verdict,
            scad_core::Verdict::Inconclusive("record-inconclusive".into())
        );
        assert_eq!(EXIT_MAP.code_for(&verdict), 5);
    }

    #[test]
    fn strength_record_names_the_default_shear_rule_or_the_case_values() {
        let pull = |name: &str, shear: Option<f64>| {
            let mut case = json!({"name": name, "type": "screw_pullout", "thread_d_mm": 3, "pitch_mm": 0.5, "engagement_mm": 6, "force_N": 100});
            if let Some(shear) = shear {
                case["shear_mpa"] = json!(shear);
            }
            case
        };
        let (_, records) = records_for(json!([pull("rule", None), pull("given", Some(10.0))]));
        let values: Vec<_> = records
            .iter()
            .map(|r| r.to_value().unwrap_or_default())
            .collect();
        assert!(
            values[0]["derived_from"]["material_source"]["name"]
                .as_str()
                .is_some_and(|n| n.starts_with("default rule: 0.6 x min(X-Y, Z)")),
            "{:#}",
            values[0]
        );
        assert_eq!(values[0]["formulas"], json!(["BOLT-010"]));
        assert_eq!(
            values[1]["derived_from"]["material_source"]["name"],
            "loads.json (case values)"
        );
    }

    /// A project with one passing screw_pullout case naming `part`, plus these files.
    fn pullout_naming(part: &str, files: &[&str]) -> i32 {
        let root =
            std::env::temp_dir().join(format!("scad-strength-{}", scad_core::unique_suffix()));
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "cube(1);\n").unwrap();
        }
        let case = json!({"name": "pull_ok", "type": "screw_pullout", "part": part, "thread_d_mm": 3, "pitch_mm": 0.5, "engagement_mm": 6, "force_N": 50, "shear_mpa": 10, "material": "PETG Basic"});
        std::fs::write(
            root.join("loads.json"),
            json!({"cases": [case]}).to_string(),
        )
        .unwrap();
        let outcome = run(
            &root,
            Path::new("fasteners.json"),
            Path::new("loads.json"),
            &[],
        );
        let _ = std::fs::remove_dir_all(&root);
        EXIT_MAP.code_for(&outcome.verdict)
    }

    #[test]
    fn load_case_naming_an_unregistered_part_is_a_usage_error() {
        assert_eq!(pullout_naming("ghost", &["parts/bracket.scad"]), 4);
        // A real part that is not built yet is not dangling: the formula still runs.
        assert_eq!(pullout_naming("Bracket", &["parts/bracket.scad"]), 0);
    }
}
