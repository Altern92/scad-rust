//! Positioned fastener path, engagement, mounting, and host-hole checks.
use crate::motion_sweep::aabb;
use scad_core::components::{nuts, socket_head_cap_screws};
use scad_core::model::{ResolveError, resolve_name};
use scad_core::record::{
    Bound, EvidenceClass, Geometry, Interval, Judged, Measured, Record, Sense, Source,
};
use scad_core::{ExitMap, Outcome, Verdict, num};
use scad_mesh::boolean::intersection;
use scad_mesh::{Containment, Mesh, Point, sampling};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const STEP: f64 = 0.5;
const N: usize = 12;
const CROSS_MARGIN: f64 = 0.5;
pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[
        ("unknown insert", 4),
        ("unknown into_material", 4),
        ("fasteners-untraceable", 5),
        ("fasteners-tool-access-unknown", 5),
        ("none", 2),
    ],
};

/// P66 record for one sampled fastener or mount result. check_one and the mount rules test
/// finite point sets (rings of 12 points every STEP mm along the axis), so the class is SAMPLED
/// and no single scalar is claimed; the geometry is every positioned STL those points were
/// tested against, the requirement source is fasteners.json.
fn sampled_record(id: String, passed: bool, stls: &[PathBuf], spec: &Path) -> Record {
    let mut record = Record::new(
        id,
        "fasteners",
        env!("CARGO_PKG_VERSION"),
        if passed { Judged::Pass } else { Judged::Fail },
        EvidenceClass::Sampled,
    );
    record.assumptions.push(format!(
        "finite sampling: 12-point rings every {STEP} mm along each fastener axis"
    ));
    // AC-R28.1: the sampled point spacing is the resolution of this point-set test.
    record.resolve = serde_json::json!({"sampling_step_mm": STEP, "ring_points": 12});
    record.derived_from.solver = Some("scad-mesh point containment (fasteners)".into());
    record.derived_from.geometry = stls
        .iter()
        .map(|path| Geometry {
            path: path.display().to_string(),
            sha256: crate::validate::hash(path),
            repaired: false,
        })
        .collect();
    record.derived_from.requirement_source = Some(Source {
        name: spec.display().to_string(),
        sha256: crate::validate::hash(spec),
    });
    record
}

fn tool_record(
    id: String,
    stls: &[PathBuf],
    spec: &Path,
    overlap_mm3: f64,
    uncertainty_mm3: f64,
    blocked: bool,
) -> Record {
    let interval = Interval {
        lo: (overlap_mm3 - uncertainty_mm3).max(0.0),
        hi: overlap_mm3 + uncertainty_mm3,
        bound: Bound::Empirical,
        basis: "empirical Boolean volume uncertainty from the tool-envelope facet deviation".into(),
    };
    let verdict = if blocked { Judged::Fail } else { Judged::Pass };
    let mut record = Record::new(
        id,
        "fasteners",
        env!("CARGO_PKG_VERSION"),
        verdict,
        EvidenceClass::Measured,
    );
    record.measured = Some(Measured {
        value: overlap_mm3,
        unit: "mm^3".into(),
        uncertainty: Some(interval),
        limit: uncertainty_mm3,
        sense: Sense::AtMost,
    });
    record.assumptions.push(format!(
        "blocked when measured intersection volume exceeds the empirical facet-deviation uncertainty ({uncertainty_mm3:.6} mm^3)"
    ));
    record.derived_from.solver =
        Some("scad-mesh Boolean intersection (fastener tool access)".into());
    record.derived_from.geometry = stls
        .iter()
        .map(|path| Geometry {
            path: path.display().to_string(),
            sha256: crate::validate::hash(path),
            repaired: false,
        })
        .collect();
    record.derived_from.requirement_source = Some(Source {
        name: spec.display().to_string(),
        sha256: crate::validate::hash(spec),
    });
    record
}

fn inconclusive_tool_record(id: String, stls: &[PathBuf], spec: &Path) -> Record {
    let mut record = Record::new(
        id,
        "fasteners",
        env!("CARGO_PKG_VERSION"),
        Judged::Inconclusive,
        EvidenceClass::Unknown,
    );
    record.derived_from.solver = Some("fastener tool access input validation".into());
    record.derived_from.geometry = stls
        .iter()
        .map(|path| Geometry {
            path: path.display().to_string(),
            sha256: crate::validate::hash(path),
            repaired: false,
        })
        .collect();
    record.derived_from.requirement_source = Some(Source {
        name: spec.display().to_string(),
        sha256: crate::validate::hash(spec),
    });
    record
}

