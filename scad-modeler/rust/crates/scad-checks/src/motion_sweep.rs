//! Sampled interference checks across declared assembly motion.
//!
//! The implementation intentionally owns no CLI parsing. `scad-check` calls
//! [`run`] and maps its [`Outcome`] through [`EXIT_MAP`].

use scad_core::model::resolve_name;
use scad_core::record::{
    Bound, Environment, EvidenceClass, Geometry, Interval, Judged, Measured, Record, Sense, Source,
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
    cell::RefCell,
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
    extra: &[("inconclusive", 5), ("sampled-clearance-bound", 5)],
};

struct Part {
    path: PathBuf,
    mesh: Mesh,
    query: QueryMesh,
    bounds: Option<[[f64; 3]; 2]>,
    volume: f64,
    watertight: bool,
    prepared: Result<boolean::PreparedSolid, String>,
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}
fn motion_verdict(failed: bool, unverified: bool, degraded: bool, checked: usize) -> Verdict {
    if failed {
        return Verdict::Fail;
    }
    if unverified {
        #[cfg(feature = "manifold-rust")]
        return Verdict::Inconclusive("mesh-query-unreliable".into());
        #[cfg(not(feature = "manifold-rust"))]
        return Verdict::Degraded("mesh-query-unreliable".into());
    }
    if degraded {
        return Verdict::Degraded("non-watertight-mesh".into());
    }
    judged_pass(checked)
}
fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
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
    sampled_bound_mm: Option<f64>,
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
        // AC-R28.1: the pose-sampling resolution, with its unit, beside the sampled clearance.
        |range| json!({"motion_id": id, "swept_deg": range, "sampling_step_deg": step, "sampled_clearance_bound_mm": sampled_bound_mm}),
    );
    record.assumptions.push(format!(
        "finite pose sampling: {samples} sampled poses{}",
        step.map_or_else(String::new, |step| format!(" at step size {step} deg"))
    ));
    record
        .assumptions
        .push("a clash narrower than the sampling step can be missed between sampled poses".into());
    record.derived_from.solver = Some("scad-mesh motion sweep".into());
    record.formulas = vec![scad_core::formula::GEAR_013];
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
        if record.verdict == Judged::Pass {
            record.verdict = Judged::Inconclusive;
        }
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
            uncertainty: sampled_bound_mm.filter(|bound| bound.is_finite() && *bound >= 0.0).map(|bound| Interval {
                lo: clearance - bound,
                hi: clearance,
                bound: Bound::Proven,
                basis: format!("maximum summed vertex displacement between consecutive sampled poses: {bound} mm"),
            }),
            limit,
            sense: Sense::AtLeast,
        });
    }
    record
}

fn add_motion_record_scope(
    record: &mut Record,
    continuous_pairs: usize,
    sampled_pairs: usize,
    unresolved: &[String],
) {
    if continuous_pairs > 0 && sampled_pairs == 0 {
        record
            .assumptions
            .retain(|assumption| !assumption.contains("clash narrower than the sampling step"));
        if unresolved.is_empty() {
            record.assumptions.push(
                "pair intervals certified by conservative advancement using measured mesh distances and summed vertex-speed bounds for all driven members".into(),
            );
        } else {
            record.assumptions.push(format!(
                "continuous advancement left unresolved intervals: {}",
                unresolved.join("; ")
            ));
        }
    } else if continuous_pairs > 0 {
        record.assumptions.push(format!(
            "{sampled_pairs} pair(s) remain sampled, not continuous; their clashes can occur between samples"
        ));
    }
}
fn number(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(|v| scad_core::num::finite(v, "").ok())
        .unwrap_or(default)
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
            // Unit tests use other words to reach the sampled path, which no valid type reaches alone.
            if let Some(kind) = d.get("type")
                && !matches!(kind.as_str(), Some("revolute" | "prismatic"))
                && !(cfg!(test) && matches!(kind.as_str(), Some("rotary" | "unsupported")))
            {
                return Err(format!(
                    "ERROR: motion driver type must be exactly \"revolute\" or \"prismatic\" (got {kind})"
                ));
            }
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
        if run.truncated || !run.status.success() || !out.is_file() {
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

/// A joints.json object with no "motion" and a top-level key that starts with "motion" in any
/// letter case ("Motion", "motion_cases") almost certainly mis-spells it. Keys starting with
/// "_" or "$" are comments and never match. Shared by motion-sweep and validate.
pub(crate) fn misspelled_motion_key(path: &Path, value: &Value) -> Option<String> {
    let obj = value.as_object()?;
    if obj.contains_key("motion") {
        return None;
    }
    let key = obj.keys().find(|key| {
        key.get(..6)
            .is_some_and(|p| p.eq_ignore_ascii_case("motion"))
    })?;
    Some(format!(
        "ERROR: {} uses top-level \"{key}\"; expected \"motion\"",
        path.display()
    ))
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
    if obj.contains_key("motions") {
        return Err(format!(
            "ERROR: {} uses top-level \"motions\"; expected \"motion\"",
            path.display()
        ));
    }
    if let Some(message) = misspelled_motion_key(path, &value) {
        return Err(message);
    }
    if obj.contains_key("motion") && obj.get("motion").is_none_or(Value::is_null) {
        return Err(format!(
            "ERROR: 'motion' in {} must be a JSON array",
            path.display()
        ));
    }
    if obj
        .get("motion")
        .is_some_and(|motion| !motion.is_array() && !motion.is_null())
    {
        return Err(format!(
            "ERROR: 'motion' in {} must be a JSON array",
            path.display()
        ));
    }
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
                            o.insert("_driver_id".into(), json!(format!("{mi}.{di}")));
                        }
                        out.push(x)
                    }
                    continue;
                }
                let mut driver = d.clone();
                if let Some(object) = driver.as_object_mut() {
                    object.insert("_driver_id".into(), json!(format!("{mi}.{di}")));
                }
                out.push(driver);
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
        .and_then(|v| scad_core::num::finite(v, "expected_interference_mm").ok())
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

/// Driver origins and axes are given in the world frame at t=0. The last listed driver acts first on the
/// part at rest and each earlier one carries the result: pose = P_1 * P_2 * ... * P_n
/// (list a carriage slide before the spin it carries).
fn composed_transforms(
    resolved: &[(Value, usize)],
    t: f64,
) -> Result<BTreeMap<usize, QueryPose>, String> {
    let mut poses = BTreeMap::new();
    for (driver, part) in resolved {
        let next = driver_pose(driver, t)?;
        let pose = poses.entry(*part).or_insert(QueryPose::IDENTITY);
        let translation = pose.rotation * next.translation + pose.translation;
        *pose = QueryPose::from_parts(translation, pose.rotation * next.rotation);
    }
    Ok(poses)
}
pub(crate) fn aabb(mesh: &Mesh) -> Option<[[f64; 3]; 2]> {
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
) -> Result<(f64, bool, Option<f64>), String> {
    let (Some(ba), Some(bb)) = (
        a.bounds.map(|b| pose_bounds(b, pose_a)),
        b.bounds.map(|b| pose_bounds(b, pose_b)),
    ) else {
        return Err("cannot measure bounds for an empty mesh".into());
    };
    if !overlap(ba, bb) {
        return distance(&a.query, pose_a, &b.query, pose_b)
            .map(|d| (d, false, None))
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
        .ok_or("cannot measure penetration depth")?
        .max(
            crate::collisions::buried_depth(Some(&inter), [(&a.query, pose_a), (&b.query, pose_b)])
                .unwrap_or(0.0),
        );
        let overlap_volume = (a.watertight && b.watertight)
            .then(|| crate::collisions::overlap_volume(Some(&inter)))
            .flatten();
        return Ok((depth, true, overlap_volume));
    }
    distance(&a.query, pose_a, &b.query, pose_b)
        .map(|d| (d, false, None))
        .map_err(|e| e.to_string())
}

