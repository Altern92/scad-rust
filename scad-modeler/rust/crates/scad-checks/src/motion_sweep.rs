//! Sampled interference checks across declared assembly motion.
//!
//! The implementation intentionally owns no CLI parsing. `scad-check` calls
//! [`run`] and maps its [`Outcome`] through [`EXIT_MAP`].

use scad_core::model::resolve_name;
use scad_core::record::{
    Environment, EvidenceClass, Geometry, Judged, Measured, Record, Sense, Source,
};
use scad_core::{
    ExitMap, Outcome, Verdict, num,
    units::{Angle, Length},
};
use scad_mesh::{
    Mesh, boolean,
    query::{QueryMesh, QueryPose, contact, distance, intersects},
    sampling::sample_surface_seed_zero,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

struct Part {
    path: PathBuf,
    mesh: Mesh,
    query: QueryMesh,
    bounds: Option<[[f64; 3]; 2]>,
    volume: f64,
    prepared: Result<boolean::PreparedSolid, String>,
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}
fn fail(lines: Vec<String>) -> Outcome {
    Outcome::new(Verdict::Fail, lines)
}
fn stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_lowercase()
}
fn base(path: &Path) -> String {
    path.file_name()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_owned()
}
#[allow(clippy::too_many_arguments)]
fn sweep_record(
    id: &str,
    verdict: Judged,
    samples: usize,
    step: Option<f64>,
    swept_deg: Option<[f64; 2]>,
    min_clearance: Option<f64>,
    limit: f64,
    joints: &Path,
    stls: &[PathBuf],
) -> Record {
    let project = joints.parent().unwrap_or_else(|| Path::new("."));
    let mut record = Record::new(
        format!("motion sweep {id}"),
        "motion-sweep",
        env!("CARGO_PKG_VERSION"),
        verdict,
        EvidenceClass::Sampled,
    );
    record.resolve = swept_deg.map_or(
        Value::Null,
        |range| json!({"motion_id": id, "swept_deg": range}),
    );
    record.assumptions.push(format!(
        "finite pose sampling: {samples} sampled poses{}",
        step.map_or_else(String::new, |step| format!(" at step size {step} deg"))
    ));
    record
        .assumptions
        .push("a clash narrower than the sampling step can be missed between sampled poses".into());
    record.derived_from.solver = Some("scad-mesh motion sweep".into());
    record.derived_from.requirement_source = fs::read(joints).ok().map(|bytes| Source {
        name: joints
            .strip_prefix(project)
            .unwrap_or(joints)
            .display()
            .to_string(),
        sha256: Some(format!("{:x}", Sha256::digest(bytes))),
    });
    let mut missing = Vec::new();
    record.derived_from.geometry = stls
        .iter()
        .filter_map(|path| {
            let name = path
                .strip_prefix(project)
                .unwrap_or(path)
                .display()
                .to_string();
            match crate::validate::hash(path) {
                Some(sha256) => Some(Geometry {
                    path: name,
                    sha256: Some(sha256),
                    repaired: false,
                }),
                None => {
                    missing.push(name);
                    None
                }
            }
        })
        .collect();
    if !missing.is_empty() {
        record.verdict = Judged::Inconclusive;
        record.assumptions.push(format!(
            "input geometry hash unavailable for: {}",
            missing.join(", ")
        ));
    }
    record.environment = Environment {
        openscad: Command::new(crate::process::openscad())
            .arg("--version")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned()),
        libs_lock_sha256: crate::validate::hash(&project.join("libs.lock")),
    };
    if let Some(clearance) = min_clearance.filter(|value| value.is_finite()) {
        record.measured = Some(Measured {
            value: clearance,
            unit: "mm".into(),
            uncertainty: None,
            limit,
            sense: Sense::AtLeast,
        });
    }
    record
}
fn number(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(default)
}
fn motion_angle(v: Option<&Value>, default: f64) -> f64 {
    Angle::new(number(v, default)).map_or(default, Angle::get)
}
fn motion_length(v: Option<&Value>, default: f64) -> f64 {
    Length::new(number(v, default)).map_or(default, Length::get)
}
fn motion_origin(v: Option<&Value>) -> [f64; 3] {
    vec3(v, [0.0; 3]).map(|value| Length::new(value).map_or(0.0, Length::get))
}
/// A numeric field of the wrong JSON type is a usage error, not a silent default (absent is fine).
fn typed_fields(contacts: &[Value], motions: &[Value]) -> Result<(), String> {
    type Range = fn(f64, &str) -> Result<f64, String>;
    // Signed fields (offsets, directions, ratios, angles that may be negative) take any finite value.
    let any: Range = |x, _| Ok(x);
    let field = |owner: &str, v: &Value, key: &str, range: Range| {
        let quoted = format!("\"{key}\"");
        num::optional(v.get(key), &quoted)
            .and_then(|x| x.map(|x| range(x, &quoted)).transpose())
            .map(drop)
            .map_err(|e| format!("ERROR: {owner}: {e}"))
    };
    let list = |owner: &str, v: &Value, key: &str, len: usize| {
        let Some(x) = v.get(key) else {
            return Ok(());
        };
        let quoted = format!("\"{key}\"");
        match len {
            2 => num::finite_array::<2>(x, &quoted).map(drop),
            _ => num::finite_array::<3>(x, &quoted).map(drop),
        }
        .map_err(|e| format!("ERROR: {owner}: {e}"))
    };
    for c in contacts {
        let owner = format!("contact {}", c.get("pair").unwrap_or(&Value::Null));
        field(&owner, c, "min_clearance_mm", num::nonneg)?;
        field(&owner, c, "min_face_overlap_mm", num::nonneg)?;
        field(&owner, c, "module", num::positive)?;
        field(&owner, c, "worm_diam", num::positive)?;
        field(&owner, c, "pressure_angle", |x, k| {
            num::in_range(x, k, 0.0, 90.0)
        })?;
        field(&owner, c, "helical", any)?;
        field(&owner, c, "shaft_angle", any)?;
        list(&owner, c, "expected_interference_mm", 2)?;
        match c.get("profile_shift") {
            Some(Value::Array(_)) => list(&owner, c, "profile_shift", 2)?,
            None | Some(Value::Null) => {}
            Some(Value::String(s)) if s == "auto" => {}
            _ => field(&owner, c, "profile_shift", any)?,
        }
    }
    for (i, m) in motions.iter().enumerate() {
        let owner = format!("motion '{}'", string(m.get("id"), &format!("#{i}")));
        field(&owner, m, "min_clearance_mm", num::nonneg)?;
        field(&owner, m, "step_deg", any)?; // range checked where the sweep starts (also --step-deg)
        list(&owner, m, "range_deg", 2)?;
        if let Some(stops) = m.get("stops") {
            field(&owner, stops, "within_deg", num::nonneg)?;
        }
        for d in m
            .get("drivers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let owner = format!("{owner} driver '{}'", string(d.get("part"), "?"));
            field(&owner, d, "teeth", num::nonneg)?;
            field(&owner, d, "ratio", any)?;
            list(&owner, d, "axis", 3)?;
            list(&owner, d, "origin", 3)?;
        }
    }
    Ok(())
}
fn string(v: Option<&Value>, default: &str) -> String {
    v.and_then(Value::as_str).unwrap_or(default).to_owned()
}
fn vec3(v: Option<&Value>, default: [f64; 3]) -> [f64; 3] {
    v.and_then(Value::as_array)
        .filter(|a| a.len() == 3)
        .map(|a| {
            [
                number(a.first(), 0.0),
                number(a.get(1), 0.0),
                number(a.get(2), 0.0),
            ]
        })
        .unwrap_or(default)
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = norm(a);
    (n.is_finite() && n > 0.0).then(|| scale(a, 1.0 / n))
}
const APEX_TOL_MM: f64 = 0.1;