/// Whether declared `name` selects the mesh `stem`: the exact stem, else the one
/// case-insensitive match (shared rule, scad_core::model::resolve_name).
fn selects(meshes: &[(String, std::rc::Rc<Mesh>, Containment)], name: &str, stem: &str) -> bool {
    resolve_name(meshes.iter().map(|m| m.0.as_str()), name).is_ok_and(|found| found == stem)
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}
fn extra_error(reason: &'static str, message: String) -> Outcome {
    Outcome::new(Verdict::Inconclusive(reason.into()), Vec::new()).with_stderr(vec![message])
}
fn unverified_geometry(message: impl Into<String>) -> Outcome {
    Outcome::new(Verdict::Degraded("geometry".into()), Vec::new()).with_stderr(vec![message.into()])
}
fn python_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(v) => if *v { "True" } else { "False" }.into(),
        Value::String(v) => format!("'{}'", v.replace('\\', "\\\\").replace('\'', "\\'")),
        Value::Array(values) => format!(
            "[{}]",
            values
                .iter()
                .map(python_repr)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(_) => "{...}".into(),
        _ => value.to_string(),
    }
}
fn vec3(v: &Value, key: &str) -> Result<Point, String> {
    let a = v
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{key} must be [x, y, z]"))?;
    if a.len() != 3 {
        return Err(format!("{key} must be [x, y, z]"));
    }
    let mut p = [0.0; 3];
    for i in 0..3 {
        p[i] = number(&a[i]).ok_or_else(|| format!("{key} must contain numbers"))?;
    }
    Ok(p)
}
fn number(v: &Value) -> Option<f64> {
    num::finite(v, "").ok()
}
/// null keeps meaning "use the default" here, as it always has in fasteners.json.
/// ISO 4762 socket head cap screw hex key size (mm across flats) for nominal thread d.
fn iso_4762_key_af(d: f64) -> Option<f64> {
    socket_head_cap_screws()
        .iter()
        .find(|row| row.standard == "ISO 4762" && (row.d - d).abs() < 1e-9)
        .map(|row| row.s)
}
fn val(v: &Value, key: &str, default: f64) -> Result<f64, String> {
    num::optional(v.get(key).filter(|x| !x.is_null()), key).map(|x| x.unwrap_or(default))
}
/// Readers below default a bad value with `unwrap_or`, so every number is checked here first.
fn fastener_numbers(f: &Value) -> Result<(), String> {
    type Range = fn(f64, &str) -> Result<f64, String>;
    let any: Range = |x, _| Ok(x); // positions along the axis may be negative
    let fields: [(&str, Range); 16] = [
        ("d", num::positive),
        ("length", num::positive),
        ("pitch", num::positive),
        ("head_d", num::positive),
        ("head_h", num::nonneg), // 0 = flush head (p27_fasteners AC-7)
        ("nut_d", num::positive),
        ("nut_h", num::nonneg),
        ("access_mm", num::nonneg),
        ("position_tol", num::nonneg),
        ("thread_from", any),
        ("bite_from", any),
        ("insert_from", any),
        ("nut_at", any),
        ("tool_length_mm", num::positive),
        ("tool_d_mm", num::positive),
        ("wrench_width_mm", num::positive),
    ];
    for (key, range) in fields {
        if let Some(x) = num::optional(f.get(key).filter(|x| !x.is_null()), key)? {
            range(x, key)?;
        }
    }
    if let Some(standard) = f.get("nut_standard").filter(|value| !value.is_null()) {
        match standard.as_str() {
            Some("DIN 934" | "ISO 4032") => {}
            _ => return Err("nut_standard must be `DIN 934` or `ISO 4032`".into()),
        }
    }
    Ok(())
}
fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}
fn inferred_drive_type(f: &Value) -> Option<&'static str> {
    let kind = ["head_type", "head", "spec"]
        .iter()
        .find_map(|key| text(f, key))?
        .to_ascii_lowercase();
    if kind.contains("socket cap")
        || kind.contains("socket-head cap")
        || kind.contains("socket head cap")
    {
        Some("hex_key")
    } else if kind.contains("hex head") || kind.contains("hex-head") {
        Some("wrench")
    } else if (kind.contains("pan") || kind.contains("flat"))
        && (kind.contains("slot") || kind.contains("phillips"))
    {
        Some("screwdriver")
    } else {
        None
    }
}
fn drive_is_wrench(f: &Value) -> bool {
    text(f, "drive_type").or_else(|| inferred_drive_type(f)) == Some("wrench")
}
fn dot(a: Point, b: Point) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Point, s: f64) -> Point {
    a.map(|x| x * s)
}
fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalized(a: Point) -> Point {
    scale(a, 1.0 / norm(a))
}
fn ring(c: Point, ax: Point, r: f64) -> Vec<Point> {
    if r == 0.0 {
        return vec![c];
    }
    let basis = if ax[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = normalized(cross(ax, basis));
    let v = cross(ax, u);
    (0..N)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / N as f64;
            add(c, add(scale(u, r * t.cos()), scale(v, r * t.sin())))
        })
        .collect()
}
// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn samples(a: f64, b: f64) -> Vec<f64> {
    if b <= a {
        return vec![];
    }
    let n = (((b - a) / STEP).ceil() as usize + 1).max(2);
    (0..n)
        .map(|i| a + (b - a) * i as f64 / (n - 1) as f64)
        .collect()
}
fn inside(meshes: &[(String, std::rc::Rc<Mesh>, Containment)], p: Point) -> Vec<usize> {
    meshes
        .iter()
        .enumerate()
        .filter_map(|(i, (_, _, q))| q.contains(p).then_some(i))
        .collect()
}
// Exact zero is the serialized sentinel for an omitted screw pitch.
#[allow(clippy::float_cmp)]
fn pitch(f: &Value) -> f64 {
    const P: &[(f64, f64)] = &[
        (1.6, 0.35),
        (2., 0.4),
        (2.5, 0.45),
        (3., 0.5),
        (3.5, 0.6),
        (4., 0.7),
        (5., 0.8),
        (6., 1.),
        (8., 1.25),
        (10., 1.5),
        (12., 1.75),
        (14., 2.),
        (16., 2.),
        (18., 2.5),
        (20., 2.5),
        (22., 2.5),
        (24., 3.),
        (27., 3.),
        (30., 3.5),
        (33., 3.5),
        (36., 4.),
    ];
    let d = val(f, "d", 0.).unwrap_or(0.);
    val(f, "pitch", 0.)
        .ok()
        .filter(|x| *x != 0.)
        .unwrap_or_else(|| {
            P.iter()
                .find(|(k, _)| *k == d)
                .map(|x| x.1)
                .unwrap_or_else(|| {
                    P.iter()
                        .min_by(|a, b| (a.0 - d).abs().total_cmp(&(b.0 - d).abs()))
                        .map(|x| x.1)
                        .unwrap_or(0.5)
                })
        })
}
fn bite_radius(f: &Value) -> f64 {
    let d = val(f, "d", 0.).unwrap_or(0.);
    ((d - pitch(f)) / 2.0 + 0.04 * d).min(d / 2.0 - 0.01)
}
fn check_one(
    f: &Value,
    meshes: &[(String, std::rc::Rc<Mesh>, Containment)],
    inserts: &Value,
) -> (Vec<String>, Vec<String>) {
    let mut errs = Vec::new();
    let mut warns = Vec::new();
    let s = vec3(f, "start").unwrap_or([0.; 3]);
    let ax = normalized(vec3(f, "axis").unwrap_or([0., 0., 1.]));
    let d = val(f, "d", 0.).unwrap_or(0.);
    let l = val(f, "length", 0.).unwrap_or(0.);
    let hd = val(f, "head_d", 1.8 * d).unwrap_or(1.8 * d);
    let hh = val(f, "head_h", 0.7 * d).unwrap_or(0.7 * d);
    let tf = val(f, "thread_from", 0.).unwrap_or(0.);
    let acc = val(f, "access_mm", 0.).unwrap_or(0.);
    let bf = val(f, "bite_from", tf).unwrap_or(tf);
    let into = text(f, "into");
    let mut empty = |t: f64, r: f64, what: &str, hint: &str| {
        let hits: BTreeSet<_> = ring(add(s, scale(ax, t)), ax, r)
            .iter()
            .flat_map(|p| inside(meshes, *p).into_iter().map(|i| meshes[i].0.clone()))
            .collect();
        if !hits.is_empty() {
            let names = hits.iter().cloned().collect::<Vec<_>>().join(", ");
            errs.push(format!(
                "{what} at {t:+.1} mm (r {r:.2}) by {names} -- Hint: {hint}"
            ));
        }
    };
    for t in samples(-hh, -0.05) {
        empty(
            t,
            hd / 2.,
            "head blocked",
            "move or cut away the part over the head (counterbore), or lower head_d/head_h",
        );
    }
    for t in samples(-hh - acc, -hh - 0.05) {
        empty(
            t,
            hd / 2.,
            "tool access blocked",
            "clear the space over the head for the tool, or lower access_mm",
        );
    }
    for t in samples(0.05, tf - 0.05) {
        empty(
            t,
            d / 2.,
            "shank blocked",
            "enlarge the clearance hole for the shank in that part",
        );
    }
    let tol = val(f, "position_tol", 0.).unwrap_or(0.);
    if tol > 0. {
        let fixed = into.is_some() || text(f, "insert").is_some();
        let end = if fixed || tf != 0. { tf } else { l };
        for t in samples(0.05, end - 0.05) {
            let r = d / 2. + if fixed { tol } else { tol / 2. };
            empty(
                t,
                r,
                &format!(
                    "clearance hole under F + {} = {:0.3} mm (position_tol {tol}, {}, Bethune sec 8-4{})",
                    if fixed { "2T" } else { "T" },
                    d + if fixed { 2. * tol } else { tol },
                    if fixed { "H - 2T = F" } else { "H - T = F" },
                    if fixed { "6" } else { "3" }
                ),
                "enlarge the clearance hole in the part named to the stated diameter, or lower position_tol",
            );
        }
    }
    let axis_pts = samples(tf + 0.05, l);
    let mut bottom = None;
    for (i, t) in axis_pts.iter().enumerate() {
        if !inside(meshes, add(s, scale(ax, *t))).is_empty() {
            if i > 0 {
                bottom = Some(*t);
            }
            break;
        }
    }
    if let Some(b) = bottom.filter(|b| *b < l - 0.3) {
        errs.push(format!("screw bottoms out: tip meets material at +{b:0.1} mm, {:0.1} mm short of seating the head -- Hint: drill the pilot deeper, or shorten the screw (length)",l-b));
    } else {
        for t in samples(tf + 0.05, l) {
            empty(
                t,
                0.35 * d,
                "no pilot",
                "add a hole/relief along the screw path in that part",
            );
        }
    }
    let tgt: Vec<_> = meshes
        .iter()
        .filter(|(n, _, _)| into.is_some_and(|x| selects(meshes, x, n)))
        .collect();
    let p2 = 2. * pitch(f);
    if !tgt.is_empty() && bottom.is_none_or(|b| b >= l - 0.3) {
        let deep = samples((l - 0.3).max(tf + 0.05), l + p2)
            .into_iter()
            .find(|t| {
                tgt.iter()
                    .any(|(_, _, q)| q.contains(add(s, scale(ax, *t))))
            });
        if let Some(x) = deep {
            warns.push(format!("WARN tapped hole ends {:0.1} mm past the tip < 2P = {p2:0.1} mm (Bethune sec 6-13)",(x-l).max(0.)));
        }
    }
    let seat_r = (d / 2. + hd / 2.) / 2. + 0.15;
    if text(f, "seat_external").unwrap_or("").trim().is_empty()
        && !ring(add(s, scale(ax, 0.3)), ax, seat_r)
            .iter()
            .any(|p| !inside(meshes, *p).is_empty())
    {
        errs.push(format!("head seats on nothing at +0.3 mm (r {seat_r:0.2} mm; required: a part face under the head) -- no part under the head -- Hint: move the fastener's start onto the seating face, or declare seat_external with a reason for an interface screw"));
    }
    if !(samples(0.3, l).iter().any(|t| {
        ring(add(s, scale(ax, *t)), ax, d / 2. + 0.6)
            .iter()
            .any(|p| !inside(meshes, *p).is_empty())
    })) {
        errs.push(format!("shank passes through no part (r {:0.2}) -- the screw is in empty space -- Hint: correct start/axis in fasteners.json so the screw passes through the parts",d/2.+0.6));
    }
    if let Some(into) = into {
        if tgt.is_empty() {
            errs.push(format!("'into' part {into:?} matches no positioned STL -- Hint: set \"into\" to the name of a positioned STL (file name without .stl)"));
        } else {
            let rb = bite_radius(f);
            for t in samples(bf + 0.3, l - 0.3) {
                if !ring(add(s, scale(ax, t)), ax, rb)
                    .iter()
                    .all(|p| tgt.iter().any(|(_, _, q)| q.contains(*p)))
                {
                    errs.push(format!("no thread material at {t:+0.1} mm (r {rb:0.2} mm, pilot over {:0.2} mm; required: material for the thread to bite) in {into} -- Hint: shrink the pilot hole or add wall material where the thread must bite",2.*rb));
                }
            }
        }
    }
    if let Some(insert) = text(f, "insert") {
        if let Some(spec) = inserts.get(insert) {
            let il = spec.get("L").and_then(number).unwrap_or(0.);
            let from = val(f, "insert_from", tf).unwrap_or(tf);
            let engagement = (l - from).max(0.).min(il);
            if engagement < il - 0.05 {
                errs.push(format!("thread engagement {engagement:0.1} mm < insert length {il} mm ({insert}, inserts.json) -- Hint: lengthen the screw to reach through the whole insert, or pick a shorter insert"));
            }
        }
    } else if into.is_some()
        && !errs
            .iter()
            .any(|e| e.starts_with("no thread material") || e.starts_with("'into'"))
    {
        let eng = l - bf;
        let mat = text(f, "into_material").unwrap_or("plastic");
        if mat == "aluminium" && eng < 2. * d - 0.05 {
            errs.push(format!("thread engagement {eng:0.1} mm < 2 d = {:0.1} mm (aluminium, Tameson chart 2.0-2.5 d) -- Hint: lengthen the screw or deepen the tapped hole to at least 2 d",2.*d));
        } else if mat == "plastic" && eng < 1.5 * d - 0.05 {
            warns.push(format!("WARN thread engagement {eng:0.1} mm < 1.5 d = {:0.1} mm (plastic, ◇ unverified floor)",1.5*d));
        }
    }
    if let Some((nut_at, nut_height)) = nut_dimensions(f).ok().flatten() {
        let chosen = nut_standard(f);
        match nut_lookup(d, chosen) {
            Some((_, used)) if used == chosen => {}
            Some((af, used)) => warns.push(format!(
                "nut AF for M{d} not in {chosen} table, using {used} ({af} mm)"
            )),
            None => warns.push(format!("nut AF not in {chosen} table, assumed 1.8*d")),
        }
        errs.extend(check_nut(f, meshes, s, ax, d, hd, nut_at, nut_height));
        let protrusion = l - nut_at - nut_height;
        if protrusion < p2 - 0.01 {
            let minimum_length = nut_at + nut_height + p2;
            errs.push(format!(
                "bolt sticks out {protrusion:.1} mm past the nut < 2P = {p2:.1} mm (nut_at {nut_at} + nut_h {nut_height}, Bethune sec 6-11) -- Hint: use a bolt at least {minimum_length} mm long, or a thinner nut/stack"
            ));
        }
    }
    let mut seen = BTreeSet::new();
    errs.retain(|e| seen.insert(e.split(" at ").next().unwrap_or(e).to_string()));
    (errs, warns)
}

