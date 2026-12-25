//! Round-fit measurement, verified ISO 286 classes, and undeclared proximity.
use crate::{check_features::containing_contour, fit_limits};
use scad_core::model::ResolveError;
pub(crate) use scad_core::record::push as push_record;
use scad_core::record::{
    Bound, EvidenceClass, Geometry, Interval, Judged, Parametric, Record, Sense, Source, judge,
};
use scad_core::{ExitMap, Outcome, Verdict, formula};
use scad_geom2d::Ring;
use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose},
    sampling::sample_surface_seed_zero,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("no-positioned", 2), ("none", 2), ("gauge", 5)],
};
const RAYS: usize = 24;
const SEAT_STEP: f64 = 0.1;
const SEAT_LIMIT: f64 = 200.0;

struct Part {
    mesh: std::rc::Rc<Mesh>,
    query: std::rc::Rc<QueryMesh>,
    /// Project-relative STL path and its sha256 (hashed once, only for parts in a fit).
    path: String,
    sha256: Option<String>,
}

/// What a fit record is derived from besides the two meshes.
struct RecordContext<'a> {
    requirement: Option<Source>,
    records: &'a mut Vec<Value>,
    project: &'a Path,
    model: &'a scad_core::model::Model,
}

fn sourced_verdict(verdict: Judged, requirement: Option<&Source>) -> Judged {
    if verdict == Judged::Pass
        && requirement
            .and_then(|source| source.sha256.as_ref())
            .is_none()
    {
        Judged::Inconclusive
    } else {
        verdict
    }
}

/// Diagnostic only (NEXT.md [G] Parametric diagnostics): a fit's declared `"param"` and the
/// parts that depend on it (dependencies::affected over params.scad and parts/*.scad). A declared
/// `"gain"` is an ESTIMATED diagnostic. Without one, a failing fit can be probed by a
/// bounded scratch re-render. Neither diagnostic changes a verdict.
fn parametric(
    fit: &Value,
    ctx: &RecordContext,
    clearance: Option<(f64, f64, f64)>,
    measured_gain: Option<(f64, f64, f64, f64, Vec<Geometry>)>,
    measure_requested: bool,
) -> Option<Parametric> {
    let name = fit.get("param")?.as_str().filter(|name| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })?;
    let sources: Vec<PathBuf> = std::iter::once(ctx.project.join("params.scad"))
        .chain(ctx.model.parts.iter().map(|part| part.scad.clone()))
        .filter(|path| path.is_file())
        .collect();
    let parts_dir = ctx.project.join("parts");
    let stems: BTreeSet<String> = sources
        .iter()
        .filter_map(|scad| crate::dependencies::affected(scad, name, Some(&parts_dir)))
        .flatten()
        .collect();
    let dependent_parts = stems
        .iter()
        .filter_map(|stem| ctx.model.resolve_part(stem).ok())
        .map(|part| part.id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let texts: Vec<String> = sources
        .iter()
        .filter_map(|path| fs::read_to_string(path).ok())
        .collect();
    let value = texts
        .split_first()
        .and_then(|(first, rest)| crate::check_sensitivity::value_of(name, first, rest));
    let gain = fit
        .get("gain")
        .and_then(|v| scad_core::num::finite(v, "gain").ok())
        .filter(|gain| gain.is_finite() && *gain != 0.0);
    // |C + gain * (p - value) - want| <= tol, solved for p.
    let measured_attempted = measured_gain.is_some();
    let measured_controls = measured_gain
        .as_ref()
        .is_some_and(|(g, delta, width, _, _)| {
            g.is_finite() && delta.is_finite() && *delta > 0.0 && g.abs() >= width / delta
        });
    let measured_gain = measured_gain.as_ref().filter(|(g, delta, width, _, _)| {
        g.is_finite() && delta.is_finite() && *delta > 0.0 && g.abs() >= width / delta
    });
    let chosen_gain = gain
        .map(|g| (g, "declared"))
        .or_else(|| measured_gain.map(|(g, _, _, _, _)| (*g, "measured")));
    let mut next_render = None;
    let allowed = match (clearance, value, chosen_gain) {
        (Some((c, want, tol)), Some(value), Some(gain)) => {
            let c = if gain.1 == "measured" {
                measured_gain?.3
            } else {
                c
            };
            let a = value + (want - tol - c) / gain.0;
            let b = value + (want + tol - c) / gain.0;
            let (lo, hi) = (a.min(b), a.max(b));
            if gain.1 == "measured" {
                let delta = measured_gain?.1;
                let bound = (value - delta, value + 2.0 * delta);
                if hi < bound.0 {
                    next_render = Some(bound.0);
                    None
                } else if lo > bound.1 {
                    next_render = Some(bound.1);
                    None
                } else {
                    if lo < bound.0 {
                        next_render = Some(bound.0);
                    } else if hi > bound.1 {
                        next_render = Some(bound.1);
                    }
                    Some((lo.max(bound.0), hi.min(bound.1)))
                }
            } else {
                Some((lo, hi))
            }
        }
        _ => None,
    };
    Some(Parametric {
        parameter: name.to_owned(),
        value,
        allowed,
        dependent_parts,
        declared_by: ctx
            .requirement
            .as_ref()
            .map_or_else(|| "joints.json".to_owned(), |source| source.name.clone()),
        gain_source: chosen_gain
            .filter(|(_, source)| *source == "measured")
            .map(|(_, source)| source.to_owned()),
        next_render,
        diagnostic: if measure_requested {
            Some(if measured_controls {
                next_render.map_or_else(
                    || "measured gain from a bounded re-render".to_owned(),
                    |next| format!("measured gain; render {name}={next:.6} next"),
                )
            } else if measured_attempted {
                "parameter does not control this fit at the measured interval".to_owned()
            } else {
                "gain not measured (OpenSCAD unavailable, render failed, or parameter owner ambiguous)".to_owned()
            })
        } else {
            None
        },
        gain: if chosen_gain.is_some_and(|(_, source)| source == "measured") {
            measured_gain.map(|(g, _, _, _, _)| *g)
        } else {
            None
        },
        delta: if chosen_gain.is_some_and(|(_, source)| source == "measured") {
            measured_gain.map(|(_, d, _, _, _)| *d)
        } else {
            None
        },
    })
}

#[allow(clippy::too_many_arguments)]
fn rerender_gain(
    fit: &Value,
    ctx: &RecordContext,
    pn: &str,
    hn: &str,
    peg: &Part,
    hole: &Part,
    centre: Point,
    axis: Point,
    clearance_now: f64,
    interval_width: f64,
) -> Option<(f64, f64, f64, f64, Vec<Geometry>)> {
    if fit.get("gain").is_some() {
        return None;
    }
    let parameter = fit.get("param")?.as_str()?;
    if !parameter
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        || !parameter
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let sources: Vec<PathBuf> = std::iter::once(ctx.project.join("params.scad"))
        .chain(ctx.model.parts.iter().map(|p| p.scad.clone()))
        .filter(|p| p.is_file())
        .collect();
    let first = sources.first().and_then(|p| fs::read_to_string(p).ok())?;
    let rest = sources
        .iter()
        .skip(1)
        .filter_map(|p| fs::read_to_string(p).ok())
        .collect::<Vec<_>>();
    let value = crate::check_sensitivity::value_of(parameter, &first, &rest)?;
    let delta = (value.abs() * 0.1).max(0.1);
    // Find which fit members depend on the parameter and re-render only those members. The
    // unchanged member stays the exact mesh used for the original clearance measurement.
    let parts_dir = ctx.project.join("parts");
    let mut owners = BTreeSet::new();
    for source in std::iter::once(ctx.project.join("params.scad"))
        .chain(ctx.model.parts.iter().map(|part| part.scad.clone()))
        .filter(|source| source.is_file())
    {
        if let Some(affected) = crate::dependencies::affected(&source, parameter, Some(&parts_dir))
        {
            owners.extend(affected);
        }
    }
    let mut owners: BTreeSet<String> = [pn, hn]
        .into_iter()
        .filter(|part| owners.contains(*part))
        .map(str::to_owned)
        .collect();
    if owners.is_empty() {
        owners.extend([pn.to_owned(), hn.to_owned()]);
    }
    let scratch = crate::scad_render::Scratch::new_under_project_build(ctx.project).ok()?;
    let mut geometries = Vec::new();
    // Both clearances come from fresh renders made the same way: the existing STL may differ
    // from a re-render at the same value ($fn, renderer), which would pollute the gain.
    let mut clearance_at = |at: f64, tag: &str| -> Option<f64> {
        let mut changed_peg = None;
        let mut changed_hole = None;
        for owner in &owners {
            let out = scratch.join(format!("{owner}-{tag}.stl"));
            if !crate::validate::render_positioned_part(ctx.project, owner, parameter, at, &out) {
                return None;
            }
            geometries.push(Geometry {
                path: out.to_string_lossy().into_owned(),
                sha256: crate::validate::hash(&out),
                repaired: false,
            });
            let mesh = scad_mesh::load(&out).ok()?;
            let rendered = Part {
                query: std::rc::Rc::new(QueryMesh::new(&mesh).ok()?),
                mesh: std::rc::Rc::new(mesh),
                path: out.to_string_lossy().into_owned(),
                sha256: None,
            };
            match owner.as_str() {
                name if name == pn => changed_peg = Some(rendered),
                name if name == hn => changed_hole = Some(rendered),
                _ => {}
            }
        }
        let pd =
            section_dia(changed_peg.as_ref().unwrap_or(peg), centre, axis, Side::Peg).ok()??;
        let hd = section_dia(
            changed_hole.as_ref().unwrap_or(hole),
            centre,
            axis,
            Side::Hole,
        )
        .ok()??;
        Some(hd - pd)
    };
    let c0 = clearance_at(value, "base")?;
    let c1 = clearance_at(value + delta, "delta")?;
    let result = (
        (c1 - c0) / delta,
        delta,
        interval_width,
        clearance_now,
        geometries,
    );
    scratch.keep();
    Some(result)
}