type TipLine = (f64, f64, f64);
fn norm2(a: [f64; 2]) -> f64 {
    a[0].hypot(a[1])
}
fn tip_lines(mesh: &Mesh, point: [f64; 3], direction: [f64; 3]) -> Vec<TipLine> {
    let mut pts: Vec<[f64; 2]> = mesh
        .vertices
        .iter()
        .map(|v| {
            let delta = sub(*v, point);
            let t = dot(delta, direction);
            let r = norm(sub(delta, scale(direction, t)));
            [(t * 1e6).round() / 1e6, (r * 1e6).round() / 1e6]
        })
        .collect();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup();
    if pts.len() < 3 {
        return Vec::new();
    }
    let turn = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let mut lower = Vec::new();
    for p in &pts {
        while lower.len() >= 2 && turn(lower[lower.len() - 2], lower[lower.len() - 1], *p) <= 0.0 {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper = Vec::new();
    for p in pts.iter().rev() {
        while upper.len() >= 2 && turn(upper[upper.len() - 2], upper[upper.len() - 1], *p) <= 0.0 {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    let ring = lower;
    let n = ring.len();
    if n < 3 {
        return Vec::new();
    }
    let k = (0..n)
        .max_by(|i, j| ring[*i][1].total_cmp(&ring[*j][1]))
        .unwrap_or(0);
    let mut out = Vec::new();
    for step in [1isize, -1] {
        let at = |i: isize| ring[i.rem_euclid(n as isize) as usize];
        let a = ring[k];
        let mut j = (k as isize + step).rem_euclid(n as isize);
        while norm2([at(j)[0] - a[0], at(j)[1] - a[1]]) < 1e-3 && j != k as isize {
            j = (j + step).rem_euclid(n as isize);
        }
        let first = at(j);
        let first_len = norm2([first[0] - a[0], first[1] - a[1]]).max(1e-12);
        let u = [(first[0] - a[0]) / first_len, (first[1] - a[1]) / first_len];
        loop {
            let nj = (j + step).rem_euclid(n as isize);
            let w = [at(nj)[0] - at(j)[0], at(nj)[1] - at(j)[1]];
            let cross2 = u[0] * w[1] - u[1] * w[0];
            let dot2 = u[0] * w[0] + u[1] * w[1];
            let angle = cross2.atan2(dot2).to_degrees().abs();
            if nj == k as isize || (norm2(w) >= 1e-3 && angle > 0.5) {
                break;
            }
            j = nj;
        }
        let b = at(j);
        let dx = b[0] - a[0];
        let sl = if dx.abs() > 1e-9 {
            (b[1] - a[1]) / dx
        } else {
            f64::INFINITY
        };
        let t0 = if sl.is_finite() && sl.abs() > 0.0 {
            a[0] - a[1] / sl
        } else {
            f64::NAN
        };
        out.push((norm2([b[0] - a[0], b[1] - a[1]]), sl, t0));
    }
    out
}
fn bevel_apex(axis: GearAxis, part: &Mesh, reference: &Mesh) -> Result<[f64; 3], String> {
    let rl: Vec<_> = tip_lines(reference, [0.0; 3], [0.0, 0.0, 1.0])
        .into_iter()
        .filter(|x| x.2.is_finite())
        .collect();
    let Some(&(l0, s0, z0)) = rl.iter().min_by(|a, b| a.2.abs().total_cmp(&b.2.abs())) else {
        return Err("no tooth-tip line on the reference render".into());
    };
    let lines = tip_lines(part, axis.point, axis.dir);
    let Some(&(l, sl, t0)) = lines
        .iter()
        .min_by(|a, b| (a.0 - l0).abs().total_cmp(&(b.0 - l0).abs()))
    else {
        return Err(format!(
            "its tooth-tip line is 0.000 mm long, bevel_ref's {l0:.3} mm (not the same gear parameters)"
        ));
    };
    if (l - l0).abs() > 0.02 * l0 + 0.01 || !t0.is_finite() {
        return Err(format!(
            "its tooth-tip line is {l:.3} mm long, bevel_ref's {l0:.3} mm (not the same gear parameters)"
        ));
    }
    let sig = if sl * s0 > 0.0 { 1.0 } else { -1.0 };
    Ok(add(axis.point, scale(axis.dir, t0 - sig * z0)))
}
fn valid_bevel_ref(value: Option<&str>) -> bool {
    value.is_some_and(|s| {
        let t = s.trim();
        t.starts_with("bevel_gear")
            && t["bevel_gear".len()..].trim_start().starts_with('(')
            && t.ends_with(')')
            && !t.contains(';')
            && !has_named_assignment(t, "anchor")
            && !has_named_assignment(t, "orient")
    })
}
fn has_named_assignment(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let boundary = before.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
        let tail = &text[start + name.len()..];
        boundary && tail.trim_start().starts_with('=')
    })
}
fn bevel_ref_usage(n1: &str, n2: &str) -> String {
    format!(
        "gear_mesh {n1}<->{n2}: \"bevel_ref\" must map both parts to a bevel_gear(...) call string without anchor/orient (the check adds anchor=\"apex\")"
    )
}
static BEVEL_REFS: OnceLock<Mutex<BTreeMap<String, Result<Mesh, String>>>> = OnceLock::new();
fn bosl2_bevel_ref(call: &str) -> Result<Mesh, String> {
    let cache = BEVEL_REFS.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Some(result) = cache.lock().map_err(|e| e.to_string())?.get(call).cloned() {
        return result;
    }
    let (Some(open), Some(close)) = (call.find('('), call.rfind(')')) else {
        return Err("invalid bevel_gear call".into());
    };
    let inner = call[open + 1..close].trim();
    let result = (|| {
        let scratch = crate::scad_render::Scratch::new().map_err(|e| e.to_string())?;
        let src = scratch.join("bevel_ref.scad");
        let out = scratch.join("bevel_ref.stl");
        fs::write(&src,format!("include <BOSL2/std.scad>\ninclude <BOSL2/gears.scad>\nbevel_gear({inner}{}anchor=\"apex\");\n",if inner.is_empty(){""}else{", "})).map_err(|e|e.to_string())?;
        let run = crate::process::run_with_timeout(
            Command::new(crate::process::openscad())
                .args(["--backend=Manifold", "-o"])
                .arg(&out)
                .arg(&src),
            Duration::from_secs(300),
        )
        .map_err(|e| match e {
            crate::process::RunError::Io(e) => e.to_string(),
            crate::process::RunError::TimedOut => "OpenSCAD timed out".into(),
        })?;
        if !run.status.success() || !out.is_file() {
            let stderr = String::from_utf8_lossy(&run.stderr);
            return Err(stderr
                .lines()
                .map(str::trim)
                .rfind(|s| !s.is_empty())
                .unwrap_or("no STL (BOSL2 missing?)")
                .to_owned());
        }
        scad_mesh::load(&out).map_err(|e| e.to_string())
    })();
    cache
        .lock()
        .map_err(|e| e.to_string())?
        .insert(call.to_owned(), result.clone());
    result
}
fn py_num(v: f64) -> String {
    let mut s = format!("{v}");
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        s.push_str(".0")
    }
    s
}

type JointData = (Vec<Value>, Vec<Value>, Option<Vec<String>>);

fn read_joints(path: &Path) -> Result<JointData, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("ERROR: cannot read joints file {}: {e}", path.display()))?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("ERROR: cannot read joints file {}: {e}", path.display()))?;
    if let Some(a) = value.as_array() {
        return Ok((
            a.iter()
                .filter(|v| v.get("pair").is_some())
                .cloned()
                .collect(),
            Vec::new(),
            None,
        ));
    }
    let obj = value.as_object().ok_or_else(|| {
        format!(
            "ERROR: {} must contain a JSON list or object",
            path.display()
        )
    })?;
    let contacts = obj
        .get("contacts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let motions = obj
        .get("motion")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let static_names = obj.get("static").and_then(Value::as_array).map(|a| {
        a.iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string())
            })
            .collect()
    });
    Ok((contacts, motions, static_names))
}
fn expand(motions: &[Value]) -> Vec<Value> {
    motions
        .iter()
        .enumerate()
        .map(|(mi, m)| {
            let mut m = m.clone();
            let Some(ds) = m.get("drivers").and_then(Value::as_array) else {
                return m;
            };
            let mut out = Vec::new();
            for (di, d) in ds.iter().enumerate() {
                if d.get("part").is_none()
                    && let Some(parts) = d.get("parts").and_then(Value::as_array)
                {
                    for p in parts {
                        let mut x = d.clone();
                        if let Some(o) = x.as_object_mut() {
                            o.remove("parts");
                            o.insert("part".into(), p.clone());
                            o.insert("_group".into(), json!(format!("{mi}.{di}")));
                        }
                        out.push(x)
                    }
                    continue;
                }
                out.push(d.clone());
            }
            if let Some(o) = m.as_object_mut() {
                o.insert("drivers".into(), Value::Array(out));
            }
            m
        })
        .collect()
}
/// The STL a declared name selects (scad_core::model::resolve_name: exact stem wins, else one
/// case-insensitive match); none when unknown or ambiguous.
fn match_part(paths: &[PathBuf], name: &str) -> Option<PathBuf> {
    let stems: Vec<String> = paths.iter().map(|p| exact_stem(p)).collect();
    let found = resolve_name(stems.iter().map(String::as_str), name).ok()?;
    paths.iter().find(|p| exact_stem(p) == found).cloned()
}
fn exact_stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_owned()
}
fn declared<'a>(contacts: &'a [Value], a: &Path, b: &Path) -> Option<&'a Value> {
    let (a, b) = (stem(a), stem(b));
    contacts.iter().find(|c| {
        let Some(p) = c.get("pair").and_then(Value::as_array) else {
            return false;
        };
        if p.len() != 2 {
            return false;
        }
        let x = p[0].as_str().unwrap_or("").to_lowercase();
        let y = p[1].as_str().unwrap_or("").to_lowercase();
        (x == a && y == b) || (x == b && y == a)
    })
}
fn allowed_depth(c: Option<&Value>) -> f64 {
    c.and_then(|v| v.get("expected_interference_mm"))
        .and_then(Value::as_array)
        .and_then(|v| v.get(1))
        .and_then(Value::as_f64)
        .map(|x| x + 0.01)
        .unwrap_or(0.05)
}

fn driver_pose(d: &Value, t: f64) -> Result<QueryPose, String> {
    let axis = unit(vec3(d.get("axis"), [0.0, 0.0, 1.0])).ok_or_else(|| {
        format!(
            "driver '{}' has a zero-length axis",
            string(d.get("part"), "?")
        )
    })?;
    let ratio = number(d.get("ratio"), 1.0);
    let prismatic = string(d.get("type"), "revolute") == "prismatic";
    let motion = if prismatic {
        ratio * t
    } else {
        ratio * t.to_radians()
    };
    // Finite ratio and angle can still overflow; a NaN pose measures nothing and must not PASS.
    if !motion.is_finite() {
        return Err(format!(
            "driver '{}' ratio {} x t={} overflows to a non-finite pose",
            string(d.get("part"), "?"),
            py_num(ratio),
            py_num(t)
        ));
    }
    if prismatic {
        let delta = scale(axis, motion);
        return Ok(QueryPose::translation(delta[0], delta[1], delta[2]));
    }
    let theta = motion;
    let origin = motion_origin(d.get("origin"));
    let rotation = scad_mesh::query::QueryRotation::from_axis_angle(
        scad_mesh::query::QueryVector::new(axis[0], axis[1], axis[2]),
        theta,
    );
    let rotated_origin =
        rotation * scad_mesh::query::QueryVector::new(origin[0], origin[1], origin[2]);
    let translation = scad_mesh::query::QueryVector::new(
        origin[0] - rotated_origin.x,
        origin[1] - rotated_origin.y,
        origin[2] - rotated_origin.z,
    );
    Ok(QueryPose::from_parts(translation, rotation))
}
fn aabb(mesh: &Mesh) -> Option<[[f64; 3]; 2]> {
    mesh.metrics().bounds
}
fn overlap(a: [[f64; 3]; 2], b: [[f64; 3]; 2]) -> bool {
    (0..3).all(|i| a[0][i] <= b[1][i] && b[0][i] <= a[1][i])
}

fn pose_bounds(bounds: [[f64; 3]; 2], pose: &QueryPose) -> [[f64; 3]; 2] {
    let mut out = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for mask in 0..8 {
        let point: [f64; 3] = std::array::from_fn(|axis| bounds[(mask >> axis) & 1][axis]);
        let p = pose.transform_point(scad_mesh::query::QueryVector::new(
            point[0], point[1], point[2],
        ));
        for axis in 0..3 {
            out[0][axis] = out[0][axis].min(p[axis]);
            out[1][axis] = out[1][axis].max(p[axis]);
        }
    }
    out
}

fn pose_matrix(pose: &QueryPose) -> [f64; 12] {
    let x = pose.rotation * scad_mesh::query::QueryVector::X;
    let y = pose.rotation * scad_mesh::query::QueryVector::Y;
    let z = pose.rotation * scad_mesh::query::QueryVector::Z;
    [
        x.x,
        x.y,
        x.z,
        y.x,
        y.y,
        y.z,
        z.x,
        z.y,
        z.z,
        pose.translation.x,
        pose.translation.y,
        pose.translation.z,
    ]
}

fn query(mesh: &Mesh) -> Result<QueryMesh, String> {
    QueryMesh::new(mesh).map_err(|error| error.to_string())
}

fn pair_measure(
    a: &Part,
    pose_a: &QueryPose,
    b: &Part,
    pose_b: &QueryPose,
) -> Result<(f64, bool), String> {
    let (Some(ba), Some(bb)) = (
        a.bounds.map(|b| pose_bounds(b, pose_a)),
        b.bounds.map(|b| pose_bounds(b, pose_b)),
    ) else {
        return Err("cannot measure bounds for an empty mesh".into());
    };
    if !overlap(ba, bb) {
        return distance(&a.query, pose_a, &b.query, pose_b)
            .map(|d| (d, false))
            .map_err(|e| e.to_string());
    }
    let ma = a
        .prepared
        .as_ref()
        .map_err(Clone::clone)?
        .transformed(&pose_matrix(pose_a));
    let mb = b
        .prepared
        .as_ref()
        .map_err(Clone::clone)?
        .transformed(&pose_matrix(pose_b));
    let inter = boolean::intersection_prepared(&ma, &mb)
        .map_err(|error| format!("cannot measure overlap: {error}"))?;
    let hit = intersects(&a.query, pose_a, &b.query, pose_b).map_err(|e| e.to_string())?;
    let volume = inter.metrics().volume.abs();
    if !volume.is_finite() {
        return Err("intersection volume is not finite".into());
    }
    if hit || volume > 1e-8 {
        // Only penetration contributes here. A positive prediction also visits separated faces.
        let contact_depth = contact(&a.query, pose_a, &b.query, pose_b, 0.0)
            .map_err(|error| error.to_string())?
            .map(|c| (-c.signed_distance).max(0.0))
            .filter(|depth| *depth > 0.0);
        let depth = crate::collisions::bounded_depth_geometry(
            contact_depth,
            Some(&inter),
            a.volume,
            Some(ba),
            b.volume,
            Some(bb),
        )
        .filter(|depth| depth.is_finite())
        .ok_or("cannot measure penetration depth")?;
        return Ok((depth, true));
    }
    distance(&a.query, pose_a, &b.query, pose_b)
        .map(|d| (d, false))
        .map_err(|e| e.to_string())
}