/// A faceted cylinder representing the straight shank of a tool, aligned to `axis`.
fn tool_cylinder(center: Point, axis: Point, radius: f64, length: f64) -> Mesh {
    let axis = normalized(axis);
    let basis = if axis[2].abs() < 0.9 {
        [0., 0., 1.]
    } else {
        [1., 0., 0.]
    };
    let u = normalized(cross(axis, basis));
    let v = cross(axis, u);
    let mut vertices = Vec::with_capacity(50);
    for z in [0., length] {
        for i in 0..24 {
            let a = std::f64::consts::TAU * i as f64 / 24.;
            vertices.push(add(
                add(center, scale(axis, z)),
                add(scale(u, radius * a.cos()), scale(v, radius * a.sin())),
            ));
        }
    }
    vertices.push(center);
    vertices.push(add(center, scale(axis, length)));
    let mut faces = Vec::with_capacity(92);
    for i in 0..24u32 {
        let j = (i + 1) % 24;
        faces.push([i, j, i + 24]);
        faces.push([j, j + 24, i + 24]);
        faces.push([48, j, i]);
        faces.push([49, i + 24, j + 24]);
    }
    Mesh { vertices, faces }
}

#[derive(Debug)]
struct ToolAccess {
    blocked: Vec<(String, f64, f64)>,
    overlap_mm3: f64,
    uncertainty_mm3: f64,
}

/// Positioned parts that go on after this screw is driven, so its tool never meets them (`installed_before`).
fn parts_added_later(
    f: &Value,
    meshes: &[(String, std::rc::Rc<Mesh>, Containment)],
) -> Result<Vec<String>, String> {
    let Some(value) = f.get("installed_before") else {
        return Ok(Vec::new());
    };
    let names = value
        .as_array()
        .ok_or("installed_before must be a list of part names")?;
    names
        .iter()
        .map(|name| {
            let name = name
                .as_str()
                .ok_or("installed_before must be a list of part names")?;
            let part = resolve_name(meshes.iter().map(|m| m.0.as_str()), name)
                .map_err(|_| format!("installed_before {name:?} matches no positioned STL"))?;
            if text(f, "into").is_some_and(|into| selects(meshes, into, part)) {
                return Err(format!(
                    "installed_before names {name:?}, the part the screw threads into"
                ));
            }
            Ok(part.to_owned())
        })
        .collect()
}

