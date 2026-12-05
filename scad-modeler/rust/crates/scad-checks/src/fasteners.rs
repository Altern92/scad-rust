//! Positioned fastener path, engagement, mounting, and host-hole checks.
use scad_core::model::{ResolveError, resolve_name};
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
    extra: &[("unknown insert", 4), ("unknown into_material", 4)],
};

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
fn val(v: &Value, key: &str, default: f64) -> Result<f64, String> {
    num::optional(v.get(key).filter(|x| !x.is_null()), key).map(|x| x.unwrap_or(default))
}
/// Readers below default a bad value with `unwrap_or`, so every number is checked here first.
fn fastener_numbers(f: &Value) -> Result<(), String> {
    type Range = fn(f64, &str) -> Result<f64, String>;
    let any: Range = |x, _| Ok(x); // positions along the axis may be negative
    let fields: [(&str, Range); 13] = [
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
    ];
    for (key, range) in fields {
        if let Some(x) = num::optional(f.get(key).filter(|x| !x.is_null()), key)? {
            range(x, key)?;
        }
    }
    Ok(())
}
fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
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
    // The catalog's standard metric nut across-flats values; explicit nut_d remains
    // the caller override. 0.01 mm³ is the volume tolerance for Boolean noise/contact.
    let af = val(f, "nut_d", nut_af(d)).unwrap_or_else(|_| nut_af(d));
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