fn pair_sampled_displacement_bound(
    pair: &Pair,
    parts: &[Part],
    results: &[SweepResult],
    resolved: &[(Value, usize)],
) -> Result<f64, String> {
    let mut bound: f64 = 0.0;
    for window in results.windows(2) {
        let before = composed_transforms(resolved, window[0].0)?;
        let after = composed_transforms(resolved, window[1].0)?;
        let displacement = |member: usize| -> f64 {
            let mesh = &parts[member].mesh;
            let a = before.get(&member).unwrap_or(&QueryPose::IDENTITY);
            let b = after.get(&member).unwrap_or(&QueryPose::IDENTITY);
            mesh.vertices
                .iter()
                .map(|vertex| {
                    let point = scad_mesh::query::QueryVector::new(vertex[0], vertex[1], vertex[2]);
                    (b.transform_point(point) - a.transform_point(point)).length()
                })
                .fold(0.0, f64::max)
        };
        // Pair clearance can change by the sum of each part's largest vertex displacement.
        let movement = displacement(pair.a) + displacement(pair.b);
        if !movement.is_finite() {
            return Err("sampled vertex displacement bound is not finite".into());
        }
        bound = bound.max(movement);
    }
    Ok(bound)
}

fn swallowed_contact_angles(swallowed: &[(f64, usize, f64, f64, f64)]) -> Vec<f64> {
    swallowed
        .iter()
        .map(|record| (record.0 * 1000.0).round() / 1000.0)
        .collect()
}

const CA_MAX_ITERATIONS: usize = 64;
const CA_MIN_RANGE_FRACTION: f64 = 1e-6;
/// Every probe of a touching pair is a full boolean, so the step sets the run time: a clash that lasts less than
/// 0.1 mm of travel can still be missed.
const RESTING_PROBE_DISTANCE_MM: f64 = 0.1;
const RESTING_PROBE_BUDGET: usize = 5_000;

/// Returns all supported drivers for every moving member of the pair.
fn pair_drivers<'a>(
    pair: &Pair,
    resolved: &'a [(Value, usize)],
) -> Option<Vec<(&'a Value, usize)>> {
    let drivers: Vec<_> = resolved
        .iter()
        .filter(|(_, ix)| *ix == pair.a || *ix == pair.b)
        .collect();
    let for_part = |part| {
        let matches: Vec<_> = resolved.iter().filter(|(_, ix)| *ix == part).collect();
        if matches.is_empty() {
            return None;
        }
        matches
            .iter()
            .all(|item| {
                matches!(
                    string(item.0.get("type"), "revolute").as_str(),
                    "revolute" | "prismatic"
                )
            })
            .then(|| {
                matches
                    .into_iter()
                    .map(|item| (&item.0, item.1))
                    .collect::<Vec<_>>()
            })
    };
    match (for_part(pair.a), for_part(pair.b)) {
        (Some(mut a), Some(b)) => {
            a.extend(b);
            Some(a)
        }
        (Some(a), None) if drivers.iter().all(|(_, ix)| *ix == pair.a) => Some(a),
        (None, Some(b)) if drivers.iter().all(|(_, ix)| *ix == pair.b) => Some(b),
        _ => None,
    }
}