fn tool_access(
    f: &Value,
    meshes: &[(String, std::rc::Rc<Mesh>, Containment)],
) -> Result<ToolAccess, String> {
    let Some(drive) = text(f, "drive_type").or_else(|| inferred_drive_type(f)) else {
        return Err("no drive_type".to_owned());
    };
    let start = vec3(f, "start")?;
    let axis = normalized(vec3(f, "axis")?);
    let hd = val(f, "head_d", 0.)?;
    let hh = val(f, "head_h", 0.)?;
    if hd <= 0. || hh <= 0. {
        return Err("missing head geometry (head_d/head_h)".into());
    }
    let (radius, length) = match drive {
        // Hex-key envelope = circumradius (s/sqrt 3) of the ISO 4762 key size s for the thread d;
        // `tool_d_mm` overrides it (e.g. ball-end or other head standards).
        "hex_key" => {
            let radius = match val(f, "tool_d_mm", 0.)? {
                d if d > 0. => d / 2.,
                _ => {
                    let d = val(f, "d", 0.)?;
                    let s = iso_4762_key_af(d).ok_or_else(|| {
                        format!("no ISO 4762 hex key size for d={d} mm; set tool_d_mm")
                    })?;
                    s / 3.0_f64.sqrt()
                }
            };
            (radius, val(f, "tool_length_mm", 50.)?)
        }
        // 4 mm is this checker's fallback #2 screwdriver shaft envelope; it is an
        // explicit catalog default because metal_parts.scad has no screwdriver shaft table.
        "screwdriver" => (2.0, val(f, "tool_length_mm", 50.)?),
        "wrench" => {
            if nut_dimensions(f)?.is_none() {
                return Err("missing nut geometry (nut_at/nut_h) for wrench drive".into());
            }
            let width = val(
                f,
                "wrench_width_mm",
                val(f, "nut_d", nut_af(val(f, "d", 0.)?, nut_standard(f)))?,
            )?;
            (width / 2., val(f, "tool_length_mm", 50.)?)
        }
        other => return Err(format!("unknown drive_type {other:?}")),
    };
    let outward = scale(axis, -1.);
    let head_top = add(start, scale(outward, hh));
    let from = add(head_top, scale(outward, 0.2));
    let tool = tool_cylinder(from, outward, radius, length);
    // The faceted tool cylinder is inscribed. Bound its omitted curved sliver by the
    // maximum radial chord deviation times the cylindrical surface area.
    let facet_deviation = radius * (1.0 - (std::f64::consts::PI / 24.0).cos());
    let uncertainty_mm3 = (2.0 * std::f64::consts::PI * radius * length
        + 2.0 * std::f64::consts::PI * radius * radius)
        * facet_deviation;
    let mut blocked = Vec::new();
    let mut overlap_mm3: f64 = 0.0;
    let later = parts_added_later(f, meshes)?;
    let tool_bounds = aabb(&tool);
    for (part, mesh, _) in meshes {
        let apart = aabb(mesh)
            .zip(tool_bounds)
            .is_some_and(|(a, b)| (0..3).any(|k| a[1][k] < b[0][k] || b[1][k] < a[0][k]));
        if apart || later.contains(part) {
            continue;
        }
        let overlap = intersection(mesh, &tool)
            .map_err(|error| format!("Boolean intersection failed for {part}: {error}"))?;
        let volume = overlap.metrics().volume.abs();
        overlap_mm3 = overlap_mm3.max(volume);
        if volume > uncertainty_mm3 {
            let distance = overlap
                .vertices
                .iter()
                .map(|point| dot(sub(*point, head_top), outward))
                .fold(f64::INFINITY, f64::min)
                .max(0.);
            blocked.push((part.clone(), distance, volume));
        }
    }
    Ok(ToolAccess {
        blocked,
        overlap_mm3,
        uncertainty_mm3,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "These independent contract and solver inputs mirror the call-site data model."
)]
fn check_nut(
    f: &Value,
    meshes: &[(String, std::rc::Rc<Mesh>, Containment)],
    start: Point,
    axis: Point,
    d: f64,
    _head_d: f64,
    nut_at: f64,
    nut_height: f64,
) -> Vec<String> {
    let bore = d / 2.0;
    let nut_name = text(f, "nut_part");
    let matches: Vec<_> = meshes
        .iter()
        .filter(|(name, _, _)| nut_name.is_some_and(|want| selects(meshes, want, name)))
        .collect();
    let mut errors = Vec::new();
    if nut_name.is_some() && matches.len() != 1 {
        errors.push(format!(
            "nut_part {:?} matches no positioned STL or is ambiguous -- Hint: give the exact nut part name",
            nut_name.unwrap_or_default()
        ));
        return errors;
    }
    let others: Vec<_> = meshes
        .iter()
        .filter(|candidate| matches.first().is_none_or(|nut| nut.0 != candidate.0))
        .collect();
    let face = add(start, scale(axis, nut_at));
    // explicit nut_d remains the caller override. 0.01 mm³ is the volume tolerance for Boolean noise/contact.
    let standard = nut_standard(f);
    let af = val(f, "nut_d", nut_af(d, standard)).unwrap_or_else(|_| nut_af(d, standard));
    let nut = hex_prism(face, axis, af, nut_height, bore);
    let mut overlaps = Vec::new();
    for (name, mesh, _) in &others {
        if let Ok(overlap) = intersection(mesh, &nut) {
            let volume = overlap.metrics().volume.abs();
            if volume > 0.01 {
                overlaps.push(format!("{name} ({volume:.2} mm³)"));
            }
        }
    }
    if !overlaps.is_empty() {
        errors.push(format!(
            "nut overlaps part material: {} (nut_at {nut_at:.1} mm, nut_h {nut_height:.1} mm) -- Hint: clear the measured overlap from {} by moving the nut or adding a nut pocket",
            overlaps.join(", "), overlaps.join(", ")
        ));
    }
    // Uniform annular samples approximate bearing area. A seat is present when at
    // least half land in material within 0.2 mm behind the bearing face.
    let bearing: Vec<_> = (0..5)
        .flat_map(|ri| {
            (0..24).map(move |ai| {
                let r = bore + (af / 2.0 - bore) * (ri as f64 + 0.5) / 5.0;
                let angle = std::f64::consts::TAU * ai as f64 / 24.0;
                let basis = if axis[2].abs() < 0.9 {
                    [0., 0., 1.]
                } else {
                    [1., 0., 0.]
                };
                let u = normalized(cross(axis, basis));
                let v = cross(axis, u);
                add(
                    add(add(face, scale(axis, -0.05)), scale(u, r * angle.cos())),
                    scale(v, r * angle.sin()),
                )
            })
        })
        .collect();
    let coverage: Vec<_> = others
        .iter()
        .map(|(name, _, q)| {
            let count = bearing.iter().filter(|p| q.contains(**p)).count();
            (name, count)
        })
        .collect();
    let best = coverage.iter().map(|(_, count)| *count).max().unwrap_or(0);
    if best * 2 < bearing.len() {
        let candidates = others
            .iter()
            .map(|(name, _, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let percent = best * 100 / bearing.len();
        errors.push(format!(
            "nut has no seat on {candidates}: support {percent}% (<50%) within 0.2 mm at nut_at {nut_at:.1} mm, nut_h {nut_height:.1} mm -- Hint: add bearing area to {candidates} (at least 50%, within 0.2 mm)"
        ));
    }
    errors
}

fn nut_standard(f: &Value) -> &str {
    text(f, "nut_standard").unwrap_or("DIN 934")
}

fn nut_catalog_af(d: f64, standard: &str) -> Option<f64> {
    nuts()
        .iter()
        .find(|row| row.standard == standard && (row.d - d).abs() < 1e-6)
        .map(|row| row.s)
}

/// AF from the chosen table, else from the other sourced table, with the table actually used; the 1.8*d guess
/// was up to 20 % too wide for M20 and M24 (job 60 review).
fn nut_lookup(d: f64, standard: &str) -> Option<(f64, &'static str)> {
    let order = if standard == "ISO 4032" {
        ["ISO 4032", "DIN 934"]
    } else {
        ["DIN 934", "ISO 4032"]
    };
    order
        .into_iter()
        .find_map(|table| nut_catalog_af(d, table).map(|af| (af, table)))
}

fn nut_af(d: f64, standard: &str) -> f64 {
    nut_lookup(d, standard).map_or(1.8 * d, |(af, _)| af)
}

fn hex_prism(face: Point, axis: Point, af: f64, height: f64, bore: f64) -> Mesh {
    let basis = if axis[2].abs() < 0.9 {
        [0., 0., 1.]
    } else {
        [1., 0., 0.]
    };
    let u = normalized(cross(axis, basis));
    let v = cross(axis, u);
    let outer = af / 3.0_f64.sqrt();
    let inner = bore.min(outer * 0.8);
    let mut vertices = Vec::new();
    for t in [0., height] {
        for i in 0..6 {
            let angle = std::f64::consts::TAU * i as f64 / 6.0;
            vertices.push(add(
                add(add(face, scale(axis, t)), scale(u, outer * angle.cos())),
                scale(v, outer * angle.sin()),
            ));
        }
    }
    for t in [0., height] {
        for i in 0..6 {
            let angle = std::f64::consts::TAU * i as f64 / 6.0;
            vertices.push(add(
                add(add(face, scale(axis, t)), scale(u, inner * angle.cos())),
                scale(v, inner * angle.sin()),
            ));
        }
    }
    let mut faces = Vec::new();
    for i in 0..6 {
        let j = (i + 1) % 6;
        let (a, b, c, e) = (i as u32, j as u32, (j + 6) as u32, (i + 6) as u32);
        faces.extend([[a, b, c], [a, c, e]]);
        let (ia, ib, ic, id) = (12 + i as u32, 12 + j as u32, 18 + j as u32, 18 + i as u32);
        faces.extend([
            [ia, ic, ib],
            [ia, id, ic],
            [a, ia, ib],
            [a, ib, b],
            [a + 6, b + 6, ic],
            [a + 6, ic, id],
        ]);
    }
    Mesh { vertices, faces }
}

fn nut_dimensions(f: &Value) -> Result<Option<(f64, f64)>, String> {
    if f.get("nut_at").is_none_or(Value::is_null) {
        return Ok(None);
    }
    let nut_at = val(f, "nut_at", 0.0)?;
    let nut_height = val(f, "nut_h", 0.0)?;
    if !nut_at.is_finite() || nut_at < 0.0 || !nut_height.is_finite() || nut_height <= 0.0 {
        return Err(format!(
            "fastener {:?}: nut_at needs nut_h > 0 (nut height, mm) and nut_at >= 0",
            text(f, "name").unwrap_or("?")
        ));
    }
    let d = val(f, "d", 0.0)?;
    let head_d = val(f, "head_d", 1.8 * d)?;
    let nut_d = val(f, "nut_d", head_d)?;
    if !nut_d.is_finite() || !d.is_finite() || d <= 0.0 || nut_d <= d {
        return Err(format!(
            "fastener {:?}: nut_d (or head_d) must be finite and larger than d",
            text(f, "name").unwrap_or("?")
        ));
    }
    if f.get("nut_part")
        .is_some_and(|v| !v.is_null() && v.as_str().is_none_or(str::is_empty))
    {
        return Err(format!(
            "fastener {:?}: nut_part must be a non-empty positioned STL name",
            text(f, "name").unwrap_or("?")
        ));
    }
    Ok(Some((nut_at, nut_height)))
}

fn cylinders(f: &Value) -> Vec<(Point, Point, f64)> {
    let s = vec3(f, "start").unwrap_or([0.; 3]);
    let ax = normalized(vec3(f, "axis").unwrap_or([0., 0., 1.]));
    let d = val(f, "d", 0.).unwrap_or(0.);
    let l = val(f, "length", 0.).unwrap_or(0.);
    let hd = val(f, "head_d", 1.8 * d).unwrap_or(1.8 * d);
    let hh = val(f, "head_h", 0.7 * d).unwrap_or(0.7 * d);
    vec![
        (sub(s, scale(ax, hh)), s, hd / 2.),
        (s, add(s, scale(ax, l)), d / 2.),
    ]
}
fn seg_dist(p1: Point, q1: Point, p2: Point, q2: Point) -> f64 {
    let d1 = sub(q1, p1);
    let d2 = sub(q2, p2);
    let r = sub(p1, p2);
    let a = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    if a <= 1e-12 && e <= 1e-12 {
        return norm(r);
    }
    if a <= 1e-12 {
        return norm(sub(p1, add(p2, scale(d2, (f / e).clamp(0., 1.)))));
    }
    if e <= 1e-12 {
        return norm(sub(p2, add(p1, scale(d1, (-dot(d1, r) / a).clamp(0., 1.)))));
    }
    let c = dot(d1, r);
    let b = dot(d1, d2);
    let den = a * e - b * b;
    let mut s = if den > 1e-12 {
        ((b * f - c * e) / den).clamp(0., 1.)
    } else {
        0.
    };
    let mut t = (b * s + f) / e;
    if t < 0. {
        t = 0.;
        s = (-c / a).clamp(0., 1.)
    } else if t > 1. {
        t = 1.;
        s = ((b - c) / a).clamp(0., 1.)
    }
    norm(sub(add(p1, scale(d1, s)), add(p2, scale(d2, t))))
}
fn crossings(fs: &[Value]) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let mut judged = 0usize;
    for i in 0..fs.len() {
        for j in i + 1..fs.len() {
            judged = judged.saturating_add(1);
            let a = cylinders(&fs[i]);
            let b = cylinders(&fs[j]);
            let gap = a
                .iter()
                .flat_map(|(p, q, r)| {
                    b.iter()
                        .map(move |(u, v, s)| seg_dist(*p, *q, *u, *v) - r - s)
                })
                .fold(f64::INFINITY, f64::min);
            if gap < CROSS_MARGIN {
                out.push(format!("fasteners cross: {} / {} (gap {gap:0.2} mm < {CROSS_MARGIN}) -- Hint: move one fastener or shorten it so the two do not meet",text(&fs[i],"name").unwrap_or("?"),text(&fs[j],"name").unwrap_or("?")));
            }
        }
    }
    (out, judged)
}
fn mount_count(
    m: &Value,
    fs: &[Value],
    meshes: &[(String, std::rc::Rc<Mesh>, Containment)],
) -> Option<usize> {
    let part = text(m, "part")?;
    let on = text(m, "on")?;
    let pm: Vec<_> = meshes
        .iter()
        .filter(|(n, _, _)| selects(meshes, part, n))
        .collect();
    if pm.is_empty() {
        return None;
    }
    let mut count = 0;
    for f in fs {
        if !text(f, "into").is_some_and(|x| x.eq_ignore_ascii_case(on)) {
            continue;
        }
        let s = vec3(f, "start").unwrap_or([0.; 3]);
        let ax = normalized(vec3(f, "axis").unwrap_or([0., 0., 1.]));
        let d = val(f, "d", 0.).unwrap_or(0.);
        let l = val(f, "length", 0.).unwrap_or(0.);
        let r = d / 2. + 0.75;
        if samples(0.05, l).iter().any(|t| {
            ring(add(s, scale(ax, *t)), ax, r)
                .iter()
                .any(|p| pm.iter().any(|(_, _, q)| q.contains(*p)))
        }) {
            count += 1
        }
    }
    Some(count)
}

fn face_data(mesh: &Mesh) -> Vec<(Point, Point, f64)> {
    mesh.faces
        .iter()
        .map(|face| {
            let a = mesh.vertices[face[0] as usize];
            let b = mesh.vertices[face[1] as usize];
            let c = mesh.vertices[face[2] as usize];
            let raw = cross(sub(b, a), sub(c, a));
            let twice = norm(raw);
            (
                scale(add(add(a, b), c), 1. / 3.),
                if twice > 0. {
                    scale(raw, 1. / twice)
                } else {
                    [0.; 3]
                },
                twice / 2.,
            )
        })
        .collect()
}
// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn covered_host_holes(
    m: &Value,
    meshes: &[(String, std::rc::Rc<Mesh>, Containment)],
) -> Vec<Point> {
    let Some(part) = text(m, "part") else {
        return vec![];
    };
    let Some(on) = text(m, "on") else {
        return vec![];
    };
    let ps: Vec<_> = meshes
        .iter()
        .filter(|(n, _, _)| selects(meshes, part, n))
        .collect();
    let hs: Vec<_> = meshes
        .iter()
        .filter(|(n, _, _)| selects(meshes, on, n))
        .collect();
    if ps.len() != 1 || hs.is_empty() {
        return vec![];
    }
    let mesh = &ps[0].1;
    let faces = face_data(mesh);
    let rims = hs
        .iter()
        .flat_map(|(_, host, _)| mesh_edges(host))
        .collect::<Vec<_>>();
    // Every flat face group of the part is a possible contact plane, however small a share of the part it is.
    let mut planes = BTreeSet::new();
    for (c, n, _) in &faces {
        let off = (dot(*n, *c) * 10.).round() as i64;
        planes.insert((n.map(|x| (x * 1000.).round() as i64), off));
    }
    // A curved part has thousands of small planes: share the sampling effort between them.
    let least = (2_000_000 / planes.len().max(1)).clamp(200, 20_000);
    let mut result = Vec::new();
    for (nv_i, off_i) in planes {
        let nv = nv_i.map(|x| x as f64 / 1000.);
        let off = off_i as f64 / 10.;
        let selected: Vec<usize> = faces
            .iter()
            .enumerate()
            .filter_map(|(i, (c, n, _))| {
                ((dot(*n, nv) > 1. - 1e-3) && (dot(*c, nv) - off).abs() < 0.1).then_some(i)
            })
            .collect();
        let area: f64 = selected.iter().map(|i| faces[*i].2).sum();
        if area < 1. {
            continue;
        }
        let submesh = mesh_from_faces(mesh, &selected);
        // The host's own edges mark a hole at any face size; samples alone get too sparse on a large face.
        let mut candidates = Vec::new();
        let touches = |p: Point| {
            hs.iter()
                .any(|(_, _, q)| q.contains(add(p, scale(nv, 0.3))))
        };
        for (from, to, normals) in &rims {
            let depth = |p: &Point| dot(*p, nv) - off;
            let near = |p: &Point| depth(p) > -0.1 && depth(p) < 0.3;
            let top = |n: &Point| dot(*n, nv) < -1. + 1e-3;
            if !near(from) || !near(to) || !normals.iter().any(top) || normals.iter().all(top) {
                continue;
            }
            // Step 0.05 mm off the host's wall into the opening: a hole of the same size in the part is no cover.
            let wall = normals
                .iter()
                .find(|n| !top(n))
                .copied()
                .unwrap_or_default();
            let out = sub(wall, scale(nv, dot(wall, nv)));
            let out = scale(out, 0.05 / norm(out).max(1e-9));
            // 1 mm steps stay linked under the 1.5 mm grouping distance below.
            let steps = norm(sub(*to, *from)).ceil().max(1.) as usize;
            for i in 0..steps {
                let p = add(*from, scale(sub(*to, *from), i as f64 / steps as f64));
                let p = add(sub(p, scale(nv, depth(&p))), out);
                if ps[0].2.contains(sub(p, scale(nv, 0.3))) && !touches(p) {
                    candidates.push(p);
                }
            }
        }
        let count = ((16. * area) as usize).clamp(least, 400_000);
        let mut touching = !candidates.is_empty();
        for p in sampling::sample_surface_seed_zero(&submesh, count) {
            if touches(p) {
                touching = true;
            } else {
                candidates.push(p);
            }
        }
        if !touching {
            continue;
        }
        // Keep sub-millimetre holes distinct; half-millimetre quantization merges them.
        candidates.sort_by_key(|p| p.map(|x| (x * 20.).round() as i64));
        candidates.dedup_by_key(|p| p.map(|x| (x * 20.).round() as i64));
        let mut grid: BTreeMap<[i64; 3], Vec<usize>> = BTreeMap::new();
        for (i, p) in candidates.iter().enumerate() {
            grid.entry(p.map(|x| (x / 1.5).floor() as i64))
                .or_default()
                .push(i);
        }
        let mut seen = vec![false; candidates.len()];
        for start in 0..candidates.len() {
            if seen[start] {
                continue;
            }
            let mut stack = vec![start];
            seen[start] = true;
            let mut group = Vec::new();
            while let Some(i) = stack.pop() {
                group.push(candidates[i]);
                let cell = candidates[i].map(|x| (x / 1.5).floor() as i64);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            if let Some(neighbors) =
                                grid.get(&[cell[0] + dx, cell[1] + dy, cell[2] + dz])
                            {
                                for &j in neighbors {
                                    if !seen[j] && norm(sub(candidates[i], candidates[j])) <= 1.5 {
                                        seen[j] = true;
                                        stack.push(j);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if group.len() < 3 {
                continue;
            }
            let mut low = [f64::INFINITY; 3];
            let mut high = [f64::NEG_INFINITY; 3];
            for p in &group {
                for k in 0..3 {
                    low[k] = low[k].min(p[k]);
                    high[k] = high[k].max(p[k]);
                }
            }
            if (0..3).any(|k| high[k] - low[k] > 20.) {
                continue;
            }
            let center = scale(
                group.iter().copied().fold([0.; 3], add),
                1. / group.len() as f64,
            );
            let q = add(center, scale(nv, 0.3));
            if hs.iter().any(|(_, _, h)| h.contains(add(q, scale(nv, 1.)))) {
                continue;
            }
            let mut surrounded = false;
            for r in [3., 6., 10.] {
                let count = ring(q, nv, r)
                    .iter()
                    .filter(|p| hs.iter().any(|(_, _, h)| h.contains(**p)))
                    .count();
                if count as f64 / N as f64 > 0.9 {
                    surrounded = true;
                    break;
                }
            }
            if surrounded {
                let ok = m
                    .get("covered_ok")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_array())
                    .filter_map(|a| {
                        if a.len() != 3 {
                            return None;
                        }
                        Some([number(&a[0])?, number(&a[1])?, number(&a[2])?])
                    })
                    .collect::<Vec<_>>();
                if !ok.iter().any(|p| norm(sub(center, *p)) < 3.)
                    && !result.iter().any(|p| norm(sub(center, *p)) < 1.)
                {
                    result.push(center);
                }
            }
        }
    }
    result
}
/// Every edge once, with the unit normals of the faces that share it (matched by position: STL faces share no indices).
fn mesh_edges(mesh: &Mesh) -> Vec<(Point, Point, Vec<Point>)> {
    let mut edges: BTreeMap<[[u64; 3]; 2], (Point, Point, Vec<Point>)> = BTreeMap::new();
    for (face, (_, n, _)) in mesh.faces.iter().zip(face_data(mesh)) {
        let v = face.map(|i| mesh.vertices[i as usize]);
        for (a, b) in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])] {
            let mut key = [a, b].map(|p| p.map(|x| (x + 0.).to_bits()));
            key.sort_unstable();
            edges.entry(key).or_insert((a, b, vec![])).2.push(n);
        }
    }
    edges.into_values().collect()
}
// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn mesh_from_faces(mesh: &Mesh, selected: &[usize]) -> Mesh {
    let mut out = Mesh::default();
    for &i in selected {
        let f = mesh.faces[i];
        let base = out.vertices.len() as u32;
        for ix in f {
            out.vertices.push(mesh.vertices[ix as usize]);
        }
        out.faces.push([base, base + 1, base + 2]);
    }
    out
}