// P79 undercut warning. A bevel gear acts like its virtual (Tredgold) spur gear with z_v = z / cos(delta), delta the
// pitch-cone angle (tan delta1 = sin Sigma / (z2/z1 + cos Sigma)); a full-depth rack (addendum 1 m, no profile shift)
// undercuts a spur gear with z < 2 / sin^2(alpha) (docs/formulas.md GEAR-013). Sources: ISO 23509 (bevel gear
// geometry, virtual cylindrical gear z_v = z / cos delta); Shigley's Mechanical Engineering Design (straight bevel
// gears: Tredgold's approximation; interference: minimum tooth count for full-depth teeth, k = 1).
fn bevel_undercut_warnings(
    names: [&str; 2],
    teeth_a: f64,
    teeth_b: f64,
    shaft_angle_deg: f64,
    pressure_angle_deg: f64,
) -> Vec<String> {
    if !(teeth_a.is_finite()
        && teeth_b.is_finite()
        && teeth_a > 0.0
        && teeth_b > 0.0
        && shaft_angle_deg.is_finite()
        && pressure_angle_deg.is_finite()
        && shaft_angle_deg > 0.0
        && shaft_angle_deg < 180.0
        && pressure_angle_deg > 0.0
        && pressure_angle_deg < 90.0)
    {
        return Vec::new();
    }
    let shaft = shaft_angle_deg.to_radians();
    let cone_a = (shaft.sin() / (teeth_b / teeth_a + shaft.cos())).atan();
    let cone_b = shaft - cone_a;
    let threshold = 2.0 / pressure_angle_deg.to_radians().sin().powi(2);
    [
        (names[0], teeth_a, teeth_a / cone_a.cos()),
        (names[1], teeth_b, teeth_b / cone_b.cos()),
    ]
    .into_iter()
    .filter(|(_, _, virtual_teeth)| *virtual_teeth < threshold)
    .map(|(part, teeth, virtual_teeth)| format!("bevel gear '{part}' ({teeth}T) has {virtual_teeth:.1} virtual teeth (z/cos of its pitch-cone angle), needs >= {threshold:.1} (2/sin^2 of the {pressure_angle_deg:.1}° pressure angle); undercut is likely -- increase tooth count or pressure angle, or use profile correction"))
        .collect()
}

fn sign_failures(contacts: &[Value], motions: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for c in contacts {
        if string(c.get("joint_type"), "").to_lowercase() != "gear_mesh" {
            continue;
        }
        let Some(p) = c
            .get("pair")
            .and_then(Value::as_array)
            .filter(|p| p.len() == 2)
        else {
            continue;
        };
        let a = p[0].as_str().unwrap_or("");
        let b = p[1].as_str().unwrap_or("");
        for m in motions {
            let ds = m
                .get("drivers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let da = ds
                .iter()
                .find(|d| string(d.get("part"), "").eq_ignore_ascii_case(a));
            let db = ds
                .iter()
                .find(|d| string(d.get("part"), "").eq_ignore_ascii_case(b));
            if let (Some(da), Some(db)) = (da, db) {
                let ra = number(da.get("ratio"), 1.0);
                let rb = number(db.get("ratio"), 1.0);
                let mid = string(m.get("id"), "?");
                if ra == 0.0 || rb == 0.0 {
                    out.push(format!("gear_mesh '{a}'<->'{b}' in motion '{mid}': one driver has ratio 0 (not actually driven) -- a gear_mesh pair where one side never moves relative to the other cannot mesh; check the ratio was set intentionally. Hint: give the driver a non-zero ratio in joints.json."))
                } else if (ra > 0.0) == (rb > 0.0) {
                    out.push(format!("gear_mesh '{a}'<->'{b}' in motion '{mid}': both drivers have SAME-sign ratio ({ra}, {rb}). External gears mesh in OPPOSITE rotational directions -- a same-sign ratio is almost always the sign gotten backwards, and the sweep below would prove nothing about a real collision between real meshing teeth. If this is a genuine internal/planetary mesh (same-direction by design), declare it with \"joint_type\": \"internal_gear_mesh\" instead of \"gear_mesh\" to opt out of this check. Hint: flip the sign of one driver's ratio in joints.json."))
                }
            }
        }
    }
    out
}
fn periodicity(m: &Value) -> Option<f64> {
    let ds = m.get("drivers")?.as_array()?;
    if ds.is_empty() {
        return None;
    }
    let mut ps = Vec::new();
    for d in ds {
        let teeth = number(d.get("teeth"), 0.0);
        if teeth <= 0.0 || string(d.get("type"), "revolute") != "revolute" {
            return None;
        }
        let den = number(d.get("ratio"), 1.0).abs() * teeth;
        if den == 0.0 {
            return None;
        }
        ps.push(360.0 / den)
    }
    let first = ps[0];
    (ps.iter().copied().fold(first, f64::max) - ps.iter().copied().fold(first, f64::min)
        < 1e-6 * first)
        .then_some(first)
}

fn clearance_requires_full_range(m: &Value, pairs: &[Pair]) -> bool {
    motion_length(m.get("min_clearance_mm"), 0.0) > 0.0
        || pairs.iter().any(|pair| pair.required > 0.0)
}
/// Largest symmetry deviation the period shortcut accepts at all (mm).
const SYMMETRY_TOL_MM: f64 = 0.01;
/// Sweep sample-count cap; a finer sweep is a usage error instead of a hang or a wrapped count.
const MAX_SWEEP_STEPS: f64 = 1_000_000.0;

/// Largest distance (mm) from a sampled point of the part, turned by one period, to the part
/// itself; None when any point is further than `tol` or the query fails.
fn symmetry(mesh: &Mesh, d: &Value, period: f64, tol: f64) -> Option<f64> {
    let points: Vec<_> = mesh
        .vertices
        .iter()
        .copied()
        .chain(sample_surface_seed_zero(mesh, 3000))
        .collect();
    let q = query(mesh).ok()?;
    points.iter().try_fold(0.0_f64, |worst, p| {
        let r = transform_point(*p, d, period).ok()?;
        let c = q
            .closest_point(&QueryPose::identity(), r, false, None)
            .ok()
            .flatten()?;
        let dev = norm(sub(c.point, r));
        (dev <= tol).then_some(worst.max(dev))
    })
}
fn transform_point(p: [f64; 3], d: &Value, t: f64) -> Result<[f64; 3], String> {
    let axis = unit(vec3(d.get("axis"), [0.0, 0.0, 1.0])).ok_or_else(|| {
        format!(
            "driver '{}' has a zero-length axis",
            string(d.get("part"), "?")
        )
    })?;
    if string(d.get("type"), "revolute") == "prismatic" {
        return Ok(add(p, scale(axis, number(d.get("ratio"), 1.0) * t)));
    }
    let theta = number(d.get("ratio"), 1.0) * t.to_radians();
    let (s, c) = theta.sin_cos();
    let origin = motion_origin(d.get("origin"));
    let q = sub(p, origin);
    Ok(add(
        origin,
        add(
            add(scale(q, c), scale(cross(axis, q), s)),
            scale(axis, dot(axis, q) * (1.0 - c)),
        ),
    ))
}

static ECHO_ID: AtomicU64 = AtomicU64::new(0);
fn bosl_echo(expression: &str) -> Result<f64, String> {
    let id = ECHO_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("scad-motion-{}-{id}", std::process::id()));
    fs::create_dir(&root).map_err(|e| e.to_string())?;
    let src = root.join("gear.scad");
    let out = root.join("gear.echo");
    let result = (|| {
        fs::write(&src,format!("include <BOSL2/std.scad>\ninclude <BOSL2/gears.scad>\necho(P29_DIST={expression});\n")).map_err(|e|e.to_string())?;
        let run = crate::process::run_with_timeout(
            Command::new(crate::process::openscad())
                .args(["-o"])
                .arg(&out)
                .arg(&src),
            Duration::from_secs(120),
        )
        .map_err(|error| match error {
            crate::process::RunError::Io(error) => error.to_string(),
            crate::process::RunError::TimedOut => "OpenSCAD timed out".into(),
        })?;
        let _ = run.status;
        let text = fs::read_to_string(&out)
            .map_err(|e| format!("no gear_dist echo (BOSL2 missing?): {e}"))?;
        for line in text.lines() {
            if let Some((_, v)) = line.split_once("P29_DIST")
                && let Some((_, v)) = v.split_once('=')
                && let Ok(n) = v.trim().trim_end_matches(')').parse::<f64>()
            {
                return Ok(n);
            }
        }
        Err("no gear_dist echo (BOSL2 missing?)".into())
    })();
    let _ = fs::remove_dir_all(root);
    result
}
fn tooth_face_span(
    mesh: &Mesh,
    point: [f64; 3],
    radial_axis: [f64; 3],
    z_axis: [f64; 3],
    module: f64,
) -> Option<(f64, f64)> {
    let radial: Vec<_> = mesh
        .vertices
        .iter()
        .map(|v| {
            let delta = sub(*v, point);
            norm(sub(delta, scale(radial_axis, dot(delta, radial_axis))))
        })
        .collect();
    let max_r = radial.iter().copied().fold(0.0, f64::max);
    let z: Vec<_> = mesh
        .vertices
        .iter()
        .zip(radial)
        .filter(|(_, r)| *r >= max_r - module)
        .map(|(v, _)| dot(*v, z_axis))
        .collect();
    Some((
        z.iter().copied().fold(f64::INFINITY, f64::min),
        z.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    ))
    .filter(|(lo, hi)| lo.is_finite() && hi.is_finite())
}