fn same_ordered_drivers(resolved: &[(Value, usize)], a: usize, b: usize) -> bool {
    let drivers_for = |part| {
        resolved
            .iter()
            .enumerate()
            .filter(|(_, (_, owner))| *owner == part)
            .map(|(index, (driver, _))| {
                driver
                    .get("_driver_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("driver:{index}"))
            })
            .collect::<Vec<_>>()
    };
    drivers_for(a) == drivers_for(b)
}

fn driver_speed_bound(driver: &Value, part: &Part) -> Option<f64> {
    let axis = unit(vec3(driver.get("axis"), [0.0, 0.0, 1.0]))?;
    let ratio = number(driver.get("ratio"), 1.0).abs();
    let speed = if string(driver.get("type"), "revolute") == "prismatic" {
        ratio * norm(axis)
    } else {
        let origin = motion_origin(driver.get("origin"));
        let radius = part
            .mesh
            .vertices
            .iter()
            .map(|point| norm(cross(sub(*point, origin), axis)))
            .fold(0.0, f64::max);
        ratio.to_radians() * radius
    };
    speed.is_finite().then_some(speed)
}

fn composed_speed_bound(drivers: &[(&Value, usize)], part: &Part, lo: f64, hi: f64) -> Option<f64> {
    let max_t = lo.abs().max(hi.abs());
    let drivers: Vec<_> = drivers.iter().map(|(driver, _)| (*driver, max_t)).collect();
    let total: f64 = composed_driver_speeds(&drivers, part)?.iter().sum();
    total.is_finite().then_some(total)
}

/// Upper bound of the speed each driver alone gives any vertex of the part (mm per unit of its parameter), wherever
/// the other drivers stand. Drivers are listed outermost first, each with the largest |parameter| it can reach.
fn composed_driver_speeds(drivers: &[(&Value, f64)], part: &Part) -> Option<Vec<f64>> {
    if let [(driver, _)] = drivers {
        return Some(vec![driver_speed_bound(driver, part)?]);
    }
    let bounds = part.bounds?;
    let center = std::array::from_fn(|i| (bounds[0][i] + bounds[1][i]) * 0.5);
    let radius = part
        .mesh
        .vertices
        .iter()
        .map(|p| norm(sub(*p, center)))
        .fold(0.0, f64::max);
    let mut translation_reach = 0.0;
    for (driver, max_t) in drivers {
        if string(driver.get("type"), "revolute") == "prismatic" {
            translation_reach += number(driver.get("ratio"), 1.0).abs() * max_t;
        }
    }
    // Velocity of a point = sum over drivers of each driver's rate times the point's distance from
    // that driver's axis after the inner (later listed) drivers have moved it. Walk inner to outer,
    // growing the bounding-sphere centre's reach: all prismatic travel, plus 2x the centre's distance
    // from each inner revolute axis (the chord of its swing).
    let mut swept_offset = translation_reach;
    let mut speeds = Vec::with_capacity(drivers.len());
    for (driver, _) in drivers.iter().rev() {
        let axis = unit(vec3(driver.get("axis"), [0.0, 0.0, 1.0]))?;
        let ratio = number(driver.get("ratio"), 1.0).abs();
        if string(driver.get("type"), "revolute") == "prismatic" {
            speeds.push(ratio);
        } else {
            let origin = motion_origin(driver.get("origin"));
            let offset = norm(cross(sub(center, origin), axis)) + swept_offset;
            speeds.push(ratio.to_radians() * (offset + radius));
            swept_offset += 2.0 * offset;
        }
    }
    speeds.reverse();
    speeds
        .iter()
        .all(|speed| speed.is_finite())
        .then_some(speeds)
}

/// Returns additional sample parameters for a pair. `None` means the interval
/// could not be certified or reduced to a measured failure within the limits.
fn advance_pair_interval(
    pair: &Pair,
    parts: &[Part],
    drivers: &[(&Value, usize)],
    lo: f64,
    hi: f64,
    required: f64,
) -> Result<Vec<f64>, String> {
    let mut speed = 0.0;
    for moving in [pair.a, pair.b] {
        let member: Vec<_> = drivers
            .iter()
            .filter(|(_, ix)| *ix == moving)
            .copied()
            .collect();
        if !member.is_empty() {
            speed += composed_speed_bound(&member, &parts[moving], lo, hi)
                .ok_or_else(|| "non-finite or invalid driver speed bound".to_owned())?;
        }
    }
    if speed == 0.0 {
        return Ok(Vec::new());
    }
    let range = hi - lo;
    let minimum_step = range * CA_MIN_RANGE_FRACTION;
    let mut t = lo;
    let mut additions = Vec::new();
    for _ in 0..CA_MAX_ITERATIONS {
        let poses = composed_transforms(
            &drivers
                .iter()
                .map(|(d, i)| ((*d).clone(), *i))
                .collect::<Vec<_>>(),
            t,
        )?;
        let pose_a = poses.get(&pair.a).unwrap_or(&QueryPose::IDENTITY);
        let pose_b = poses.get(&pair.b).unwrap_or(&QueryPose::IDENTITY);
        let (distance, hit, _) = pair_measure(&parts[pair.a], pose_a, &parts[pair.b], pose_b)?;
        // `pair_measure` returns positive penetration depth for a hit. For the
        // Lipschitz bound, restore signed distance and honor declared fit depth.
        let signed_distance = if hit { -distance } else { distance };
        // A declared contact only overrides the ordinary collision threshold
        // when there is no positive clearance requirement for this pair.
        let threshold = if required > 0.0 {
            required
        } else {
            pair.allow.map_or(required, |allowed| -allowed)
        };
        if signed_distance <= threshold {
            additions.push(t);
            return Ok(additions);
        }
        let remaining = hi - t;
        if signed_distance - speed * remaining > threshold {
            return Ok(additions);
        }
        let advance = (signed_distance - threshold) / speed;
        if !advance.is_finite() || advance <= minimum_step {
            // Probe one minimum step before giving up. It may find a measured
            // contact; if it does not, the interval remains INCONCLUSIVE.
            let probe = (t + minimum_step).min(hi);
            if probe > t {
                let poses = composed_transforms(
                    &drivers
                        .iter()
                        .map(|(d, i)| ((*d).clone(), *i))
                        .collect::<Vec<_>>(),
                    probe,
                )?;
                let probe_a = poses.get(&pair.a).unwrap_or(&QueryPose::IDENTITY);
                let probe_b = poses.get(&pair.b).unwrap_or(&QueryPose::IDENTITY);
                let (probe_distance, probe_hit, _) =
                    pair_measure(&parts[pair.a], probe_a, &parts[pair.b], probe_b)?;
                let probe_signed = if probe_hit {
                    -probe_distance
                } else {
                    probe_distance
                };
                if probe_signed <= threshold {
                    additions.push(probe);
                    return Ok(additions);
                }
            }
            return Err(format!(
                "{} <-> {} interval [{:.9}, {:.9}]",
                base(&parts[pair.a].path),
                base(&parts[pair.b].path),
                lo,
                hi
            ));
        }
        let next = (t + advance).min(hi);
        if next <= t {
            return Err(format!(
                "{} <-> {} interval [{:.9}, {:.9}]",
                base(&parts[pair.a].path),
                base(&parts[pair.b].path),
                lo,
                hi
            ));
        }
        t = next;
        additions.push(t);
        if t >= hi {
            return Ok(additions);
        }
    }
    Err(format!(
        "{} <-> {} interval [{:.9}, {:.9}]",
        base(&parts[pair.a].path),
        base(&parts[pair.b].path),
        lo,
        hi
    ))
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

/// The period shortcut checks each driver's symmetry on its own, which only proves
/// pose(t + period) = pose(t) when the rotations of one part commute: same axis line.
fn revolute_drivers_share_one_axis_per_part(resolved: &[(Value, usize)]) -> bool {
    let line = |d: &Value| {
        unit(vec3(d.get("axis"), [0.0, 0.0, 1.0]))
            .map(|axis| (axis, motion_origin(d.get("origin"))))
    };
    resolved.iter().enumerate().all(|(i, (first, part))| {
        let Some((axis, origin)) = line(first) else {
            return false;
        };
        resolved[i + 1..]
            .iter()
            .filter(|(_, other)| other == part)
            .all(|(second, _)| {
                line(second).is_some_and(|(axis2, origin2)| {
                    norm(cross(axis, axis2)) < 1e-9
                        && norm(cross(axis, sub(origin2, origin))) < 1e-6
                })
            })
    })
}

fn clearance_requires_full_range(m: &Value, pairs: &[Pair]) -> bool {
    motion_length(m.get("min_clearance_mm"), 0.0) > 0.0
        || pairs.iter().any(|pair| pair.required > 0.0)
}
/// Largest symmetry deviation the period shortcut accepts at all (mm).
const SYMMETRY_TOL_MM: f64 = 0.01;
/// Sweep sample-count cap; a finer sweep is a usage error instead of a hang or a wrapped count.
const MAX_SWEEP_STEPS: f64 = 1_000_000.0;
const MAX_COMBINED_POSITIONS: usize = 256;
/// Poses measured per run to prove the space between the combined grid positions, over all pairs.
const MAX_PROOF_POSITIONS: usize = 2048;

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
        if run.truncated {
            return Err(format!(
                "OpenSCAD output exceeded the {} byte capture limit",
                crate::process::MAX_PROCESS_OUTPUT
            ));
        }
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
                        c.get("module")
                            .and_then(|v| scad_core::num::finite(v, "module").ok()),
                        c.get("worm_diam")
                            .and_then(|v| scad_core::num::finite(v, "worm_diam").ok()),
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
    declared_joint_type: Option<String>,
    declared_window: Option<(f64, f64)>,
}
fn sampled_pair_required_clearance(pair: &Pair) -> f64 {
    if pair.required > 0.0 {
        pair.required
    } else {
        -pair.allow.unwrap_or(0.0)
    }
}
type SwallowedContact = (usize, f64, f64, f64);
type SampleEvaluation = (f64, Option<usize>, Vec<usize>, Vec<SwallowedContact>);
type SweepResult = (f64, f64, Option<usize>, Vec<usize>, Vec<SwallowedContact>);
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
) -> Result<SampleEvaluation, String> {
    let mut worst = f64::INFINITY;
    let mut wp = None;
    let mut clashes = Vec::new();
    let mut swallowed = Vec::new();
    let mut margin = f64::INFINITY;
    for (pi, p) in pairs.iter().enumerate() {
        let pose_a = transforms.get(&p.a).unwrap_or(&QueryPose::IDENTITY);
        let pose_b = transforms.get(&p.b).unwrap_or(&QueryPose::IDENTITY);
        let (d, hit, volume) =
            pair_measure(&parts[p.a], pose_a, &parts[p.b], pose_b).map_err(|error| {
                format!(
                    "{} <-> {}: {error}",
                    base(&parts[p.a].path),
                    base(&parts[p.b].path)
                )
            })?;
        if hit
            && p.allow.is_some()
            && parts[p.a].watertight
            && parts[p.b].watertight
            && let Some(volume) = volume
        {
            let min_own_volume = parts[p.a].volume.min(parts[p.b].volume);
            if min_own_volume > 0.0
                && volume > crate::collisions::MAX_DECLARED_OVERLAP_FRACTION * min_own_volume
            {
                swallowed.push((pi, volume, 100.0 * volume / min_own_volume, d));
            }
        }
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
    Ok((worst, wp, clashes, swallowed))
}

/// An even grid over the combined ranges of all motions, ends included, of at most
/// `MAX_COMBINED_POSITIONS` positions; with more than 8 motions only the first ones are varied.
fn combined_motion_positions(motions: &[Value]) -> Vec<Vec<f64>> {
    let fits = |n: usize| {
        u32::try_from(motions.len())
            .ok()
            .and_then(|k| n.checked_pow(k))
            .is_some_and(|total| total <= MAX_COMBINED_POSITIONS)
    };
    let per_motion = (3..=MAX_COMBINED_POSITIONS)
        .take_while(|n| fits(*n))
        .last()
        .unwrap_or(2);
    let mut positions = vec![Vec::new()];
    for motion in motions {
        let range = motion.get("range_deg").and_then(Value::as_array);
        let low = motion_angle(range.and_then(|values| values.first()), 0.0);
        let high = motion_angle(range.and_then(|values| values.get(1)), 360.0);
        let steps = if positions.len() * per_motion > MAX_COMBINED_POSITIONS {
            1
        } else {
            per_motion
        };
        positions = (0..steps)
            .flat_map(|step| {
                let value = low + (high - low) * step as f64 / (per_motion - 1) as f64;
                positions.iter().map(move |before| {
                    let mut position = before.clone();
                    position.push(value);
                    position
                })
            })
            .collect();
    }
    positions
}

/// The poses of all moved parts with every motion at its own parameter value; earlier motions carry later ones.
fn combined_transforms(
    motion_parts: &[Vec<(Value, usize)>],
    values: &[f64],
) -> Result<BTreeMap<usize, QueryPose>, String> {
    let mut transforms = BTreeMap::new();
    for (resolved, value) in motion_parts.iter().zip(values) {
        for (part, pose) in composed_transforms(resolved, *value)? {
            let current = transforms.entry(part).or_insert(QueryPose::IDENTITY);
            *current = QueryPose::from_parts(
                current.rotation * pose.translation + current.translation,
                current.rotation * pose.rotation,
            );
        }
    }
    Ok(transforms)
}

/// For every motion, an upper bound of the relative movement of the pair in mm per unit of that motion's parameter.
/// Leading drivers both parts share move them as one body and do not count.
fn combined_pair_speeds(
    pair: &Pair,
    parts: &[Part],
    motion_parts: &[Vec<(Value, usize)>],
    ranges: &[(f64, f64)],
) -> Result<Vec<f64>, String> {
    let chain = |part: usize| -> Vec<(usize, &Value)> {
        motion_parts
            .iter()
            .enumerate()
            .flat_map(|(motion, drivers)| {
                drivers
                    .iter()
                    .filter(move |(_, owner)| *owner == part)
                    .map(move |(driver, _)| (motion, driver))
            })
            .collect()
    };
    let (a, b) = (chain(pair.a), chain(pair.b));
    let shared = a
        .iter()
        .zip(&b)
        .take_while(|((_, left), (_, right))| {
            left.get("_driver_id").is_some() && left.get("_driver_id") == right.get("_driver_id")
        })
        .count();
    let mut speeds = vec![0.0; ranges.len()];
    for (part, drivers) in [(pair.a, &a[shared..]), (pair.b, &b[shared..])] {
        if drivers.is_empty() {
            continue;
        }
        let reach: Vec<_> = drivers
            .iter()
            .map(|(motion, driver)| {
                (
                    *driver,
                    ranges[*motion].0.abs().max(ranges[*motion].1.abs()),
                )
            })
            .collect();
        let bounds = composed_driver_speeds(&reach, &parts[part])
            .ok_or("non-finite or invalid driver speed bound")?;
        for ((motion, _), speed) in drivers.iter().zip(bounds) {
            speeds[*motion] += speed;
        }
    }
    Ok(speeds)
}

enum CellProof {
    /// Smallest clearance left over the required one after subtracting the movement inside a cell.
    Clear {
        margin: f64,
        positions: usize,
    },
    /// A measured pose that breaks the required clearance (negative distance: penetration).
    Violated {
        values: Vec<f64>,
        distance: f64,
    },
    Unproven {
        cell: Vec<(f64, f64)>,
    },
}

/// Proves that the pair keeps its clearance for every combination of the motions. A cell is clear when the distance at
/// its middle exceeds the most the parts can approach each other inside it; otherwise it is halved along the motion
/// that moves the pair most. Breadth first, so that the whole range is looked at before the limit is reached.
fn prove_combined_pair(
    pair: &Pair,
    parts: &[Part],
    motion_parts: &[Vec<(Value, usize)>],
    ranges: &[(f64, f64)],
    limit: usize,
) -> Result<CellProof, String> {
    let speeds = combined_pair_speeds(pair, parts, motion_parts, ranges)?;
    let mut cells = std::collections::VecDeque::from([ranges.to_vec()]);
    let (mut margin, mut positions) = (f64::INFINITY, 0);
    while let Some(mut cell) = cells.pop_front() {
        if positions == limit {
            return Ok(CellProof::Unproven { cell });
        }
        positions += 1;
        let values: Vec<f64> = cell.iter().map(|(lo, hi)| lo + (hi - lo) * 0.5).collect();
        let poses = combined_transforms(motion_parts, &values)?;
        let pose = |part| poses.get(&part).unwrap_or(&QueryPose::IDENTITY);
        let (measured, hit, _) =
            pair_measure(&parts[pair.a], pose(pair.a), &parts[pair.b], pose(pair.b))?;
        let distance = if hit { -measured } else { measured };
        if !distance.is_finite() {
            return Err("clearance is not finite".into());
        }
        if hit || distance < pair.required {
            return Ok(CellProof::Violated { values, distance });
        }
        let travel: Vec<f64> = cell
            .iter()
            .zip(&speeds)
            .map(|((lo, hi), speed)| speed * (hi - lo).abs() * 0.5)
            .collect();
        let left = distance - pair.required - travel.iter().sum::<f64>();
        if left > 0.0 {
            margin = margin.min(left);
            continue;
        }
        let widest = (0..cell.len())
            .max_by(|left, right| travel[*left].total_cmp(&travel[*right]))
            .ok_or("no motion to split")?;
        let (lo, hi) = cell[widest];
        let mut upper = cell.clone();
        cell[widest] = (lo, values[widest]);
        upper[widest] = (values[widest], hi);
        cells.extend([cell, upper]);
    }
    Ok(CellProof::Clear { margin, positions })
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
) -> Result<(Value, f64, usize), SweepError> {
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
    let mut pairs = Vec::new();
    for a in 0..parts.len() {
        for b in a + 1..parts.len() {
            if !(moving.contains(&a) || moving.contains(&b)) {
                continue;
            }
            if same_ordered_drivers(&resolved, a, b) {
                continue;
            }
            let c = declared(contacts, &parts[a].path, &parts[b].path);
            pairs.push(Pair {
                a,
                b,
                allow: c.map(|c| allowed_depth(Some(c))),
                declared_joint_type: c.map(|c| string(c.get("joint_type"), "contact")),
                declared_window: c.map(|c| {
                    let values = c.get("expected_interference_mm").and_then(Value::as_array);
                    (
                        values
                            .and_then(|values| values.first())
                            .and_then(|v| {
                                scad_core::num::finite(v, "expected_interference_mm").ok()
                            })
                            .unwrap_or(0.0),
                        values
                            .and_then(|values| values.get(1))
                            .and_then(|v| {
                                scad_core::num::finite(v, "expected_interference_mm").ok()
                            })
                            .unwrap_or(0.0),
                    )
                }),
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
        lines.push(format!("  '{id}': nothing to check -- no pair involving a moving part has different ordered drivers."));
        return Ok((
            json!({"id":m.get("id"),"pass":true,"samples":0}),
            f64::NAN,
            0,
        ));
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
            || within / step.min(0.25) > MAX_SWEEP_STEPS
        {
            return Err(format!(
                "ERROR: motion '{id}': stops needs \"ends\" from [\"low\",\"high\"] and \"within_deg\" > 0 (got {s})"
            )
            .into());
        }
    }
    let make_transforms = |t: f64| composed_transforms(&resolved, t);
    let sample_cache: RefCell<BTreeMap<u64, SampleEvaluation>> = RefCell::new(BTreeMap::new());
    let sample = |t: f64| -> Result<_, SweepError> {
        if let Some(result) = sample_cache.borrow().get(&t.to_bits()) {
            return Ok(result.clone());
        }
        let result = evaluate(parts, &pairs, &make_transforms(t)?)
            .map_err(|error| SweepError::Geometry(format!("motion '{id}' at t={t:.2}: {error}")))?;
        sample_cache
            .borrow_mut()
            .insert(t.to_bits(), result.clone());
        Ok(result)
    };
    let sweep = |lo: f64, hi: f64| -> Result<Vec<_>, SweepError> {
        let raw_steps = ((hi - lo) / step).ceil() + 1.0;
        if !raw_steps.is_finite() || raw_steps > MAX_SWEEP_STEPS + 1.0 {
            return Err(SweepError::Usage(format!(
                "ERROR: motion '{id}': sweep sample count exceeds {MAX_SWEEP_STEPS}"
            )));
        }
        let steps = (raw_steps as usize).max(2);
        let mut results = Vec::new();
        for i in 0..steps {
            let t = lo + i as f64 * (hi - lo) / (steps - 1) as f64;
            let (w, p, c, swallowed) = sample(t)?;
            results.push((t, w, p, c, swallowed))
        }
        let wi = results
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let span = (hi - lo) / (steps - 1) as f64;
        let flo = (results[wi].0 - 2.0 * span).max(lo);
        let fhi = (results[wi].0 + 2.0 * span).min(hi);
        if fhi > flo {
            for i in 0..=20 {
                let t = flo + i as f64 * (fhi - flo) / 20.0;
                let (w, p, c, swallowed) = sample(t)?;
                results.push((t, w, p, c, swallowed))
            }
        }
        results.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(results)
    };
    let has_continuous_pair = pairs.iter().any(|pair| {
        pair_drivers(pair, &resolved).is_some_and(|drivers| {
            [pair.a, pair.b].into_iter().all(|member| {
                let part_drivers: Vec<_> = drivers
                    .iter()
                    .filter(|(_, ix)| *ix == member)
                    .copied()
                    .collect();
                part_drivers.is_empty()
                    || composed_speed_bound(&part_drivers, &parts[member], lo, hi).is_some()
            })
        })
    });
    let mut results = None;
    let mut period =
        periodicity(m).filter(|p| *p < hi - lo && !clearance_requires_full_range(m, &pairs));
    if period.is_some() && !revolute_drivers_share_one_axis_per_part(&resolved) {
        lines.push("  gear periodicity refused: a part has two revolute drivers about different axes, whose rotations do not commute -- full range swept".into());
        period = None;
    }
    if let Some(period) = period {
        let deviation: Option<f64> = resolved
            .iter()
            .map(|(d, i)| {
                let tolerance = if has_continuous_pair {
                    1e-10
                } else {
                    SYMMETRY_TOL_MM
                };
                symmetry(&parts[*i].mesh, d, period, tolerance)
            })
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
    let mut results = match results {
        Some(r) => r,
        None => sweep(lo, hi)?,
    };
    let mut continuous_pairs = 0usize;
    let mut unresolved_intervals = Vec::new();
    let mut ccd_failures: Vec<(usize, f64)> = Vec::new();
    let mut sampled_pairs = 0usize;
    let mut sampled_pair_indices = BTreeSet::new();
    let mut declared_contact_fallbacks: Vec<String> = Vec::new();
    let mut resting_probe_count = 0usize;
    let mut resting_probe_bound_reached = false;
    for (pair_index, pair) in pairs.iter().enumerate() {
        // A measured failure already decides this pair; never let a later
        // unresolved interval downgrade it to INCONCLUSIVE.
        if results.iter().any(|result| result.3.contains(&pair_index)) {
            continue;
        }
        let Some(drivers) = pair_drivers(pair, &resolved) else {
            sampled_pairs += 1;
            sampled_pair_indices.insert(pair_index);
            continue;
        };
        continuous_pairs += 1;
        let interval_ends: Vec<_> = results.iter().map(|r| r.0).collect();
        for bounds in interval_ends.windows(2) {
            let extra = match advance_pair_interval(
                pair,
                parts,
                &drivers,
                bounds[0],
                bounds[1],
                pair.required,
            ) {
                Ok(extra) => extra,
                Err(interval) if pair.allow.is_some() && pair.required <= 0.0 => {
                    // A declared contact in touch (a lid resting on a plate, a slider on its rail) keeps distance ~0,
                    // so advancement can never certify it: fall back to the sampled check, as before v1.3.
                    continuous_pairs -= 1;
                    sampled_pairs += 1;
                    sampled_pair_indices.insert(pair_index);
                    declared_contact_fallbacks.push(interval);
                    if pair.declared_joint_type.as_deref() == Some("resting") {
                        let moving: Vec<_> = drivers
                            .iter()
                            .filter(|(_, ix)| *ix == pair.a || *ix == pair.b)
                            .copied()
                            .collect();
                        let speed = [pair.a, pair.b]
                            .into_iter()
                            .filter_map(|member| {
                                let member_drivers: Vec<_> = moving
                                    .iter()
                                    .filter(|(_, ix)| *ix == member)
                                    .copied()
                                    .collect();
                                (!member_drivers.is_empty()).then(|| {
                                    composed_speed_bound(&member_drivers, &parts[member], lo, hi)
                                })
                            })
                            .collect::<Option<Vec<_>>>();
                        let speed = speed
                            .map(|values| values.into_iter().sum::<f64>())
                            .unwrap_or(0.0);
                        if speed > 0.0 {
                            let step = (RESTING_PROBE_DISTANCE_MM / speed)
                                .max((hi - lo) * CA_MIN_RANGE_FRACTION);
                            let mut t = lo + step;
                            while t < hi {
                                if resting_probe_count >= RESTING_PROBE_BUDGET {
                                    resting_probe_bound_reached = true;
                                    break;
                                }
                                resting_probe_count += 1;
                                let transforms = make_transforms(t)?;
                                let pose_a =
                                    transforms.get(&pair.a).unwrap_or(&QueryPose::IDENTITY);
                                let pose_b =
                                    transforms.get(&pair.b).unwrap_or(&QueryPose::IDENTITY);
                                let (depth, hit, _) =
                                    pair_measure(&parts[pair.a], pose_a, &parts[pair.b], pose_b)
                                        .map_err(|error| {
                                            SweepError::Geometry(format!("motion '{id}': {error}"))
                                        })?;
                                if hit && pair.allow.is_none_or(|allowed| depth > allowed) {
                                    results.push((
                                        t,
                                        -1.0,
                                        Some(pair_index),
                                        vec![pair_index],
                                        Vec::new(),
                                    ));
                                    break;
                                }
                                t += step;
                            }
                        }
                    }
                    break;
                }
                Err(interval) => {
                    unresolved_intervals.push(format!(
                        "{interval} (iteration or minimum-step limit reached)"
                    ));
                    break;
                }
            };
            for t in extra {
                let (w, p, c, swallowed) = sample(t)?;
                // Conservative advancement stops at the first time of contact (distance reaches the threshold), so a
                // contact it reaches is the failure itself, even when the stopping sample only touches.
                let kind = if c.contains(&pair_index)
                    || (pair.allow.is_none() && p == Some(pair_index) && w <= pair.required)
                {
                    Some("collision found")
                } else if pair.required > 0.0 && p == Some(pair_index) && w <= 0.0 {
                    Some("clearance violation")
                } else {
                    None
                };
                if let Some(kind) = kind
                    && !ccd_failures.iter().any(|(pi, _)| *pi == pair_index)
                {
                    lines.push(format!(
                        "  FAIL  continuous {kind} for {} <-> {} in interval [{:.6}, {:.6}] at t={t:.6}",
                        base(&parts[pair.a].path),
                        base(&parts[pair.b].path),
                        bounds[0],
                        bounds[1]
                    ));
                    ccd_failures.push((pair_index, t));
                }
                results.push((t, w, p, c, swallowed));
            }
        }
        results.sort_by(|a, b| a.0.total_cmp(&b.0));
        results.dedup_by(|a, b| a.0.to_bits() == b.0.to_bits());
    }
    if resting_probe_bound_reached {
        lines.push(format!(
            "  resting-pair interval search reached its work bound ({RESTING_PROBE_BUDGET} probes)"
        ));
    }
    if continuous_pairs > 0 {
        lines.push(format!("  continuous conservative advancement: {continuous_pairs} pair(s), {} measured positions", results.len()));
    }
    if sampled_pairs > 0 {
        lines.push("  sampled, not continuous: coupled or unsupported motion paths".into());
    }
    for interval in &declared_contact_fallbacks {
        lines.push(format!("  declared contact {interval}: in contact, not certifiable by conservative advancement; sampled only"));
    }
    for interval in &unresolved_intervals {
        lines.push(format!(
            "  INCONCLUSIVE: motion '{id}' conservative advancement: {interval}"
        ));
    }
    let mut sampled_clearance_bound_mm: Option<f64> = None;
    let mut sampled_clearance_min_mm: Option<f64> = None;
    let mut sampled_pair_clearances: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
    let mut sampled_clearance_uncertain = false;
    for pair_index in &sampled_pair_indices {
        let pair = &pairs[*pair_index];
        // Resting contact is judged by its existing contact semantics, so its zero
        // clearance is not a clearance claim that the sampling bound should narrow.
        if pair.declared_joint_type.as_deref() == Some("resting") {
            continue;
        }
        let mut minimum = f64::INFINITY;
        for result in &results {
            let transforms = make_transforms(result.0)?;
            let pose_a = transforms.get(&pair.a).unwrap_or(&QueryPose::IDENTITY);
            let pose_b = transforms.get(&pair.b).unwrap_or(&QueryPose::IDENTITY);
            let (clearance, hit, _) = pair_measure(&parts[pair.a], pose_a, &parts[pair.b], pose_b)
                .map_err(|error| SweepError::Geometry(format!("motion '{id}': {error}")))?;
            let sampled_clearance = if hit { -clearance } else { clearance };
            minimum = minimum.min(sampled_clearance);
        }
        let bound = pair_sampled_displacement_bound(pair, parts, &results, &resolved)
            .map_err(|error| SweepError::Geometry(format!("motion '{id}': {error}")))?;
        sampled_clearance_min_mm =
            Some(sampled_clearance_min_mm.map_or(minimum, |v| v.min(minimum)));
        sampled_clearance_bound_mm =
            Some(sampled_clearance_bound_mm.map_or(bound, |v| v.max(bound)));
        sampled_pair_clearances.insert(*pair_index, (minimum, bound));
        let required = sampled_pair_required_clearance(pair);
        if minimum - bound < required {
            sampled_clearance_uncertain = true;
            lines.push(format!(
                "  INCONCLUSIVE: sampled clearance {:.3} mm minus geometric bound {:.3} mm is below required {:.3} mm for {} <-> {}; use a finer step",
                minimum, bound, required, base(&parts[pair.a].path), base(&parts[pair.b].path)
            ));
        }
    }
    let Some(worst) = results.iter().min_by(|a, b| a.1.total_cmp(&b.1)) else {
        return Err(format!("ERROR: motion '{id}' produced no sweep samples").into());
    };
    let clashes: Vec<_> = results.iter().filter(|r| !r.3.is_empty()).collect();
    let swallowed: Vec<_> = results
        .iter()
        .flat_map(|result| {
            result
                .4
                .iter()
                .map(move |(pi, volume, percent, depth)| (result.0, *pi, *volume, *percent, *depth))
        })
        .collect();
    let violations: Vec<_> = results
        .iter()
        .filter(|r| {
            r.3.is_empty()
                && r.2.is_some_and(|pi| {
                    // Clearance equal to the requirement passes (>= contract); keep the old 1e-12 tolerance.
                    r.1 < pairs[pi].required - 1e-12
                        && (pairs[pi].allow.is_none() || pairs[pi].required > 0.0)
                })
        })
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
            let n = (within / step.min(0.25)).ceil() as usize;
            let mut hit = None;
            for i in 1..=n {
                let t = edge + sign * within * i as f64 / n as f64;
                let (w, _, c, _) = sample(t)?;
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
    for (t, pi, volume, percent, depth) in &swallowed {
        let pair = &pairs[*pi];
        let label = format!(
            "{} <-> {}",
            base(&parts[pair.a].path),
            base(&parts[pair.b].path)
        );
        lines.push(format!(
            "  FAIL  IMPLAUSIBLE DECLARED OVERLAP: {label} is declared '{}' ({}-{} mm, measured depth {depth:.3} mm) at sample t={t:.2}deg, but the {volume:.2} mm^3 overlap is {percent:.0}% of the smaller part's own volume -- far beyond what a surface-level interference fit produces. This is gross overlap, not a press fit; Hint: fix the position/size at the source.",
            pair.declared_joint_type.as_deref().unwrap_or("contact"),
            py_float_repr(pair.declared_window.map_or(0.0, |window| window.0)),
            py_float_repr(pair.declared_window.map_or(0.0, |window| window.1)),
        ));
    }
    let ok = clashes.is_empty()
        && violations.is_empty()
        && stop_fail.is_empty()
        && swallowed.is_empty()
        && unresolved_intervals.is_empty()
        && ccd_failures.is_empty()
        && !sampled_clearance_uncertain;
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
    let concrete_failure = !ccd_failures.is_empty()
        || !clashes.is_empty()
        || !violations.is_empty()
        || !stop_fail.is_empty()
        || !swallowed.is_empty();
    let status =
        if (!unresolved_intervals.is_empty() || sampled_clearance_uncertain) && !concrete_failure {
            "INCONCLUSIVE"
        } else {
            "CHECKED"
        };
    let record_clearance = worst.2.and_then(|pair_index| {
        sampled_pair_clearances
            .get(&pair_index)
            .map(|(minimum, _)| *minimum)
            .or_else(|| (worst.1 >= 0.0).then_some(worst.1))
    });
    let record_bound = worst.2.and_then(|pair_index| {
        sampled_pair_clearances
            .get(&pair_index)
            .map(|(_, bound)| *bound)
    });
    let record_required_clearance = worst
        .2
        .map(|pair_index| sampled_pair_required_clearance(&pairs[pair_index]))
        .unwrap_or_else(|| motion_length(m.get("min_clearance_mm"), 0.0));
    let out = json!({"id":m.get("id"),"pass":ok,"status":status,"continuous_pairs":continuous_pairs,"sampled_pairs":sampled_pairs,"sampled_clearance_min_mm":sampled_clearance_min_mm,"sampled_clearance_bound_mm":sampled_clearance_bound_mm,"record_clearance_mm":record_clearance,"record_clearance_bound_mm":record_bound,"record_required_clearance_mm":record_required_clearance,"sampled_clearance_inconclusive":sampled_clearance_uncertain,"unresolved_intervals":unresolved_intervals,"samples":results.len(),"swept_deg":[lo,hi],"step_deg":step,"min_clearance_required_mm":motion_length(m.get("min_clearance_mm"),0.0),"worst":{"t_deg":(worst.0*10000.0).round()/10000.0,"clearance_mm":clearance,"pair":worst_pair,"interfering":worst.1<0.0},"clash_t_deg":clashes.iter().map(|r|(r.0*1000.0).round()/1000.0).collect::<Vec<_>>(),"violation_t_deg":violations.iter().map(|r|(r.0*1000.0).round()/1000.0).collect::<Vec<_>>(),"swallowed_contact_t_deg":swallowed_contact_angles(&swallowed),"stop_failures":stop_fail});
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
    } else if concrete_failure {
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
    } else {
        lines.push(format!(
            "  INCONCLUSIVE  '{id}': {} positions; sampled clearance bound or continuous intervals remain unresolved",
            results.len()
        ));
    }
    Ok((out, worst.1, pairs.len()))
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
            Verdict::Done,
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
            watertight: topology.is_watertight,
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
    let mut judged_pairs = 0usize;
    let mut records = Vec::new();
    let mut failed = false;
    let mut unverified = false;
    let mut sampled_clearance_inconclusive = false;
    for m in &motions {
        match run_one(m, &parts, stls, &contacts, step_override, &mut lines) {
            Ok((mut out, clearance, pair_count)) => {
                judged_pairs = judged_pairs.saturating_add(pair_count);
                let is_inconclusive = out["status"] == "INCONCLUSIVE";
                failed |= out["pass"] == false && !is_inconclusive;
                unverified |= is_inconclusive;
                sampled_clearance_inconclusive |= out["sampled_clearance_inconclusive"] == true;
                let judged = if is_inconclusive {
                    Judged::Inconclusive
                } else if out["pass"] == true {
                    Judged::Pass
                } else {
                    Judged::Fail
                };
                let mut record = sweep_record(
                    &string(m.get("id"), "motion"),
                    judged,
                    usize::try_from(out["samples"].as_u64().unwrap_or(0)).unwrap_or(0),
                    num::produced(&out["step_deg"]),
                    num::finite_array::<2>(&out["swept_deg"], "swept_deg").ok(),
                    num::produced(&out["record_clearance_mm"])
                        .or_else(|| clearance.is_finite().then_some(clearance)),
                    num::produced(&out["record_clearance_bound_mm"]),
                    num::produced(&out["record_required_clearance_mm"])
                        .or_else(|| num::produced(&out["min_clearance_required_mm"]))
                        .unwrap_or(0.0),
                    joints,
                    stls,
                );
                let continuous_pairs = out["continuous_pairs"].as_u64().unwrap_or(0);
                let sampled_pairs = out["sampled_pairs"].as_u64().unwrap_or(0);
                let unresolved: Vec<_> = out["unresolved_intervals"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                add_motion_record_scope(
                    &mut record,
                    usize::try_from(continuous_pairs).unwrap_or(usize::MAX),
                    usize::try_from(sampled_pairs).unwrap_or(usize::MAX),
                    &unresolved,
                );
                let _ = scad_core::record::push(&record, &mut records);
                if record.verdict == Judged::Pass
                    && records
                        .last()
                        .is_some_and(|record| record["verdict"] == "INCONCLUSIVE")
                {
                    unverified = true;
                    out["pass"] = json!(false);
                    out["status"] = json!("INCONCLUSIVE");
                    lines.push(
                        "INCONCLUSIVE: motion-sweep requirement source hash is unavailable".into(),
                    );
                }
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
    let mut motion_parts = Vec::new();
    for motion in &motions {
        let mut resolved = Vec::new();
        for driver in motion
            .get("drivers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = string(driver.get("part"), "");
            if let Some(path) = match_part(stls, &name)
                && let Some(index) = stls.iter().position(|candidate| candidate == &path)
            {
                resolved.push((driver.clone(), index));
            }
        }
        motion_parts.push(resolved);
    }
    let mut appearances = vec![0usize; parts.len()];
    for resolved in &motion_parts {
        let members: BTreeSet<_> = resolved.iter().map(|(_, part)| *part).collect();
        for part in members {
            appearances[part] += 1;
        }
    }
    let combined = appearances.iter().any(|count| *count > 1);
    if combined {
        let positions = combined_motion_positions(&motions);
        let mut combined_pairs = Vec::new();
        for a in 0..parts.len() {
            for b in a + 1..parts.len() {
                if appearances[a] == 0 && appearances[b] == 0 {
                    continue;
                }
                let same_drivers = motion_parts
                    .iter()
                    .all(|resolved| same_ordered_drivers(resolved, a, b));
                if same_drivers {
                    continue;
                }
                let contact = declared(&contacts, &parts[a].path, &parts[b].path);
                combined_pairs.push(Pair {
                    a,
                    b,
                    allow: contact.map(|value| allowed_depth(Some(value))),
                    declared_joint_type: contact
                        .map(|value| string(value.get("joint_type"), "contact")),
                    declared_window: None,
                    required: contact
                        .map(|value| motion_length(value.get("min_clearance_mm"), 0.0))
                        .unwrap_or(0.0),
                });
            }
        }
        lines.push(format!(
            "Combined motion check: {} position(s) on a grid over all motions.",
            positions.len()
        ));
        let mut grid_clear = true;
        for (position_index, values) in positions.iter().enumerate() {
            let Ok(transforms) = combined_transforms(&motion_parts, values) else {
                unverified = true;
                grid_clear = false;
                lines.push(format!(
                    "INCONCLUSIVE: could not compose combined motion position {}.",
                    position_index + 1
                ));
                break;
            };
            match evaluate(&parts, &combined_pairs, &transforms) {
                Ok((_, _, clashes, _)) if !clashes.is_empty() => {
                    failed = true;
                    grid_clear = false;
                    let pair = &combined_pairs[clashes[0]];
                    lines.push(format!(
                        "FAIL: {} <-> {} interfere with the motions combined at {values:?} -- Hint: limit the ranges, or move the part that is in the way",
                        parts[pair.a].path.file_name().unwrap_or_default().to_string_lossy(),
                        parts[pair.b].path.file_name().unwrap_or_default().to_string_lossy(),
                    ));
                    break;
                }
                Err(error) => {
                    unverified = true;
                    grid_clear = false;
                    lines.push(format!(
                        "INCONCLUSIVE: combined motion position {}: {error}",
                        position_index + 1
                    ));
                    break;
                }
                _ => {}
            }
        }
        let pair_name = |pair: &Pair| {
            format!(
                "{} <-> {}",
                base(&parts[pair.a].path),
                base(&parts[pair.b].path)
            )
        };
        // A declared contact without a clearance touches by design: no margin can be proven, only sampled.
        let (sampled, provable): (Vec<&Pair>, Vec<&Pair>) = combined_pairs
            .iter()
            .partition(|pair| pair.allow.is_some() && pair.required <= 0.0);
        if grid_clear {
            for pair in &sampled {
                lines.push(format!(
                    "  sampled only (declared contact; positions between the grid were not checked): {}",
                    pair_name(pair)
                ));
            }
            // The grid varies the first 8 motions only (2^8 positions).
            if !sampled.is_empty() && motions.len() > 8 {
                unverified = true;
                sampled_clearance_inconclusive = true;
                let held: Vec<_> = motions[8..]
                    .iter()
                    .map(|motion| string(motion.get("id"), "motion"))
                    .collect();
                lines.push(format!(
                    "INCONCLUSIVE: the grid for declared contacts varies only the first 8 motions; held still: {}",
                    held.join(", ")
                ));
            }
            let ranges: Vec<(f64, f64)> = motions
                .iter()
                .map(|motion| {
                    let range = motion.get("range_deg").and_then(Value::as_array);
                    (
                        motion_angle(range.and_then(|values| values.first()), 0.0),
                        motion_angle(range.and_then(|values| values.get(1)), 360.0),
                    )
                })
                .collect();
            for pair in &provable {
                let limit = (MAX_PROOF_POSITIONS / provable.len()).max(1);
                match prove_combined_pair(pair, &parts, &motion_parts, &ranges, limit) {
                    Ok(CellProof::Clear { margin, positions }) => lines.push(format!(
                        "  proven clear at every combination of the motions: {}, smallest margin {margin:.3} mm ({positions} position(s))",
                        pair_name(pair)
                    )),
                    Ok(CellProof::Violated { values, distance }) => {
                        failed = true;
                        lines.push(if distance < pair.required && distance >= 0.0 {
                            format!(
                                "FAIL: {} clearance {distance:.3} mm < {:.3} mm with the motions combined at {values:?} -- Hint: limit the ranges, or move the part that is in the way",
                                pair_name(pair),
                                pair.required
                            )
                        } else {
                            format!(
                                "FAIL: {} interfere with the motions combined at {values:?} -- Hint: limit the ranges, or move the part that is in the way",
                                pair_name(pair)
                            )
                        });
                    }
                    Ok(CellProof::Unproven { cell }) => {
                        unverified = true;
                        sampled_clearance_inconclusive = true;
                        let cell: Vec<_> = motions
                            .iter()
                            .zip(cell)
                            .map(|(motion, (lo, hi))| {
                                format!("{} {lo:.3}..{hi:.3}", string(motion.get("id"), "motion"))
                            })
                            .collect();
                        lines.push(format!(
                            "INCONCLUSIVE: {} not proven clear after {limit} combined position(s), for example at {} -- Hint: narrow the ranges, widen the gap, or declare the contact in joints.json if the parts touch by design",
                            pair_name(pair),
                            cell.join(", ")
                        ));
                    }
                    Err(error) => {
                        unverified = true;
                        lines.push(format!(
                            "INCONCLUSIVE: combined motions of {}: {error}",
                            pair_name(pair)
                        ));
                    }
                }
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
            ..Outcome::new(
                motion_verdict(failed, unverified, degraded, judged_pairs),
                lines,
            )
        };
    }
    if sampled_clearance_inconclusive {
        return Outcome {
            json: Some(json!({"records": records})),
            ..Outcome::new(
                Verdict::Inconclusive("sampled-clearance-bound".into()),
                lines,
            )
        };
    }
    if unverified {
        return Outcome {
            json: Some(json!({"records": records})),
            ..Outcome::new(
                motion_verdict(failed, unverified, degraded, judged_pairs),
                lines,
            )
        };
    }
    if degraded {
        lines.push(
            "\nDEGRADED: no failures, but a mesh was not watertight. Treat as not checked.".into(),
        );
        return Outcome {
            json: Some(json!({"records": records})),
            ..Outcome::new(
                motion_verdict(failed, unverified, degraded, judged_pairs),
                lines,
            )
        };
    }
    lines.push("\nOK: no interference or clearance violation at any sampled position.".into());
    Outcome {
        json: Some(json!({"records": records})),
        ..Outcome::new(
            motion_verdict(failed, unverified, degraded, judged_pairs),
            lines,
        )
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod formula_registry_tests {
    use scad_mesh::query::{QueryPose, QueryRotation, QueryVector};
    #[test]
    fn formula_geo_012_reference_rigid_transform() {
        let rotation = QueryRotation::from_axis_angle(
            QueryVector::new(0., 0., 1.),
            std::f64::consts::FRAC_PI_2,
        );
        let pose = QueryPose::from_parts(QueryVector::new(10., 0., 0.), rotation);
        let p = pose.transform_point(QueryVector::new(1., 0., 0.));
        assert!((p.x - 10.).abs() < 1e-12 && (p.y - 1.).abs() < 1e-12 && p.z.abs() < 1e-12);
    }
    #[test]
    fn formula_geo_012_negative_translation_is_not_rotated() {
        // p' = R p + t, not R (p + t): with R = 90 deg about z, t = (10,0,0), p = (1,0,0)
        // the wrong order would give (0, 11, 0).
        let rotation = QueryRotation::from_axis_angle(
            QueryVector::new(0., 0., 1.),
            std::f64::consts::FRAC_PI_2,
        );
        let pose = QueryPose::from_parts(QueryVector::new(10., 0., 0.), rotation);
        let p = pose.transform_point(QueryVector::new(1., 0., 0.));
        assert!(p.x.abs() > 1. && (p.y - 11.).abs() > 1.);
    }
}

#[cfg(test)]
mod judged_count_tests {
    use super::{Verdict, judged_pass};
    #[test]
    fn counted_motion_judgment_preserves_two_items_and_zero_is_done() {
        assert_eq!(
            judged_pass(2),
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
        assert_eq!(judged_pass(0), Verdict::Done);
    }
}