fn read_json(path: &Path) -> Result<Value, String> {
    let b = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", path.display()))
}
fn list_stls(project: &Path) -> Vec<PathBuf> {
    let dir = project.join("build/positioned");
    let mut v = fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("stl"))
        })
        .collect::<Vec<_>>();
    v.sort();
    v
}
fn leaky(mesh: &Mesh) -> bool {
    let mut counts: HashMap<[u32; 2], usize> = HashMap::new();
    for &[a, b, c] in &mesh.faces {
        for (x, y) in [(a, b), (b, c), (c, a)] {
            *counts.entry([x.min(y), x.max(y)]).or_default() += 1;
        }
    }
    counts.values().any(|n| n % 2 == 1)
}
fn render(
    project: &Path,
    names: &[String],
    outdir: &str,
    defs: Option<&Value>,
) -> Result<Vec<PathBuf>, String> {
    let assembly = project.join("assembly.scad");
    if !assembly.is_file() {
        return Err("instances declared but no assembly.scad here".into());
    }
    let dest = project.join(outdir);
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let cache = env::var("SCAD_NO_CACHE").as_deref() != Ok("1");
    let mut out = Vec::new();
    for name in names {
        let stl = dest.join(format!("{name}.stl"));
        let explicit = defs.is_some();
        let mut defines = Vec::new();
        if let Some(vals) = defs.and_then(|x| x.get(name)).and_then(Value::as_object) {
            for (k, v) in vals {
                let rendered = match v {
                    Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
                    _ => v.to_string(),
                };
                defines.push(format!("{k}={rendered}"));
            }
        } else {
            defines.push(format!(
                "MODE={}",
                serde_json::to_string("part").unwrap_or_default()
            ));
            defines.push(format!(
                "PART={}",
                serde_json::to_string(name).unwrap_or_default()
            ));
        }
        // content-keyed like validate's renders: mtimes lie under clock skew
        let flags = if explicit {
            "Manifold binstl hardwarnings"
        } else {
            "Manifold binstl"
        };
        let key = cache
            .then(|| crate::validate::render_cache_key(project, &assembly, flags, &defines))
            .flatten();
        let record = crate::validate::render_record(&stl);
        crate::validate::guard_build_path(project, &stl)
            .map_err(|error| format!("unsafe build output path: {error}"))?;
        if key
            .as_deref()
            .is_some_and(|key| crate::validate::render_record_matches(&record, key, &stl))
        {
            out.push(stl);
            continue;
        }
        let mut cmd = Command::new(crate::process::openscad());
        cmd.current_dir(project).args(["--backend=Manifold"]);
        if explicit {
            cmd.arg("--hardwarnings");
        }
        for define in &defines {
            cmd.arg("-D").arg(define);
        }
        let status = crate::process::run_with_timeout(
            cmd.arg("-o")
                .arg(&stl)
                .args(["--export-format=binstl"])
                .arg(&assembly),
            crate::process::render_timeout(),
        )
        .map_err(|e| match e {
            crate::process::RunError::Io(e) => format!("cannot run OpenSCAD: {e}"),
            crate::process::RunError::TimedOut => crate::process::timeout_message(),
        })?;
        if status.truncated {
            let _ = fs::remove_file(&stl);
            return Err(format!(
                "OpenSCAD output exceeded the {} byte capture limit; render is incomplete",
                crate::process::MAX_PROCESS_OUTPUT
            ));
        }
        if !status.status.success() {
            let _ = fs::remove_file(&stl);
            return Err(format!("instances failed to render: {}", stl.display()));
        }
        if let Some(key) = key {
            crate::validate::write_render_record(&record, &key, &stl);
        }
        out.push(stl);
    }
    Ok(out)
}
/// Run against the project tree. `stls` is empty for the default positioned STL set.
pub fn run(project: &Path, fasteners_path: &Path, stls: &[PathBuf]) -> Outcome {
    run_with_assets(project, fasteners_path, stls, None)
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn run_with_assets(
    project: &Path,
    fasteners_path: &Path,
    stls: &[PathBuf],
    mut assets: Option<&mut crate::mesh_assets::MeshAssets>,
) -> Outcome {
    let data = match read_json(&project.join(fasteners_path)) {
        Ok(v) => v,
        Err(e) => return usage(format!("bad {}: {e}", fasteners_path.display())),
    };
    let mounts = data
        .get("mounts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (i, mount) in mounts.iter().enumerate() {
        if text(mount, "part").is_none() || text(mount, "on").is_none() {
            return usage(format!(
                "bad {}: mount #{i} needs \"part\" and \"on\"",
                fasteners_path.display()
            ));
        }
    }
    let instances = data
        .get("instances")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let purchased = data
        .get("purchased")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (name, defs) in &purchased {
        let valid_name =
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let valid_defs = defs.as_object().is_some_and(|o| {
            !o.is_empty()
                && o.iter().all(|(key, value)| {
                    let mut chars = key.chars();
                    chars
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
                        && (value.is_string() || value.is_number())
                })
        });
        if !valid_name || !valid_defs {
            return usage(format!(
                "bad {}: purchased {name:?}: needs {{-D name: string or number}}",
                fasteners_path.display()
            ));
        }
    }
    let allf = if data.is_array() {
        data.as_array().cloned()
    } else {
        data.get("fasteners").and_then(Value::as_array).cloned()
    };
    let Some(allf) = allf else {
        return usage("bad fasteners: expected an array or object with fasteners");
    };
    let no_start: Vec<_> = allf
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            f.is_object()
                && f.get("start").is_none()
                && ["name", "axis", "d", "length"]
                    .iter()
                    .any(|k| f.get(k).is_some())
        })
        .map(|(i, f)| {
            text(f, "name")
                .map(str::to_owned)
                .unwrap_or_else(|| format!("#{}", i + 1))
        })
        .collect();
    if !no_start.is_empty() {
        return usage(format!(
            "bad {}: fastener(s) without \"start\": {}",
            fasteners_path.display(),
            no_start.join(", ")
        ));
    }
    let mut fs = allf
        .into_iter()
        .filter(|f| f.get("start").is_some())
        .collect::<Vec<_>>();
    for f in &fs {
        for k in ["name", "axis", "d", "length"] {
            if f.get(k).is_none() {
                return usage(format!(
                    "bad {}: missing field {k}",
                    fasteners_path.display()
                ));
            }
        }
        if let Err(error) = fastener_numbers(f) {
            return usage(format!(
                "bad {}: fastener {}: {error}",
                fasteners_path.display(),
                text(f, "name").unwrap_or("?")
            ));
        }
        if let Err(error) = nut_dimensions(f) {
            return usage(format!("bad {}: {error}", fasteners_path.display()));
        }
        let tol = match val(f, "position_tol", 0.) {
            Ok(x) => x,
            Err(e) => return usage(format!("bad {}: {e}", fasteners_path.display())),
        };
        if !tol.is_finite() || tol < 0. {
            return usage(format!(
                "bad {}: fastener {}: position_tol must be a number >= 0 mm",
                fasteners_path.display(),
                text(f, "name").unwrap_or("?")
            ));
        }
        if tol > 0.
            && (text(f, "into").is_some() || text(f, "insert").is_some())
            && val(f, "thread_from", 0.).unwrap_or(0.) <= 0.
        {
            return usage(format!(
                "bad {}: fastener {}: position_tol on a screw into a part needs thread_from (where the clearance hole ends and the thread starts)",
                fasteners_path.display(),
                text(f, "name").unwrap_or("?")
            ));
        }
    }
    let Some(skill_root) = crate::strength::skill_root() else {
        return usage("cannot locate the skill's references/inserts.json");
    };
    let refpath = skill_root.join("references/inserts.json");
    let inserts = match read_json(&refpath) {
        Ok(v) => v,
        Err(e) => return usage(e),
    };
    for f in &mut fs {
        if let Some(ins) = text(f, "insert")
            && inserts.get(ins).is_none()
        {
            let accepted = inserts
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(k, _)| !k.starts_with('_'))
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>()
                .join(", ");
            return extra_error(
                "unknown insert",
                format!(
                    "bad {}: fastener {:?}: unknown insert {ins:?} (accepted: {accepted})",
                    fasteners_path.display(),
                    text(f, "name").unwrap_or("?")
                ),
            );
        }
        let mut mat = f
            .get("into_material")
            .map(|v| {
                v.as_str().map(str::to_owned).unwrap_or_else(|| {
                    if v.is_null() {
                        "None".into()
                    } else {
                        v.to_string()
                    }
                })
            })
            .unwrap_or_else(|| "plastic".into())
            .to_ascii_lowercase();
        if mat == "aluminum" {
            mat = "aluminium".into()
        }
        if mat != "plastic" && mat != "aluminium" {
            let original = f.get("into_material").map(python_repr).unwrap_or_default();
            return extra_error(
                "unknown into_material",
                format!(
                    "bad {}: fastener {:?}: unknown into_material {original} (accepted: plastic, aluminium, aluminum)",
                    fasteners_path.display(),
                    text(f, "name").unwrap_or("?")
                ),
            );
        }
        if let Some(o) = f.as_object_mut() {
            o.insert("into_material".into(), Value::String(mat));
        }
    }
    let mut paths = if stls.is_empty() {
        list_stls(project)
    } else {
        stls.iter()
            .map(|p| {
                if p.is_absolute() {
                    p.clone()
                } else {
                    project.join(p)
                }
            })
            .collect()
    };
    if !instances.is_empty() && stls.is_empty() {
        let names = instances
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if names.len() != instances.len() {
            return usage("bad instances: expected string names");
        }
        match render(project, &names, "build/positioned", None) {
            Ok(v) => paths.extend(v),
            Err(e) => return unverified_geometry(e),
        }
    }
    paths.sort();
    paths.dedup();
    if paths.is_empty() || fs.is_empty() {
        return unverified_geometry("no positioned STLs or no fasteners -- nothing checked");
    }
    let measured_paths = paths.clone();
    if !purchased.is_empty() {
        let names = purchased.keys().cloned().collect::<Vec<_>>();
        let defs = Value::Object(purchased.clone());
        match render(project, &names, "build/purchased", Some(&defs)) {
            Ok(v) => paths.extend(v),
            Err(e) => return unverified_geometry(e),
        }
    }
    let mut meshes = Vec::new();
    for p in paths {
        let mesh = match if let Some(assets) = assets.as_deref_mut() {
            assets.load(&p)
        } else {
            scad_mesh::load(&p).map(std::rc::Rc::new)
        } {
            Ok(m) => m,
            Err(e) => return usage(format!("cannot load {}: {e}", p.display())),
        };
        if leaky(&mesh) {
            return unverified_geometry(format!(
                "not watertight, screw paths cannot be tested: {} -- re-export closed meshes",
                p.file_stem().and_then(|x| x.to_str()).unwrap_or("?")
            ));
        }
        let Some(q) = Containment::new(&mesh) else {
            return usage(format!("{} contains no geometry", p.display()));
        };
        meshes.push((
            p.file_stem()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_owned(),
            mesh,
            q,
        ));
    }
    // Case-only duplicate STLs would make a declared name pick either part: refuse them.
    let declared = fs
        .iter()
        .flat_map(|f| [text(f, "into"), text(f, "nut_part")])
        .chain(mounts.iter().flat_map(|m| [text(m, "part"), text(m, "on")]))
        .flatten();
    for name in declared {
        if let Err(error @ ResolveError::Ambiguous(..)) =
            resolve_name(meshes.iter().map(|m| m.0.as_str()), name)
        {
            return usage(format!("fasteners.json: {error}"));
        }
    }
    let mut lines = Vec::new();
    let mut records = Vec::new();
    let mut untraceable = Vec::new();
    let mut pending_tool_records = Vec::new();
    let spec = project.join(fasteners_path);
    let mut record = |id: String, passed: bool| {
        if let Err(message) = scad_core::record::push(
            &sampled_record(id, passed, &measured_paths, &spec),
            &mut records,
        ) {
            untraceable.push(message);
        }
    };
    let mut nbad = 0;
    let mut ntool_unknown = 0;
    let mut ntool_missing = 0;
    let mut ntool_blocked = 0;
    let mut fastener_judged = 0usize;
    let mut mount_judged = 0usize;
    let mut ntool_judged = 0usize;
    for f in &fs {
        fastener_judged = fastener_judged.saturating_add(1);
        let (errs, warns) = check_one(f, &meshes, &inserts);
        record(
            format!("fasteners {}", text(f, "name").unwrap_or("?")),
            errs.is_empty(),
        );
        nbad += usize::from(!errs.is_empty());
        lines.push(format!(
            "{}{}",
            if errs.is_empty() { "OK   " } else { "FAIL " },
            text(f, "name").unwrap_or("?")
        ));
        lines.extend(errs.into_iter().chain(warns).map(|e| format!("       {e}")));

        let name = text(f, "name").unwrap_or("?");
        match tool_access(f, &meshes) {
            Ok(access) => {
                ntool_judged = ntool_judged.saturating_add(1);
                let blocked = !access.blocked.is_empty();
                if blocked {
                    ntool_blocked += 1;
                }
                for (part, distance, _) in &access.blocked {
                    lines.push(format!(
                        "FAIL tool cannot reach {name}: blocked by {part} at {distance:.1} mm from the head"
                    ));
                }
                lines.push(format!(
                    "{} tool access {name}: maximum measured overlap {:.4} mm³; {}",
                    if blocked { "FAIL" } else { "PASS" },
                    access.overlap_mm3,
                    if drive_is_wrench(f) {
                        "wrench head width cylinder approximation"
                    } else {
                        "tool shank envelope"
                    }
                ));
                if let Some(later) = f.get("installed_before") {
                    lines.push(format!(
                        "       declared installed before {later}: tool access not checked against it"
                    ));
                }
                pending_tool_records.push(tool_record(
                    format!("fasteners tool access {name}"),
                    &measured_paths,
                    &spec,
                    access.overlap_mm3,
                    access.uncertainty_mm3,
                    blocked,
                ));
            }
            Err(message) if message == "no drive_type" => {
                ntool_missing += 1;
                lines.push(format!("NOT CHECKED tool access {name}: no drive_type"));
                lines.push("       Hint: set drive_type to hex_key, screwdriver, or wrench".into());
            }
            Err(message) => {
                ntool_judged = ntool_judged.saturating_add(1);
                ntool_unknown += 1;
                lines.push(format!("INCONCLUSIVE tool access {name}: {message}"));
                pending_tool_records.push(inconclusive_tool_record(
                    format!("fasteners tool access {name}"),
                    &measured_paths,
                    &spec,
                ));
            }
        }
    }
    let (cross, crossing_pairs_judged) = crossings(&fs);
    let crossing_judged = crossing_pairs_judged;
    for i in 0..cross.len() {
        record(format!("fasteners crossing {}", i + 1), false);
    }
    lines.extend(cross.iter().map(|e| format!("FAIL {e}")));
    let mut mount_failures = Vec::new();
    for m in &mounts {
        mount_judged = mount_judged.saturating_add(1);
        let part = text(m, "part").unwrap_or("?");
        let on = text(m, "on").unwrap_or("?");
        let k = mount_count(m, &fs, &meshes);
        let need = m.get("min").and_then(Value::as_i64).unwrap_or(1).max(0) as usize;
        let mut mount_failed = false;
        if k.is_none() {
            lines.push(format!("FAIL mount {part} -> {on}: part matches no positioned STL -- Hint: name a positioned STL (file name without .stl) in the mount's \"part\""));
            mount_failed = true;
        } else if k.unwrap_or(0) < need {
            let n = k.unwrap_or(0);
            lines.push(if n==0{format!("FAIL mount {part} -> {on}: no declared fastener goes through it into {on} -- Hint: declare the screw in fasteners.json with this part in its path and \"into\": \"{on}\"")}else{format!("FAIL mount {part} -> {on}: {n} fastener(s), need {need} -- Hint: declare more fasteners through it into {on}, or lower the mount's \"min\"")});
            mount_failed = true;
        } else {
            lines.push(format!(
                "OK   mount {part} -> {on}: {} fastener(s)",
                k.unwrap_or(0)
            ));
        }
        if k.is_some() {
            for c in covered_host_holes(m, &meshes) {
                lines.push(format!("FAIL mount {part} -> {on}: covers host hole at ({:.1}, {:.1}, {:.1}) -- no declared fastener uses it; Hint: add a hole/relief, declare its screw, or list it in covered_ok",c[0],c[1],c[2]));
                mount_failed = true;
            }
        }
        record(format!("fasteners mount {part} -> {on}"), !mount_failed);
        mount_failures.push(mount_failed);
    }
    lines.push(format!(
        "fasteners: {}/{} OK, {} crossing pair(s){}",
        fs.len().saturating_sub(nbad),
        fs.len(),
        cross.len(),
        if mounts.is_empty() {
            String::new()
        } else {
            format!(
                ", mounts {}/{} OK",
                mount_failures.iter().filter(|failed| !**failed).count(),
                mounts.len()
            )
        }
    ));
    drop(record);
    for tool_record in pending_tool_records {
        if let Err(message) = scad_core::record::push(&tool_record, &mut records) {
            untraceable.push(message);
        }
    }
    // FAIL first; a PASS that cannot be traced to hashed inputs is INCONCLUSIVE, never PASS.
    let verdict = finish_verdict(
        nbad > 0 || !cross.is_empty() || mount_failures.contains(&true) || ntool_blocked > 0,
        ntool_unknown > 0,
        ntool_missing > 0,
        &mut untraceable,
        &mut lines,
        fastener_judged + crossing_judged + mount_judged + ntool_judged,
    );
    Outcome {
        json: Some(serde_json::json!({ "records": records })),
        ..Outcome::new(verdict, lines)
    }
}