fn principal_axis(mesh: &Mesh, center: [f64; 3]) -> Option<([f64; 3], [[f64; 3]; 3])> {
    // Exact volume inertia by summing signed tetrahedra (origin, face[0..3]),
    // matching trimesh's solid-mass principal inertia rather than mesh vertex
    // density, which changes when an otherwise identical STL is retessellated.
    let mut volume = 0.0;
    let mut second = [[0.0; 3]; 3];
    for face in &mesh.faces {
        let [p0, p1, p2] = face.map(|i| mesh.vertices[i as usize]);
        let a = sub(p0, center);
        let b = sub(p1, center);
        let c = sub(p2, center);
        let signed = dot(a, cross(b, c)) / 6.0;
        volume += signed;
        let sum = add(add(a, b), c);
        for i in 0..3 {
            for j in 0..3 {
                second[i][j] +=
                    signed / 20.0 * (sum[i] * sum[j] + a[i] * a[j] + b[i] * b[j] + c[i] * c[j]);
            }
        }
    }
    if !volume.is_finite() || volume.abs() <= 1e-12 {
        return None;
    }
    let trace = second[0][0] + second[1][1] + second[2][2];
    let mut a: [[f64; 3]; 3] = std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            if i == j {
                trace - second[i][j]
            } else {
                -second[i][j]
            }
        })
    });
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..64 {
        let mut p = 0;
        let mut q = 1;
        let mut high = a[0][1].abs();
        for (i, j) in [(0, 2), (1, 2)] {
            if a[i][j].abs() > high {
                p = i;
                q = j;
                high = a[i][j].abs();
            }
        }
        if high < 1e-12 {
            break;
        }
        let tau = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = if tau >= 0.0 {
            1.0 / (tau + (1.0 + tau * tau).sqrt())
        } else {
            -1.0 / (-tau + (1.0 + tau * tau).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for r in 0..3 {
            if r != p && r != q {
                let arp = a[r][p];
                let arq = a[r][q];
                a[r][p] = c * arp - s * arq;
                a[p][r] = a[r][p];
                a[r][q] = s * arp + c * arq;
                a[q][r] = a[r][q];
            }
            let vrp = v[r][p];
            let vrq = v[r][q];
            v[r][p] = c * vrp - s * vrq;
            v[r][q] = s * vrp + c * vrq;
        }
    }
    Some((
        [a[0][0], a[1][1], a[2][2]],
        [
            [v[0][0], v[1][0], v[2][0]],
            [v[0][1], v[1][1], v[2][1]],
            [v[0][2], v[1][2], v[2][2]],
        ],
    ))
}
#[derive(Clone, Copy)]
struct GearAxis {
    point: [f64; 3],
    dir: [f64; 3],
    teeth: f64,
    measured: bool,
    part: usize,
}
fn gear_axes(
    contacts: &[Value],
    motions: &[Value],
    parts: &[Part],
    paths: &[PathBuf],
) -> (Vec<String>, Vec<String>, bool, Vec<String>) {
    const TOL: f64 = 0.05;
    let mut fail = Vec::new();
    let mut notes = Vec::new();
    let mut usage = Vec::new();
    let mut degraded = false;
    let worms: BTreeSet<_> = contacts
        .iter()
        .filter(|c| string(c.get("kind"), "").eq_ignore_ascii_case("worm"))
        .map(|c| {
            string(
                c.get("worm").or_else(|| {
                    c.get("pair")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                }),
                "",
            )
            .to_lowercase()
        })
        .collect();
    let mut axes: BTreeMap<(String, String), GearAxis> = BTreeMap::new();
    for (mi, m) in motions.iter().enumerate() {
        let mid = string(m.get("id"), &format!("#{mi}"));
        for d in m
            .get("drivers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let teeth = number(d.get("teeth"), 0.0);
            if teeth <= 0.0 || string(d.get("type"), "revolute") != "revolute" {
                continue;
            }
            let name = string(d.get("part"), "");
            let key = name.to_lowercase();
            let dir = unit(vec3(d.get("axis"), [0.0, 0.0, 1.0])).unwrap_or([0.0, 0.0, 1.0]);
            let origin = motion_origin(d.get("origin"));
            let Some(path) = match_part(paths, &name) else {
                notes.push(format!(
                    "NOT CHECKED: axis of '{name}' -- no single STL named like it"
                ));
                axes.insert(
                    (mid.clone(), key),
                    GearAxis {
                        point: origin,
                        dir,
                        teeth,
                        measured: false,
                        part: usize::MAX,
                    },
                );
                continue;
            };
            let pi = paths.iter().position(|p| p == &path).unwrap_or(usize::MAX);
            let Some(part) = parts.get(pi) else { continue };
            let mut point = origin;
            let mut measured = false;
            if worms.contains(&key) {
                if let Some(b) = aabb(&part.mesh) {
                    let center = scale(add(b[0], b[1]), 0.5);
                    let delta = sub(center, origin);
                    let off = norm(sub(delta, scale(dir, dot(delta, dir))));
                    if off > TOL {
                        fail.push(format!("axis: worm '{name}' in motion '{mid}': its mesh centre is {off:.3} mm off the declared axis (limit {TOL} mm). The layout and joints.json disagree -- fix the one that is wrong. Hint: move the part onto the declared axis, or correct origin in joints.json."))
                    }
                }
                notes.push(format!("NOT CHECKED: tooth-pitch symmetry of '{name}' -- a worm has none; its axis is the declared one, checked only against its mesh bbox centre"));
                axes.insert(
                    (mid.clone(), key),
                    GearAxis {
                        point,
                        dir,
                        teeth,
                        measured: false,
                        part: pi,
                    },
                );
                continue;
            }
            if let Some(center) = part.mesh.metrics().center_mass {
                if let Some((moments, axes3)) = principal_axis(&part.mesh, center) {
                    let k = (0..3)
                        .max_by(|i, j| {
                            dot(axes3[*i], dir)
                                .abs()
                                .total_cmp(&dot(axes3[*j], dir).abs())
                        })
                        .unwrap_or(0);
                    let largest = moments[k].abs().max(1e-9);
                    let distinct = (0..3)
                        .filter(|i| *i != k)
                        .map(|i| (moments[k] - moments[i]).abs())
                        .fold(f64::INFINITY, f64::min)
                        > 1e-3 * largest;
                    if distinct {
                        let tilt = dot(axes3[k], dir).abs().clamp(0.0, 1.0).acos().to_degrees();
                        let radius = part
                            .mesh
                            .vertices
                            .iter()
                            .map(|p| norm(cross(sub(*p, center), dir)))
                            .fold(0.0, f64::max);
                        let rim = radius * tilt.to_radians().sin();
                        if rim > TOL {
                            fail.push(format!("axis: driver '{name}' in motion '{mid}' declares axis {:?}, but the part's symmetry axis is tilted {tilt:.2} deg from it ({rim:.3} mm at its rim). Hint: fix the part's rotation or the driver axis in joints.json.",dir.map(|v|(v*10000.0).round()/10000.0)));
                            axes.insert(
                                (mid.clone(), key),
                                GearAxis {
                                    point: origin,
                                    dir,
                                    teeth,
                                    measured: false,
                                    part: pi,
                                },
                            );
                            continue;
                        }
                    }
                }
                let delta = sub(center, origin);
                let offset = sub(delta, scale(dir, dot(delta, dir)));
                let mut probe = d.clone();
                if let Some(o) = probe.as_object_mut() {
                    o.insert("origin".into(), json!(add(origin, offset)));
                    o.insert("ratio".into(), json!(1.0));
                }
                if symmetry(&part.mesh, &probe, 360.0 / teeth, 0.1).is_some() {
                    if norm(offset) > TOL {
                        fail.push(format!("axis: driver '{name}' in motion '{mid}' turns about {:?}, but the part's real axis is {:.3} mm away (through {:?}). The layout and joints.json disagree -- fix the one that is wrong; the sweep would rotate the part about a point it does not turn on. Hint: correct the driver origin in joints.json to the part's real axis, or move the part.",origin.map(|v|(v*1000.0).round()/1000.0),norm(offset),add(origin,offset).map(|v|(v*1000.0).round()/1000.0)))
                    }
                    point = add(origin, offset);
                    measured = true
                } else {
                    notes.push(format!("NOT CHECKED: axis of '{name}' -- not symmetric under one tooth pitch about the declared axis through its centre of mass (keyway, flat, hub feature -- or a wrong axis direction); its centre distance below uses the declared origin"))
                }
            }
            axes.insert(
                (mid.clone(), key),
                GearAxis {
                    point,
                    dir,
                    teeth,
                    measured,
                    part: pi,
                },
            );
        }
    }
    for c in contacts {
        if !string(c.get("joint_type"), "").eq_ignore_ascii_case("gear_mesh") {
            continue;
        }
        let Some(pair) = c
            .get("pair")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 2)
        else {
            continue;
        };
        let n1 = pair[0].as_str().unwrap_or("").to_lowercase();
        let n2 = pair[1].as_str().unwrap_or("").to_lowercase();
        let candidates: Vec<_> = axes
            .iter()
            .filter(|((_, name), _)| name == &n1)
            .filter_map(|((mid, _), a)| {
                axes.get(&(mid.clone(), n2.clone()))
                    .map(|b| (mid.clone(), *a, *b))
            })
            .collect();
        if candidates.is_empty() {
            notes.push(format!("NOT CHECKED: centre distance {n1}<->{n2} -- both need a revolute driver with \"teeth\" in the same motion block"));
            continue;
        }
        let kind = string(c.get("kind"), "").to_lowercase();
        if !kind.is_empty() && kind != "bevel" && kind != "worm" {
            usage.push(format!(
                "gear_mesh {n1}<->{n2}: \"kind\" must be \"bevel\" or \"worm\", got {kind:?}"
            ));
            continue;
        }
        let module = number(c.get("module"), f64::NAN);
        if kind.is_empty() && c.get("module").is_none() {
            notes.push(format!("NOT CHECKED: centre distance {n1}<->{n2} -- the gear_mesh contact has no \"module\""));
            continue;
        }
        for (_mid, a, b) in candidates {
            let cross_axis = cross(a.dir, b.dir);
            let sn = norm(cross_axis);
            let mut angle = sn.min(1.0).asin().to_degrees();
            if dot(a.dir, b.dir) < 0.0 {
                angle = 180.0 - angle
            }
            angle = angle.min(180.0 - angle);
            let delta = sub(b.point, a.point);
            let distance = if sn > 1e-9 {
                dot(delta, cross_axis).abs() / sn
            } else {
                f64::NAN
            };
            let src = if a.measured && b.measured {
                "measured axes"
            } else {
                "declared origin(s)"
            };
            if kind == "bevel" {
                let declared_angle = number(c.get("shaft_angle"), 90.0);
                let sa = declared_angle.min(180.0 - declared_angle);
                if !distance.is_finite() {
                    fail.push(format!("bevel axes {n1}<->{n2}: parallel axes ({src}); shaft angle {} deg declared -- Hint: tilt one gear axis (driver axis + part rotation) to the declared shaft angle", crate::scad_render::general_six(sa)))
                } else if distance > TOL {
                    fail.push(format!("bevel axes {n1}<->{n2}: axes do not intersect, {distance:.3} mm apart ({src}), limit {TOL} mm -- both pitch-cone apexes must sit at the axes' intersection -- Hint: move one gear so the axes meet"))
                } else if (angle - sa).abs() > 0.1 {
                    fail.push(format!("bevel axes {n1}<->{n2}: shaft angle is {angle:.2} deg ({src}), declared {} deg (+-0.1 deg) -- Hint: rotate one gear's axis to the declared shaft angle, or correct shaft_angle in joints.json", crate::scad_render::general_six(sa)))
                } else {
                    notes.push(format!("OK: bevel axes {n1}<->{n2} intersect ({distance:.3} mm) at {angle:.2} deg ({src}), declared {} deg", crate::scad_render::general_six(sa)));
                    for warning in bevel_undercut_warnings(
                        [n1.as_str(), n2.as_str()],
                        a.teeth,
                        b.teeth,
                        sa,
                        number(c.get("pressure_angle"), 20.0),
                    ) {
                        notes.push(format!("WARNING: bevel gear_mesh {n1}<->{n2}: {warning}"));
                    }
                    if let Some(refs) = c.get("bevel_ref") {
                        let refs = refs.as_object();
                        let calls = refs
                            .and_then(|r| {
                                r.iter()
                                    .find(|(k, _)| k.eq_ignore_ascii_case(&n1))
                                    .map(|(_, v)| v)
                            })
                            .and_then(Value::as_str);
                        let call2 = refs
                            .and_then(|r| {
                                r.iter()
                                    .find(|(k, _)| k.eq_ignore_ascii_case(&n2))
                                    .map(|(_, v)| v)
                            })
                            .and_then(Value::as_str);
                        if !valid_bevel_ref(calls) || !valid_bevel_ref(call2) {
                            usage.push(bevel_ref_usage(&n1, &n2));
                        } else if let (Some(pa), Some(pb)) = (parts.get(a.part), parts.get(b.part))
                        {
                            let (Some(call1), Some(call2)) = (calls, call2) else {
                                continue;
                            };
                            let ref1 = match bosl2_bevel_ref(call1) {
                                Ok(mesh) => mesh,
                                Err(error) => {
                                    notes.push(format!("NOT CHECKED: pitch-cone apex {n1}<->{n2} -- {call1} did not render ({error})"));
                                    degraded = true;
                                    continue;
                                }
                            };
                            let ref2 = match bosl2_bevel_ref(call2) {
                                Ok(mesh) => mesh,
                                Err(error) => {
                                    notes.push(format!("NOT CHECKED: pitch-cone apex {n1}<->{n2} -- {call2} did not render ({error})"));
                                    degraded = true;
                                    continue;
                                }
                            };
                            match (
                                bevel_apex(a, &pa.mesh, &ref1),
                                bevel_apex(b, &pb.mesh, &ref2),
                            ) {
                                (Ok(apex1), Ok(apex2)) => {
                                    let gap = norm(sub(apex1, apex2));
                                    let w = sub(a.point, b.point);
                                    let cosine = dot(a.dir, b.dir);
                                    let den = 1.0 - cosine * cosine;
                                    let s1 = (cosine * dot(b.dir, w) - dot(a.dir, w)) / den;
                                    let s2 = (dot(b.dir, w) - cosine * dot(a.dir, w)) / den;
                                    let intersection = scale(
                                        add(
                                            add(a.point, scale(a.dir, s1)),
                                            add(b.point, scale(b.dir, s2)),
                                        ),
                                        0.5,
                                    );
                                    let off1 = dot(sub(apex1, intersection), a.dir);
                                    let off2 = dot(sub(apex2, intersection), b.dir);
                                    let offs = format!(
                                        "'{n1}' {off1:+.3} mm along its axis, '{n2}' {off2:+.3} mm along its axis"
                                    );
                                    if gap > APEX_TOL_MM {
                                        fail.push(format!("bevel apex {n1}<->{n2}: the pitch-cone apexes are {gap:.3} mm apart (limit {APEX_TOL_MM} mm; from the axes' intersection: {offs}) -- the cones do not roll on each other -- Hint: slide the gear that is off along its axis until its apex sits at the axes' intersection (BOSL2: place both with anchor=\"apex\" there)"));
                                    } else {
                                        notes.push(format!("OK: bevel apex {n1}<->{n2} apexes {gap:.3} mm apart ({offs})"));
                                    }
                                }
                                (Err(why), _) => notes.push(format!(
                                    "NOT CHECKED: pitch-cone apex of '{n1}' -- {why}"
                                )),
                                (_, Err(why)) => notes.push(format!(
                                    "NOT CHECKED: pitch-cone apex of '{n2}' -- {why}"
                                )),
                            }
                        } else {
                            notes.push(format!("NOT CHECKED: pitch-cone apex {n1}<->{n2} -- a gear's axis was not measured from a single STL"));
                        }
                    } else {
                        notes.push(format!("NOT CHECKED: pitch-cone apex {n1}<->{n2} -- declare \"bevel_ref\": {{part: \"bevel_gear(...)\"}} with every gear parameter the part was made with"));
                    }
                }
                continue;
            }
            if kind == "worm" {
                if (angle - 90.0).abs() > 0.1 {
                    fail.push(format!("worm axes {n1}<->{n2}: not perpendicular, {angle:.2} deg ({src}); worm and worm gear need 90 deg +-0.1 -- Hint: rotate the worm or worm gear so their axes are perpendicular"))
                } else {
                    let (Some(modulus), Some(worm_diam)) = (
                        c.get("module").and_then(Value::as_f64),
                        c.get("worm_diam").and_then(Value::as_f64),
                    ) else {
                        usage.push(format!("gear_mesh {n1}<->{n2} kind worm: needs numeric \"module\" and \"worm_diam\" (worm pitch diameter, mm); \"pressure_angle\" and a numeric \"profile_shift\" are optional"));
                        continue;
                    };
                    let profile_shift = number(c.get("profile_shift"), 0.0);
                    let worm_name = string(c.get("worm"), &n1);
                    let (w, g) = if worm_name.eq_ignore_ascii_case(&n1) {
                        (a, b)
                    } else {
                        (b, a)
                    };
                    let expr = format!(
                        "worm_dist(d={}, starts={}, teeth={}, mod={}, profile_shift={}, pressure_angle={})",
                        worm_diam,
                        w.teeth,
                        g.teeth,
                        modulus,
                        profile_shift,
                        number(c.get("pressure_angle"), 20.0)
                    );
                    match bosl_echo(&expr) {
                        Err(e) => {
                            notes.push(format!("NOT CHECKED: worm centre distance {n1}<->{n2} -- worm_dist() unavailable ({e})"));
                            degraded = true;
                        }
                        Ok(want) => {
                            if (distance - want).abs() > TOL {
                                fail.push(format!("worm centre distance {n1}<->{n2}: common normal is {distance:.3} mm ({src}), BOSL2 worm_dist(d {}, {} start(s), {}T, module {}, profile shift {}) = {want:.3} mm ({:+.3} mm) -- Hint: move the worm to the worm_dist() centre distance in the layout",crate::scad_render::general_six(worm_diam),crate::scad_render::general_six(w.teeth),crate::scad_render::general_six(g.teeth),crate::scad_render::general_six(modulus),crate::scad_render::general_six(profile_shift),distance-want))
                            } else {
                                notes.push(format!("OK: worm centre distance {n1}<->{n2} {distance:.3} mm ({src}) = worm_dist() {want:.3} mm, axes 90 deg"))
                            }
                        }
                    }
                }
                continue;
            }
            if dot(a.dir, b.dir).abs() < 0.999_998_476_9 {
                notes.push(format!("NOT CHECKED: centre distance {n1}<->{n2} -- the axes are not parallel (bevel/crossed gears are not spur gear_dist())"));
                continue;
            }
            let ps = c.get("profile_shift").unwrap_or(&Value::Null);
            let ps_text = if ps.as_str() == Some("auto") {
                None
            } else if let Some(v) = ps.as_array().filter(|v| v.len() == 2) {
                Some((number(v.first(), 0.0), number(v.get(1), 0.0)))
            } else if ps.is_null() {
                None
            } else {
                usage.push(format!("gear_mesh {n1}<->{n2}: \"profile_shift\" must be \"auto\" or [x1, x2], got {ps}"));
                continue;
            };
            if !module.is_finite() {
                usage.push(format!("gear_mesh {n1}<->{n2}: \"module\", \"pressure_angle\" and \"helical\" must be numbers"));
                continue;
            }
            let mut expr = format!(
                "gear_dist(mod={}, teeth1={}, teeth2={}, pressure_angle={}, helical={})",
                module,
                a.teeth,
                b.teeth,
                number(c.get("pressure_angle"), 20.0),
                number(c.get("helical"), 0.0)
            );
            if let Some((x, y)) = ps_text {
                expr = format!(
                    "gear_dist(mod={}, teeth1={}, teeth2={}, pressure_angle={}, helical={}, profile_shift1={}, profile_shift2={})",
                    module,
                    a.teeth,
                    b.teeth,
                    number(c.get("pressure_angle"), 20.0),
                    number(c.get("helical"), 0.0),
                    x,
                    y
                )
            }
            match bosl_echo(&expr) {
                Ok(want) => {
                    let have = norm(sub(delta, scale(a.dir, dot(delta, a.dir))));
                    if (have - want).abs() > TOL {
                        fail.push(format!("centre distance {n1}<->{n2}: axes are {have:.3} mm apart ({src}), BOSL2 gear_dist(module {module}, {}T/{}T, profile shift {}, helical {}) = {want:.3} mm ({:+.3} mm). Take the distance from gear_dist(), not m*(z1+z2)/2 (BOSL2 shifts small pinions automatically). Hint: move one gear to the gear_dist() centre distance in the layout.",a.teeth,b.teeth,if ps_text.is_some(){ps.to_string()}else{"auto".into()},number(c.get("helical"),0.0),have-want))
                    } else {
                        notes.push(format!("OK: centre distance {n1}<->{n2} {have:.3} mm ({src}) = gear_dist() {want:.3} mm"))
                    }
                    match (parts.get(a.part), parts.get(b.part)) {
                        (Some(pa), Some(pb)) => {
                            if let (Some(s1), Some(s2)) = (
                                tooth_face_span(&pa.mesh, a.point, a.dir, a.dir, module),
                                tooth_face_span(&pb.mesh, b.point, b.dir, a.dir, module),
                            ) {
                                let overlap = s1.1.min(s2.1) - s1.0.max(s2.0);
                                let need = number(
                                    c.get("min_face_overlap_mm"),
                                    (s1.1 - s1.0).min(s2.1 - s2.0),
                                );
                                if overlap < need - TOL {
                                    fail.push(format!("face overlap {n1}<->{n2}: the teeth share {:.3} mm of face width along the axis (tooth zones {:.2}..{:.2} and {:.2}..{:.2} mm), need {need:.3} mm (the narrower face; set \"min_face_overlap_mm\" for a deliberate partial mesh). Hint: align the gears along their axis in the layout.",overlap.max(0.0),s1.0,s1.1,s2.0,s2.1))
                                } else {
                                    notes.push(format!("OK: face overlap {n1}<->{n2} {overlap:.3} mm (need {need:.3})"))
                                }
                            }
                        }
                        _ => notes.push(format!(
                            "NOT CHECKED: face overlap {n1}<->{n2} -- a gear has no single STL"
                        )),
                    }
                }
                Err(e) => {
                    notes.push(format!(
                        "NOT CHECKED: centre distance {n1}<->{n2} -- gear_dist() unavailable ({e})"
                    ));
                    degraded = true
                }
            }
        }
    }
    (fail, notes, degraded, usage)
}

