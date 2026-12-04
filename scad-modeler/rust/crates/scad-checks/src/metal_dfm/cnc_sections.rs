use geo::{
    Area, BooleanOps, BoundingRect, Buffer, Centroid, Distance, Euclidean, InteriorPoint,
    LineString, MultiPolygon, Point as PlanePoint, Polygon, Rect,
};
use scad_mesh::{Mesh, Point};

const PROFILE_LEVELS: usize = 200;
const CORNER_NOISE_MM: f64 = 0.02;
const ROUNDNESS: f64 = 0.02;

struct Hole {
    center: PlanePoint,
    diameter: f64,
    entry: f64,
    bottom: f64,
}

fn material_section(mesh: &Mesh, z: f64) -> Result<MultiPolygon, String> {
    let Some(section) = mesh.section([0.0, 0.0, z], [0.0, 0.0, 1.0]) else {
        return Ok(MultiPolygon::new(Vec::new()));
    };
    if !section.open.is_empty() {
        return Err(format!("open or branched mesh section at z {z:.4}"));
    }
    let mut material = MultiPolygon::new(Vec::new());
    for ring in section.closed {
        let line = LineString::from_iter(ring.into_iter().map(|[x, y, _]| (x, y)));
        let polygon = Polygon::new(line, Vec::new());
        material = material.xor(&polygon);
    }
    Ok(material)
}

fn near_rect(a: Rect, b: Rect) -> bool {
    [a.min(), a.max()]
        .iter()
        .zip([b.min(), b.max()])
        .all(|(a, b)| (a.x - b.x).abs() <= 1e-5 && (a.y - b.y).abs() <= 1e-5)
}

fn circular(section: &Polygon, center: PlanePoint, radius: f64) -> bool {
    radius > 0.0
        && section.interiors().is_empty()
        && section
            .exterior()
            .points()
            .all(|point| (Euclidean.distance(point, center) - radius).abs() < ROUNDNESS * radius)
}

fn buffer(region: &MultiPolygon, radius: f64) -> MultiPolygon {
    use geo::algorithm::buffer::{BufferStyle, LineJoin};
    region.buffer_with_style(
        BufferStyle::new(radius).line_join(LineJoin::Round(std::f64::consts::FRAC_PI_2 / 64.0)),
    )
}

