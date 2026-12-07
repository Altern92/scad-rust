use super::{cross, dot, norm, scale, sub};
use geo::{
    Area, BooleanOps, BoundingRect, Buffer, Contains, Coord, InteriorPoint, Intersects, Line,
    LineString, MultiPolygon, Point as GeoPoint, Polygon, SimplifyVwPreserve,
    line_intersection::{LineIntersection, line_intersection},
};
use scad_mesh::{Mesh, Point};

pub(super) struct LayerFailure {
    pub area: f64,
    pub height: f64,
    pub center: [f64; 2],
}

const SUPPORTED_OUTLINE_TOLERANCE_MM2: f64 = 1e-6;
const MAX_LAYERS: f64 = 50_000.0;

fn section_polygons(
    mesh: &Mesh,
    origin: Point,
    up: Point,
    x: Point,
    y: Point,
) -> MultiPolygon<f64> {
    let Some(section) = mesh.section(origin, up) else {
        return MultiPolygon(Vec::new());
    };
    let rings: Vec<_> = section
        .closed
        .into_iter()
        .filter(|ring| ring.len() >= 4)
        .map(|ring| {
            let exterior = ring
                .into_iter()
                .map(|point| Coord {
                    x: dot(point, x),
                    y: dot(point, y),
                })
                .collect::<Vec<_>>();
            Polygon::new(LineString::new(exterior), Vec::new())
        })
        .collect();
    let areas = rings.iter().map(Area::unsigned_area).collect::<Vec<_>>();
    let depths = rings
        .iter()
        .enumerate()
        .map(|(index, ring)| {
            let point = GeoPoint::from(ring.exterior().0[0]);
            rings
                .iter()
                .enumerate()
                .filter(|(other, shell)| areas[*other] > areas[index] && shell.contains(&point))
                .count()
        })
        .collect::<Vec<_>>();
    let polygons = rings
        .iter()
        .enumerate()
        .filter(|(index, _)| depths[*index] % 2 == 0 && areas[*index] > 0.0)
        .map(|(index, shell)| {
            let holes = rings
                .iter()
                .enumerate()
                .filter(|(other, ring)| {
                    depths[*other] == depths[index] + 1
                        && shell.contains(&GeoPoint::from(ring.exterior().0[0]))
                })
                .map(|(_, ring)| ring.exterior().clone())
                .collect();
            Polygon::new(shell.exterior().clone(), holes)
        })
        .collect();
    MultiPolygon(polygons)
}

fn hit_distance(
    edges: &[Line<f64>],
    point: GeoPoint<f64>,
    direction: [f64; 2],
    bridge_max_mm: f64,
) -> f64 {
    let [dx, dy] = direction;
    let [x, y] = [point.x(), point.y()];
    let ray = Line::new(
        point.0,
        Coord {
            x: x + dx * bridge_max_mm,
            y: y + dy * bridge_max_mm,
        },
    );
    let distance = |q: Coord<f64>| ((q.x - x) * dx + (q.y - y) * dy).max(0.0);
    edges
        .iter()
        .copied()
        .filter_map(|edge| match line_intersection(ray, edge) {
            Some(LineIntersection::SinglePoint { intersection, .. }) => {
                Some(distance(intersection))
            }
            Some(LineIntersection::Collinear { intersection }) => {
                Some(distance(intersection.start).min(distance(intersection.end)))
            }
            None => None,
        })
        .fold(f64::INFINITY, f64::min)
}

fn is_bridged(
    held: &MultiPolygon<f64>,
    edges: &[Line<f64>],
    point: GeoPoint<f64>,
    bridge_max_mm: f64,
) -> bool {
    if held.intersects(&point) {
        return true;
    }
    let [x, y] = [point.x(), point.y()];
    let nearby = edges
        .iter()
        .copied()
        .filter(|edge| {
            edge.start.x.min(edge.end.x) <= x + bridge_max_mm
                && edge.start.x.max(edge.end.x) >= x - bridge_max_mm
                && edge.start.y.min(edge.end.y) <= y + bridge_max_mm
                && edge.start.y.max(edge.end.y) >= y - bridge_max_mm
        })
        .collect::<Vec<_>>();
    (0..8).any(|axis| {
        let angle = std::f64::consts::PI * f64::from(axis) / 8.0;
        let (dy, dx) = angle.sin_cos();
        hit_distance(&nearby, point, [dx, dy], bridge_max_mm)
            + hit_distance(&nearby, point, [-dx, -dy], bridge_max_mm)
            <= bridge_max_mm
    })
}