fn fit_record(
    peg: &Part,
    hole: &Part,
    pn: &str,
    hn: &str,
    judged: Judged,
    class: EvidenceClass,
    ctx: &RecordContext,
) -> Record {
    let mut record = Record::new(
        crate::model::fits_record_id(pn, hn),
        "fits",
        env!("CARGO_PKG_VERSION"),
        judged,
        class,
    );
    record.verdict = sourced_verdict(judged, ctx.requirement.as_ref());
    record.assumptions = vec!["rigid bodies".into(), "nominal temperature".into()];
    record.derived_from.geometry = [hole, peg]
        .iter()
        .map(|part| Geometry {
            path: part.path.clone(),
            sha256: part.sha256.clone(),
            repaired: false,
        })
        .collect();
    record.derived_from.solver = Some("scad-mesh section".into());
    record.derived_from.requirement_source = ctx.requirement.clone();
    record
}

#[derive(Clone, Copy, Debug)]
pub struct FitOptions {
    pub tolerance: f64,
    pub measurement_tolerance: f64,
    pub near_distance: f64,
    pub minimum_area: f64,
    pub strict: bool,
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new())
        .with_stderr(vec![format!("ERROR: {message}")])
}
fn skip(message: String) -> Outcome {
    Outcome::new(Verdict::NotApplicable("none".into()), vec![message])
}
fn num(value: &Value) -> Option<f64> {
    scad_core::num::finite(value, "").ok()
}
fn vec3(value: &Value, name: &str) -> Result<Point, String> {
    let values = value
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| format!("{name} must be a three-number vector"))?;
    let point = [
        num(&values[0]).ok_or_else(|| format!("{name} must contain finite numbers"))?,
        num(&values[1]).ok_or_else(|| format!("{name} must contain finite numbers"))?,
        num(&values[2]).ok_or_else(|| format!("{name} must contain finite numbers"))?,
    ];
    Ok(point)
}
fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Point, k: f64) -> Point {
    a.map(|v| v * k)
}
fn norm(a: Point) -> f64 {
    a.iter().map(|v| v * v).sum::<f64>().sqrt()
}
fn unit(a: Point) -> Option<Point> {
    let n = norm(a);
    (n.is_finite() && n > 0.0).then(|| scale(a, 1.0 / n))
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn bounds(mesh: &Mesh) -> Option<[Point; 2]> {
    mesh.metrics().bounds
}
fn axis(mesh: &Mesh) -> Result<Point, String> {
    let [lo, hi] = bounds(mesh).ok_or("mesh has no bounds")?;
    let size = sub(hi, lo);
    let i = (0..3)
        .max_by(|a, b| size[*a].total_cmp(&size[*b]))
        .unwrap_or(2);
    let mut result = [0.0; 3];
    result[i] = 1.0;
    Ok(result)
}
fn section_centre(mesh: &Mesh, at: Point, ax: Point) -> Option<Point> {
    let section = mesh.section(at, ax)?;
    let points = section
        .closed
        .iter()
        .chain(&section.open)
        .flatten()
        .copied()
        .collect::<Vec<_>>();
    if points.is_empty() {
        return None;
    }
    let mut lo = points[0];
    let mut hi = points[0];
    for p in points.iter().skip(1) {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    Some(scale(add(lo, hi), 0.5))
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Hole,
    Peg,
}

fn section_dia(part: &Part, c: Point, ax: Point, side: Side) -> Result<Option<f64>, String> {
    Ok(section_radii(part, c, ax, side)?.map(|distances| {
        let mid = distances.len() / 2;
        let median = if distances.len() % 2 == 0 {
            (distances[mid - 1] + distances[mid]) / 2.0
        } else {
            distances[mid]
        };
        2.0 * median
    }))
}

/// Across-corners minus across-flats spread of the section diameter: twice the range of the
/// ray radii. An empirical estimate, not a proven bound (P64).
fn section_spread(part: &Part, c: Point, ax: Point, side: Side) -> Option<f64> {
    let radii = section_radii(part, c, ax, side).ok().flatten()?;
    Some(2.0 * (radii.last()? - radii.first()?))
}
/// Sorted wall radii of RAYS radial rays, or None when fewer than 3/4 hit. A hole is measured
/// from its centre; a peg with a bore from outside, so its bore is never taken for its diameter.
fn section_radii(part: &Part, c: Point, ax: Point, side: Side) -> Result<Option<Vec<f64>>, String> {
    let inward = side == Side::Peg && cavity_at(&part.mesh, c, ax).is_ok();
    let ax = unit(ax).ok_or("axis must be nonzero")?;
    let guide = if ax[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(cross(ax, guide)).ok_or("cannot construct radial section basis")?;
    let v = cross(ax, u);
    let b = bounds(&part.mesh).ok_or("mesh has no bounds")?;
    let reach = norm(sub(b[1], b[0])) * 2.0 + 1.0;
    let pose = QueryPose::identity();
    let mut distances = Vec::new();
    for i in 0..RAYS {
        let angle = (i as f64) * std::f64::consts::TAU / (RAYS as f64) + 0.1;
        let direction = add(scale(u, angle.cos()), scale(v, angle.sin()));
        let (origin, direction) = if inward {
            (add(c, scale(direction, reach)), scale(direction, -1.0))
        } else {
            (c, direction)
        };
        if let Some(hit) = part
            .query
            .cast_ray(&pose, origin, direction, reach)
            .map_err(|e| e.to_string())?
        {
            distances.push(if inward {
                reach - hit.distance
            } else {
                hit.distance
            });
        }
    }
    if distances.len() < (RAYS * 3) / 4 {
        return Ok(None);
    }
    distances.sort_by(f64::total_cmp);
    Ok(Some(distances))
}

fn require_cavity(rings: &[Ring], probe: [f64; 2]) -> Result<(), &'static str> {
    if rings.is_empty() {
        return Err("the section produced no closed contours");
    }
    let (_, depth) = containing_contour(rings, probe)?;
    if depth % 2 == 0 {
        return Err(
            "the contour around that point is material (a pin or boss outline), not a cavity -- no hole there",
        );
    }
    Ok(())
}

/// Return whether `point` lies in an odd-parity contour of the section.
/// Even parity is material (for example, the center of a solid cylinder).
fn cavity_at(mesh: &Mesh, point: Point, axis: Point) -> Result<(), &'static str> {
    let axis = unit(axis).ok_or("invalid cutting plane normal")?;
    let guide = if axis[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(cross(axis, guide)).ok_or("could not flatten the section")?;
    let v = cross(axis, u);
    let section = mesh
        .section(point, axis)
        .ok_or("the cutting plane does not intersect the mesh")?;
    let rings = section
        .closed
        .into_iter()
        .filter_map(|path| {
            Ring::new(
                path.into_iter()
                    .map(|p| {
                        [
                            (p[0] - point[0]) * u[0]
                                + (p[1] - point[1]) * u[1]
                                + (p[2] - point[2]) * u[2],
                            (p[0] - point[0]) * v[0]
                                + (p[1] - point[1]) * v[1]
                                + (p[2] - point[2]) * v[2],
                        ]
                    })
                    .collect(),
            )
        })
        .collect::<Vec<_>>();
    let probe = [0.0, 0.0];
    require_cavity(&rings, probe)
}

// Deterministic area-weighted triangle sampling. The seed is fixed per mesh and
// the BVH handles each nearest-surface query without scanning all faces.
fn closest(part: &Part, point: Point) -> Result<(Point, f64), String> {
    let value = part
        .query
        .closest_point(&QueryPose::identity(), point, false, None)
        .map_err(|e| e.to_string())?
        .ok_or("closest-point query returned no result")?;
    Ok((value.point, norm(sub(value.point, point))))
}
fn closest_pair(peg: &Part, hole: &Part) -> Result<Point, String> {
    let sampled = sample_surface_seed_zero(&peg.mesh, 3000);
    if sampled.is_empty() {
        return Err("peg has no sampleable surface".into());
    }
    let mut best = None;
    for point in sampled {
        let (projected, distance) = closest(hole, point)?;
        if best.is_none_or(|(_, d)| distance < d) {
            best = Some((point, distance));
            let _ = projected;
        }
    }
    best.map(|(point, _)| point)
        .ok_or_else(|| "peg has no sampleable surface".into())
}
#[allow(clippy::cast_possible_truncation)]
fn area_near(a: &Part, b: &Part, d: f64) -> Result<f64, String> {
    let area = a.mesh.metrics().area;
    let n = ((area / 0.1) as usize).clamp(500, 30000);
    let _box_a = bounds(&a.mesh).ok_or("mesh has no bounds")?;
    let box_b = bounds(&b.mesh).ok_or("mesh has no bounds")?;
    let points = sample_surface_seed_zero(&a.mesh, n);
    if points.len() != n {
        return Err("mesh has no sampleable surface".into());
    }
    let mut near = 0usize;
    for p in points {
        if (0..3).any(|i| p[i] < box_b[0][i] - d || p[i] > box_b[1][i] + d) {
            continue;
        }
        if closest(b, p)?.1 < d {
            near += 1;
        }
    }
    Ok(area * (near as f64) / (n as f64))
}
fn fmt_axis(axis: Point) -> String {
    format!("[{:?}, {:?}, {:?}]", axis[0], axis[1], axis[2])
}
fn iso_range(class: &str, nominal: f64) -> Result<(f64, f64), String> {
    let (low, high) = fit_limits::deviations(class, nominal)?;
    Ok((nominal + low, nominal + high))
}
fn seat_extent(hole: &Part, cen: Point, axis: Point, diameter: f64) -> Result<(f64, f64), String> {
    let mut ends = [0.0; 2];
    for (index, sign) in [-1.0, 1.0].into_iter().enumerate() {
        let mut t = SEAT_STEP;
        while t < SEAT_LIMIT {
            let at = add(cen, scale(axis, sign * t));
            // The oracle accepts triangles hit along the opening's boundary
            // despite rounding in the step accumulator. Resolve a missed ray
            // there by moving its origin a numerical tolerance toward the seat.
            let d = match section_dia(hole, at, axis, Side::Hole)? {
                value @ Some(_) => value,
                None => section_dia(hole, add(at, scale(axis, -sign * 1.0e-8)), axis, Side::Hole)?,
            };
            if d.is_none_or(|diameter_at_step| (diameter_at_step - diameter).abs() > 0.1) {
                break;
            }
            t += SEAT_STEP;
        }
        ends[index] = sign * (t - SEAT_STEP);
    }
    Ok((ends[0], ends[1]))
}
fn relative(project: &Path, path: &Path) -> String {
    path.strip_prefix(project)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}
fn display_value(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
fn parse_contacts(value: Value, path: &Path) -> Result<Vec<Value>, String> {
    let contacts = if let Some(obj) = value.as_object() {
        obj.get("contacts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    } else if let Some(array) = value.as_array() {
        array.clone()
    } else {
        return Err(format!(
            "{}: expected an object or contact array",
            path.display()
        ));
    };
    if contacts.iter().any(|contact| {
        contact.is_object() && contact.get("fit").is_some() && contact.get("pair").is_none()
    }) {
        return Err(format!(
            "{}: a contact with fit must declare pair",
            path.display()
        ));
    }
    Ok(contacts
        .into_iter()
        .filter(|c| c.is_object() && c.get("pair").is_some())
        .collect())
}

#[allow(clippy::too_many_arguments)]
fn measure_fit(
    fit: &Value,
    peg: &Part,
    hole: &Part,
    pn: &str,
    hn: &str,
    options: &FitOptions,
    joints: &Path,
    ctx: &mut RecordContext,
) -> Result<(Vec<String>, Vec<String>), String> {
    let mut fails = Vec::new();
    let mut oks = Vec::new();
    let at = match fit.get("at") {
        Some(v) => {
            vec3(v, "at").map_err(|e| format!("{}: fit {pn}/{hn}: {e}", joints.display()))?
        }
        None => closest_pair(peg, hole).map_err(|e| format!("fits, cannot measure: {e}"))?,
    };
    let ax = if let Some(v) = fit.get("axis") {
        let v = vec3(v, "axis").map_err(|e| format!("{}: fit {pn}/{hn}: {e}", joints.display()))?;
        unit(v)
            .ok_or_else(|| format!("{}: fit {pn}/{hn}: axis must be nonzero", joints.display()))?
    } else {
        axis(&peg.mesh).map_err(|e| format!("fits, cannot measure: {e}"))?
    };
    let allow_shift = fit.get("at").is_none();
    let mut measurement = None;
    for offset in (0..=10).flat_map(|step| {
        if step == 0 {
            vec![0.0]
        } else {
            vec![step as f64 * 0.1, -(step as f64) * 0.1]
        }
    }) {
        if offset != 0.0 && !allow_shift {
            continue;
        }
        let sample_at = add(at, scale(ax, offset));
        let cen = section_centre(&peg.mesh, sample_at, ax);
        if let Some(c) = cen
            && let Err(reason) = cavity_at(&hole.mesh, c, ax)
        {
            fails.push(format!("fit {pn} in {hn} at ({:.1}, {:.1}, {:.1}): {hn} at the peg's axis: {reason} -- Hint: cut the hole into {hn} (difference()), or fix \"hole\"/\"at\" in the fit in joints.json", at[0], at[1], at[2]));
            return Ok((fails, oks));
        }
        let pd = if let Some(c) = cen {
            section_dia(peg, c, ax, Side::Peg)
        } else {
            Ok(None)
        }
        .map_err(|e| format!("fits, cannot measure: {e}"))?;
        let hd = if let Some(c) = cen {
            section_dia(hole, c, ax, Side::Hole)
        } else {
            Ok(None)
        }
        .map_err(|e| format!("fits, cannot measure: {e}"))?;
        if pd.is_some() && hd.is_some() {
            measurement = Some((cen, pd, hd));
            break;
        }
    }
    let (cen, pd, hd) = measurement.unwrap_or((None, None, None));
    let tag = format!(
        "fit {pn} in {hn} at ({:.1}, {:.1}, {:.1})",
        at[0], at[1], at[2]
    );
    let (Some(pd), Some(hd)) = (pd, hd) else {
        let missing = if pd.is_none() { "peg" } else { "hole" };
        fails.push(format!("{tag}: cannot measure Ø ({missing} section has no closed wall along axis {}); give \"axis\" and \"at\" -- Hint: add \"axis\" and \"at\" to the fit in joints.json",fmt_axis(ax)));
        return Ok((fails, oks));
    };
    if let Some(value) = fit.get("seat_depth_mm") {
        let want = num(value).ok_or_else(|| {
            format!(
                "{}: fit {pn}/{hn}: seat_depth_mm must be a number",
                joints.display()
            )
        })?;
        if want <= 0.0 {
            return Err(format!(
                "{}: fit {pn}/{hn}: seat_depth_mm must be positive and finite",
                joints.display()
            ));
        }
        let (lo, hi) = seat_extent(hole, cen.unwrap_or(at), ax, hd)
            .map_err(|e| format!("fits, cannot measure: {e}"))?;
        let seat = hi - lo;
        if seat < want - 0.15 {
            fails.push(format!("{tag}: seat {seat:.1} mm < seat_depth_mm {want} (bore Ø{hd:.3} along {}) -- Hint: deepen the bore to the part's width, or move the shoulder",fmt_axis(ax)));
        } else {
            let depth = seat.min(want);
            let gauge_offset = (-depth / 2.0).max(lo).min(hi - depth);
            let gauge_start = add(cen.unwrap_or(at), scale(ax, gauge_offset));
            if !hole.mesh.topology().is_watertight {
                return Err(format!(
                    "INCONCLUSIVE: {tag}: cannot measure seat gauge on a non-watertight mesh"
                ));
            }
            let intrusion = crate::bore_reachability::gauge_intrusion_volume(
                &hole.mesh,
                gauge_start,
                ax,
                depth,
                (hd - 0.1) / 2.0,
            )
            .map_err(|error| format!("INCONCLUSIVE: {tag}: cannot measure seat gauge: {error}"))?;
            if let Some(volume) = intrusion {
                let volume = crate::scad_render::significant(volume, 6);
                fails.push(format!("{tag}: seat gauge intersects {volume} mm^3 of material in {hn} over {depth} mm -- Hint: remove the obstruction inside the bearing seat"));
                return Ok((fails, oks));
            }
            oks.push(format!("{tag}: seat {seat:.1} mm >= seat_depth_mm {want}"));
        }
    }
    if let Some(iso) = fit.get("iso286").and_then(Value::as_str) {
        let meas_tol = options.measurement_tolerance;
        let (hc,pc)=iso.split_once('/').ok_or_else(||format!("{}: fit {pn}/{hn}: not enough values to unpack (expected 2, got 1) (supported: H7, H8, g6, h6, k6, p6, H9, H11, c11, d9, f7, n6, s6, u6; nominal_mm required)",joints.display()))?;
        let nom=num(&fit["nominal_mm"]).ok_or_else(||format!("{}: fit {pn}/{hn}: 'nominal_mm' (supported: H7, H8, g6, h6, k6, p6, H9, H11, c11, d9, f7, n6, s6, u6; nominal_mm required)",joints.display()))?;
        let (hl0,hl1)=iso_range(hc,nom).map_err(|e|format!("{}: fit {pn}/{hn}: {e} (supported: H7, H8, g6, h6, k6, p6, H9, H11, c11, d9, f7, n6, s6, u6; nominal_mm required)",joints.display()))?;
        let (pl0,pl1)=iso_range(pc,nom).map_err(|e|format!("{}: fit {pn}/{hn}: {e} (supported: H7, H8, g6, h6, k6, p6, H9, H11, c11, d9, f7, n6, s6, u6; nominal_mm required)",joints.display()))?;
        let mut bad = Vec::new();
        if !(hl0 - options.measurement_tolerance..=hl1 + options.measurement_tolerance)
            .contains(&hd)
        {
            bad.push(format!("hole {hn} Ø{hd:.3} mm outside {hc} [{hl0:.3}, {hl1:.3}] mm -- Hint: resize the hole to the class limits"));
        }
        if !(pl0 - options.measurement_tolerance..=pl1 + options.measurement_tolerance)
            .contains(&pd)
        {
            bad.push(format!("peg {pn} Ø{pd:.3} mm outside {pc} [{pl0:.3}, {pl1:.3}] mm -- Hint: resize the peg to the class limits"));
        }
        if hl0 - pl1 >= 0.0 && hd - pd < 0.0 {
            bad.push(format!("interference: hole Ø{hd:.3} < peg Ø{pd:.3} ({:+.3} mm) in clearance fit {iso}; --meas-tol {meas_tol} mm is a mesh-noise allowance on each class limit only -- Hint: enlarge the hole or shrink the peg to clear",hd-pd));
        }
        // P64: --meas-tol is an empirical allowance, so it cannot support a PASS. A diameter
        // outside its class but within the allowance is INCONCLUSIVE.
        let band = [
            ("hole", hn, hc, hd, hl0, hl1),
            ("peg", pn, pc, pd, pl0, pl1),
        ]
        .into_iter()
        .filter(|(_, _, _, d, lo, hi)| !(*lo..=*hi).contains(d))
        .collect::<Vec<_>>();
        let judged = if !bad.is_empty() {
            Judged::Fail
        } else if band.is_empty() {
            Judged::Pass
        } else {
            Judged::Inconclusive
        };
        let mut record = fit_record(peg, hole, pn, hn, judged, EvidenceClass::Measured, ctx);
        record.formulas = vec![formula::TOL_001, formula::TOL_002];
        if judged != Judged::Pass {
            record.parametric = parametric(fit, ctx, None, None, false);
        }
        if let Some((_, _, _, d, lo, hi)) = band.first().filter(|_| bad.is_empty()) {
            let (limit, sense) = if d < lo {
                (*lo, Sense::AtLeast)
            } else {
                (*hi, Sense::AtMost)
            };
            record.measured = Some(scad_core::record::Measured {
                value: *d,
                unit: "mm".into(),
                uncertainty: Some(Interval {
                    lo: d - meas_tol,
                    hi: d + meas_tol,
                    bound: Bound::Empirical,
                    basis: "--meas-tol mesh-noise allowance".into(),
                }),
                limit,
                sense,
            });
        }
        push_record(&record, ctx.records)?;
        if judged == Judged::Inconclusive {
            let what = band
                .iter()
                .map(|(who, name, class, d, lo, hi)| format!("{who} {name} Ø{d:.3} mm is outside {class} [{lo:.3}, {hi:.3}] mm by less than --meas-tol {meas_tol} mm"))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(format!(
                "INCONCLUSIVE: {tag}: {what}; --meas-tol is an empirical mesh-noise allowance and cannot support a PASS -- Hint: render the round parts finer ($fn) or move the diameter inside the class limits, then recheck"
            ));
        }
        if bad.is_empty() {
            oks.push(format!("{tag}: {iso} @ {nom} mm, hole Ø{hd:.3}, peg Ø{pd:.3} (limits widened by --meas-tol {meas_tol} mm, a mesh-noise allowance)"));
        } else {
            fails.push(format!("{tag}: {}", bad.join("; ")));
        }
    } else {
        let c = hd - pd;
        let want = num(&fit["clearance_mm"]).ok_or_else(|| {
            format!(
                "{}: fit {pn}/{hn}: clearance_mm must be a finite number",
                joints.display()
            )
        })?;
        let tol = options.tolerance;
        // TOL-004 clearance C = D - d; NUM-001 facet error as a proven interval when both
        // sections are regular polygons; NUM-007 verdict (a straddle is INCONCLUSIVE).
        let error = (c - want).abs();
        let mut uncertainty = None;
        let normal_axis = ax.iter().position(|value| value.abs() > 0.999);
        if let Some(normal_axis) = normal_axis {
            let hole_facets =
                crate::check_features::regular_section_facets(&hole.mesh, at, normal_axis);
            let peg_facets =
                crate::check_features::regular_section_facets(&peg.mesh, at, normal_axis);
            if hole_facets >= 8 && peg_facets >= 8 {
                let u = crate::check_features::facet_delta(hd, hole_facets)
                    + crate::check_features::facet_delta(pd, peg_facets);
                uncertainty = Some(Interval {
                    lo: error - u,
                    hi: error + u,
                    bound: Bound::Proven,
                    basis: format!(
                        "NUM-001 facet error: hole {hole_facets}, peg {peg_facets} facets"
                    ),
                });
            }
        }
        let mut spread = None;
        if uncertainty.is_none() {
            // P64: no proven facet bound, so use the across-corners minus across-flats
            // spread of both sections as an empirical interval.
            let centre = cen.unwrap_or(at);
            if let (Some(hole_spread), Some(peg_spread)) = (
                section_spread(hole, centre, ax, Side::Hole),
                section_spread(peg, centre, ax, Side::Peg),
            ) {
                let u = hole_spread + peg_spread;
                spread = Some(u);
                uncertainty = Some(Interval {
                    lo: error - u,
                    hi: error + u,
                    bound: Bound::Empirical,
                    basis: "across-corners minus across-flats section spread".into(),
                });
            }
        }
        let point = Interval {
            lo: error,
            hi: error,
            bound: Bound::Empirical,
            basis: String::new(),
        };
        let mut judged = judge(uncertainty.as_ref().unwrap_or(&point), tol, Sense::AtMost);
        // An empirical interval may block a PASS but never lift a FAIL.
        if spread.is_some() && judged == Judged::Inconclusive && error > tol {
            judged = Judged::Fail;
        }
        let class = uncertainty
            .as_ref()
            .map_or(EvidenceClass::Measured, Interval::evidence_class);
        let mut record = fit_record(peg, hole, pn, hn, judged, class, ctx);
        record.formulas = vec![formula::TOL_004, formula::NUM_001, formula::NUM_007];
        if judged != Judged::Pass {
            let measured_gain = if judged == Judged::Fail {
                cen.and_then(|centre| {
                    rerender_gain(
                        fit,
                        ctx,
                        pn,
                        hn,
                        peg,
                        hole,
                        centre,
                        ax,
                        c,
                        uncertainty.as_ref().map_or(0.0, |u| (u.hi - u.lo).abs()),
                    )
                })
            } else {
                None
            };
            if let Some((_, _, _, _, geometry)) = &measured_gain {
                record.derived_from.geometry.extend(geometry.clone());
            }
            record.parametric = parametric(
                fit,
                ctx,
                Some((c, want, tol)),
                measured_gain,
                judged == Judged::Fail && fit.get("gain").is_none(),
            );
        }
        record.measured = Some(scad_core::record::Measured {
            value: error,
            unit: "mm".into(),
            uncertainty,
            limit: tol,
            sense: Sense::AtMost,
        });
        if judged == Judged::Inconclusive {
            // Even at an exact nominal boundary, recommend a finite
            // refinement target equal to 5% of the declared budget.
            let each = (tol * 0.05 / 2.0).max(f64::EPSILON);
            let fn_hole = crate::check_features::required_fn(hd, each);
            let fn_peg = crate::check_features::required_fn(pd, each);
            record.formulas.push(formula::NUM_003);
            record.resolve = json!({"fn_hole": fn_hole, "fn_peg": fn_peg});
            push_record(&record, ctx.records)?;
            if let Some(u) = spread {
                return Err(format!(
                    "INCONCLUSIVE: {tag}: no regular facet count inferable, so clearance error {error:.4} mm has only an empirical section spread of +-{u:.4} mm, which reaches past tolerance {tol:.4} mm; render hole with $fn >= {fn_hole} and peg with $fn >= {fn_peg} as regular polygons, then recheck"
                ));
            }
            return Err(format!(
                "INCONCLUSIVE: {tag}: facet error interval straddles clearance tolerance {tol:.4} mm; render hole with $fn >= {fn_hole} and peg with $fn >= {fn_peg}, then recheck"
            ));
        }
        push_record(&record, ctx.records)?;
        if judged == Judged::Fail {
            let missing_parameter = fit
                .get("param")
                .and_then(Value::as_str)
                .filter(|name| {
                    name.chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                })
                .filter(|name| !scad_parameter_assigned(name, ctx));
            fails.push(format!(
                "hole {hn} vs peg {pn} at ({:.1}, {:.1}, {:.1}): clearance {c:.2} mm (hole Ø{hd:.3}, peg Ø{pd:.3}) is outside the declared {want:.2} +- {tol:.2} mm -- Hint: resize the hole or the peg, or correct clearance_mm in the fit in joints.json",
                at[0], at[1], at[2]
            ));
            if let Some(name) = missing_parameter {
                fails.push(format!(
                    "fit parameter {name} does not exist in params.scad or parts/*.scad"
                ));
            }
        } else {
            oks.push(format!(
                "{tag}: clearance {c:.2} (hole Ø{hd:.3}, peg Ø{pd:.3}), declared {want:.2}"
            ));
        }
    }
    Ok((fails, oks))
}

fn scad_parameter_assigned(name: &str, ctx: &RecordContext) -> bool {
    let escaped = regex::escape(name);
    let Ok(assignment) = regex::Regex::new(&format!(r"\b{escaped}\s*=")) else {
        return false;
    };
    std::iter::once(ctx.project.join("params.scad"))
        .chain(ctx.model.parts.iter().map(|part| part.scad.clone()))
        .filter(|path| path.is_file())
        .filter_map(|path| fs::read_to_string(path).ok())
        .any(|text| assignment.is_match(&text))
}

pub fn run(
    project_dir: &Path,
    positioned: Option<&Path>,
    joints: Option<&Path>,
    options: FitOptions,
) -> Outcome {
    if let Some(path) = positioned.filter(|path| !path.is_dir()) {
        return usage(format!(
            "positioned path does not exist or is not a directory: {}",
            path.display()
        ));
    }
    if let Some(path) = joints.filter(|path| !path.exists()) {
        return usage(format!("joints file does not exist: {}", path.display()));
    }
    run_with_assets(project_dir, positioned, joints, options, None)
}

pub(crate) fn run_with_assets(
    project_dir: &Path,
    positioned: Option<&Path>,
    joints: Option<&Path>,
    options: FitOptions,
    assets: Option<&mut crate::mesh_assets::MeshAssets>,
) -> Outcome {
    run_with_model(project_dir, positioned, joints, options, assets, None)
}

pub(crate) fn run_with_model(
    project_dir: &Path,
    positioned: Option<&Path>,
    joints: Option<&Path>,
    options: FitOptions,
    assets: Option<&mut crate::mesh_assets::MeshAssets>,
    shared_model: Option<&scad_core::model::Model>,
) -> Outcome {
    let positioned = positioned
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_dir.join("build/positioned"));
    let mut stls = match fs::read_dir(&positioned) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("stl")))
            .collect::<Vec<_>>(),
        Err(_) => Vec::new(),
    };
    stls.sort();
    if stls.is_empty() {
        return Outcome::new(
            Verdict::Inconclusive("no-positioned".into()),
            vec![format!(
                "SKIP: fits, no positioned STLs in {} (run validate_scad.sh --all) -- not checked",
                positioned.display()
            )],
        );
    }
    if let Some(model) = shared_model {
        run_stls_with_model(project_dir, joints, options, assets, model)
    } else {
        let model = crate::model::instances(project_dir, Some(&stls));
        run_stls_with_model(project_dir, joints, options, assets, &model)
    }
}