fn finish_verdict(
    failed: bool,
    tool_unknown: bool,
    tool_missing: bool,
    untraceable: &mut Vec<String>,
    lines: &mut Vec<String>,
    checked: usize,
) -> Verdict {
    if failed {
        Verdict::Fail
    } else if tool_unknown {
        Verdict::Inconclusive("fasteners-tool-access-unknown".to_owned())
    } else if !untraceable.is_empty() {
        lines.append(untraceable);
        Verdict::Inconclusive("fasteners-untraceable".to_owned())
    } else if tool_missing {
        Verdict::NotApplicable("none".to_owned())
    } else if checked == 0 {
        Verdict::Done
    } else {
        judged_pass(checked)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod formula_registry_tests {
    use super::seg_dist;
    #[test]
    fn formula_col_001_reference_unit_spheres() {
        assert!(
            (seg_dist([0., 0., 0.], [0., 0., 0.], [5., 0., 0.], [5., 0., 0.]) - 5.).abs() < 1e-12
        );
    }
    #[test]
    fn formula_col_001_negative_overlapping_spheres() {
        let gap = seg_dist([0., 0., 0.], [0., 0., 0.], [1.5, 0., 0.], [1.5, 0., 0.]) - 1. - 1.;
        assert!(gap < 0.);
    }
    #[test]
    fn formula_geo_002_reference_point_distance() {
        assert!(
            (seg_dist([1., 2., 3.], [1., 2., 3.], [4., 6., 3.], [4., 6., 3.]) - 5.).abs() < 1e-12
        );
    }
    #[test]
    fn formula_geo_002_negative_clearance_limit() {
        assert!(seg_dist([1., 2., 3.], [1., 2., 3.], [4., 6., 3.], [4., 6., 3.]) < 5.5);
    }
}

#[cfg(test)]
mod judged_count_contract_tests {
    use super::{Verdict, judged_pass};

    #[test]
    fn judged_count_is_preserved_and_zero_is_done() {
        assert_eq!(
            judged_pass(2),
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
        assert_eq!(judged_pass(0), Verdict::Done);
    }
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}