#[allow(clippy::float_cmp)]
pub(super) fn measure(
    mesh: &Mesh,
    axis: Point,
    radius: f64,
    reach: f64,
    hole_ratio: f64,
) -> Result<(Vec<String>, Vec<String>, bool), String> {
    let reference = if axis[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = super::cnc::cross(axis, reference);
    let x_length = super::cnc::norm(x);
    let x = x.map(|component| component / x_length);
    let y = super::cnc::cross(axis, x);
    let mesh = Mesh {
        vertices: mesh
            .vertices
            .iter()
            .map(|point| [x, y, axis].map(|basis| super::cnc::dot(*point, basis)))
            .collect(),
        faces: mesh.faces.clone(),
    };
    let [minimum, maximum] = mesh.metrics().bounds.ok_or("mesh has no bounds")?;
    let mut levels: Vec<_> = mesh
        .vertices
        .iter()
        .map(|point| (point[2] * 10000.0).round_ties_even() / 10000.0)
        .collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    let [bottom, top] = [
        *levels.first().ok_or("mesh has no axial levels")?,
        *levels.last().ok_or("mesh has no axial levels")?,
    ];
    let sampled = levels.len() > PROFILE_LEVELS + 1;
    if bottom == top {
        return Err("target is thinner than the CNC section resolution".into());
    }
    if sampled {
        levels = (0..=PROFILE_LEVELS)
            .map(|index| bottom + (top - bottom) * (index as f64) / (PROFILE_LEVELS as f64))
            .collect();
    }
    let pad = 4.0 * radius + 1.0;
    let border = Rect::new(
        (minimum[0] - pad, minimum[1] - pad),
        (maximum[0] + pad, maximum[1] + pad),
    );
    let mut accessible = MultiPolygon::new(vec![border.to_polygon()]);
    let mut holes: Vec<Hole> = Vec::new();
    let mut pockets = None::<(f64, PlanePoint)>;
    let mut corner = None::<(f64, PlanePoint, f64, f64)>;

    for levels in levels.windows(2).rev() {
        let [lo, hi] = [levels[0], levels[1]];
        let material = material_section(&mesh, lo.midpoint(hi))?;
        accessible = accessible.difference(&material);
        let mut holes_in_slice = Vec::new();

        for region in &accessible.0 {
            if region
                .bounding_rect()
                .is_some_and(|bounds| near_rect(bounds, border))
            {
                continue;
            }
            let Some(center) = region.centroid() else {
                continue;
            };
            let r = (region.unsigned_area() / std::f64::consts::PI).sqrt();
            if circular(region, center, r) {
                holes_in_slice.push(region.clone());
                if let Some(hole) = holes.iter_mut().find(|hole| {
                    Euclidean.distance(hole.center, center) < r / 2.0
                        && (hole.diameter - 2.0 * r).abs() < r / 2.0
                }) {
                    hole.bottom = lo;
                } else {
                    holes.push(Hole {
                        center,
                        diameter: 2.0 * r,
                        entry: hi,
                        bottom: lo,
                    });
                }
            } else if pockets.as_ref().is_none_or(|(depth, _)| top - lo > *depth) {
                pockets = Some((top - lo, center));
            }
        }

        let needed = accessible.difference(&MultiPolygon::new(holes_in_slice));
        let swept = buffer(&buffer(&needed, -radius), radius);
        if swept.0.is_empty() && !needed.0.is_empty() {
            return Err(format!(
                "tool-center offset produced no valid region at z {lo:.4}"
            ));
        }
        if material.0.is_empty() || swept.0.is_empty() {
            continue;
        }
        for remnant in needed.difference(&swept).0 {
            if Euclidean.distance(&remnant, &material) > 1e-5 {
                continue;
            }
            let distance = remnant
                .exterior()
                .points()
                .map(|point| Euclidean.distance(&point, &swept))
                .fold(0.0, f64::max);
            if distance > CORNER_NOISE_MM
                && corner
                    .as_ref()
                    .is_none_or(|(maximum, ..)| distance > *maximum)
                && let Some(point) = remnant.interior_point()
            {
                corner = Some((distance, point, lo, hi));
            }
        }
    }

    let mut info = vec![format!(
        "pocket depth {:.2}",
        pockets.map_or(0.0, |(depth, _)| depth)
    )];
    let mut findings = Vec::new();
    if let Some((distance, at, lo, hi)) = corner {
        findings.push(format!(
            "inside corner tighter than the tool: material up to {distance:.2} mm the R {radius} tool cannot reach at ({:.1}, {:.1}) z {lo:.2}..{hi:.2} -- Hint: give inside vertical corners a radius >= {radius}, add a dog-bone relief, or use a smaller tool",
            at.x(), at.y(),
        ));
    }
    if let Some((depth, at)) = pockets
        && depth > reach + 1e-9
    {
        findings.push(format!(
            "pocket depth {depth:.2} > tool reach {reach} at ({:.1}, {:.1}) -- Hint: make the pocket shallower, machine it from the other side, or declare a longer tool",
            at.x(), at.y(),
        ));
    }
    for hole in holes {
        let depth = hole.entry - hole.bottom;
        let diameter = hole.diameter;
        let ratio = depth / diameter;
        info.push(format!(
            "hole d {diameter:.2} depth {depth:.2} ({ratio:.2} x d)"
        ));
        if depth > hole_ratio * diameter + 1e-9 {
            findings.push(format!(
                "hole d {diameter:.2} depth {depth:.2} = {ratio:.2} x d > {hole_ratio} at ({:.1}, {:.1}) -- Hint: shorten the hole, enlarge it, drill from both sides, or use the verified shop limit",
                hole.center.x(), hole.center.y(),
            ));
        }
    }
    if sampled {
        info.push(
            "curved profile exceeds the exact section budget; some axial levels were sampled"
                .into(),
        );
    }
    Ok((info, findings, !sampled))
}