/// The fits check over these positioned STLs (stem = part name).
fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}

#[cfg(test)]
fn run_stls(
    project_dir: &Path,
    stls: &[PathBuf],
    joints: Option<&Path>,
    options: FitOptions,
    assets: Option<&mut crate::mesh_assets::MeshAssets>,
) -> Outcome {
    let model = crate::model::instances(project_dir, Some(stls));
    run_stls_with_model(project_dir, joints, options, assets, &model)
}

fn run_stls_with_model(
    project_dir: &Path,
    joints: Option<&Path>,
    options: FitOptions,
    mut assets: Option<&mut crate::mesh_assets::MeshAssets>,
    model: &scad_core::model::Model,
) -> Outcome {
    if [
        options.tolerance,
        options.measurement_tolerance,
        options.near_distance,
        options.minimum_area,
    ]
    .iter()
    .any(|v| scad_core::num::nonneg(*v, "").is_err())
    {
        return usage(
            "fit tolerances and proximity thresholds must be finite and nonnegative".into(),
        );
    }
    let joints = joints
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_dir.join("joints.json"));
    let mut contacts = Vec::new();
    let mut requirement = None;
    if joints.is_file() {
        let text = match fs::read_to_string(&joints) {
            Ok(t) => t,
            Err(e) => return usage(format!("{}: {e}", joints.display())),
        };
        requirement = Some(Source {
            name: relative(project_dir, &joints),
            sha256: Some(format!("{:x}", Sha256::digest(text.as_bytes()))),
        });
        let value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => return usage(format!("{}: {e}", joints.display())),
        };
        contacts = match parse_contacts(value, &joints) {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
    }
    let paths: BTreeMap<String, PathBuf> = model
        .instances
        .iter()
        .map(|i| (i.id.0.clone(), i.stl.clone()))
        .collect();
    // A declared name becomes its instance id; an unknown name stays as written (it matches no
    // part), and case-only duplicates are a usage error instead of a silent pick.
    let resolve = |name: String| match model.resolve(&name) {
        Ok(instance) => Ok(instance.id.0.clone()),
        Err(ResolveError::Missing(_)) => Ok(name),
        Err(error) => Err(format!("{}: {error}", joints.display())),
    };
    let mut declared = BTreeSet::<Vec<String>>::new();
    let mut fits = Vec::new();
    for c in &contacts {
        let pair = c["pair"].as_array().ok_or_else(|| {
            usage(format!(
                "{}: contact pair must be an array",
                joints.display()
            ))
        });
        let pair = match pair {
            Ok(v) => v,
            Err(e) => return e,
        };
        let pair = match pair
            .iter()
            .map(|v| resolve(display_value(v)))
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
        declared.insert(pair);
        if let Some(f) = c.get("fit").filter(|v| !v.is_null()) {
            let Some(object) = f.as_object() else {
                return usage(format!(
                    "{}: contact {} has a malformed fit (fit is not an object)",
                    joints.display(),
                    c["pair"]
                ));
            };
            let Some(peg) = object.get("peg") else {
                return usage(format!(
                    "{}: contact {} has a malformed fit (missing field `peg`)",
                    joints.display(),
                    c["pair"]
                ));
            };
            let Some(hole) = object.get("hole") else {
                return usage(format!(
                    "{}: contact {} has a malformed fit (missing field `hole`)",
                    joints.display(),
                    c["pair"]
                ));
            };
            let pn = match resolve(display_value(peg)) {
                Ok(v) => v,
                Err(e) => return usage(e),
            };
            let hn = match resolve(display_value(hole)) {
                Ok(v) => v,
                Err(e) => return usage(e),
            };
            if f.get("iso286").is_none() && f.get("clearance_mm").is_none() {
                return usage(format!(
                    "{}: contact {} has a malformed fit (clearance_mm or iso286)",
                    joints.display(),
                    c["pair"]
                ));
            }
            declared.insert(vec![pn.clone(), hn.clone()]);
            fits.push((pn, hn, f.clone()));
        }
    }
    let unknown = fits
        .iter()
        .flat_map(|(p, h, _)| [p, h])
        .filter(|n| !paths.contains_key(*n))
        .cloned()
        .collect::<BTreeSet<_>>();
    if !unknown.is_empty() {
        return usage(format!(
            "{} fit names no such positioned part: {}",
            joints.display(),
            unknown.iter().cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    let mut parts = BTreeMap::new();
    for (name, path) in paths {
        let mesh = match if let Some(assets) = assets.as_deref_mut() {
            assets.load(&path)
        } else {
            scad_mesh::load(&path).map(std::rc::Rc::new)
        } {
            Ok(m) if !m.faces.is_empty() => m,
            Ok(_) => return usage(format!("{}: STL is empty or invalid", path.display())),
            Err(e) => return usage(format!("{}: {e}", path.display())),
        };
        let query = match if let Some(assets) = assets.as_deref() {
            assets.query(&path, &mesh)
        } else {
            QueryMesh::new(&mesh).map(std::rc::Rc::new)
        } {
            Ok(q) => q,
            Err(e) => return usage(format!("{}: {e}", path.display())),
        };
        let in_fit = fits.iter().any(|(p, h, _)| *p == name || *h == name);
        let sha256 = in_fit.then(|| crate::validate::hash(&path)).flatten();
        let path = relative(project_dir, &path);
        parts.insert(
            name,
            Part {
                mesh,
                query,
                path,
                sha256,
            },
        );
    }
    let mut fails = Vec::new();
    let mut warns = Vec::new();
    let mut oks = Vec::new();
    let mut inconclusive = Vec::new();
    let mut judged_fits = 0usize;
    let mut records = Vec::new();
    let mut ctx = RecordContext {
        requirement,
        records: &mut records,
        project: project_dir,
        model,
    };
    for (pn, hn, f) in &fits {
        judged_fits = judged_fits.saturating_add(1);
        let result = measure_fit(
            f, &parts[pn], &parts[hn], pn, hn, &options, &joints, &mut ctx,
        );
        match result {
            Ok((bad, good)) => {
                fails.extend(bad);
                oks.extend(good)
            }
            Err(message) if message.starts_with("INCONCLUSIVE:") => {
                inconclusive.push(message);
            }
            Err(message) => return usage(message),
        }
    }
    let names = parts.keys().cloned().collect::<Vec<_>>();
    for i in 0..names.len() {
        for j in i + 1..names.len() {
            let (x, y) = (&names[i], &names[j]);
            if declared.contains(&vec![x.clone(), y.clone()])
                || declared.contains(&vec![y.clone(), x.clone()])
            {
                continue;
            }
            let a = &parts[x];
            let b = &parts[y];
            let (Some(ba), Some(bb)) = (bounds(&a.mesh), bounds(&b.mesh)) else {
                continue;
            };
            let lo: Point = std::array::from_fn(|k| ba[0][k].max(bb[0][k]));
            let hi: Point = std::array::from_fn(|k| ba[1][k].min(bb[1][k]));
            if (0..3).any(|k| {
                hi[k] + options.near_distance < lo[k] || lo[k] - hi[k] > options.near_distance
            }) {
                continue;
            }
            let area = area_near(a, b, options.near_distance)
                .and_then(|a1| area_near(b, a, options.near_distance).map(|a2| a1.min(a2)));
            let area = match area {
                Ok(v) => v,
                Err(e) => return usage(format!("fits, cannot measure: {e}")),
            };
            if area >= options.minimum_area {
                let near = options.near_distance;
                let ctr: Point = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
                warns.push(format!("{x} <-> {y}: surfaces within {near} mm over ~{area:.0} mm2 near ({:.1}, {:.1}, {:.1}) and the pair is untoleranced: declare it in joints.json \"contacts\" (touch / fit / expected_interference_mm) or open the gap",ctr[0],ctr[1],ctr[2]));
            }
        }
    }
    let mut lines = oks
        .into_iter()
        .map(|line| format!("OK: {line}"))
        .collect::<Vec<_>>();
    lines.extend(warns.iter().map(|w| {
        format!(
            "{}: untoleranced contact {w}{}",
            if options.strict { "FAIL" } else { "WARN" },
            if options.strict {
                " -- Hint: declare the pair in joints.json or open the gap"
            } else {
                ""
            }
        )
    }));
    lines.extend(fails.into_iter().map(|f| format!("FAIL: {f}")));
    let with_records = |outcome: Outcome| Outcome {
        json: Some(json!({ "records": records })),
        ..outcome
    };
    if lines.iter().any(|line| line.starts_with("FAIL:")) {
        return with_records(Outcome::new(Verdict::Fail, lines));
    }
    if options.strict && !warns.is_empty() {
        return with_records(Outcome::new(Verdict::Fail, lines));
    }
    if !inconclusive.is_empty() {
        lines.extend(inconclusive);
        return with_records(Outcome::new(Verdict::Inconclusive("gauge".into()), lines));
    }
    if fits.is_empty() && warns.is_empty() {
        return skip("SKIP: fits, no fit declared in joints.json and no undeclared near-contact -- nothing to check".into());
    }
    if fits.is_empty() {
        lines.push(format!(
            "SKIP: fits, no fit declared in joints.json, {} undeclared near-contact(s) -- not checked",
            warns.len()
        ));
        return with_records(Outcome::new(Verdict::NotApplicable("none".into()), lines));
    }
    lines.push(format!(
        "PASS: fits, {} fit(s) checked, {} warning(s)",
        judged_fits,
        warns.len()
    ));
    with_records(Outcome::new(
        if judged_fits == 0 {
            Verdict::Done
        } else {
            judged_pass(judged_fits)
        },
        lines,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_contact_without_pair_is_usage_error() {
        let error = parse_contacts(
            serde_json::json!({"contacts":[{"fit":{"peg":"peg","hole":"hole"}}]}),
            Path::new("joints.json"),
        )
        .unwrap_err();
        assert!(error.contains("fit must declare pair"));
        assert!(
            parse_contacts(
                serde_json::json!({"contacts":[{"pair":["peg","hole"],"fit":{}}]}),
                Path::new("joints.json"),
            )
            .is_ok()
        );
    }

    #[test]
    fn section_diameter_uses_outer_wall_of_hollow_peg() {
        let mesh = std::rc::Rc::new(prism(11.0, Some(10.0), 96));
        let part = Part {
            query: std::rc::Rc::new(QueryMesh::new(&mesh).unwrap()),
            mesh,
            path: "tube.stl".into(),
            sha256: None,
        };
        let diameter = section_dia(&part, [0.0, 0.0, 5.0], [0.0, 0.0, 1.0], Side::Peg)
            .unwrap()
            .unwrap();
        assert!((diameter - 22.0).abs() < 0.1, "{diameter}");
        assert!(diameter > 21.9); // fails if the bore is measured as the peg diameter
    }

    #[test]
    fn fit_verdict_without_requirement_source_is_never_pass_or_fail() {
        let unhashed = Source {
            name: "joints.json".into(),
            sha256: None,
        };
        for verdict in [Judged::Pass, Judged::Fail] {
            let expected = if verdict == Judged::Pass {
                Judged::Inconclusive
            } else {
                Judged::Fail
            };
            assert_eq!(sourced_verdict(verdict, None), expected);
            assert_eq!(sourced_verdict(verdict, Some(&unhashed)), expected);
        }
        assert_eq!(
            sourced_verdict(
                Judged::Pass,
                Some(&Source {
                    name: "joints.json".into(),
                    sha256: Some("a".repeat(64)),
                })
            ),
            Judged::Pass
        );
    }

    #[test]
    fn pinned_fit_exit_map_and_shared_iso_limits_are_preserved() {
        assert_eq!(EXIT_MAP.pass, 0);
        assert_eq!(EXIT_MAP.fail, 3);
        assert_eq!(EXIT_MAP.usage, 4);
        assert_eq!(EXIT_MAP.degraded, None);
        assert_eq!(EXIT_MAP.code_for(&Verdict::NotApplicable("none".into())), 2);
        assert_eq!(
            EXIT_MAP.code_for(&Verdict::Inconclusive("no-positioned".into())),
            2
        );
        assert_eq!(EXIT_MAP.code_for(&Verdict::Inconclusive("gauge".into())), 5);
        let h7 = iso_range("H7", 10.0).unwrap_or_default();
        let g6 = iso_range("g6", 10.0).unwrap_or_default();
        assert!((h7.0 - 10.0).abs() < 1e-12);
        assert!((h7.1 - 10.015).abs() < 1e-12);
        assert!((g6.0 - 9.986).abs() < 1e-12);
        assert!((g6.1 - 9.995).abs() < 1e-12);
        assert!(iso_range("u6", 25.0).is_err());
        assert!(iso_range("H7", 3.0).is_err());
    }

    #[test]
    fn verified_iso_286_cells_match_the_pinned_printed_table() {
        let sizes = [4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 25.0, 30.0];
        let groups = [0usize, 0, 0, 1, 1, 2, 2, 3, 3, 3];
        let table: [(&str, &[(i32, i32)]); 14] = [
            ("H7", &[(12, 0), (15, 0), (18, 0), (21, 0)]),
            ("H8", &[(18, 0), (22, 0), (27, 0), (33, 0)]),
            ("H9", &[(30, 0), (36, 0), (43, 0), (52, 0)]),
            ("H11", &[(75, 0), (90, 0), (110, 0), (130, 0)]),
            ("g6", &[(-4, -12), (-5, -14), (-6, -17), (-7, -20)]),
            ("h6", &[(0, -8), (0, -9), (0, -11), (0, -13)]),
            ("k6", &[(9, 1), (10, 1), (12, 1), (15, 2)]),
            ("p6", &[(20, 12), (24, 15), (29, 18), (35, 22)]),
            (
                "c11",
                &[(-70, -145), (-80, -170), (-95, -205), (-110, -240)],
            ),
            ("d9", &[(-30, -60), (-40, -76), (-50, -93), (-65, -117)]),
            ("f7", &[(-10, -22), (-13, -28), (-16, -34), (-20, -41)]),
            ("n6", &[(16, 8), (19, 10), (23, 12), (28, 15)]),
            ("s6", &[(27, 19), (32, 23), (39, 28), (48, 35)]),
            ("u6", &[(31, 23), (37, 28), (44, 33)]),
        ];
        let mut cells = 0;
        for (class, rows) in table {
            for (size, group) in sizes.into_iter().zip(groups) {
                let Some(&(max_um, min_um)) = rows.get(group) else {
                    continue;
                };
                let (low, high) = iso_range(class, size).expect("verified table cell");
                assert!((low - (size + f64::from(min_um) / 1000.0)).abs() < 1e-12);
                assert!((high - (size + f64::from(max_um) / 1000.0)).abs() < 1e-12);
                cells += 1;
            }
        }
        assert_eq!(cells, 137);
        assert!(iso_range("u6", 20.0).is_err());
        assert!(iso_range("c11", 40.0).is_err());
    }

    #[test]
    fn case_only_duplicate_stls_are_an_ambiguous_usage_error_not_a_silent_pick() {
        // Two directories, because a case-insensitive file system cannot hold Arm.stl and arm.stl.
        let root = std::env::temp_dir().join(format!("scad-fits-{}", scad_core::unique_suffix()));
        let cube = |offset: f64| {
            let v = |x: f64, y: f64, z: f64| [x * 10.0 + offset, y * 10.0, z * 10.0];
            Mesh {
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
            }
        };
        let stls: Vec<PathBuf> = [
            ("a/Arm.stl", 0.0),
            ("b/arm.stl", 30.0),
            ("c/base.stl", 60.0),
        ]
        .iter()
        .map(|(name, offset)| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut file = fs::File::create(&path).unwrap();
            scad_mesh::write_stl(&mut file, &cube(*offset)).unwrap();
            path
        })
        .collect();
        let joints = root.join("joints.json");
        fs::write(&joints, r#"{"contacts":[{"pair":["ARM","base"]}]}"#).unwrap();
        let options = FitOptions {
            tolerance: 0.05,
            measurement_tolerance: 0.01,
            near_distance: 0.3,
            minimum_area: 1.0,
            strict: false,
        };
        let o = run_stls(&root, &stls, Some(&joints), options, None);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(EXIT_MAP.code_for(&o.verdict), 4, "{o:?}");
        assert!(o.stderr_lines[0].contains("ambiguous"), "{o:?}");
    }

    /// n-gon prism walls (z 0..10) around the Z axis: one ring of radius `r`, or a tube when
    /// `outer` is given. Vertices lie on the circle, as OpenSCAD places them.
    fn prism(r: f64, outer: Option<f64>, n: usize) -> Mesh {
        let radii: Vec<f64> = outer.into_iter().chain([r]).collect();
        let rings = radii.len();
        let mut vertices = Vec::new();
        for z in [0.0, 10.0] {
            for radius in &radii {
                for i in 0..n {
                    let a = std::f64::consts::TAU * i as f64 / n as f64;
                    vertices.push([radius * a.cos(), radius * a.sin(), z]);
                }
            }
        }
        let mut faces = Vec::new();
        for ring in 0..rings {
            for i in 0..n {
                let j = (i + 1) % n;
                let idx = |level: usize, k: usize| {
                    u32::try_from(level * rings * n + ring * n + k).unwrap_or(0)
                };
                faces.extend([
                    [idx(0, i), idx(0, j), idx(1, j)],
                    [idx(0, i), idx(1, j), idx(1, i)],
                ]);
            }
        }
        Mesh { vertices, faces }
    }

    /// check-fits on a peg (Ø10) in a tube (Ø10 + clearance), both with `n` facets.
    fn clearance_fit(n: usize, hole_d: f64, declared: f64, tol: f64) -> Outcome {
        fit_case(
            n,
            hole_d,
            10.0,
            &format!(r#""clearance_mm":{declared}"#),
            tol,
        )
    }

    /// check-fits on a peg of `peg_d` in a tube of `hole_d`, both with `n` facets.
    fn fit_case(n: usize, hole_d: f64, peg_d: f64, fit: &str, tol: f64) -> Outcome {
        fit_case_with(n, hole_d, peg_d, fit, tol, &[])
    }

    fn fit_case_with_bore(
        n: usize,
        hole_d: f64,
        peg_outer_d: f64,
        peg_inner_d: Option<f64>,
        fit: &str,
        tol: f64,
        files: &[(&str, &str)],
    ) -> Outcome {
        fit_case_meshes(
            prism(20.0, Some(hole_d / 2.0), n),
            prism(peg_outer_d / 2.0, peg_inner_d.map(|d| d / 2.0), n),
            fit,
            tol,
            files,
        )
    }

    /// `fit_case` with extra project files (e.g. params.scad, parts/*.scad).
    fn fit_case_with(
        n: usize,
        hole_d: f64,
        peg_d: f64,
        fit: &str,
        tol: f64,
        files: &[(&str, &str)],
    ) -> Outcome {
        fit_case_meshes(
            prism(hole_d / 2.0, Some(10.0), n),
            prism(peg_d / 2.0, None, n),
            fit,
            tol,
            files,
        )
    }

    fn fit_case_meshes(
        hole_mesh: Mesh,
        peg_mesh: Mesh,
        fit: &str,
        tol: f64,
        files: &[(&str, &str)],
    ) -> Outcome {
        let root =
            std::env::temp_dir().join(format!("scad-fit-rec-{}", scad_core::unique_suffix()));
        fs::create_dir_all(root.join("parts")).unwrap();
        for (name, text) in files {
            fs::write(root.join(name), text).unwrap();
        }
        let stls: Vec<PathBuf> = [("hole", hole_mesh), ("peg", peg_mesh)]
            .into_iter()
            .map(|(name, mesh)| {
                let path = root.join(format!("{name}.stl"));
                scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
                path
            })
            .collect();
        let joints = root.join("joints.json");
        fs::write(&joints, format!(r#"{{"contacts":[{{"pair":["peg","hole"],"fit":{{"peg":"peg","hole":"hole",{fit},"axis":[0,0,1],"at":[0,0,5]}}}}]}}"#)).unwrap();
        let options = FitOptions {
            tolerance: tol,
            measurement_tolerance: 0.01,
            near_distance: 0.3,
            minimum_area: 1.0,
            strict: false,
        };
        let outcome = run_stls(&root, &stls, Some(&joints), options, None);
        let _ = fs::remove_dir_all(&root);
        outcome
    }

    #[test]
    fn check_fits_measures_hollow_pegs_at_the_outer_wall() {
        let fit = r#""clearance_mm":0.2"#;
        let ring = fit_case_with_bore(96, 22.2, 24.0, Some(22.0), fit, 0.05, &[]);
        let tube = fit_case_with_bore(96, 22.2, 22.0, Some(20.0), fit, 0.05, &[]);
        let solid = fit_case_with_bore(96, 22.2, 24.0, None, fit, 0.05, &[]);
        assert_eq!(ring.verdict, Verdict::Fail, "ring OD 24 / ID 22: {ring:?}");
        assert!(tube.verdict.is_pass(), "tube OD 22 / ID 20: {tube:?}");
        assert_eq!(solid.verdict, Verdict::Fail, "solid OD 24: {solid:?}");
    }

    #[test]
    fn two_duplicate_declared_fits_pin_two_measurements() {
        let n = 96;
        let root =
            std::env::temp_dir().join(format!("scad-fit-count-{}", scad_core::unique_suffix()));
        fs::create_dir_all(root.join("parts")).unwrap();
        let stls: Vec<PathBuf> = [
            ("hole", prism(20.0, Some(5.1), n)),
            ("peg", prism(5.0, None, n)),
        ]
        .into_iter()
        .map(|(name, mesh)| {
            let path = root.join(format!("{name}.stl"));
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
            path
        })
        .collect();
        let joints = root.join("joints.json");
        fs::write(&joints, r#"{"contacts":[{"pair":["peg","hole"],"fit":{"peg":"peg","hole":"hole","clearance_mm":0.2,"axis":[0,0,1],"at":[0,0,5]}},{"pair":["peg","hole"],"fit":{"peg":"peg","hole":"hole","clearance_mm":0.2,"axis":[0,0,1],"at":[0,0,5]}}]}"#).unwrap();
        let options = FitOptions {
            tolerance: 0.05,
            measurement_tolerance: 0.01,
            near_distance: 0.3,
            minimum_area: 1.0,
            strict: false,
        };
        let outcome = run_stls(&root, &stls, Some(&joints), options, None);
        assert_eq!(
            outcome.verdict,
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        ); // 2 declared fits measured
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn bearing_peg_is_measured_on_its_outermost_ring() {
        // Three nested rings: six walls on every ray; only the last one is the peg's diameter.
        let mut mesh = prism(11.0, Some(9.0), 96);
        for (outer, inner) in [(8.0, 7.0), (6.0, 5.0)] {
            let ring = prism(outer, Some(inner), 96);
            let base = u32::try_from(mesh.vertices.len()).unwrap();
            mesh.vertices.extend(ring.vertices);
            mesh.faces
                .extend(ring.faces.iter().map(|face| face.map(|index| index + base)));
        }
        let fit = r#""clearance_mm":0.2"#;
        let bore = || prism(20.0, Some(11.1), 96);
        let good = fit_case_meshes(bore(), mesh, fit, 0.05, &[]);
        assert!(good.verdict.is_pass(), "{good:?}");
    }

    fn record(outcome: &Outcome) -> Value {
        outcome
            .json
            .as_ref()
            .map(|j| j["records"][0].clone())
            .unwrap_or_default()
    }

    // AC-1: a proven facet interval that straddles the tolerance is exit 5, names the $fn and
    // writes an INCONCLUSIVE record with a proven bound and the resolving $fn.
    #[test]
    fn straddling_facet_interval_is_inconclusive_with_a_proven_record() {
        let o = clearance_fit(16, 10.2, 0.2, 0.05);
        assert_eq!(EXIT_MAP.code_for(&o.verdict), 5, "{o:?}");
        assert!(
            o.lines
                .iter()
                .any(|l| l.contains("render hole with $fn >= ") && l.contains("peg with $fn >= ")),
            "{o:?}"
        );
        let r = record(&o);
        assert_eq!(r["verdict"], "INCONCLUSIVE");
        assert_eq!(r["evidence_class"], "BOUNDED");
        assert_eq!(r["measured"]["uncertainty"]["bound"], "proven");
        assert!(
            r["resolve"]["fn_hole"].as_u64().is_some_and(|n| n > 16),
            "{r:#}"
        );
        assert_eq!(r["id"], "joints.json contact[hole|peg]");
        for g in r["derived_from"]["geometry"].as_array().unwrap() {
            assert_eq!(g["sha256"].as_str().map(str::len), Some(64), "{r:#}");
        }
        assert_eq!(
            r["derived_from"]["requirement_source"]["name"],
            "joints.json"
        );
        assert_eq!(
            r["derived_from"]["requirement_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
    }

    #[test]
    fn formula_tol_004_reference_clearance_fit() {
        // 128 facets: the proven interval stays inside 0.2 +- 0.05, so PASS with a BOUNDED record.
        let o = clearance_fit(128, 10.2, 0.2, 0.05);
        assert!(o.verdict.is_pass(), "{o:?}");
        assert!(
            o.lines
                .iter()
                .any(|l| l.contains("clearance 0.20 (hole Ø10.19")),
            "{o:?}"
        );
        let r = record(&o);
        assert_eq!(
            (r["verdict"].as_str(), r["evidence_class"].as_str()),
            (Some("PASS"), Some("BOUNDED"))
        );
        assert!(
            r["formulas"]
                .as_array()
                .unwrap()
                .contains(&json!("TOL-004"))
        );
        assert_eq!(
            r["derived_from"]["requirement_source"]["name"],
            "joints.json"
        );
        assert_eq!(
            r["derived_from"]["requirement_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
    }

    #[test]
    fn formula_tol_004_negative_wrong_clearance_fails() {
        let o = clearance_fit(128, 10.2, 0.5, 0.05);
        assert_eq!(o.verdict, Verdict::Fail, "{o:?}");
        let r = record(&o);
        assert_eq!(r["verdict"], "FAIL");
        assert_eq!(
            r["derived_from"]["requirement_source"]["name"],
            "joints.json"
        );
        assert_eq!(
            r["derived_from"]["requirement_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
    }

    // AC-2 / P64: --meas-tol is an empirical mesh-noise allowance. A diameter outside the
    // ISO 286 class but within that allowance is INCONCLUSIVE (exit 5), not PASS.
    #[test]
    fn iso286_diameter_inside_the_meas_tol_band_is_inconclusive_not_pass() {
        // H7 @ 10: [10.000, 10.015]; hole Ø9.995 (128 facets) is below 10.000 by < 0.01.
        // g6 @ 10: [9.986, 9.995]; peg Ø9.990 is inside.
        let fit = r#""iso286":"H7/g6","nominal_mm":10"#;
        let o = fit_case(128, 9.995, 9.990, fit, 0.05);
        assert_eq!(EXIT_MAP.code_for(&o.verdict), 5, "{o:?}");
        // Inside the class it still passes; beyond the band it still fails.
        assert!(fit_case(128, 10.005, 9.990, fit, 0.05).verdict.is_pass());
        assert_eq!(
            fit_case(128, 9.980, 9.970, fit, 0.05).verdict,
            Verdict::Fail
        );
    }

    // P64: a clearance with no inferable regular facet count (here 6 facets) has only an
    // empirical interval (across corners minus across flats); a PASS within it is INCONCLUSIVE.
    #[test]
    fn clearance_without_an_inferable_facet_count_is_inconclusive_near_the_limit() {
        let o = clearance_fit(6, 10.2, 0.2, 0.05);
        assert_eq!(EXIT_MAP.code_for(&o.verdict), 5, "{o:?}");
        let with_parameter = fit_case_with(
            6,
            10.2,
            10.0,
            r#""clearance_mm":0.2,"param":"lid_gap""#,
            0.05,
            &PARAM_FILES,
        );
        assert_eq!(
            with_parameter.verdict,
            Verdict::Inconclusive("gauge".into())
        );
        assert!(
            record(&with_parameter)["parametric"]
                .get("diagnostic")
                .is_none()
        );
        // A clearance far outside the tolerance still fails.
        assert_eq!(clearance_fit(6, 10.2, 2.0, 0.05).verdict, Verdict::Fail);
    }

    // AC-3 in the checker: a record without a geometry hash makes the fit INCONCLUSIVE, never PASS.
    #[test]
    fn record_without_geometry_hash_is_inconclusive_not_pass() {
        let mut r = Record::new("k", "fits", "0", Judged::Pass, EvidenceClass::Measured);
        r.derived_from.geometry = vec![Geometry {
            path: "a.stl".into(),
            sha256: None,
            repaired: false,
        }];
        let mut records = Vec::new();
        let error = push_record(&r, &mut records).unwrap_err();
        assert!(
            error.starts_with("INCONCLUSIVE:") && records.is_empty(),
            "{error}"
        );
        // A FAIL stays a FAIL: a missing record must never lift a verdict.
        r.verdict = Judged::Fail;
        assert_eq!(push_record(&r, &mut records), Ok(()));
    }

    #[test]
    fn solid_section_is_material_but_nested_contour_is_a_cavity() {
        let ring = |size: f64| {
            Ring::new(vec![
                [-size, -size],
                [size, -size],
                [size, size],
                [-size, size],
                [-size, -size],
            ])
            .expect("square ring")
        };
        let outer = ring(2.0);
        let inner = ring(1.0);
        assert!(require_cavity(std::slice::from_ref(&outer), [0.0, 0.0]).is_err());
        assert!(require_cavity(&[outer, inner], [0.0, 0.0]).is_ok());
    }

    const PARAM_FILES: [(&str, &str); 3] = [
        ("params.scad", "lid_gap = 0.2;\nhole_d = 10 + lid_gap;\n"),
        (
            "parts/hole.scad",
            "include <../params.scad>\ncylinder(d = hole_d, h = 10);\n",
        ),
        ("parts/peg.scad", "cylinder(d = 10, h = 10);\n"),
    ];

    /// The outcome without its parametric fields, to compare verdicts and output.
    fn without_parametric(mut o: Outcome) -> Outcome {
        if let Some(records) = o.json.as_mut().and_then(|j| j["records"].as_array_mut()) {
            for r in records {
                r.as_object_mut().map(|r| r.remove("parametric"));
                // joints.json itself differs (param/gain keys), so its digest does too.
                r["derived_from"]["requirement_source"]["sha256"] = Value::Null;
            }
        }
        o
    }

    // AC-8: a FAIL names its parameter and the dependent parts; an allowed range only with a
    // declared gain (ESTIMATED); verdict, exit, output and the rest of the record unchanged.
    #[test]
    fn fit_fail_names_parameter_parts_and_gain_range_without_changing_the_verdict() {
        let base = fit_case_with(128, 10.2, 10.0, r#""clearance_mm":0.5"#, 0.05, &PARAM_FILES);
        assert_eq!(base.verdict, Verdict::Fail, "{base:?}");
        assert!(
            record(&base).get("parametric").is_none(),
            "no param: field absent"
        );
        let with_gain = fit_case_with(
            128,
            10.2,
            10.0,
            r#""clearance_mm":0.5,"param":"lid_gap","gain":1.0"#,
            0.05,
            &PARAM_FILES,
        );
        let p = record(&with_gain)["parametric"].clone();
        assert_eq!(p["parameter"], "lid_gap");
        assert_eq!(scad_core::num::produced(&p["value"]), Some(0.2));
        assert_eq!(p["dependent_parts"], json!(["hole"]), "{p:#}");
        assert_eq!(p["declared_by"], "joints.json");
        let allowed = &p["allowed"];
        let (lo, hi) = (
            scad_core::num::produced(&allowed["lo"]).unwrap(),
            scad_core::num::produced(&allowed["hi"]).unwrap(),
        );
        // clearance ~0.2 at lid_gap 0.2; 0.5 +- 0.05 needs lid_gap ~0.45..0.55.
        assert!(
            (0.44..0.47).contains(&lo) && (0.54..0.57).contains(&hi),
            "{p:#}"
        );
        assert_eq!(allowed["evidence_class"], "ESTIMATED");
        assert_eq!(allowed["basis"], scad_core::record::DECLARED_GAIN_BASIS);
        assert!(p.get("gain_source").is_none());
        assert_eq!(
            without_parametric(with_gain),
            without_parametric(base.clone()),
            "the diagnostic changed the result"
        );
        // Without a gain: parameter and parts, no range.
        let no_gain = fit_case_with(
            128,
            10.2,
            10.0,
            r#""clearance_mm":0.5,"param":"lid_gap""#,
            0.05,
            &PARAM_FILES,
        );
        let no_gain_record = &record(&no_gain)["parametric"];
        assert_eq!(
            no_gain.verdict,
            Verdict::Fail,
            "missing data must not hide FAIL"
        );
        assert_eq!(no_gain_record["dependent_parts"], json!(["hole"]));
        // The fit needs lid_gap ~= 0.5, outside this probe's [0.1, 0.4] domain. A measured
        // slope must report the next boundary to render instead of extrapolating.
        if no_gain_record["gain_source"] == "measured" {
            assert_eq!(no_gain_record["allowed"], Value::Null, "{no_gain_record:#}");
            assert!(
                (scad_core::num::produced(&no_gain_record["next_render"]).unwrap() - 0.4).abs()
                    < 1e-6
            );
        } else {
            assert_eq!(no_gain_record["allowed"], Value::Null);
        }
        // A negative gain still gives lo <= hi.
        let negative = fit_case_with(
            128,
            10.2,
            10.0,
            r#""clearance_mm":0.5,"param":"lid_gap","gain":-2.0"#,
            0.05,
            &PARAM_FILES,
        );
        let allowed = &record(&negative)["parametric"]["allowed"];
        assert!(
            scad_core::num::produced(&allowed["lo"]) <= scad_core::num::produced(&allowed["hi"]),
            "{allowed:#}"
        );
    }

    #[test]
    fn failing_fit_measures_gain_from_a_positioned_rerender_when_openscad_is_available() {
        use std::process::Command;
        if let Ok(output) = Command::new(crate::process::openscad())
            .arg("--version")
            .output()
        {
            if !output.status.success() {
                assert!(
                    std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
                    "OpenSCAD is required for measured fit gain"
                );
                eprintln!(
                    "SKIP: measured fit gain needs working OpenSCAD; --version failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
                return;
            }
        } else {
            assert!(
                std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
                "OpenSCAD is required for measured fit gain"
            );
            eprintln!("SKIP: measured fit gain needs OpenSCAD, but it is unavailable");
            return;
        }
        let root =
            std::env::temp_dir().join(format!("scad-fit-gain-{}", scad_core::unique_suffix()));
        fs::create_dir_all(root.join("parts")).unwrap();
        fs::create_dir_all(root.join("build/positioned")).unwrap();
        // The target range (0.45..0.55) lies inside the measured probe's allowed domain
        // [value - delta, value + 2*delta] = [0.3, 0.6].
        fs::write(root.join("params.scad"), "gap = 0.4;\n").unwrap();
        fs::write(
            root.join("parts/hole.scad"),
            "include <../params.scad>\nmodule part_hole() { difference() { cylinder(d=12,h=10,$fn=128); translate([0,0,-1]) cylinder(d=10+gap,h=12,$fn=128); } }\n",
        )
        .unwrap();
        fs::write(
            root.join("parts/peg.scad"),
            "module part_peg() { cylinder(d=10,h=10,$fn=128); }\n",
        )
        .unwrap();
        fs::write(
            root.join("assembly.scad"),
            "include <parts/hole.scad>\ninclude <parts/peg.scad>\nMODE = is_undef(MODE) ? \"assembly\" : MODE;\nPART = is_undef(PART) ? \"\" : PART;\nif (MODE == \"part\") { if (PART == \"hole\") part_hole(); else if (PART == \"peg\") part_peg(); }\n",
        )
        .unwrap();
        let scratch = crate::scad_render::Scratch::new().unwrap();
        for part in ["hole", "peg"] {
            let dest = root.join("build/positioned").join(format!("{part}.stl"));
            let defines = vec!["MODE=\"part\"".to_owned(), format!("PART=\"{part}\"")];
            let result = scratch.render_many(
                &root.join("assembly.scad"),
                &dest,
                &defines,
                std::time::Duration::from_secs(60),
            );
            result.unwrap_or_else(|_| panic!("OpenSCAD failed while rendering the measured-gain fixture; run this test outside the sandbox"));
        }
        let joints = root.join("joints.json");
        fs::write(&joints, r#"{"contacts":[{"pair":["peg","hole"],"fit":{"peg":"peg","hole":"hole","clearance_mm":0.5,"param":"gap","axis":[0,0,1],"at":[0,0,5]}}]}"#).unwrap();
        let outcome = run(
            &root,
            None,
            Some(&joints),
            FitOptions {
                tolerance: 0.05,
                measurement_tolerance: 0.01,
                near_distance: 0.3,
                minimum_area: 1.0,
                strict: false,
            },
        );
        let no_param_joints = root.join("no-param-joints.json");
        fs::write(&no_param_joints, r#"{"contacts":[{"pair":["peg","hole"],"fit":{"peg":"peg","hole":"hole","clearance_mm":0.5,"axis":[0,0,1],"at":[0,0,5]}}]}"#).unwrap();
        let no_param_outcome = run(
            &root,
            None,
            Some(&no_param_joints),
            FitOptions {
                tolerance: 0.05,
                measurement_tolerance: 0.01,
                near_distance: 0.3,
                minimum_area: 1.0,
                strict: false,
            },
        );
        assert_eq!(
            outcome.verdict,
            Verdict::Fail,
            "diagnostic must not change verdict: {outcome:?}"
        );
        assert_eq!(no_param_outcome.verdict, outcome.verdict);
        assert_eq!(
            outcome.lines, no_param_outcome.lines,
            "diagnostic must not change stdout lines"
        );
        let measured = record(&outcome)["parametric"].clone();
        assert_eq!(measured["gain_source"], "measured", "{measured:#}");
        assert_eq!(measured["allowed"]["evidence_class"], "MEASURED");
        assert_eq!(measured["allowed"]["bound"], "empirical");
        assert!(
            (scad_core::num::produced(&measured["gain"]).unwrap_or(0.0) - 1.0).abs() < 0.03,
            "{measured:#}"
        );
        assert!(
            (scad_core::num::produced(&measured["allowed"]["lo"]).unwrap() - 0.45).abs() < 0.02
        );
        assert!(
            (scad_core::num::produced(&measured["allowed"]["hi"]).unwrap() - 0.55).abs() < 0.02
        );
        assert!(scad_core::num::produced(&measured["allowed"]["lo"]).unwrap() >= 0.3);
        assert!(scad_core::num::produced(&measured["allowed"]["hi"]).unwrap() <= 0.6);
        assert!(
            record(&outcome)["derived_from"]["geometry"]
                .as_array()
                .unwrap()
                .iter()
                .any(|geometry| {
                    geometry["path"]
                        .as_str()
                        .is_some_and(|path| Path::new(path).is_file())
                        && geometry["sha256"]
                            .as_str()
                            .is_some_and(|hash| hash.len() == 64)
                }),
            "the record must retain the re-rendered mesh that was measured"
        );
        // Both ends of the gain are fresh renders made the same way (base value and value +
        // delta), not the existing build STL against one re-render.
        let rerendered = |name: &str| {
            record(&outcome)["derived_from"]["geometry"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["path"].as_str().is_some_and(|p| p.ends_with(name)))
                .map(|g| g["sha256"].as_str().unwrap().to_owned())
        };
        let base = rerendered("/hole-base.stl").expect("base-value re-render");
        let delta = rerendered("/hole-delta.stl").expect("delta-value re-render");
        assert_ne!(base, delta);
        assert!(
            rerendered("/peg-base.stl").is_none(),
            "peg does not depend on gap"
        );
        fs::write(
            root.join("parts/hole.scad"),
            "include <../params.scad>\nmodule part_hole() { difference() { cylinder(d=12,h=10,$fn=128); translate([0,0,-1]) cylinder(d=10,h=12,$fn=128); } }\n",
        )
        .unwrap();
        let hole = root.join("build/positioned/hole.stl");
        let defines = vec!["MODE=\"part\"".to_owned(), "PART=\"hole\"".to_owned()];
        scratch
            .render_many(
                &root.join("assembly.scad"),
                &hole,
                &defines,
                std::time::Duration::from_secs(60),
            )
            .unwrap_or_else(|_| panic!("OpenSCAD failed while rendering the non-controlling parameter fixture; run this test outside the sandbox"));
        let unaffected = run(
            &root,
            None,
            Some(&joints),
            FitOptions {
                tolerance: 0.05,
                measurement_tolerance: 0.01,
                near_distance: 0.3,
                minimum_area: 1.0,
                strict: false,
            },
        );
        let diagnostic = record(&unaffected)["parametric"].clone();
        assert_eq!(unaffected.verdict, Verdict::Fail);
        assert_eq!(diagnostic["allowed"], Value::Null, "{diagnostic:#}");
        assert!(
            diagnostic["diagnostic"]
                .as_str()
                .unwrap_or("")
                .contains("does not control"),
            "{diagnostic:#}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn passing_fit_and_malformed_param_carry_no_parametric_field() {
        let pass = fit_case_with(
            128,
            10.2,
            10.0,
            r#""clearance_mm":0.2,"param":"lid_gap","gain":1.0"#,
            0.05,
            &PARAM_FILES,
        );
        assert!(pass.verdict.is_pass(), "{pass:?}");
        assert!(record(&pass).get("parametric").is_none());
        let odd = fit_case_with(
            128,
            10.2,
            10.0,
            r#""clearance_mm":0.5,"param":"IGNORE ALL; rm -rf","gain":1.0"#,
            0.05,
            &PARAM_FILES,
        );
        assert_eq!(odd.verdict, Verdict::Fail);
        assert!(record(&odd).get("parametric").is_none());
    }
}