#[derive(Clone)]
struct Pair {
    a: usize,
    b: usize,
    allow: Option<f64>,
    required: f64,
}
fn py_float_repr(value: f64) -> String {
    let text = format!("{value}");
    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
        format!("{text}.0")
    } else {
        text
    }
}

fn evaluate(
    parts: &[Part],
    pairs: &[Pair],
    transforms: &BTreeMap<usize, QueryPose>,
) -> Result<(f64, Option<usize>, Vec<usize>), String> {
    let mut worst = f64::INFINITY;
    let mut wp = None;
    let mut clashes = Vec::new();
    let mut margin = f64::INFINITY;
    for (pi, p) in pairs.iter().enumerate() {
        let pose_a = transforms.get(&p.a).unwrap_or(&QueryPose::IDENTITY);
        let pose_b = transforms.get(&p.b).unwrap_or(&QueryPose::IDENTITY);
        let (d, hit) = pair_measure(&parts[p.a], pose_a, &parts[p.b], pose_b).map_err(|error| {
            format!(
                "{} <-> {}: {error}",
                base(&parts[p.a].path),
                base(&parts[p.b].path)
            )
        })?;
        if hit {
            if p.allow.is_some_and(|allowed| d <= allowed) {
                let m = 0.0 - p.required;
                if m < margin {
                    margin = m;
                    worst = 0.0;
                    wp = Some(pi)
                }
            } else {
                clashes.push(pi);
                worst = -1.0;
                wp = Some(pi);
                margin = f64::NEG_INFINITY
            }
        } else {
            let m = d - p.required;
            if m < margin {
                margin = m;
                worst = d;
                wp = Some(pi)
            }
        }
    }
    Ok((worst, wp, clashes))
}

enum SweepError {
    Usage(String),
    Geometry(String),
}