fn nut_af(d: f64) -> f64 {
    const TABLE: &[(f64, f64)] = &[
        (3., 5.5),
        (4., 7.),
        (5., 8.),
        (6., 10.),
        (8., 13.),
        (10., 17.),
        (12., 19.),
        (14., 22.),
        (16., 24.),
        (18., 27.),
        (20., 30.),
        (22., 32.),
        (24., 36.),
    ];
    TABLE
        .iter()
        .find(|(size, _)| (*size - d).abs() < 1e-6)
        .map_or(1.8 * d, |(_, af)| *af)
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
fn crossings(fs: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..fs.len() {
        for j in i + 1..fs.len() {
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
    out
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
    let base = sampling::sample_surface_even_seed_zero(mesh, 20_000);
    if base.is_empty() {
        return vec![];
    }
    let touch = base
        .iter()
        .map(|sample| {
            hs.iter()
                .any(|(_, _, q)| q.contains(add(sample.point, scale(faces[sample.face].1, 0.3))))
        })
        .collect::<Vec<_>>();
    if !touch.iter().any(|x| *x) {
        return vec![];
    }
    let mut planes: BTreeMap<([i64; 3], i64), Vec<usize>> = BTreeMap::new();
    for (i, sample) in base.iter().enumerate() {
        if !touch[i] {
            continue;
        }
        let n = faces[sample.face].1;
        let off = (dot(n, sample.point) * 10.).round() as i64;
        let key = (n.map(|x| (x * 1000.).round() as i64), off);
        planes.entry(key).or_default().push(i);
    }
    let mut result = Vec::new();
    for ((nv_i, off_i), idx) in planes {
        if idx.len() < 3 {
            continue;
        }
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
        let count = 20_000usize.max((4. * area) as usize).min(400_000);
        let extra = sampling::sample_surface_seed_zero(&submesh, count);
        let mut candidates = Vec::new();
        for (i, sample) in base.iter().enumerate() {
            if dot(faces[sample.face].1, nv) > 1. - 1e-3
                && (dot(sample.point, nv) - off).abs() < 0.1
                && !touch[i]
            {
                candidates.push(sample.point);
            }
        }
        for p in extra {
            let is_touch = hs
                .iter()
                .any(|(_, _, q)| q.contains(add(p, scale(nv, 0.3))));
            if !is_touch {
                candidates.push(p);
            }
        }
        candidates.sort_by_key(|p| p.map(|x| (x * 2.).round() as i64));
        candidates.dedup_by_key(|p| p.map(|x| (x * 2.).round() as i64));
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
    let mut nbad = 0;
    for f in &fs {
        let (errs, warns) = check_one(f, &meshes, &inserts);
        nbad += usize::from(!errs.is_empty());
        lines.push(format!(
            "{}{}",
            if errs.is_empty() { "OK   " } else { "FAIL " },
            text(f, "name").unwrap_or("?")
        ));
        lines.extend(errs.into_iter().chain(warns).map(|e| format!("       {e}")));
    }
    let cross = crossings(&fs);
    lines.extend(cross.iter().map(|e| format!("FAIL {e}")));
    let mut mbad = 0;
    for m in &mounts {
        let part = text(m, "part").unwrap_or("?");
        let on = text(m, "on").unwrap_or("?");
        let k = mount_count(m, &fs, &meshes);
        let need = m.get("min").and_then(Value::as_i64).unwrap_or(1).max(0) as usize;
        if k.is_none() {
            lines.push(format!("FAIL mount {part} -> {on}: part matches no positioned STL -- Hint: name a positioned STL (file name without .stl) in the mount's \"part\""));
            mbad += 1;
        } else if k.unwrap_or(0) < need {
            let n = k.unwrap_or(0);
            lines.push(if n==0{format!("FAIL mount {part} -> {on}: no declared fastener goes through it into {on} -- Hint: declare the screw in fasteners.json with this part in its path and \"into\": \"{on}\"")}else{format!("FAIL mount {part} -> {on}: {n} fastener(s), need {need} -- Hint: declare more fasteners through it into {on}, or lower the mount's \"min\"")});
            mbad += 1;
        } else {
            lines.push(format!(
                "OK   mount {part} -> {on}: {} fastener(s)",
                k.unwrap_or(0)
            ));
        }
        if k.is_some() {
            for c in covered_host_holes(m, &meshes) {
                lines.push(format!("FAIL mount {part} -> {on}: covers host hole at ({:.1}, {:.1}, {:.1}) -- no declared fastener uses it; Hint: add a hole/relief, declare its screw, or list it in covered_ok",c[0],c[1],c[2]));
                mbad += 1;
            }
        }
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
                mounts.len().saturating_sub(mbad),
                mounts.len()
            )
        }
    ));
    Outcome::new(
        if nbad > 0 || !cross.is_empty() || mbad > 0 {
            Verdict::Fail
        } else {
            Verdict::Pass
        },
        lines,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plastic_engagement_warning_matches_reference_wording() {
        let fastener = json!({
            "name": "M5", "start": [0,0,0], "axis": [0,0,-1],
            "d": 5, "length": 6, "head_d": 8, "head_h": 2,
            "into": "part", "thread_from": 0
        });
        let target = positioned("part", cube([-10., -10., -20.], [10., 10., 0.]));
        let (_, warnings) = check_one(&fastener, &[target], &Value::Null);
        assert!(warnings.iter().any(|warning| {
            warning == "WARN thread engagement 6.0 mm < 1.5 d = 7.5 mm (plastic, ◇ unverified floor)"
        }), "{warnings:?}");
    }

    fn cube(lo: Point, hi: Point) -> Mesh {
        let vertices = vec![
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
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

    fn positioned(name: &str, mesh: Mesh) -> (String, std::rc::Rc<Mesh>, Containment) {
        let containment = Containment::new(&mesh).expect("closed fixture mesh");
        (name.into(), std::rc::Rc::new(mesh), containment)
    }

    #[test]
    fn bolt_needs_two_pitches_past_the_nut() {
        let mut bolt = json!({
            "name": "bolt", "start": [0, 0, 0], "axis": [0, 0, 1],
            "d": 6, "pitch": 1, "length": 14, "nut_at": 8, "nut_h": 5
        });
        let (errors, _) = check_one(&bolt, &[], &Value::Null);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("1.0 mm past the nut < 2P"))
        );
        bolt["length"] = json!(15);
        let (errors, _) = check_one(&bolt, &[], &Value::Null);
        assert!(!errors.iter().any(|error| error.contains("past the nut")));
        bolt["nut_h"] = Value::Null;
        assert!(nut_dimensions(&bolt).is_err());
    }

    #[test]
    fn nut_envelope_checks_blockage_seating_and_modeled_nut_self_exclusion() {
        let fastener = json!({
            "name": "M10 seat", "start": [0,0,10], "axis": [0,0,-1],
            "d": 10, "length": 40, "head_d": 16, "nut_at": 20, "nut_h": 8
        });
        let seat = positioned("seat", cube([-12., -12., -9.97], [12., 12., -9.93]));
        let embedded = positioned("block", cube([5., -2., -14.], [7., 2., -13.]));
        let errors = check_nut(
            &fastener,
            &[seat, embedded],
            [0., 0., 10.],
            [0., 0., -1.],
            10.,
            16.,
            20.,
            8.,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("nut overlaps part material")
                    && e.contains("block")
                    && e.contains("mm³")),
            "{errors:?}"
        );
        assert!(
            !errors.iter().any(|e| e.contains("seats on nothing")),
            "{errors:?}"
        );

        let floating = positioned("seat", cube([-12., -12., -8.], [12., 12., -7.]));
        let errors = check_nut(
            &fastener,
            &[floating],
            [0., 0., 10.],
            [0., 0., -1.],
            10.,
            16.,
            20.,
            8.,
        );
        assert!(
            errors.iter().any(|e| e.contains("nut has no seat")),
            "{errors:?}"
        );

        let modeled = positioned("hex_nut", cube([-7., -7., -18.], [7., 7., -10.]));
        let missing_ref_seat = positioned("seat", cube([-12., -12., -9.97], [12., 12., -9.93]));
        let errors = check_nut(
            &json!({"nut_part":"absent"}),
            &[missing_ref_seat],
            [0., 0., 10.],
            [0., 0., -1.],
            10.,
            16.,
            20.,
            8.,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("matches no positioned STL")),
            "{errors:?}"
        );
        let modeled_seat = positioned("seat", cube([-12., -12., -9.97], [12., 12., -9.93]));
        let errors = check_nut(
            &json!({"nut_part":"HEX_NUT"}),
            &[modeled_seat, modeled],
            [0., 0., 10.],
            [0., 0., -1.],
            10.,
            16.,
            20.,
            8.,
        );
        assert!(
            errors.is_empty(),
            "modeled nut is not checked against itself: {errors:?}"
        );
        assert!(
            !errors.iter().any(|e| e.contains("nut blocked")),
            "modeled nut must not collide with itself: {errors:?}"
        );
        assert!(
            !errors.iter().any(|e| e.contains("seats on nothing")),
            "seat part must be detected with modeled nut excluded: {errors:?}"
        );
    }

    #[test]
    fn nut_inside_part_material_fails_with_part_and_measurements() {
        let fastener = json!({"name":"M10 bolt", "d":10, "nut_d":17, "nut_at":20, "nut_h":8});
        let part = positioned("housing", cube([-12., -12., -15.], [12., 12., -8.]));
        let errors = check_nut(
            &fastener,
            &[part],
            [0., 0., 10.],
            [0., 0., -1.],
            10.,
            16.,
            20.,
            8.,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("housing") && e.contains("overlap") && e.contains("mm³")),
            "{errors:?}"
        );
    }

    #[test]
    fn nut_without_half_bearing_area_fails_but_supported_pocket_passes() {
        let fastener = json!({"name":"M10 bolt", "d":10, "nut_d":17, "nut_at":20, "nut_h":8});
        // A narrow post touches the bearing plane but supports less than half its area.
        let post = positioned("post", cube([-2., -2., -10.05], [2., 2., -9.95]));
        let errors = check_nut(
            &fastener,
            &[post],
            [0., 0., 10.],
            [0., 0., -1.],
            10.,
            16.,
            20.,
            8.,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("nut has no seat") && e.contains("post") && e.contains("50%")),
            "{errors:?}"
        );

        // Material below the bearing face supports the whole nut; the nut volume itself is clear.
        let seat = positioned("seat", cube([-12., -12., -10.0], [12., 12., -9.8]));
        let errors = check_nut(
            &fastener,
            &[seat],
            [0., 0., 10.],
            [0., 0., -1.],
            10.,
            16.,
            20.,
            8.,
        );
        assert!(
            !errors
                .iter()
                .any(|e| e.contains("nut has no seat") || e.contains("nut overlaps")),
            "{errors:?}"
        );
    }

    #[test]
    fn scalar_geometry_and_legacy_repr_helpers_keep_signs_and_boundaries() {
        assert_eq!(sub([5., -2., 7.], [3., 4., -1.]), [2., -6., 8.]);
        assert_eq!(
            python_repr(&json!([null, true, "a'b", 2])),
            "[None, True, 'a\\'b', 2]"
        );
        assert!(
            (seg_dist([0., 0., 0.], [1., 0., 0.], [2., 1., 0.], [2., -1., 0.]) - 1.).abs() < 1e-12
        );
        assert!(
            (seg_dist([0., 0., 0.], [1., 0., 0.], [2., 2., 0.], [2., 1., 0.]) - 2f64.sqrt()).abs()
                < 1e-12
        );
        // A point segment against a non-degenerate segment exercises the first
        // projection branch; the closest point is the segment endpoint at x=1.
        assert!(
            (seg_dist([1., 1., 0.], [1., 1., 0.], [0., 0., 0.], [2., 0., 0.]) - 1.).abs() < 1e-12
        );
        // The symmetric branch clamps a projection before the first endpoint.
        assert!(
            (seg_dist([0., 0., 0.], [1., 0., 0.], [2., 1., 0.], [2., 1., 0.]) - 2f64.sqrt()).abs()
                < 1e-12
        );
    }

    #[test]
    fn nut_dimensions_reject_equal_diameter_and_accept_valid_larger_nut() {
        let valid = json!({"name":"M5", "d":5, "nut_d":8, "nut_at":2, "nut_h":2});
        assert!(nut_dimensions(&valid).is_ok());
        let invalid = json!({"name":"M5", "d":5, "nut_d":5, "nut_at":2, "nut_h":2});
        assert!(nut_dimensions(&invalid).is_err());
    }

    #[test]
    fn segment_distance_clamps_projection_using_squared_segment_length() {
        // The second segment projects before the start of the first; the nearest
        // point is therefore the first segment's start, regardless of its length.
        let distance = seg_dist([0., 0., 0.], [2., 0., 0.], [-1., 3., 0.], [-1., 4., 0.]);
        assert!((distance - 10f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn nut_bearing_annulus_uses_actual_radial_span() {
        let fastener = json!({"name":"M10", "d":10, "nut_d":17, "nut_at":20, "nut_h":8});
        let narrow_seat = positioned("seat", cube([-5.8, -5.8, -10.05], [5.8, 5.8, -9.95]));
        let errors = check_nut(
            &fastener,
            &[narrow_seat],
            [0., 0., 10.],
            [0., 0., -1.],
            10.,
            17.,
            20.,
            8.,
        );
        assert!(
            errors.iter().any(|e| e.contains("nut has no seat")),
            "{errors:?}"
        );
    }

    #[test]
    fn mount_count_uses_half_diameter_plus_clearance_margin() {
        let fastener =
            json!({"name":"s", "start":[0,0,0], "axis":[0,0,1], "d":2, "length":2, "into":"host"});
        let narrow = positioned("part", cube([1.6, -0.1, 0.3], [1.8, 0.1, 1.7]));
        assert_eq!(
            mount_count(&json!({"part":"part", "on":"host"}), &[fastener], &[narrow]),
            Some(1)
        );
        let elsewhere = json!({"name":"s", "start":[10,10,0], "axis":[0,0,1], "d":2, "length":2, "into":"host"});
        let narrow = positioned("part", cube([1.6, -0.1, 0.3], [1.8, 0.1, 1.7]));
        assert_eq!(
            mount_count(
                &json!({"part":"part", "on":"host"}),
                &[elsewhere],
                &[narrow]
            ),
            Some(0)
        );
    }

    #[test]
    fn crossing_margin_is_strict_and_inclusive_of_only_subthreshold_gaps() {
        let make = |name: &str, y: f64| json!({"name":name, "start":[0, y, 0], "axis":[1,0,0], "d":1, "length":10});
        let just_inside = vec![make("a", 0.), make("b", 1.8 + CROSS_MARGIN - 1e-6)];
        let just_outside = vec![make("a", 0.), make("b", 1.8 + CROSS_MARGIN + 1e-6)];
        assert_eq!(crossings(&just_inside).len(), 1);
        assert!(crossings(&just_outside).is_empty());
    }

    /// One 3 mm screw down the Z axis through a lid (hole r 1.85, z -3..0) into a base
    /// (pilot r 1.15). Each rule fails on its own defect and passes once the defect is fixed.
    #[test]
    fn screw_rules_each_fail_on_their_defect_and_pass_when_fixed() {
        let plate = |name: &str, hole: f64, bottom: f64, top: f64| {
            positioned(
                name,
                revolved(
                    &[(15., bottom), (15., top), (hole, top), (hole, bottom)],
                    64,
                ),
            )
        };
        let lid = || plate("lid", 1.85, -3., 0.);
        let base = || plate("base", 1.15, -12., -3.);
        let screw = |extra: Value| {
            let mut f = json!({"name": "s", "start": [0, 0, 0], "axis": [0, 0, -1],
                "d": 3, "head_d": 6, "head_h": 2, "length": 10});
            for (k, v) in extra.as_object().unwrap() {
                f[k] = v.clone();
            }
            f
        };
        let errors = |f: Value,
                      meshes: &[(String, std::rc::Rc<Mesh>, Containment)],
                      inserts: &Value| { check_one(&f, meshes, inserts).0 };
        let fails = |errs: Vec<String>, needle: &str| {
            assert!(
                errs.iter().any(|e| e.contains(needle)),
                "want {needle:?}: {errs:?}"
            );
        };
        let none = Value::Null;
        // position_tol on a through bolt (no thread): F + T over the whole length
        let through = |tol: f64| screw(json!({"length": 3, "position_tol": tol}));
        assert_eq!(errors(through(0.6), &[lid()], &none), Vec::<String>::new());
        fails(
            errors(through(0.8), &[lid()], &none),
            "clearance hole under F + T = 3.800",
        );
        // position_tol on a screw into a part: F + 2T over the clearance hole
        let fixed =
            |tol: f64| screw(json!({"into": "base", "thread_from": 3, "position_tol": tol}));
        assert_eq!(
            errors(fixed(0.3), &[lid(), base()], &none),
            Vec::<String>::new()
        );
        fails(
            errors(fixed(0.4), &[lid(), base()], &none),
            "clearance hole under F + 2T = 3.800",
        );
        // the tip meets a floor under a short pilot
        let short = || plate("base", 1.15, -8., -3.);
        let floor = || positioned("floor", cuboid([-15., -15., -12.], [15., 15., -8.]));
        let tapped =
            |length: f64| screw(json!({"into": "base", "thread_from": 3, "length": length}));
        assert_eq!(
            errors(tapped(5.), &[lid(), short(), floor()], &none),
            Vec::<String>::new()
        );
        fails(
            errors(tapped(10.), &[lid(), short(), floor()], &none),
            "screw bottoms out",
        );
        // nothing under the head, unless declared external; nothing around the shank
        let raised = screw(json!({"start": [0, 0, 1], "length": 4}));
        fails(
            errors(raised.clone(), &[lid()], &none),
            "head seats on nothing",
        );
        let mut external = raised;
        external["seat_external"] = json!("interface screw");
        assert!(
            !errors(external, &[lid()], &none)
                .iter()
                .any(|e| e.contains("seats on nothing"))
        );
        fails(
            errors(through(0.), &[], &none),
            "shank passes through no part",
        );
        // a heat-set insert longer than the screw reaches
        let inserts = json!({"M3x4": {"L": 4}});
        let insert =
            |length: f64| screw(json!({"insert": "M3x4", "thread_from": 3, "length": length}));
        assert_eq!(
            errors(insert(7.5), &[lid(), base()], &inserts),
            Vec::<String>::new()
        );
        fails(
            errors(insert(5.), &[lid(), base()], &inserts),
            "< insert length 4 mm",
        );
        // aluminium needs 2 d of thread
        let alu = |length: f64| {
            screw(
                json!({"into": "base", "thread_from": 3, "length": length, "into_material": "aluminium"}),
            )
        };
        assert_eq!(
            errors(alu(9.5), &[lid(), base()], &none),
            Vec::<String>::new()
        );
        fails(
            errors(alu(7.), &[lid(), base()], &none),
            "< 2 d = 6.0 mm (aluminium",
        );
    }

    #[test]
    fn nut_dimensions_reject_negative_or_flat_nuts_and_empty_nut_part() {
        let nut = |extra: Value| {
            let mut f = json!({"name": "n", "d": 3, "nut_d": 5.5, "nut_at": 2, "nut_h": 2.4});
            for (k, v) in extra.as_object().unwrap() {
                f[k] = v.clone();
            }
            nut_dimensions(&f)
        };
        assert_eq!(nut(json!({"nut_at": 0})), Ok(Some((0., 2.4))));
        assert_eq!(nut(json!({"nut_part": "hex"})), Ok(Some((2., 2.4))));
        for bad in [
            json!({"nut_at": -1}),
            json!({"nut_h": 0}),
            json!({"nut_h": -1}),
            json!({"d": 0}),
            json!({"d": -3}),
            json!({"nut_part": ""}),
            json!({"nut_part": 7}),
        ] {
            assert!(nut(bad.clone()).is_err(), "{bad}");
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    /// Watertight solid of revolution about Z from a closed chain of (radius, z) rings.
    fn revolved(profile: &[(f64, f64)], facets: usize) -> Mesh {
        let mut vertices = Vec::new();
        for &(radius, z) in profile {
            for index in 0..facets {
                let angle = std::f64::consts::TAU * index as f64 / facets as f64;
                vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
            }
        }
        let mut faces = Vec::new();
        for ring in 0..profile.len() {
            let next_ring = (ring + 1) % profile.len();
            for index in 0..facets {
                let next = (index + 1) % facets;
                let a = (ring * facets + index) as u32;
                let b = (ring * facets + next) as u32;
                let c = (next_ring * facets + index) as u32;
                let d = (next_ring * facets + next) as u32;
                faces.extend([[a, b, d], [a, d, c]]);
            }
        }
        Mesh { vertices, faces }
    }

    /// Closed axis-aligned box from `lo` to `hi`, outward winding.
    fn cuboid(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
        let v = |x: usize, y: usize, z: usize| {
            [[lo[0], hi[0]][x], [lo[1], hi[1]][y], [lo[2], hi[2]][z]]
        };
        Mesh {
            vertices: vec![
                v(0, 0, 0),
                v(1, 0, 0),
                v(1, 1, 0),
                v(0, 1, 0),
                v(0, 0, 1),
                v(1, 0, 1),
                v(1, 1, 1),
                v(0, 1, 1),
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
    }

    /// A 3 mm bracket plate on top of a round frame (z 0..10) that has a 4 mm hole through its axis.
    fn mount_project(fasteners: &serde_json::Value) -> (PathBuf, Outcome) {
        let mut frame = revolved(&[(20.0, 0.0), (20.0, 10.0), (2.0, 10.0), (2.0, 0.0)], 64);
        // off the origin, so a hole is found by its extent, not by its coordinates
        for v in &mut frame.vertices {
            v[0] += 15.0;
            v[1] += 15.0;
        }
        let bracket = cuboid([7.0, 7.0, 10.0], [23.0, 23.0, 13.0]);
        mount_project_with(frame, bracket, fasteners)
    }

    fn mount_project_with(
        frame: Mesh,
        bracket: Mesh,
        fasteners: &serde_json::Value,
    ) -> (PathBuf, Outcome) {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "scad-fasteners-mount-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let mut stls = Vec::new();
        for (name, mesh) in [("frame", frame), ("bracket", bracket)] {
            let path = dir.join(format!("{name}.stl"));
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
            stls.push(path);
        }
        fs::write(dir.join("fasteners.json"), fasteners.to_string()).unwrap();
        let out = run(&dir, Path::new("fasteners.json"), &stls);
        (dir, out)
    }

    #[test]
    fn case_only_duplicate_host_stls_are_an_ambiguous_usage_error() {
        // Two directories: a case-insensitive file system cannot hold Frame.stl and frame.stl.
        let dir =
            std::env::temp_dir().join(format!("scad-fasteners-dup-{}", scad_core::unique_suffix()));
        let mut stls = Vec::new();
        for (name, lo) in [("a/Frame", 0.0), ("b/frame", 40.0), ("c/bracket", 80.0)] {
            let path = dir.join(format!("{name}.stl"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mesh = cuboid([lo, 0.0, 0.0], [lo + 10.0, 10.0, 10.0]);
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
            stls.push(path);
        }
        let screw = json!({"name": "s1", "start": [5, 5, 12], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "FRAME"});
        fs::write(
            dir.join("fasteners.json"),
            json!({"fasteners": [screw]}).to_string(),
        )
        .unwrap();
        let out = run(&dir, Path::new("fasteners.json"), &stls);
        let _ = fs::remove_dir_all(dir);
        assert_eq!(EXIT_MAP.code_for(&out.verdict), 4, "{out:?}");
        assert!(out.stderr_lines.join(" ").contains("ambiguous"), "{out:?}");
    }

    #[test]
    fn mount_counts_fasteners_through_the_part_against_its_minimum() {
        let screw = json!({"name": "s1", "start": [20, 20, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
        for (min, ok) in [(1, true), (2, false)] {
            let (dir, out) = mount_project(&json!({
                "fasteners": [screw.clone()],
                "mounts": [{"part": "bracket", "on": "frame", "min": min, "covered_ok": [[15, 15, 10]]}]
            }));
            let text = out.lines.join("\n");
            if ok {
                assert!(
                    text.contains("OK   mount bracket -> frame: 1 fastener(s)"),
                    "{text}"
                );
            } else {
                assert!(
                    text.contains("FAIL mount bracket -> frame: 1 fastener(s), need 2"),
                    "{text}"
                );
            }
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_plate_covering_a_host_hole_fails_the_mount_unless_listed() {
        let screw = json!({"name": "s1", "start": [20, 20, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
        let (dir, out) = mount_project(&json!({
            "fasteners": [screw.clone()],
            "mounts": [{"part": "bracket", "on": "frame", "min": 0}]
        }));
        let text = out.lines.join("\n");
        assert!(matches!(out.verdict, Verdict::Fail), "{out:?}");
        assert!(
            text.contains("covers host hole at (15.0, 15.0, 10.0)"),
            "{text}"
        );
        assert!(text.contains("mounts 0/1 OK"), "{text}");
        let _ = fs::remove_dir_all(dir);
        let (dir, out) = mount_project(&json!({
            "fasteners": [screw.clone()],
            "mounts": [{"part": "bracket", "on": "frame", "min": 0, "covered_ok": [[15, 15, 10]]}]
        }));
        let text = out.lines.join("\n");
        assert!(!text.contains("covers host hole"), "{text}");
        assert!(text.contains("mounts 1/1 OK"), "{text}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_small_host_hole_under_a_large_plate_is_still_found() {
        // A 2 mm hole under a 200 mm plate gets fewer than 3 of the 20 000 even surface samples, so
        // the contact plane must come from the touching samples, not the ones over the hole.
        let mut frame = revolved(&[(150.0, 0.0), (150.0, 10.0), (1.0, 10.0), (1.0, 0.0)], 64);
        for v in &mut frame.vertices {
            v[0] += 100.0;
            v[1] += 100.0;
        }
        let plate = cuboid([0.0, 0.0, 10.0], [200.0, 200.0, 13.0]);
        let screw = json!({"name": "s1", "start": [150, 150, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
        let (dir, out) = mount_project_with(
            frame,
            plate,
            &json!({"fasteners": [screw], "mounts": [{"part": "bracket", "on": "frame", "min": 0}]}),
        );
        let text = out.lines.join("\n");
        let _ = fs::remove_dir_all(dir);
        assert_eq!(text.matches("covers host hole at (").count(), 1, "{text}");
        assert!(matches!(out.verdict, Verdict::Fail), "{out:?}");
    }

    #[test]
    fn a_raised_step_beside_a_covered_hole_does_not_hide_it() {
        // The plate's underside steps up 0.5 mm just past the hole. Only faces in the contact plane
        // may be sampled: the step face is parallel, so taking it too merges the hole into one
        // 100 mm candidate group, which is then dropped as too large.
        let mut frame = revolved(&[(150.0, 0.0), (150.0, 10.0), (1.0, 10.0), (1.0, 0.0)], 64);
        for v in &mut frame.vertices {
            v[0] += 100.0;
            v[1] += 100.0;
        }
        let mut plate = cuboid([0.0, 0.0, 10.0], [101.05, 200.0, 13.0]);
        let step = cuboid([101.1, 0.0, 10.5], [200.0, 200.0, 13.0]);
        let base = u32::try_from(plate.vertices.len()).expect("fixture mesh fits STL indices");
        plate.vertices.extend(step.vertices);
        plate
            .faces
            .extend(step.faces.iter().map(|f| f.map(|i| i + base)));
        let screw = json!({"name": "s1", "start": [50, 150, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
        let (dir, out) = mount_project_with(
            frame,
            plate,
            &json!({"fasteners": [screw], "mounts": [{"part": "bracket", "on": "frame", "min": 0}]}),
        );
        let text = out.lines.join("\n");
        let _ = fs::remove_dir_all(dir);
        assert_eq!(text.matches("covers host hole at (").count(), 1, "{text}");
    }

    #[test]
    fn purchased_define_names_must_be_identifiers_and_nut_must_exceed_bolt() {
        let (dir, out) = mount_project(&json!({"fasteners": [], "purchased": {"m3": {"1len": 8}}}));
        assert!(matches!(out.verdict, Verdict::Usage(_)), "{out:?}");
        let _ = fs::remove_dir_all(dir);
        let nut =
            |nut_d: f64| json!({"name": "n", "d": 3, "nut_d": nut_d, "nut_at": 2, "nut_h": 2.4});
        assert!(nut_dimensions(&nut(2.5)).is_err());
        assert!(nut_dimensions(&nut(3.0)).is_err());
        assert!(nut_dimensions(&nut(5.5)).is_ok());
    }
}