fn unsupported_fraction(
    component: &Polygon<f64>,
    held: &MultiPolygon<f64>,
    edges: &[Line<f64>],
    area: f64,
    bridge_max_mm: f64,
) -> Option<(f64, GeoPoint<f64>)> {
    let representative = component.interior_point()?;
    let Some(held_bounds) = held.bounding_rect() else {
        return Some((1.0, representative));
    };
    // Two hits on opposite sides bound a bridged point on every coordinate axis.
    let can_bridge =
        |point| held_bounds.intersects(&point) && is_bridged(held, edges, point, bridge_max_mm);
    let bounds = component.exterior().0.iter().fold(
        [
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ],
        |[min_x, max_x, min_y, max_y], q| {
            [
                min_x.min(q.x),
                max_x.max(q.x),
                min_y.min(q.y),
                max_y.max(q.y),
            ]
        },
    );
    let [min_x, max_x, min_y, max_y] = bounds;
    let step = (area / 150.0).sqrt().max(0.3);
    let mut samples = 0;
    let mut unsupported = 0;
    let mut x = min_x + step / 2.0;
    while x < max_x {
        let mut y = min_y + step / 2.0;
        while y < max_y {
            let point = GeoPoint::new(x, y);
            if component.contains(&point) {
                samples += 1;
                unsupported += usize::from(!can_bridge(point));
            }
            y += step;
        }
        x += step;
    }
    let fraction = if samples == 0 {
        if can_bridge(representative) { 0.0 } else { 1.0 }
    } else {
        unsupported as f64 / samples as f64
    };
    Some((fraction, representative))
}

#[allow(clippy::cast_possible_truncation, clippy::float_cmp)]
pub(super) fn analyze(
    mesh: &Mesh,
    up: Point,
    overhang_deg: f64,
    layer: f64,
    bridge_max_mm: f64,
    min_region_mm2: f64,
) -> Result<Option<LayerFailure>, String> {
    let cross_axis = if up[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = sub(cross_axis, scale(up, dot(cross_axis, up)));
    let x = scale(x, 1.0 / norm(x));
    let y = cross(up, x);
    let [lo, hi] =
        mesh.vertices
            .iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], &point| {
                let h = dot(point, up);
                [lo.min(h), hi.max(h)]
            });
    let count = ((hi - lo - layer * 0.5) / layer).ceil();
    if count < 2.0 {
        return Ok(None);
    }
    if !count.is_finite() || lo + layer == lo {
        return Err("layer height is below mesh coordinate precision".into());
    }
    // Each layer is a polygon boolean; an absurd count would run for hours instead of answering.
    if count > MAX_LAYERS {
        return Err(format!(
            "{count} layers exceed the {MAX_LAYERS} layer budget (raise --layer)"
        ));
    }
    let grow = layer * overhang_deg.to_radians().tan();
    if !grow.is_finite() {
        return Err("non-finite support offset".into());
    }
    let mut supported = MultiPolygon(Vec::new());
    let mut worst: Option<LayerFailure> = None;
    for index in 0..count as usize {
        let height = lo + (index as f64 + 0.5) * layer;
        let part = section_polygons(mesh, scale(up, height), up, x, y);
        if index == 0 || part.0.is_empty() {
            supported = part;
            continue;
        }
        if grow >= 0.0 && part == supported {
            continue;
        }
        let held = part.intersection(&supported.buffer(grow));
        let rest = part.difference(&held);
        if rest.0.is_empty() {
            supported = held.simplify_vw_preserve(SUPPORTED_OUTLINE_TOLERANCE_MM2);
            continue;
        }
        let bridge_support = held.buffer(0.01);
        let bridge_edges = bridge_support
            .0
            .iter()
            .flat_map(|poly| std::iter::once(poly.exterior()).chain(poly.interiors()))
            .flat_map(LineString::lines)
            .collect::<Vec<_>>();
        let mut next = held;
        let mut free_area = 0.0;
        let mut center = None;
        for component in rest.0 {
            let area = component.unsigned_area();
            if area < 1e-6 {
                continue;
            }
            let Some((fraction, representative)) = unsupported_fraction(
                &component,
                &bridge_support,
                &bridge_edges,
                area,
                bridge_max_mm,
            ) else {
                continue;
            };
            if fraction == 0.0 {
                next = next.union(&MultiPolygon(vec![component]));
            } else {
                free_area += area * fraction;
                center.get_or_insert([representative.x(), representative.y()]);
            }
        }
        if free_area >= min_region_mm2
            && worst
                .as_ref()
                .is_none_or(|current| free_area > current.area)
            && let Some(center) = center
        {
            worst = Some(LayerFailure {
                area: free_area,
                height,
                center,
            });
        }
        // The next layer buffers this outline again. Remove sub-resolution
        // corners so repeated buffers cannot keep subdividing the same arcs.
        supported = next.simplify_vw_preserve(SUPPORTED_OUTLINE_TOLERANCE_MM2);
    }
    Ok(worst)
}