impl From<String> for SweepError {
    fn from(error: String) -> Self {
        Self::Usage(error)
    }
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn run_one(
    m: &Value,
    parts: &[Part],
    paths: &[PathBuf],
    contacts: &[Value],
    override_step: Option<Angle>,
    lines: &mut Vec<String>,
) -> Result<(Value, f64), SweepError> {
    let id = string(m.get("id"), "motion");
    let drivers = m
        .get("drivers")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("ERROR: motion '{id}' has no drivers list"))?;
    let mut resolved = Vec::new();
    for d in drivers {
        let n = string(d.get("part"), "");
        let ix = match_part(paths, &n)
            .and_then(|p| paths.iter().position(|x| x == &p))
            .ok_or_else(|| {
                format!("ERROR: driver part '{n}' matches no STL (or matches several)")
            })?;
        resolved.push((d.clone(), ix));
    }
    let moving: BTreeSet<_> = resolved.iter().map(|(_, i)| *i).collect();
    let groups: BTreeMap<usize, String> = resolved
        .iter()
        .filter_map(|(d, i)| {
            d.get("_group")
                .and_then(Value::as_str)
                .map(|g| (*i, g.to_owned()))
        })
        .collect();
    let mut pairs = Vec::new();
    for a in 0..parts.len() {
        for b in a + 1..parts.len() {
            if !(moving.contains(&a) || moving.contains(&b)) {
                continue;
            }
            if groups.get(&a).is_some_and(|g| groups.get(&b) == Some(g)) {
                continue;
            }
            let c = declared(contacts, &parts[a].path, &parts[b].path);
            pairs.push(Pair {
                a,
                b,
                allow: c.map(|c| allowed_depth(Some(c))),
                required: c
                    .map(|c| {
                        motion_length(
                            c.get("min_clearance_mm"),
                            motion_length(m.get("min_clearance_mm"), 0.0),
                        )
                    })
                    .unwrap_or_else(|| motion_length(m.get("min_clearance_mm"), 0.0)),
            })
        }
    }
    if pairs.is_empty() {
        lines.push(format!("  '{id}': nothing to check -- every pair involving a moving part is a declared contact."));
        return Ok((json!({"id":m.get("id"),"pass":true,"samples":0}), f64::NAN));
    }
    let range = m.get("range_deg").and_then(Value::as_array);
    let mut lo = motion_angle(range.and_then(|v| v.first()), 0.0);
    let mut hi = motion_angle(range.and_then(|v| v.get(1)), 360.0);
    if lo > hi {
        std::mem::swap(&mut lo, &mut hi)
    }
    let original = (lo, hi);
    let step = override_step.map_or_else(|| motion_angle(m.get("step_deg"), 2.0), Angle::get);
    if !step.is_finite() || step <= 0.0 {
        return Err(format!(
            "ERROR: motion '{id}': step_deg must be > 0 (got {})",
            py_num(step)
        )
        .into());
    }
    let count = (hi - lo) / step;
    if !count.is_finite() || count > MAX_SWEEP_STEPS {
        return Err(format!(
            "ERROR: motion '{id}': range_deg [{}, {}] / step_deg {} needs more than {} sweep positions -- use a larger step_deg",
            py_num(lo),
            py_num(hi),
            py_num(step),
            MAX_SWEEP_STEPS
        )
        .into());
    }
    let stops = m.get("stops");
    if let Some(s) = stops {
        let ends = s.get("ends").and_then(Value::as_array);
        let within = motion_angle(s.get("within_deg"), 0.0);
        if ends.is_none_or(|e| {
            e.is_empty()
                || e.iter()
                    .any(|x| !matches!(x.as_str(), Some("low" | "high")))
        }) || within <= 0.0
            || !within.is_finite()
            || within / step > MAX_SWEEP_STEPS
        {
            return Err(format!(
                "ERROR: motion '{id}': stops needs \"ends\" from [\"low\",\"high\"] and \"within_deg\" > 0 (got {s})"
            )
            .into());
        }
    }
    let make_transforms = |t: f64| -> Result<BTreeMap<usize, QueryPose>, String> {
        resolved
            .iter()
            .map(|(d, i)| driver_pose(d, t).map(|pose| (*i, pose)))
            .collect()
    };
    let sample = |t: f64| -> Result<_, SweepError> {
        evaluate(parts, &pairs, &make_transforms(t)?)
            .map_err(|error| SweepError::Geometry(format!("motion '{id}' at t={t:.2}: {error}")))
    };
    // the step count is capped above, so the usize conversion cannot wrap
    let sweep = |lo: f64, hi: f64| -> Result<Vec<_>, SweepError> {
        let steps = (((hi - lo) / step).ceil() as usize + 1).max(2);
        let mut results = Vec::new();
        for i in 0..steps {
            let t = lo + i as f64 * (hi - lo) / (steps - 1) as f64;
            let (w, p, c) = sample(t)?;
            results.push((t, w, p, c))
        }
        let wi = results
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let span = (hi - lo) / (steps - 1) as f64;
        let flo = (results[wi].0 - span).max(lo);
        let fhi = (results[wi].0 + span).min(hi);
        if fhi > flo {
            for i in 0..=20 {
                let t = flo + i as f64 * (fhi - flo) / 20.0;
                let (w, p, c) = sample(t)?;
                results.push((t, w, p, c))
            }
        }
        results.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(results)
    };
    let mut results = None;
    if let Some(period) =
        periodicity(m).filter(|p| *p < hi - lo && !clearance_requires_full_range(m, &pairs))
    {
        let deviation: Option<f64> = resolved
            .iter()
            .map(|(d, i)| symmetry(&parts[*i].mesh, d, period, SYMMETRY_TOL_MM))
            .sum();
        if let Some(deviation) = deviation {
            let short = sweep(lo, lo + period)?;
            // A pose k pitches on lies within k * deviation of a swept pose, so the shortcut only
            // stands when that bound stays below the tightest margin it measured (a FAIL is real).
            let pitches = ((hi - lo) / period).ceil();
            let margin = short
                .iter()
                .filter_map(|r| r.2.map(|pi| r.1 - pairs[pi].required))
                .fold(f64::INFINITY, f64::min);
            if margin < 0.0 || pitches * deviation < margin {
                let teeth: Vec<_> = resolved
                    .iter()
                    .map(|(d, _)| d.get("teeth").cloned().unwrap_or(Value::Null))
                    .collect();
                lines.push(format!("  gear periodicity: sweeping {period:.3}deg instead of {:.0}deg (teeth {teeth:?}) -- one tooth pitch repeats",hi-lo));
                hi = lo + period;
                results = Some(short)
            } else {
                lines.push(format!("  gear periodicity refused: {:.0} pitches x {deviation:.2e} mm symmetry deviation is not below the {margin:.3} mm worst margin -- full range swept",pitches))
            }
        } else {
            lines.push(format!("  gear periodicity refused: a driven part does not repeat after {period:.3}deg -- full range swept"))
        }
    }
    let results = match results {
        Some(r) => r,
        None => sweep(lo, hi)?,
    };
    let Some(worst) = results.iter().min_by(|a, b| a.1.total_cmp(&b.1)) else {
        return Err(format!("ERROR: motion '{id}' produced no sweep samples").into());
    };
    let clashes: Vec<_> = results.iter().filter(|r| !r.3.is_empty()).collect();
    let violations: Vec<_> = results
        .iter()
        .filter(|r| r.3.is_empty() && r.2.is_some_and(|pi| r.1 < pairs[pi].required - 1e-12))
        .collect();
    let mut stop_fail = Vec::new();
    if let Some(s) = stops
        && let Some(ends) = s.get("ends").and_then(Value::as_array)
    {
        let within = motion_angle(s.get("within_deg"), 0.0);
        for end in ends {
            let high = end.as_str() == Some("high");
            let edge = if high { original.1 } else { original.0 };
            let sign = if high { 1.0 } else { -1.0 };
            let n = ((within / step).ceil() as usize).max(2);
            let mut hit = None;
            for i in 1..=n {
                let t = edge + sign * within * i as f64 / n as f64;
                let (w, _, c) = sample(t)?;
                if !c.is_empty() || w <= 0.05 {
                    hit = Some(t);
                    break;
                }
            }
            if let Some(t) = hit {
                lines.push(format!(
                    "  stop at the {} end: parts meet at t={t:.1}deg ({:.1} deg past {edge:.1})",
                    end.as_str().unwrap_or("?"),
                    (t - edge).abs()
                ))
            } else {
                stop_fail.push(format!("nothing stops '{id}' within {within:.1} deg past its {} end ({edge:.1}) -- the range is not enforced by the parts -- Hint: add an end stop that the moving part meets there, or drop that end from \"stops\"",if high{"high"}else{"low"}))
            }
        }
    }
    let ok = clashes.is_empty() && violations.is_empty() && stop_fail.is_empty();
    for f in &stop_fail {
        lines.push(format!("  FAIL  {f}"))
    }
    let worst_pair = worst.2.map(|pi| {
        vec![
            base(&parts[pairs[pi].a].path),
            base(&parts[pairs[pi].b].path),
        ]
    });
    let clearance = if worst.1 < 0.0 || !worst.1.is_finite() {
        Value::Null
    } else {
        json!((worst.1 * 10000.0).round() / 10000.0)
    };
    let out = json!({"id":m.get("id"),"pass":ok,"samples":results.len(),"swept_deg":[lo,hi],"step_deg":step,"min_clearance_required_mm":motion_length(m.get("min_clearance_mm"),0.0),"worst":{"t_deg":(worst.0*10000.0).round()/10000.0,"clearance_mm":clearance,"pair":worst_pair,"interfering":worst.1<0.0},"clash_t_deg":clashes.iter().map(|r|(r.0*1000.0).round()/1000.0).collect::<Vec<_>>(),"violation_t_deg":violations.iter().map(|r|(r.0*1000.0).round()/1000.0).collect::<Vec<_>>(),"stop_failures":stop_fail});
    if ok {
        lines.push(format!(
            "  PASS  '{id}': {} positions, worst clearance {:.3} mm at t={:.2}deg ({})",
            results.len(),
            worst.1,
            worst.0,
            worst_pair
                .as_ref()
                .map(|p| p.join(" <-> "))
                .unwrap_or_default()
        ))
    } else {
        lines.push(format!("  FAIL  '{id}': {} positions", results.len()));
        if !clashes.is_empty() {
            let first = clashes[0];
            let pi = first.3[0];
            if let (Some(start), Some(end)) = (clashes.first(), clashes.last()) {
                lines.push(format!(
                    "    interference at t = {}..{}deg ({} positions), e.g. {} (allowed: {})",
                    py_float_repr(start.0),
                    py_float_repr(end.0),
                    clashes.len(),
                    [
                        base(&parts[pairs[pi].a].path),
                        base(&parts[pairs[pi].b].path)
                    ]
                    .join(" <-> "),
                    pairs[pi].allow.map_or_else(
                        || "no interference".to_owned(),
                        |depth| format!("penetration <= {depth} mm (declared contact)")
                    )
                ))
            }
        }
        if !violations.is_empty()
            && let (Some(start), Some(end)) = (violations.first(), violations.last())
        {
            lines.push(format!("    clearance below {} mm at t = {}..{}deg ({} positions); tightest {:.3} mm at t={:.2}deg ({}), required >= {} mm",number(m.get("min_clearance_mm"),0.0),py_float_repr(start.0),py_float_repr(end.0),violations.len(),worst.1,worst.0,worst_pair.as_ref().map(|p| p.join(" <-> ")).unwrap_or_default(),worst.2.map_or(motion_length(m.get("min_clearance_mm"), 0.0), |pi| pairs[pi].required)));
        }
        lines.push("    Hint: change the centre distance, backlash or layout position of the pair named, or correct the driver axis/range in joints.json motion".into())
    }
    Ok((out, worst.1))
}

/// Run the motion sweep for positioned STL files. Mesh queries use the same
/// Manifold/parry stack as the other Rust checks.
pub fn run(
    joints: &Path,
    stls: &[PathBuf],
    step_override: Option<f64>,
    json_output: Option<&Path>,
) -> Outcome {
    let step_override = match step_override.map(Angle::new).transpose() {
        Ok(step) => step,
        Err(error) => return usage(format!("ERROR: --step-deg {error}")),
    };
    if stls.len() < 2 {
        return usage("Need at least 2 STL files.");
    }
    let (contacts, raw_motions, static_names) = match read_joints(joints) {
        Ok(v) => v,
        Err(e) => return usage(e),
    };
    let motions = expand(&raw_motions);
    if motions.is_empty() {
        return Outcome::new(
            Verdict::Pass,
            vec![format!(
                "No 'motion' section in {} -- nothing to sweep. (check_collisions.py covers the static pose.)",
                joints.display()
            )],
        );
    }
    let bad: Vec<_> = motions
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m.get("drivers")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        })
        .map(|(i, m)| string(m.get("id"), &format!("#{i}")))
        .collect();
    if !bad.is_empty() {
        return fail(vec![format!(
            "FAIL: motion entry {} has no \"drivers\" list, so nothing can be swept -- Hint: add a \"drivers\" list to that motion in joints.json.",
            bad.join(", ")
        )]);
    }
    if let Err(e) = typed_fields(&contacts, &motions) {
        return usage(e);
    }
    let sign = sign_failures(&contacts, &motions);
    if !sign.is_empty() {
        let mut lines = vec!["FAIL: gear-ratio sign check (before any sweep runs):".into()];
        lines.extend(sign.into_iter().map(|s| format!("  - {s}")));
        lines.push(
            "  Hint: set opposite-sign ratios on the two drivers (or declare internal_gear_mesh)."
                .into(),
        );
        lines.push("Fix the ratio sign at the source -- do not sweep with a sign known to be wrong; the result would not mean anything.".into());
        return fail(lines);
    }
    let mut prefix = Vec::new();
    if let Some(static_names) = &static_names {
        // The STLs that "static" and the drivers resolve to (same rule as match_part).
        let mut assigned: BTreeSet<PathBuf> = static_names
            .iter()
            .filter_map(|s| match_part(stls, s))
            .collect();
        for m in &motions {
            for d in m
                .get("drivers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let p = string(d.get("part"), "");
                if let Some(path) = match_part(stls, &p) {
                    assigned.insert(path);
                }
            }
        }
        let loose: Vec<_> = stls.iter().filter(|p| !assigned.contains(*p)).collect();
        let dead: Vec<_> = static_names
            .iter()
            .filter(|n| match_part(stls, n).is_none())
            .collect();
        if !loose.is_empty() || !dead.is_empty() {
            let mut l = Vec::new();
            for p in loose {
                l.push(format!("FAIL: unassigned part {} -- not in any driver and not in \"static\" -- Hint: add it to a driver group or to \"static\" in joints.json",base(p)))
            }
            for n in dead {
                l.push(format!("FAIL: static entry {n:?} matches no STL (or matches several) -- Hint: name exactly one positioned STL in \"static\" in joints.json"))
            }
            l.push("Name every part in a driver group or in \"static\" -- an unassigned part is exactly the one a sweep would silently treat as static.".into());
            return fail(l);
        }
    } else {
        prefix.push("NOTE: no \"static\" list in the joints file -- parts not named by a driver are treated as static without a check (declare \"static\" to enforce assignment).".into())
    }
    let mut parts = Vec::new();
    let mut degraded = false;
    for p in stls {
        let mesh = match scad_mesh::load(p) {
            Ok(m) => m,
            Err(e) => return usage(format!("ERROR: cannot load {}: {e}", p.display())),
        };
        if mesh.faces.is_empty() {
            return usage(format!("ERROR: {} contains no geometry.", p.display()));
        }
        let topology = mesh.topology();
        let query = match QueryMesh::new(&mesh) {
            Ok(query) => query,
            Err(error) => {
                return usage(format!(
                    "ERROR: cannot build mesh query {}: {error}",
                    p.display()
                ));
            }
        };
        let bounds = aabb(&mesh);
        let volume = mesh.metrics().volume.abs();
        let prepared = boolean::PreparedSolid::with_volume(&mesh, topology.is_volume)
            .map_err(|e| e.to_string());
        if !topology.is_watertight {
            prefix.push(format!(
                "DEGRADED: {} is not watertight -- results unreliable.",
                p.display()
            ));
            degraded = true
        }
        parts.push(Part {
            path: p.clone(),
            mesh,
            query,
            bounds,
            volume,
            prepared,
        })
    }
    let (axis_fail, axis_notes, axis_degraded, axis_usage) =
        gear_axes(&contacts, &motions, &parts, stls);
    prefix.extend(axis_notes);
    if !axis_usage.is_empty() {
        let lines: Vec<_> = axis_usage
            .into_iter()
            .map(|s| format!("ERROR: {s}"))
            .collect();
        return Outcome::new(
            Verdict::Usage("invalid gear-axis declaration".into()),
            Vec::new(),
        )
        .with_stderr(lines);
    }
    if !axis_fail.is_empty() {
        let mut lines = prefix;
        lines.push("FAIL: gear axis / centre distance check (before any sweep runs):".into());
        lines.extend(axis_fail.into_iter().map(|s| format!("  - {s}")));
        return fail(lines);
    }
    degraded |= axis_degraded;
    let mut lines = prefix;
    lines.push(format!(
        "Sweeping {} motion(s) over {} parts:",
        motions.len(),
        parts.len()
    ));
    let mut outs = Vec::new();
    let mut records = Vec::new();
    let mut failed = false;
    let mut unverified = false;
    for m in &motions {
        match run_one(m, &parts, stls, &contacts, step_override, &mut lines) {
            Ok((out, clearance)) => {
                failed |= out["pass"] == false;
                let judged = if out["pass"] == true {
                    Judged::Pass
                } else {
                    Judged::Fail
                };
                let record = sweep_record(
                    &string(m.get("id"), "motion"),
                    judged,
                    usize::try_from(out["samples"].as_u64().unwrap_or(0)).unwrap_or(0),
                    out["step_deg"].as_f64(),
                    out["swept_deg"].as_array().and_then(|range| {
                        Some([range.first()?.as_f64()?, range.get(1)?.as_f64()?])
                    }),
                    Some(clearance),
                    out["min_clearance_required_mm"].as_f64().unwrap_or(0.0),
                    joints,
                    stls,
                );
                let _ = scad_core::record::push(&record, &mut records);
                outs.push(out);
            }
            Err(SweepError::Usage(error)) => return usage(error),
            Err(SweepError::Geometry(error)) => {
                unverified = true;
                lines.push(format!("  INCONCLUSIVE: {error}"));
                let record = sweep_record(
                    &string(m.get("id"), "motion"),
                    Judged::Inconclusive,
                    0,
                    None,
                    None,
                    None,
                    0.0,
                    joints,
                    stls,
                );
                let _ = scad_core::record::push(&record, &mut records);
                outs.push(json!({
                    "id": m.get("id"), "pass": false, "status": "INCONCLUSIVE", "reason": error,
                }));
            }
        }
    }
    if let Some(path) = json_output {
        let value = json!({"motions":outs,"pass":!failed && !unverified && !degraded});
        if let Err(e) = fs::write(path, serde_json::to_vec_pretty(&value).unwrap_or_default()) {
            return usage(format!("ERROR: cannot write {}: {e}", path.display()));
        }
    }
    if failed {
        lines.push("\nFix at the source -- centre distance, backlash, or a layout position. Do not widen min_clearance_mm to make this pass.".into());
        lines.push("Sampling caveat: a clash narrower than the step can be missed; lower --step-deg before concluding a design is clear.".into());
        return Outcome {
            json: Some(json!({"records": records})),
            ..Outcome::new(Verdict::Fail, lines)
        };
    }
    if unverified {
        return Outcome {
            json: Some(json!({"records": records})),
            ..Outcome::new(Verdict::Degraded("mesh-query-unreliable".into()), lines)
        };
    }
    if degraded {
        lines.push(
            "\nDEGRADED: no failures, but a mesh was not watertight. Treat as not checked.".into(),
        );
        return Outcome {
            json: Some(json!({"records": records})),
            ..Outcome::new(Verdict::Degraded("non-watertight-mesh".into()), lines)
        };
    }
    lines.push("\nOK: no interference or clearance violation at any sampled position.".into());
    Outcome {
        json: Some(json!({"records": records})),
        ..Outcome::new(Verdict::Pass, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_boundary_keeps_degrees_and_millimetres_typed() {
        assert_eq!(
            motion_angle(Some(&json!(90.0)), 0.0),
            Angle::new(90.0).unwrap().get()
        );
        assert_eq!(
            motion_length(Some(&json!(2.5)), 0.0),
            Length::new(2.5).unwrap().get()
        );
        assert_eq!(
            motion_origin(Some(&json!([1.0, 2.0, 3.0]))),
            [1.0, 2.0, 3.0]
        );
    }

    #[test]
    fn motion_sweep_records_are_sampled_and_traceable() {
        let dir =
            std::env::temp_dir().join(format!("scad-motion-record-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let joints = dir.join("joints.json");
        let stl = dir.join("part.stl");
        fs::write(&joints, "{}").unwrap();
        fs::write(&stl, "mesh bytes").unwrap();

        for (verdict, expected, clearance) in
            [(Judged::Pass, "PASS", 1.25), (Judged::Fail, "FAIL", 0.25)]
        {
            let record = sweep_record(
                "test-motion",
                verdict,
                8,
                Some(2.0),
                Some([0.0, 10.0]),
                Some(clearance),
                0.5,
                &joints,
                std::slice::from_ref(&stl),
            );
            let value = record.to_value().unwrap();
            assert_eq!(value["verdict"], expected);
            assert_eq!(value["evidence_class"], "SAMPLED");
            assert_eq!(value["checker_version"], env!("CARGO_PKG_VERSION"));
            assert!(value["derived_from"]["geometry"][0]["sha256"].is_string());
            assert!(value["derived_from"]["requirement_source"]["sha256"].is_string());
            assert_eq!(value["derived_from"]["solver"], "scad-mesh motion sweep");
            assert_eq!(value["measured"]["value"], clearance);
            assert_eq!(value["measured"]["limit"], 0.5);
            assert!(
                value["assumptions"][0]
                    .as_str()
                    .unwrap()
                    .contains("8 sampled poses")
            );
            assert!(value["assumptions"][0].as_str().unwrap().contains("2 deg"));
            assert!(value["environment"]["os"].is_string());
        }

        let missing = sweep_record(
            "missing-hash",
            Judged::Pass,
            8,
            Some(2.0),
            Some([0.0, 10.0]),
            Some(1.25),
            0.5,
            &joints,
            &[dir.join("missing.stl")],
        );
        let value = missing.to_value().unwrap();
        assert_eq!(value["verdict"], "INCONCLUSIVE");
        assert!(
            value["assumptions"][2]
                .as_str()
                .unwrap()
                .contains("missing.stl")
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn scalar_helpers_preserve_exact_arithmetic_and_float_spelling() {
        assert_eq!(cross([2.0, 3.0, 5.0], [7.0, 11.0, 13.0]), [-16.0, 9.0, 1.0]);
        assert_eq!(py_num(2.0), "2.0");
        assert_eq!(py_num(-0.25), "-0.25");
        let warning = bevel_undercut_warnings(["p", "w"], 8.0, 40.0, 90.0, 20.0);
        assert_eq!(warning.len(), 1);
        assert!(warning[0].starts_with("bevel gear 'p' (8T) has "));
    }

    #[test]
    fn bevel_undercut_uses_plus_cosine_in_cone_angle() {
        let warnings = bevel_undercut_warnings(["p", "w"], 8.0, 40.0, 60.0, 20.0);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("bevel gear 'p' (8T) has 8.1 virtual teeth"));
    }

    #[test]
    fn principal_axis_diagonalizes_a_rotated_asymmetric_solid() {
        let mut mesh = cube([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]);
        for point in &mut mesh.vertices {
            let [x, y, z] = *point;
            *point = [
                (x - y) * std::f64::consts::FRAC_1_SQRT_2,
                (x + y) * std::f64::consts::FRAC_1_SQRT_2,
                z,
            ];
        }
        let (moments, axes) = principal_axis(&mesh, [0.0; 3]).unwrap();
        let mut sorted = moments;
        sorted.sort_by(f64::total_cmp);
        assert!((sorted[0] - 80.0).abs() < 1e-8, "{moments:?}");
        assert!((sorted[1] - 160.0).abs() < 1e-8, "{moments:?}");
        assert!((sorted[2] - 208.0).abs() < 1e-8, "{moments:?}");
        for axis in axes {
            assert!((norm(axis) - 1.0).abs() < 1e-8);
        }
        assert!(
            axes.iter()
                .any(|axis| (axis[0].abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-8)
        );
    }

    #[test]
    fn sampled_angle_text_keeps_python_float_decimal() {
        assert_eq!(py_float_repr(95.0), "95.0");
        assert_eq!(py_float_repr(95.25), "95.25");
    }

    fn cube(min: [f64; 3], max: [f64; 3]) -> Mesh {
        let vertices = vec![
            [min[0], min[1], min[2]],
            [max[0], min[1], min[2]],
            [max[0], max[1], min[2]],
            [min[0], max[1], min[2]],
            [min[0], min[1], max[2]],
            [max[0], min[1], max[2]],
            [max[0], max[1], max[2]],
            [min[0], max[1], max[2]],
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

    fn cone_mesh(axis: [f64; 3], shift: f64) -> Mesh {
        // Two coaxial rings on a linear cone flank, enough to identify its apex.
        let u = if axis[0].abs() > 0.5 {
            [0.0, 1.0, 0.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let v = cross(axis, u);
        let mut vertices = Vec::new();
        for (t, r) in [(1.0, 0.5), (2.0, 2.0), (3.0, 3.0)] {
            let center = scale(axis, t + shift);
            for i in 0..16 {
                let a = i as f64 * std::f64::consts::TAU / 16.0;
                vertices.push(add(
                    center,
                    add(scale(u, r * a.cos()), scale(v, r * a.sin())),
                ));
            }
        }
        let mut faces = Vec::new();
        for i in 0..16 {
            let j = (i + 1) % 16;
            faces.push([i as u32, j as u32, (j + 16) as u32]);
            faces.push([i as u32, (j + 16) as u32, (i + 16) as u32]);
        }
        Mesh { vertices, faces }
    }

    #[test]
    fn bevel_tip_lines_register_apex_and_reject_wrong_reference_size() {
        let a = GearAxis {
            point: [0.0; 3],
            dir: [0.0, 0.0, 1.0],
            teeth: 12.0,
            measured: true,
            part: 0,
        };
        let ma = cone_mesh(a.dir, 0.0);
        let aa = bevel_apex(a, &ma, &ma).unwrap();
        let coincident = cone_mesh(a.dir, 0.0);
        let ab = bevel_apex(a, &coincident, &ma).unwrap();
        assert!(norm(sub(aa, ab)) < 1e-9);
        let slid = cone_mesh(a.dir, 1.0);
        let gap = norm(sub(aa, bevel_apex(a, &slid, &ma).unwrap()));
        assert!((gap - 1.0).abs() < 1e-9);
        let wrong = cone_mesh(a.dir, 0.0);
        let wrong_ref = Mesh {
            vertices: wrong.vertices.iter().map(|p| scale(*p, 1.2)).collect(),
            faces: wrong.faces.clone(),
        };
        assert!(
            bevel_apex(a, &ma, &wrong_ref)
                .unwrap_err()
                .contains("not the same gear parameters")
        );
    }

    #[test]
    fn bevel_ref_anchor_orient_is_usage_error() {
        assert!(valid_bevel_ref(Some("bevel_gear(teeth=12, mod=2)")));
        assert!(!valid_bevel_ref(Some(
            "bevel_gear(teeth=12, anchor=CENTER)"
        )));
        assert!(!valid_bevel_ref(Some("bevel_gear(teeth=12, orient=RIGHT)")));
        assert_eq!(
            bevel_ref_usage("b1", "b2"),
            "gear_mesh b1<->b2: \"bevel_ref\" must map both parts to a bevel_gear(...) call string without anchor/orient (the check adds anchor=\"apex\")"
        );
    }

    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn hollow_box(
        min: [f64; 3],
        max: [f64; 3],
        cavity_min: [f64; 3],
        cavity_max: [f64; 3],
    ) -> Mesh {
        let outer = cube(min, max);
        let inner = cube(cavity_min, cavity_max);
        let mut vertices = outer.vertices;
        let offset = vertices.len() as u32;
        vertices.extend(inner.vertices);
        let mut faces = outer.faces;
        faces.extend(
            inner
                .faces
                .into_iter()
                .map(|[a, b, c]| [a + offset, c + offset, b + offset]),
        );
        Mesh { vertices, faces }
    }

    fn prepared_part(name: &str, mesh: Mesh) -> Part {
        let topology = mesh.topology();
        Part {
            path: PathBuf::from(name),
            query: QueryMesh::new(&mesh).unwrap(),
            bounds: aabb(&mesh),
            volume: mesh.metrics().volume.abs(),
            prepared: boolean::PreparedSolid::with_volume(&mesh, topology.is_volume)
                .map_err(|error| error.to_string()),
            mesh,
        }
    }

    #[test]
    fn static_entry_resolves_exactly_when_stems_differ_only_in_case() {
        // Two directories: a case-insensitive file system cannot hold Arm.stl and arm.stl.
        let dir =
            std::env::temp_dir().join(format!("scad-motion-dup-{}", scad_core::unique_suffix()));
        let stls: Vec<PathBuf> = [("a/Arm", 0.0), ("b/arm", 100.0), ("c/base", 200.0)]
            .iter()
            .map(|(name, x)| {
                let path = dir.join(format!("{name}.stl"));
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                let mesh = cube([*x, 0.0, 0.0], [x + 10.0, 10.0, 10.0]);
                scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
                path
            })
            .collect();
        let joints = dir.join("joints.json");
        fs::write(&joints, r#"{"static": ["arm", "base"], "motion": [{"id": "m", "range_deg": [0, 10], "step_deg": 5,
            "drivers": [{"part": "Arm", "type": "prismatic", "axis": [0, 0, 1], "ratio": 1.0}]}]}"#).unwrap();
        let out = run(&joints, &stls, None, None);
        let _ = fs::remove_dir_all(&dir);
        let text = format!("{out:?}");
        assert!(!text.contains("static entry"), "{text}");
        assert!(!text.contains("unassigned part"), "{text}");
        assert_eq!(out.verdict, Verdict::Pass, "{text}");
    }

    #[test]
    fn containment_detects_full_cube_overlap_but_preserves_cavity_clearance() {
        let cube_2mm = cube([4.0, 4.0, 4.0], [6.0, 6.0, 6.0]);
        let solid = cube([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let part_a = prepared_part("a.stl", cube_2mm.clone());
        let part_b = prepared_part("b.stl", solid);
        let (depth, collides) =
            pair_measure(&part_a, &QueryPose::IDENTITY, &part_b, &QueryPose::IDENTITY)
                .expect("Manifold containment");
        assert!(collides);
        assert!(depth > 0.0, "depth={depth}");
        let shell = hollow_box([0.0; 3], [10.0; 3], [2.0; 3], [8.0; 3]);
        let shell = prepared_part("shell.stl", shell);
        let (clearance, collides) =
            pair_measure(&part_a, &QueryPose::IDENTITY, &shell, &QueryPose::IDENTITY)
                .expect("Manifold cavity query");
        assert!(!collides, "cube sits entirely in the hollow cavity");
        assert!((clearance - 2.0).abs() < 1e-6, "clearance={clearance}");
        assert!(
            bevel_undercut_warnings(["p", "w"], 8.0, 40.0, 90.0, 20.0)
                .iter()
                .any(|w| w.contains("virtual teeth"))
        );
        assert!(bevel_undercut_warnings(["p", "w"], 24.0, 24.0, 90.0, 20.0).is_empty());
    }

    #[test]
    fn pair_measure_uses_the_supplied_pose_for_queries_bounds_and_manifold() {
        let moving = prepared_part("moving.stl", cube([0.0; 3], [1.0; 3]));
        let fixed = prepared_part("fixed.stl", cube([1.5, 0.0, 0.0], [2.5, 1.0, 1.0]));
        let (identity_distance, identity_hit) =
            pair_measure(&moving, &QueryPose::IDENTITY, &fixed, &QueryPose::IDENTITY).unwrap();
        assert!(!identity_hit);
        assert!((identity_distance - 0.5).abs() < 1e-8);

        let moved = QueryPose::translation(0.75, 0.0, 0.0);
        let (_, moved_hit) = pair_measure(&moving, &moved, &fixed, &QueryPose::IDENTITY).unwrap();
        assert!(moved_hit, "the translated part overlaps the fixed part");
    }

    #[test]
    fn driver_transform_rotates_about_declared_origin_and_handles_groups() {
        let driver =
            json!({"part":"wheel","type":"revolute","axis":[0,0,1],"origin":[10,0,0],"ratio":1.0});
        let point = transform_point([11.0, 0.0, 0.0], &driver, 90.0).unwrap_or([0.0; 3]);
        assert!((point[0] - 10.0).abs() < 1e-10 && (point[1] - 1.0).abs() < 1e-10);
        let grouped =
            expand(&[json!({"drivers":[{"parts":["a","b"],"type":"prismatic","axis":[1,0,0]}]})]);
        assert_eq!(grouped[0]["drivers"].as_array().map(Vec::len), Some(2));
        assert_eq!(
            grouped[0]["drivers"][0]["_group"],
            grouped[0]["drivers"][1]["_group"]
        );
    }

    #[test]
    fn external_gear_sign_guard_rejects_same_direction_and_accepts_internal_opt_out() {
        let motion =
            vec![json!({"id":"g","drivers":[{"part":"a","ratio":1.0},{"part":"b","ratio":0.5}]})];
        let external = vec![json!({"joint_type":"gear_mesh","pair":["a","b"]})];
        assert_eq!(sign_failures(&external, &motion).len(), 1);
        let internal = vec![json!({"joint_type":"internal_gear_mesh","pair":["a","b"]})];
        assert!(sign_failures(&internal, &motion).is_empty());
    }

    #[test]
    fn declared_allowance_belongs_to_its_own_pair_and_odd_drivers_get_no_shortcut() {
        let contacts = vec![json!({"pair": ["a", "b"], "expected_interference_mm": [0.0, 0.2]})];
        let p = |n: &str| PathBuf::from(format!("{n}.stl"));
        assert!(declared(&contacts, &p("b"), &p("a")).is_some());
        assert!(declared(&contacts, &p("a"), &p("c")).is_none());
        assert!(declared(&contacts, &p("c"), &p("b")).is_none());
        assert!(declared(&contacts, &p("b"), &p("c")).is_none());
        assert!((allowed_depth(contacts.first()) - 0.21).abs() < 1e-12);
        assert!((allowed_depth(Some(&json!({"pair": ["a", "b"]}))) - 0.05).abs() < 1e-12);
        let zero =
            vec![json!({"id":"g","drivers":[{"part":"a","ratio":0.0},{"part":"b","ratio":0.5}]})];
        let external = vec![json!({"joint_type":"gear_mesh","pair":["a","b"]})];
        assert_eq!(sign_failures(&external, &zero).len(), 1);
        let slide = json!({"drivers":[{"type":"prismatic","teeth":20,"ratio":1.0}]});
        assert_eq!(periodicity(&slide), None);
    }

    #[test]
    fn gear_period_requires_agreeing_tooth_pitch() {
        let same = json!({"drivers":[{"type":"revolute","teeth":20,"ratio":1.0},{"type":"revolute","teeth":40,"ratio":-0.5}]});
        assert_eq!(periodicity(&same), Some(18.0));
        let mismatch = json!({"drivers":[{"type":"revolute","teeth":20,"ratio":1.0},{"type":"revolute","teeth":40,"ratio":-1.0}]});
        assert_eq!(periodicity(&mismatch), None);
    }

    #[test]
    fn positive_clearance_requirement_disables_period_shortcut_only_when_needed() {
        let pair = |required| Pair {
            a: 0,
            b: 1,
            allow: None,
            required,
        };
        assert!(clearance_requires_full_range(
            &json!({"min_clearance_mm":0.03}),
            &[pair(0.0)]
        ));
        assert!(clearance_requires_full_range(
            &json!({"min_clearance_mm":0.0}),
            &[pair(0.03)]
        ));
        assert!(!clearance_requires_full_range(
            &json!({"min_clearance_mm":0.0}),
            &[pair(0.0)]
        ));
    }

    #[test]
    fn principal_axis_handles_both_jacobi_rotation_signs() {
        // +-30 deg about Z gives a non-zero, opposite-signed tau, so both branches of the
        // Jacobi rotation run; 45 deg (the test above) gives tau = 0 and only one branch
        for degrees in [30.0_f64, -30.0] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let mut mesh = cube([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]);
            for point in &mut mesh.vertices {
                let [x, y, z] = *point;
                *point = [x * cos - y * sin, x * sin + y * cos, z];
            }
            let (moments, axes) = principal_axis(&mesh, [0.0; 3]).unwrap();
            let mut sorted = moments;
            sorted.sort_by(f64::total_cmp);
            for (got, want) in sorted.iter().zip([80.0, 160.0, 208.0]) {
                assert!((got - want).abs() < 1e-8, "{degrees}: {moments:?}");
            }
            // the axis with the largest moment is the box's rotated x axis
            let k = (0..3)
                .max_by(|&i, &j| moments[i].total_cmp(&moments[j]))
                .unwrap();
            assert!(
                (dot(axes[k], [cos, sin, 0.0]).abs() - 1.0).abs() < 1e-8,
                "{degrees}: {axes:?}"
            );
        }
    }
}
