//! Assembly behavior gate: render the declared pose grid and check holding,
//! clearance, ground support, stops, and joint mobility.
use scad_core::model::Model;
use scad_core::record::{
    Bound, EvidenceClass, Geometry, Interval, Judged, Measured, Record, Sense, Source, judge,
};
use scad_core::{Outcome, Verdict, num};
use scad_mesh::{
    Containment, Mesh, Metrics, Point, boolean, load,
    query::{self, QueryMesh, QueryPose},
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::LazyLock,
    sync::{Arc, Mutex},
};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[
        ("geometry query", 5),
        ("behavior-untraceable", 5),
        ("positioned geometry unavailable", 5),
    ],
};
const MAX_GAP: f64 = 1.0;
const VOL_EPS: f64 = 0.01;
const STOP_TOUCH: f64 = 0.05;
const PIECE_MIN: f64 = 0.01;

fn sampled_gate_record(
    gate: &str,
    value: f64,
    unit: &str,
    interval: Interval,
    limit: f64,
    geometry: Vec<Geometry>,
    requirement_source: Option<Source>,
) -> Record {
    let verdict = judge(&interval, limit, Sense::AtMost);
    let mut record = Record::new(
        format!("behavior {gate}"),
        "behavior",
        env!("CARGO_PKG_VERSION"),
        verdict,
        EvidenceClass::Sampled,
    );
    record.assumptions.push(
        "measurement is sampled over the finite declared pose set; no interpolation between poses is claimed".into(),
    );
    record.derived_from.solver = Some("scad-mesh behavior pose sampling".into());
    record.derived_from.requirement_source = requirement_source;
    record.derived_from.geometry = geometry;
    record.measured = Some(Measured {
        value,
        unit: unit.into(),
        uncertainty: Some(interval),
        limit,
        sense: Sense::AtMost,
    });
    let limit_source = record
        .derived_from
        .requirement_source
        .as_ref()
        .map(|source| source.name.clone());
    record.resolve = json!({
        "limit_source": limit_source,
        "reason": "the gate passes when the computed failing-finding count is at most zero"
    });
    if record.verdict == Judged::Inconclusive {
        record.resolve = json!({
            "reason": "sample interval straddles the declared limit",
            "limit_source": limit_source,
            "hint": "use a finer pose step or move the measured value farther inside the declared limit, then rerun validate"
        });
    }
    if record.verdict == Judged::Pass
        && (record.derived_from.requirement_source.is_none()
            || record.derived_from.geometry.is_empty()
            || record
                .derived_from
                .geometry
                .iter()
                .any(|geometry| geometry.sha256.as_deref().is_none_or(str::is_empty)))
    {
        record.verdict = Judged::Inconclusive;
        record.resolve = json!({"reason": "input source or STL sha256 unavailable", "limit_source": limit_source, "hint": "restore readable behavior.json and positioned geometry, then rerun validate"});
    }
    record
}

pub(crate) static SOURCE_TOKEN: LazyLock<regex::Regex> = LazyLock::new(|| {
    crate::static_regex(
        r#"\b(?:include|use)\b(?:\s|/\*[\s\S]*?\*/|//[^\r\n]*\r?\n)*<(?P<path>[^>]*)>|(?P<comment>//[^\r\n]*|/\*[\s\S]*?\*/)|"(?:\\[\s\S]|[^"\\])*""#,
    )
});
pub(crate) static EXTERNAL_CALL: LazyLock<regex::Regex> =
    LazyLock::new(|| crate::static_regex(r"\b(rands|text|textmetrics|import|surface)\s*\("));

fn seeded_rands(arguments: &str) -> bool {
    let mut args = Vec::new();
    let mut closers = Vec::new();
    let mut start = 0;
    for (index, token) in arguments.char_indices() {
        match token {
            '(' => closers.push(')'),
            '[' => closers.push(']'),
            '{' => closers.push('}'),
            ')' if closers.is_empty() => {
                args.push(arguments[start..index].trim());
                if args.iter().any(|arg| arg.is_empty()) {
                    return false;
                }
                let numeric = |value: &str| value.trim().parse::<f64>().is_ok_and(f64::is_finite);
                // A variable or expression can evaluate to undef, which leaves rands unseeded.
                return args.len() == 4
                    && numeric(args[3].rsplit_once('=').map_or(args[3], |(_, value)| value));
            }
            ')' | ']' | '}' if closers.pop() != Some(token) => return false,
            ',' if closers.is_empty() => {
                args.push(arguments[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    false
}

fn cacheable_calls(source: &str) -> bool {
    EXTERNAL_CALL.captures_iter(source).all(|call| {
        let Some(matched) = call.get(0) else {
            return false;
        };
        &call[1] == "rands" && seeded_rands(&source[matched.end()..])
    })
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}
fn fail(lines: Vec<String>) -> Outcome {
    Outcome::new(Verdict::Fail, lines)
}
fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}
fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(_) => scad_core::num::produced(v).is_some_and(|x| x != 0.0),
        Value::String(x) => !x.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
fn fmt(v: &Value) -> String {
    match v {
        Value::String(x) => format!("\"{x}\""),
        _ => v.to_string(),
    }
}
fn num(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(|v| scad_core::num::finite(v, "").ok())
        .unwrap_or(default)
}
fn name(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Null => "None".into(),
        _ => v.to_string(),
    }
}
fn err_usage(path: &Path, e: impl std::fmt::Display) -> Outcome {
    usage(format!("cannot read {}: {e}", path.display()))
}

#[allow(
    clippy::result_large_err,
    reason = "Outcome is the structured diagnostic payload used by these internal APIs."
)]
fn read_behavior(path: &Path) -> Result<Value, Outcome> {
    let bytes = fs::read(path).map_err(|e| err_usage(path, e))?;
    let d: Value = serde_json::from_slice(&bytes).map_err(|e| err_usage(path, e))?;
    let bodies = d
        .get("bodies")
        .filter(|v| truth(v))
        .and_then(Value::as_object)
        .ok_or_else(|| {
            usage(format!(
                "{}: \"bodies\" must be a non-empty object",
                path.display()
            ))
        })?;
    let names: BTreeSet<_> = bodies.keys().cloned().collect();
    if let Some(spares) = d.get("spares")
        && !spares.as_array().is_some_and(|entries| {
            entries.iter().all(|entry| {
                entry.as_str().is_some_and(|name| {
                    !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
                })
            })
        })
    {
        return Err(usage(format!(
            "{}: spares must be a list of part names",
            path.display()
        )));
    }
    for (n, b) in bodies {
        if arr(b.get("render")).is_empty() {
            return Err(usage(format!(
                "{}: body {n} needs a non-empty \"render\" list",
                path.display()
            )));
        }
    }
    for j in arr(d.get("joints")) {
        for k in ["a", "b"] {
            let x = j.get(k).and_then(Value::as_str).unwrap_or("");
            if !names.contains(x) {
                return Err(usage(format!(
                    "{}: joint names unknown body {:?}",
                    path.display(),
                    j.get(k).unwrap_or(&Value::Null)
                )));
            }
        }
        if let Err(e) =
            num::finite(&j["max_gap"], "max_gap").and_then(|x| num::nonneg(x, "max_gap"))
        {
            return Err(usage(format!(
                "{}: joint {}-{} has no max_gap: {e}",
                path.display(),
                s(j, "a"),
                s(j, "b")
            )));
        }
        let overlap = j.get("max_overlap_mm3").unwrap_or(&Value::Null);
        let max_overlap = if overlap.is_null() {
            VOL_EPS
        } else {
            num::finite(overlap, "max_overlap_mm3")
                .and_then(|x| num::nonneg(x, "max_overlap_mm3"))
                .map_err(|e| {
                    usage(format!(
                        "{}: joint {}-{}: max_overlap_mm3 must be a number >= 0 ({e})",
                        path.display(),
                        s(j, "a"),
                        s(j, "b")
                    ))
                })?
        };
        if max_overlap > VOL_EPS && s(j, "derivation").trim().is_empty() {
            return Err(usage(format!(
                "{}: joint {}-{}: max_overlap_mm3 {max_overlap} needs a non-empty \"derivation\" (the press fit / insert size it comes from)",
                path.display(),
                s(j, "a"),
                s(j, "b")
            )));
        }
        let t = j.get("type").and_then(Value::as_str).unwrap_or("fixed");
        if !["fixed", "ball", "revolute", "slider"].contains(&t) {
            return Err(usage(format!(
                "{}: joint {}-{}: type {:?} not in [\"ball\", \"fixed\", \"revolute\", \"slider\"]",
                path.display(),
                s(j, "a"),
                s(j, "b"),
                t
            )));
        }
        let coord = |x: Option<&Value>| x.is_some_and(|x| num::finite_array::<3>(x, "").is_ok());
        if t != "fixed" && !coord(j.get("at")) {
            return Err(usage(format!(
                "{}: {t} joint {}-{} needs \"at\": [x, y, z]",
                path.display(),
                s(j, "a"),
                s(j, "b")
            )));
        }
        if ["revolute", "slider"].contains(&t) && !coord(j.get("axis")) {
            return Err(usage(format!(
                "{}: {t} joint {}-{} needs \"axis\"",
                path.display(),
                s(j, "a"),
                s(j, "b")
            )));
        }
        if let Some(an) = j.get("angle").filter(|x| !x.is_null()) {
            if an.get("max_deg").is_none()
                || an
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .is_empty()
            {
                return Err(usage(format!(
                    "{}: joint {}-{}: angle needs max_deg and a non-empty source",
                    path.display(),
                    s(j, "a"),
                    s(j, "b")
                )));
            }
            if an.get("axis").is_some() && !coord(an.get("axis")) {
                return Err(usage(format!(
                    "{}: joint {}-{}: angle.axis needs [x, y, z]",
                    path.display(),
                    s(j, "a"),
                    s(j, "b")
                )));
            }
            if !truth(an.get("echo").unwrap_or(&Value::Null))
                && t != "revolute"
                && an.get("axis").is_none()
            {
                return Err(usage(format!(
                    "{}: joint {}-{}: angle without echo needs a revolute joint or angle.axis (a ball joint's total turn includes its free spin, so only an axis direction is a tilt)",
                    path.display(),
                    s(j, "a"),
                    s(j, "b")
                )));
            }
        }
    }
    for p in arr(d.get("clearance").and_then(|x| x.get("pairs"))) {
        for k in ["a", "b"] {
            let x = p.get(k).and_then(Value::as_str).unwrap_or("");
            if !names.contains(x) {
                return Err(usage(format!(
                    "{}: clearance pair names unknown body {:?}",
                    path.display(),
                    p.get(k).unwrap_or(&Value::Null)
                )));
            }
        }
    }
    for i in arr(d.get("dof").and_then(|x| x.get("idle"))) {
        let x = s(i, "body");
        if !names.contains(x) {
            return Err(usage(format!(
                "{}: dof.idle names unknown body {:?}",
                path.display(),
                i.get("body").unwrap_or(&Value::Null)
            )));
        }
    }
    if let Some(g) = d.get("ground").filter(|x| !x.is_null()) {
        let gb = arr(g.get("bodies"));
        for b in gb {
            let x = name(b);
            if !names.contains(&x) {
                return Err(usage(format!(
                    "{}: ground names unknown body {:?}",
                    path.display(),
                    b
                )));
            }
        }
        if gb.is_empty() {
            return Err(usage(format!(
                "{}: ground needs \"bodies\"",
                path.display()
            )));
        }
    }
    behavior_numbers(&d).map_err(|e| usage(format!("{}: {e}", path.display())))?;
    Ok(d)
}

/// Numbers read later with a default (`num`) must not silently fall back on a wrong type or NaN.
fn behavior_numbers(d: &Value) -> Result<(), String> {
    let opt = |v: Option<&Value>, f: &str, range: fn(f64, &str) -> Result<f64, String>| {
        num::optional(v, f).and_then(|x| x.map(|x| range(x, f)).transpose())
    };
    for (n, b) in d["bodies"].as_object().into_iter().flatten() {
        opt(b.get("mass_g"), "mass_g", num::nonneg).map_err(|e| format!("body {n}: {e}"))?;
        opt(b.get("density"), "density", num::positive).map_err(|e| format!("body {n}: {e}"))?;
    }
    for j in arr(d.get("joints")) {
        for key in ["at", "axis"] {
            if let Some(v) = j.get(key).filter(|v| !v.is_null()) {
                num::finite_array::<3>(v, key)
                    .map_err(|e| format!("joint {}-{}: {e}", s(j, "a"), s(j, "b")))?;
            }
        }
        if let Some(an) = j.get("angle").filter(|x| !x.is_null()) {
            num::finite(&an["max_deg"], "angle.max_deg")
                .and_then(|x| num::nonneg(x, "angle.max_deg"))
                .map_err(|e| format!("joint {}-{}: {e}", s(j, "a"), s(j, "b")))?;
        }
    }
    let clearance = d.get("clearance").unwrap_or(&Value::Null);
    opt(clearance.get("default"), "clearance.default", num::nonneg)?;
    for p in arr(clearance.get("pairs")) {
        opt(p.get("min"), "clearance.pairs.min", num::nonneg)?;
    }
    if let Some(g) = d.get("ground").filter(|x| !x.is_null()) {
        num::optional(g.get("z"), "ground.z")?;
        opt(g.get("tol"), "ground.tol", num::nonneg)?;
    }
    Ok(())
}

#[derive(Clone)]
struct Renderer {
    project: PathBuf,
    scad: String,
    extra: Vec<(String, String)>,
    cache: PathBuf,
    run_cache: PathBuf,
    measured_geometry: Arc<Mutex<BTreeMap<PathBuf, Geometry>>>,
}
// Each parallel render worker owns a run directory that its Drop removes, so names must never repeat.
fn run_dir_name() -> String {
    format!("run-{}-{}", std::process::id(), scad_core::unique_suffix())
}
impl Drop for Renderer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.run_cache);
    }
}
impl Renderer {
    fn new(project: &Path, scad: String, extra: Vec<(String, String)>) -> Result<Self, String> {
        let project = if project.is_absolute() {
            project.to_path_buf()
        } else {
            env::current_dir().map_err(|e| e.to_string())?.join(project)
        };
        let cache = project.join("build/behavior");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let run_cache = cache.join(run_dir_name());
        fs::create_dir_all(&run_cache).map_err(|e| e.to_string())?;
        Ok(Self {
            project: project.to_path_buf(),
            scad,
            extra,
            cache,
            run_cache,
            measured_geometry: Arc::new(Mutex::new(BTreeMap::new())),
        })
    }

    fn geometry_evidence(&self) -> Vec<Geometry> {
        self.measured_geometry
            .lock()
            .map(|geometry| geometry.values().cloned().collect())
            .unwrap_or_default()
    }

    fn preserve_measured_stl(&self, source: &Path) {
        let Ok(bytes) = fs::read(source) else {
            return;
        };
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let evidence_dir = self.project.join("build/behavior/evidence");
        if fs::create_dir_all(&evidence_dir).is_err() {
            return;
        }
        let destination = evidence_dir.join(format!("{digest}.stl"));
        let destination_matches = fs::read(&destination)
            .ok()
            .is_some_and(|stored| format!("{:x}", Sha256::digest(stored)) == digest);
        if !destination_matches && fs::write(&destination, bytes).is_err() {
            return;
        }
        let path = destination
            .strip_prefix(&self.project)
            .unwrap_or(&destination)
            .display()
            .to_string();
        let geometry = Geometry {
            path,
            sha256: Some(digest),
            repaired: false,
        };
        if let Ok(mut measured) = self.measured_geometry.lock() {
            measured.insert(destination, geometry);
        }
    }
    fn resolve_library(&self, parent: &Path, rel: &str) -> Option<PathBuf> {
        let local = parent.join(rel);
        if local.is_file() {
            return Some(local);
        }
        if let Some(paths) = env::var_os("OPENSCADPATH") {
            for root in env::split_paths(&paths) {
                let candidate = root.join(rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
            let candidate = PathBuf::from(home)
                .join("Documents/OpenSCAD/libraries")
                .join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }
    fn dependency_hash(
        &mut self,
        path: &Path,
        seen: &mut BTreeSet<PathBuf>,
        h: &mut Sha256,
    ) -> bool {
        let path = fs::canonicalize(path).unwrap_or(path.to_path_buf());
        if !seen.insert(path.clone()) {
            return true;
        }
        let Ok(bytes) = fs::read(&path) else {
            return false;
        };
        let mut cacheable = true;
        h.update(path.to_string_lossy().as_bytes());
        h.update(&bytes);
        let text = String::from_utf8_lossy(&bytes);
        let masked = SOURCE_TOKEN.replace_all(&text, |token: &regex::Captures<'_>| {
            if let Some(rel) = token.name("path") {
                if let Some(dep) = self
                    .resolve_library(path.parent().unwrap_or(Path::new(".")), rel.as_str().trim())
                {
                    cacheable &= self.dependency_hash(&dep, seen, h);
                } else {
                    cacheable = false;
                }
            }
            if token.name("path").is_some() || token.name("comment").is_some() {
                " "
            } else {
                "\"\""
            }
        });
        cacheable && cacheable_calls(&masked)
    }
    fn args(&self, defines: &Map<String, Value>) -> Vec<String> {
        let mut a = Vec::new();
        for (k, v) in defines {
            a.push("-D".into());
            a.push(format!("{k}={}", fmt(v)));
        }
        for (k, v) in &self.extra {
            a.push("-D".into());
            a.push(format!("{k}={v}"));
        }
        a
    }
    fn render(
        &mut self,
        scad: Option<&str>,
        defines: &Map<String, Value>,
        echo: bool,
    ) -> Result<(Mesh, String), String> {
        let rel = scad.filter(|x| !x.is_empty()).unwrap_or(&self.scad);
        let file = if Path::new(rel).is_absolute() {
            PathBuf::from(rel)
        } else {
            self.project.join(rel)
        };
        if !file.is_file() {
            return Err(format!("no such file: {}", file.display()));
        }
        let mut hash = Sha256::new();
        hash.update(b"render-key-v2\0");
        let mut cacheable = self.dependency_hash(&file, &mut BTreeSet::new(), &mut hash);
        cacheable &= env::var_os("SCAD_NO_CACHE").is_none_or(|v| v.is_empty());
        let version = env::var("OPENSCAD_VERSION")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                let v = crate::process::run_with_timeout(
                    Command::new(crate::process::openscad()).arg("--version"),
                    crate::process::render_timeout(),
                )
                .ok()?;
                (v.status.success() && !v.truncated).then(|| {
                    format!(
                        "{}{}",
                        String::from_utf8_lossy(&v.stdout),
                        String::from_utf8_lossy(&v.stderr)
                    )
                    .trim()
                    .to_owned()
                })
            });
        if let Some(v) = version {
            hash.update(v.as_bytes());
        } else {
            cacheable = false;
        }
        if let Some(paths) = env::var_os("OPENSCADPATH") {
            hash.update(paths.to_string_lossy().as_bytes());
        }
        let args = self.args(defines);
        cacheable &= args.iter().all(|arg| {
            let masked = SOURCE_TOKEN.replace_all(arg, "\"\"");
            cacheable_calls(&masked)
        });
        let key = format!("{:x}", hash.finalize()) + &file.to_string_lossy() + &args.join(" ");
        let stem = format!("{:x}", Sha256::digest(key.as_bytes()))[..20].to_string();
        let cache_dir = if cacheable {
            &self.cache
        } else {
            &self.run_cache
        };
        let target = cache_dir.join(format!("{stem}.stl"));
        let echo_path = cache_dir.join(format!("{stem}.echo"));
        let output = if echo { &echo_path } else { &target };
        if !output.is_file() {
            let tmp =
                output.with_file_name(format!("{stem}.tmp.{}", if echo { "echo" } else { "stl" }));
            let mut command = Command::new(crate::process::openscad());
            if !echo {
                command.arg("--backend=Manifold");
            }
            let run = crate::process::run_with_timeout(
                command
                    .args(&args)
                    .arg("-o")
                    .arg(&tmp)
                    .arg(&file)
                    .current_dir(file.parent().unwrap_or(&self.project)),
                crate::process::render_timeout(),
            )
            .map_err(|error| match error {
                crate::process::RunError::Io(e) => e.to_string(),
                crate::process::RunError::TimedOut => crate::process::timeout_message(),
            })?;
            if !behavior_render_succeeded(&run, tmp.is_file()) {
                return Err(format!(
                    "{}\n{}",
                    file.display(),
                    String::from_utf8_lossy(&run.stderr)
                        .chars()
                        .rev()
                        .take(600)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect::<String>()
                ));
            }
            fs::rename(tmp, output).map_err(|e| e.to_string())?;
        }
        if echo {
            return Ok((
                Mesh::default(),
                fs::read_to_string(echo_path).unwrap_or_default(),
            ));
        }
        let mesh = load(&target).map_err(|e| e.to_string())?;
        if mesh.faces.is_empty() {
            return Err(format!("empty render: {}", file.display()));
        }
        self.preserve_measured_stl(&target);
        Ok((mesh, String::new()))
    }
}

fn behavior_render_succeeded(run: &crate::process::RunOutput, output_exists: bool) -> bool {
    !run.truncated && run.status.success() && output_exists
}
// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn merge(meshes: Vec<Mesh>) -> Mesh {
    let mut out = Mesh::default();
    for m in meshes {
        let offset = out.vertices.len() as u32;
        out.vertices.extend(m.vertices);
        out.faces
            .extend(m.faces.into_iter().map(|f| f.map(|i| i + offset)));
    }
    out
}
fn point_dist(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}
struct BodyMesh {
    mesh: Mesh,
    metrics: Metrics,
    query: OnceCell<Result<QueryMesh, String>>,
    prepared: OnceCell<Result<boolean::PreparedSolid, String>>,
}

impl BodyMesh {
    fn new(mesh: Mesh) -> Self {
        Self {
            metrics: mesh.metrics(),
            mesh,
            query: OnceCell::new(),
            prepared: OnceCell::new(),
        }
    }

    fn query(&self) -> Result<&QueryMesh, String> {
        self.query
            .get_or_init(|| QueryMesh::new(&self.mesh).map_err(|error| error.to_string()))
            .as_ref()
            .map_err(String::clone)
    }

    fn prepared(&self) -> Result<&boolean::PreparedSolid, String> {
        self.prepared
            .get_or_init(|| boolean::PreparedSolid::new(&self.mesh).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(String::clone)
    }
}

fn mesh_distance(a: &BodyMesh, b: &BodyMesh) -> Result<f64, String> {
    query::distance(
        a.query()?,
        &QueryPose::IDENTITY,
        b.query()?,
        &QueryPose::IDENTITY,
    )
    .map_err(|error| error.to_string())
}

fn mesh_intersection(a: &BodyMesh, b: &BodyMesh) -> Result<Mesh, String> {
    boolean::intersection_prepared(a.prepared()?, b.prepared()?).map_err(|error| error.to_string())
}
#[allow(
    clippy::result_large_err,
    reason = "Outcome is the structured diagnostic payload used by these internal APIs."
)]
fn checked_measurement(
    result: Result<f64, impl std::fmt::Display>,
    context: impl FnOnce() -> String,
) -> Result<f64, Outcome> {
    let error = match result {
        Ok(value) if value.is_finite() => return Ok(value),
        Ok(_) => "non-finite result".into(),
        Err(error) => error.to_string(),
    };
    Err(geometry_unavailable(context(), error))
}

fn geometry_unavailable(context: String, error: String) -> Outcome {
    Outcome::new(
        Verdict::Inconclusive("geometry query".into()),
        vec![format!("INCONCLUSIVE {context}: {error}")],
    )
}

fn bounds_overlap(a: Option<[Point; 2]>, b: Option<[Point; 2]>) -> bool {
    a.zip(b).is_none_or(|(a, b)| {
        (0..3).all(|axis| a[0][axis] <= b[1][axis] && b[0][axis] <= a[1][axis])
    })
}
fn render_body(
    r: &mut Renderer,
    spec: &Value,
    pose: &Map<String, Value>,
    static_body: bool,
) -> Result<Mesh, String> {
    let mut pieces = Vec::new();
    for render in arr(spec.get("render")) {
        let mut defines = render.as_object().cloned().unwrap_or_default();
        if !static_body {
            for (k, v) in pose {
                defines.insert(k.clone(), v.clone());
            }
        }
        let (m, _) = r.render(spec.get("scad").and_then(Value::as_str), &defines, false)?;
        pieces.push(m);
    }
    Ok(merge(pieces))
}

type PoseBodyRender = (String, Result<Mesh, String>);

fn render_pose_bodies(
    renderer: &Renderer,
    jobs: Vec<(String, Value, Map<String, Value>, bool)>,
) -> Result<Vec<PoseBodyRender>, String> {
    if jobs.is_empty() {
        return Ok(Vec::new());
    }
    let workers = crate::process::render_jobs().max(1).min(jobs.len());
    let mut batches = (0..workers).map(|_| Vec::new()).collect::<Vec<_>>();
    for (index, job) in jobs.into_iter().enumerate() {
        batches[index % workers].push((index, job));
    }
    let mut indexed_results = Vec::with_capacity(batches.len());
    std::thread::scope(|scope| {
        let handles = batches
            .into_iter()
            .map(|batch| {
                let project = renderer.project.clone();
                let scad = renderer.scad.clone();
                let extra = renderer.extra.clone();
                let measured_geometry = renderer.measured_geometry.clone();
                scope.spawn(move || {
                    let mut worker = Renderer::new(&project, scad, extra)?;
                    worker.measured_geometry = measured_geometry;
                    Ok::<_, String>(
                        batch
                            .into_iter()
                            .map(|(index, (name, spec, pose, is_static))| {
                                (
                                    index,
                                    name.clone(),
                                    render_body(&mut worker, &spec, &pose, is_static),
                                )
                            })
                            .collect::<Vec<_>>(),
                    )
                })
            })
            .collect::<Vec<_>>();
        for handle in handles {
            match handle.join() {
                Ok(Ok(batch)) => indexed_results.extend(batch),
                Ok(Err(error)) => indexed_results.push((usize::MAX, String::new(), Err(error))),
                Err(_) => indexed_results.push((
                    usize::MAX,
                    String::new(),
                    Err("behavior render worker panicked".into()),
                )),
            }
        }
    });
    indexed_results.sort_by_key(|(index, _, _)| *index);
    if let Some((_, _, Err(error))) = indexed_results
        .iter()
        .find(|(_, _, result)| result.is_err())
    {
        return Err(error.clone());
    }
    Ok(indexed_results
        .into_iter()
        .map(|(_, name, result)| (name, result))
        .collect())
}
fn combos(keys: &[String], axes: &[Vec<Value>]) -> Vec<Map<String, Value>> {
    if keys.is_empty() {
        return vec![Map::new()];
    }
    let mut rows = vec![Map::new()];
    for (key, values) in keys.iter().zip(axes) {
        let mut next = Vec::new();
        for row in &rows {
            for v in values {
                let mut n = row.clone();
                n.insert(key.clone(), v.clone());
                next.push(n);
            }
        }
        rows = next;
    }
    if rows.is_empty() {
        vec![Map::new()]
    } else {
        rows
    }
}
fn pose_text(p: &Map<String, Value>) -> String {
    if p.is_empty() {
        "nominal".into()
    } else {
        p.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}
fn pair_key(a: &str, b: &str) -> String {
    if a <= b {
        format!("{a}\0{b}")
    } else {
        format!("{b}\0{a}")
    }
}
/// An edge of the support polygon: a point on it and its inward unit normal.
type SupportEdge = ([f64; 2], [f64; 2]);

/// Edges of the convex hull of the ground contacts; `None` when they span no polygon.
fn support_edges(points: &[[f64; 2]]) -> Option<Vec<SupportEdge>> {
    let mut p = points.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup_by(|a, b| (a[0] - b[0]).abs() < 0.00005 && (a[1] - b[1]).abs() < 0.00005);
    if p.len() < 3 {
        return None;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut h = Vec::new();
    for x in &p {
        while h.len() >= 2 && cross(h[h.len() - 2], h[h.len() - 1], *x) <= 1e-10 {
            h.pop();
        }
        h.push(*x);
    }
    let lower = h.len();
    for x in p.iter().rev().skip(1) {
        while h.len() > lower && cross(h[h.len() - 2], h[h.len() - 1], *x) <= 1e-10 {
            h.pop();
        }
        h.push(*x);
    }
    if h.len() < 4 {
        return None;
    }
    h.pop();
    (0..h.len())
        .map(|i| {
            let (a, b) = (h[i], h[(i + 1) % h.len()]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = (dx * dx + dy * dy).sqrt();
            (len >= 1e-10).then_some((a, [-dy / len, dx / len]))
        })
        .collect()
}

/// Density range (g/cm3) of a body that declares neither `mass_g` nor `density`: light plastic to steel.
const DENSITY_LOW: f64 = 1.0;
const DENSITY_HIGH: f64 = 7.85;

/// Tip-over margin over every density from low to high of the `open` bodies.
struct TipMargin {
    /// Smallest distance of the mass centre inside the support polygon, and that mass centre.
    worst: f64,
    centre: Point,
    /// The mass centre is outside the same edge whatever the densities.
    always_tips: bool,
}

/// `open` bodies: name, volume in cm3, centre. `None` when the ground contacts give no support polygon.
fn tip_margin(
    fixed_mass: f64,
    fixed_moment: Point,
    open: &[(String, f64, Point)],
    contacts: &[[f64; 2]],
) -> Option<TipMargin> {
    let mut result = TipMargin {
        worst: f64::INFINITY,
        centre: [0.0; 3],
        always_tips: false,
    };
    for (on_edge, normal) in support_edges(contacts)? {
        let inside = |p: Point| normal[0] * (p[0] - on_edge[0]) + normal[1] * (p[1] - on_edge[1]);
        // The mass centre is nearest to an edge when the bodies on its far side, up to some body, are heavy and the
        // rest light, and farthest the other way round: n + 1 cases per edge cover every combination.
        let mut sorted: Vec<_> = open.iter().collect();
        sorted.sort_by(|a, b| inside(a.2).total_cmp(&inside(b.2)));
        let mut best = f64::NEG_INFINITY;
        for split in 0..=sorted.len() {
            for (first, rest) in [(DENSITY_HIGH, DENSITY_LOW), (DENSITY_LOW, DENSITY_HIGH)] {
                let (mut total, mut moment) = (fixed_mass, fixed_moment);
                for (k, (_, volume, centre)) in sorted.iter().enumerate() {
                    let mass = volume * if k < split { first } else { rest };
                    total += mass;
                    for i in 0..3 {
                        moment[i] += mass * centre[i];
                    }
                }
                let centre = if total > 0.0 {
                    moment.map(|x| x / total)
                } else {
                    moment
                };
                let margin = inside(centre);
                best = best.max(margin);
                if margin < result.worst {
                    result.worst = margin;
                    result.centre = centre;
                }
            }
        }
        result.always_tips |= best < 0.0;
    }
    Some(result)
}
fn validate_pose_at(poses: &[Map<String, Value>], at: &Value) -> Option<Map<String, Value>> {
    poses
        .iter()
        .find(|p| {
            at.as_object()
                .is_some_and(|a| a.iter().all(|(k, v)| p.get(k) == Some(v)))
        })
        .cloned()
}
fn rank(mut a: Vec<Vec<f64>>, cols: usize) -> usize {
    if a.is_empty() {
        return 0;
    }
    let scale = a
        .iter()
        .flatten()
        .map(|x| x.abs())
        .fold(0.0, f64::max)
        .max(1.0)
        * 1e-9;
    let (mut row, mut col) = (0, 0);
    while row < a.len() && col < cols {
        let pivot = (row..a.len())
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap_or(row);
        if a[pivot][col].abs() <= scale {
            col += 1;
            continue;
        }
        a.swap(row, pivot);
        let divisor = a[row][col];
        for value in a[row].iter_mut().skip(col) {
            *value /= divisor;
        }
        for i in 0..a.len() {
            if i != row {
                let f = a[i][col];
                for j in col..cols {
                    a[i][j] -= f * a[row][j];
                }
            }
        }
        row += 1;
        col += 1;
    }
    row
}
fn skew(p: Point) -> [[f64; 3]; 3] {
    [[0.0, -p[2], p[1]], [p[2], 0.0, -p[0]], [-p[1], p[0], 0.0]]
}
fn perp(axis: Point) -> [[f64; 3]; 2] {
    let l = point_dist(axis, [0.0; 3]).max(1e-12);
    let u = axis.map(|x| x / l);
    let mut a = if u[2].abs() < 0.9 {
        [-u[1], u[0], 0.0]
    } else {
        [0.0, -u[2], u[1]]
    };
    let al = point_dist(a, [0.0; 3]).max(1e-12);
    a = a.map(|x| x / al);
    let b = [
        u[1] * a[2] - u[2] * a[1],
        u[2] * a[0] - u[0] * a[2],
        u[0] * a[1] - u[1] * a[0],
    ];
    [a, b]
}
fn dof_matrix(joints: &[Value], moving: &[String], scale: f64) -> Vec<Vec<f64>> {
    let mut rows = Vec::new();
    for j in joints {
        let t = j.get("type").and_then(Value::as_str).unwrap_or("fixed");
        let pt: Point = j
            .get("at")
            .and_then(Value::as_array)
            .map(|a| {
                std::array::from_fn(|i| {
                    a.get(i)
                        .and_then(|v| scad_core::num::finite(v, "at").ok())
                        .unwrap_or(0.0)
                })
            })
            .unwrap_or([0.0; 3]);
        let sk = skew(pt);
        let bv: Vec<Vec<f64>> = (0..3)
            .map(|i| {
                let mut r = vec![0.0; 6];
                r[i] = 1.0;
                for k in 0..3 {
                    r[k + 3] = -sk[i][k] / scale;
                }
                r
            })
            .collect();
        let bw: Vec<Vec<f64>> = (0..3)
            .map(|i| {
                let mut r = vec![0.0; 6];
                r[i + 3] = 1.0 / scale;
                r
            })
            .collect();
        let mut local = Vec::new();
        match t {
            "fixed" => {
                local.extend(bv);
                local.extend(bw);
            }
            "ball" => local.extend(bv),
            "revolute" => {
                local.extend(bv);
                let axis: Point = j
                    .get("axis")
                    .and_then(Value::as_array)
                    .map(|a| {
                        std::array::from_fn(|i| {
                            a.get(i)
                                .and_then(|v| scad_core::num::finite(v, "axis").ok())
                                .unwrap_or(0.0)
                        })
                    })
                    .unwrap_or([0.0, 0.0, 1.0]);
                for direction in perp(axis) {
                    let mut r = vec![0.0; 6];
                    for i in 0..3 {
                        for k in 0..3 {
                            r[k + 3] += direction[i] * bw[i][k + 3];
                        }
                    }
                    local.push(r);
                }
            }
            _ => {
                let axis: Point = j
                    .get("axis")
                    .and_then(Value::as_array)
                    .map(|a| {
                        std::array::from_fn(|i| {
                            a.get(i)
                                .and_then(|v| scad_core::num::finite(v, "axis").ok())
                                .unwrap_or(0.0)
                        })
                    })
                    .unwrap_or([0.0, 0.0, 1.0]);
                for direction in perp(axis) {
                    let mut r = vec![0.0; 6];
                    for i in 0..3 {
                        for k in 0..3 {
                            r[k] += direction[i] * bv[i][k];
                        }
                    }
                    local.push(r);
                }
                local.extend(bw);
            }
        }
        for r in local {
            let mut full = vec![0.0; moving.len() * 6];
            for (body, sign) in [(s(j, "a"), 1.0), (s(j, "b"), -1.0)] {
                if let Some(index) = moving.iter().position(|x| x == body) {
                    for k in 0..6 {
                        full[index * 6 + k] += sign * r[k];
                    }
                }
            }
            rows.push(full);
        }
    }
    rows
}
fn point_mesh_distance(body: &BodyMesh, point: Point) -> Result<f64, String> {
    let mesh = &body.mesh;
    if mesh.topology().is_watertight && Containment::new(mesh).is_some_and(|c| c.contains(point)) {
        return Ok(0.0);
    }
    let query = body.query()?;
    let mut best = f64::INFINITY;
    for p in mesh.vertices.iter().copied() {
        best = best.min(point_dist(p, point));
    }
    if let Some(p) = query
        .closest_point(&QueryPose::IDENTITY, point, false, None)
        .map_err(|e| e.to_string())?
    {
        best = best.min(point_dist(p.point, point));
    }
    Ok(best)
}
fn rigid_rotation(reference: &Mesh, current: &Mesh) -> Option<[[f64; 3]; 3]> {
    if reference.vertices.len() != current.vertices.len() || reference.vertices.len() < 3 {
        return None;
    }
    let n = reference.vertices.len() as f64;
    let mut ca = [0.0; 3];
    let mut cb = [0.0; 3];
    for (a, b) in reference.vertices.iter().zip(&current.vertices) {
        for i in 0..3 {
            ca[i] += a[i] / n;
            cb[i] += b[i] / n;
        }
    }
    let mut s = [[0.0; 3]; 3];
    for (a, b) in reference.vertices.iter().zip(&current.vertices) {
        for i in 0..3 {
            for j in 0..3 {
                s[i][j] += (a[i] - ca[i]) * (b[j] - cb[j]);
            }
        }
    }
    let tr = s[0][0] + s[1][1] + s[2][2];
    let mut m = [[0.0; 4]; 4];
    m[0][0] = tr;
    m[0][1] = s[1][2] - s[2][1];
    m[0][2] = s[2][0] - s[0][2];
    m[0][3] = s[0][1] - s[1][0];
    m[1][0] = m[0][1];
    m[2][0] = m[0][2];
    m[3][0] = m[0][3];
    m[1][1] = s[0][0] - s[1][1] - s[2][2];
    m[1][2] = s[0][1] + s[1][0];
    m[2][1] = m[1][2];
    m[1][3] = s[2][0] + s[0][2];
    m[3][1] = m[1][3];
    m[2][2] = -s[0][0] + s[1][1] - s[2][2];
    m[2][3] = s[1][2] + s[2][1];
    m[3][2] = m[2][3];
    m[3][3] = -s[0][0] - s[1][1] + s[2][2];
    let mut v = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    for _ in 0..80 {
        let mut p = 0;
        let mut q = 1;
        for (i, j) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
            if m[i][j].abs() > m[p][q].abs() {
                p = i;
                q = j;
            }
        }
        if m[p][q].abs() < 1e-12 {
            break;
        }
        let angle = 0.5 * (2.0 * m[p][q]).atan2(m[q][q] - m[p][p]);
        let (c, z) = (angle.cos(), angle.sin());
        for k in 0..4 {
            if k != p && k != q {
                let x = m[k][p];
                let y = m[k][q];
                m[k][p] = c * x - z * y;
                m[p][k] = m[k][p];
                m[k][q] = z * x + c * y;
                m[q][k] = m[k][q];
            }
        }
        let app = c * c * m[p][p] - 2.0 * z * c * m[p][q] + z * z * m[q][q];
        let aqq = z * z * m[p][p] + 2.0 * z * c * m[p][q] + c * c * m[q][q];
        m[p][p] = app;
        m[q][q] = aqq;
        m[p][q] = 0.0;
        m[q][p] = 0.0;
        for row in &mut v {
            let x = row[p];
            let y = row[q];
            row[p] = c * x - z * y;
            row[q] = z * x + c * y;
        }
    }
    let index = (0..4).max_by(|&i, &j| m[i][i].total_cmp(&m[j][j]))?;
    let [w, x, y, z] = [v[0][index], v[1][index], v[2][index], v[3][index]];
    let r = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    let mut error = 0.0;
    for (a, b) in reference.vertices.iter().zip(&current.vertices) {
        let p: [f64; 3] = std::array::from_fn(|i| {
            r[i][0] * (a[0] - ca[0]) + r[i][1] * (a[1] - ca[1]) + r[i][2] * (a[2] - ca[2]) + cb[i]
        });
        error += point_dist(p, *b).powi(2);
    }
    if (error / n).sqrt() < 0.01 {
        Some(r)
    } else {
        None
    }
}
fn rotate(r: [[f64; 3]; 3], p: Point) -> Point {
    std::array::from_fn(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2])
}
fn rotation_degrees(r: [[f64; 3]; 3]) -> f64 {
    ((r[0][0] + r[1][1] + r[2][2] - 1.0) / 2.0)
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}
fn parse_echoes(text: &str, names: &BTreeSet<String>) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        for token in line.split(',') {
            let token = token.trim().trim_start_matches("ECHO: ");
            if let Some((n, v)) = token.split_once(" = ")
                && names.contains(n)
                && let Ok(value) = v.trim().trim_end_matches(';').parse::<f64>()
                && out.get(n).is_none_or(|old: &f64| value.abs() > old.abs())
            {
                out.insert(n.to_string(), value);
            }
        }
    }
    out
}
fn loose_pieces(
    body: &str,
    meshes: &BTreeMap<String, Rc<BodyMesh>>,
    joints: &[Value],
) -> Result<Vec<(usize, BodyMesh, Vec<String>)>, String> {
    let partners: Vec<(String, f64)> = joints
        .iter()
        .filter_map(|j| {
            if s(j, "a") == body {
                Some((s(j, "b").into(), num(j.get("max_gap"), 0.0)))
            } else if s(j, "b") == body {
                Some((s(j, "a").into(), num(j.get("max_gap"), 0.0)))
            } else {
                None
            }
        })
        .collect();
    if partners.is_empty() {
        return Ok(Vec::new());
    }
    let pieces: Vec<_> = meshes[body]
        .mesh
        .split()
        .into_iter()
        .map(BodyMesh::new)
        .filter(|m| {
            let Some([lo, hi]) = m.metrics.bounds else {
                return false;
            };
            let ext: Point = std::array::from_fn(|i| hi[i] - lo[i]);
            ext.into_iter().fold(f64::INFINITY, f64::min) > PIECE_MIN
                && !(m.metrics.volume < 0.0 && m.mesh.topology().is_watertight)
        })
        .collect();
    if pieces.len() < 2 {
        return Ok(Vec::new());
    }
    let mut held = vec![false; pieces.len()];
    let touch = partners.iter().map(|x| x.1).fold(0.0, f64::max);
    for (i, p) in pieces.iter().enumerate() {
        for (name, gap) in &partners {
            if mesh_distance(p, &meshes[name])? <= *gap {
                held[i] = true;
                break;
            }
        }
    }
    let mut adj = vec![Vec::<usize>::new(); pieces.len()];
    for i in 0..pieces.len() {
        for j in i + 1..pieces.len() {
            if mesh_distance(&pieces[i], &pieces[j])? <= touch {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    let mut q: VecDeque<usize> = held
        .iter()
        .enumerate()
        .filter_map(|(i, h)| h.then_some(i))
        .collect();
    while let Some(i) = q.pop_front() {
        for &j in &adj[i] {
            if !held[j] {
                held[j] = true;
                q.push_back(j);
            }
        }
    }
    let names: Vec<String> = partners
        .iter()
        .map(|x| x.0.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    Ok(pieces
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !held[*i])
        .map(|(i, m)| (i, m, names.clone()))
        .collect())
}
#[allow(
    clippy::result_large_err,
    reason = "Outcome is the structured diagnostic payload used by these internal APIs."
)]
// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn run_inner(
    project: &Path,
    behavior_file: &Path,
    model: &Model,
    extra: &[(String, String)],
) -> Result<Outcome, Outcome> {
    let bp = if behavior_file.is_absolute() {
        behavior_file.to_path_buf()
    } else {
        project.join(behavior_file)
    };
    let d = read_behavior(&bp)?;
    let bodies = d
        .get("bodies")
        .and_then(Value::as_object)
        .ok_or_else(|| usage("behavior bodies missing"))?;
    let joints = arr(d.get("joints"));
    let names: Vec<String> = bodies.keys().cloned().collect();
    for spec in bodies.values() {
        for render in arr(spec.get("render")) {
            let part = s(render, "PART").trim_matches('"');
            if !part.is_empty()
                && s(render, "MODE").trim_matches('"') != "assembly"
                && let Err(error) = crate::model::resolve_part_or_name(model, part)
            {
                return Err(usage(format!("{}: {error}", bp.display())));
            }
        }
    }
    let ground = d.get("ground").filter(|x| !x.is_null());
    let clearance = d.get("clearance").unwrap_or(&Value::Null);
    let default_clear = num(clearance.get("default"), 0.0);
    let mut pair_clear = BTreeMap::new();
    for p in arr(clearance.get("pairs")) {
        pair_clear.insert(pair_key(s(p, "a"), s(p, "b")), num(p.get("min"), 0.0));
    }
    let poses_decl = d.get("poses").and_then(Value::as_object);
    let keys: Vec<String> = poses_decl
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default();
    let axes: Vec<Vec<Value>> = poses_decl
        .map(|p| keys.iter().map(|k| arr(p.get(k)).to_vec()).collect())
        .unwrap_or_default();
    let poses = combos(&keys, &axes);
    let pose_count = poses.len();
    let mut renderer = Renderer::new(
        project,
        d.get("scad")
            .and_then(Value::as_str)
            .unwrap_or("assembly.scad")
            .to_string(),
        extra.to_vec(),
    )
    .map_err(|e| {
        fail(vec![
            format!("FAIL render: {e}"),
            "BEHAVIOR: render failure".into(),
        ])
    })?;
    let mut fails: BTreeMap<&str, Vec<String>> = BTreeMap::from([
        ("holds", Vec::new()),
        ("moves", Vec::new()),
        ("stands", Vec::new()),
        ("kinematics", Vec::new()),
    ]);
    let mut per_pose: BTreeMap<(String, String), (f64, String, usize)> = BTreeMap::new();
    let mut add = |gate: &str, key: String, sev: f64, msg: String| {
        let e = per_pose.entry((gate.to_string(), key)).or_insert((
            f64::NEG_INFINITY,
            String::new(),
            0,
        ));
        e.2 += 1;
        if sev > e.0 {
            e.0 = sev;
            e.1 = msg;
        }
    };
    // Declared spares ship loose, so they need no body (names validated in read_behavior).
    let mut covered: BTreeSet<String> = arr(d.get("spares"))
        .iter()
        .filter_map(|name| name.as_str().map(str::to_lowercase))
        .collect();
    let mut whole = false;
    for spec in bodies.values() {
        for r in arr(spec.get("render")) {
            let mode = s(r, "MODE").trim_matches('"');
            let part = s(r, "PART").trim_matches('"');
            whole |= mode == "assembly";
            covered.insert(part.to_lowercase());
        }
    }
    let built: BTreeSet<String> = fs::read_dir(project.join("build"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "stl"))
        .filter_map(|p| p.file_stem().map(|x| x.to_string_lossy().to_lowercase()))
        .collect();
    if let Ok(entries) = fs::read_dir(project.join("parts")) {
        let mut files: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "scad"))
            .collect();
        files.sort();
        for path in files {
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let src = fs::read_to_string(&path).unwrap_or_default();
            if whole
                || src.contains("PREVIEW_FILE")
                || src.contains("LIBRARY_FILE")
                || (!built.is_empty() && !built.contains(&name.to_lowercase()))
            {
                continue;
            }
            if !covered.contains(&name.to_lowercase()) {
                fails.entry("holds").or_default().push(format!("part {name} is in no body -- add it to behavior.json \"bodies\" (render {{\"MODE\": \"part\", \"PART\": \"{name}\"}}) so the gate sees it -- Hint: add the body to behavior.json"));
            }
        }
    }
    let joined: BTreeSet<String> = joints
        .iter()
        .flat_map(|j| [s(j, "a").to_string(), s(j, "b").to_string()])
        .collect();
    for n in &names {
        if !joined.contains(n) && names.len() > 1 {
            fails.entry("holds").or_default().push(format!("{n} is not held by anything (in no joint) -- declare what holds it, and model that part if it is purchased -- Hint: add a joint for it in behavior.json \"joints\""));
        }
    }
    for j in joints {
        let gap = num(j.get("max_gap"), 0.0);
        if gap > MAX_GAP {
            fails.entry("holds").or_default().push(format!("{} <-> {}: max_gap {} mm > 1: a gap is not a joint -- model the purchased part that bridges it (rod end, pin, spacer) -- Hint: lower max_gap in behavior.json after modelling that part, do not raise it",s(j,"a"),s(j,"b"),j.get("max_gap").unwrap_or(&Value::Null)));
        }
    }
    let mut adj: BTreeMap<String, BTreeSet<String>> =
        names.iter().map(|n| (n.clone(), BTreeSet::new())).collect();
    for j in joints {
        let (a, b) = (s(j, "a").to_string(), s(j, "b").to_string());
        adj.entry(a.clone()).or_default().insert(b.clone());
        adj.entry(b).or_default().insert(a);
    }
    let mut groups = Vec::new();
    let mut seen = BTreeSet::new();
    for n in &names {
        if seen.contains(n) {
            continue;
        }
        let mut q = vec![n.clone()];
        let mut group = BTreeSet::new();
        while let Some(x) = q.pop() {
            if group.insert(x.clone()) {
                seen.insert(x.clone());
                q.extend(
                    adj.get(&x)
                        .into_iter()
                        .flatten()
                        .filter(|y| !group.contains(*y))
                        .cloned(),
                );
            }
        }
        groups.push(group);
    }
    let roots: BTreeSet<String> = ground
        .map(|g| arr(g.get("bodies")).iter().map(name).collect())
        .unwrap_or_default();
    for g in &groups {
        if g.len() == 1 && g.iter().all(|body| !joined.contains(body)) {
            continue;
        }
        if ground.is_some() && !g.iter().any(|x| roots.contains(x)) {
            fails.entry("holds").or_default().push(format!("detached group [{}] does not reach a ground body ({}) -- no load path to the ground -- Hint: add a joint in behavior.json from this group to a ground body",g.iter().cloned().collect::<Vec<_>>().join(", "),roots.iter().cloned().collect::<Vec<_>>().join(", ")));
        } else if ground.is_none() && groups.len() > 1 {
            fails.entry("holds").or_default().push(format!("detached group [{}] (joint graph has {} groups) -- Hint: add the missing joint in behavior.json so all bodies form one group",g.iter().cloned().collect::<Vec<_>>().join(", "),groups.len()));
        }
    }
    let pose_at = d.get("dof").and_then(|x| x.get("at"));
    let dof_pose = if let Some(at) = pose_at {
        validate_pose_at(&poses, at).ok_or_else(|| {
            usage(format!(
                "dof.at {} matches no pose of the grid {}",
                at,
                poses_decl
                    .map(|x| Value::Object(x.clone()))
                    .unwrap_or(json!({}))
            ))
        })?
    } else {
        poses
            .iter()
            .find(|p| p.values().all(|v| scad_core::num::produced(v) == Some(0.0)))
            .cloned()
            .unwrap_or_else(|| poses[0].clone())
    };
    let mut static_cache: BTreeMap<String, Rc<BodyMesh>> = BTreeMap::new();
    let mut dof_meshes: BTreeMap<String, Rc<BodyMesh>> = BTreeMap::new();
    let mut worst_joint: BTreeMap<String, (f64, String)> = BTreeMap::new();
    let mut worst_pair: BTreeMap<String, (f64, String)> = BTreeMap::new();
    let mut margin_best: Option<(f64, String, Point)> = None;
    let mut default_density = BTreeSet::new();
    let mut tip_undecided = BTreeSet::<String>::new();
    let joint_pairs: BTreeSet<String> = joints
        .iter()
        .map(|j| pair_key(s(j, "a"), s(j, "b")))
        .collect();
    for pose in &poses {
        let ptxt = pose_text(pose);
        let mut meshes = BTreeMap::new();
        let positioned_only = joints.is_empty() && poses_decl.is_none();
        let rendered = if positioned_only {
            names
                .iter()
                .map(|name| {
                    let spec = &bodies[name];
                    let part = arr(spec.get("render"))
                        .iter()
                        .map(|render| s(render, "PART").trim_matches('"'))
                        .find(|part| !part.is_empty())
                        .unwrap_or(name);
                    let instance = model
                        .instances
                        .iter()
                        .find(|instance| instance.id.0.eq_ignore_ascii_case(part));
                    let result = instance
                        .ok_or_else(|| format!("no positioned STL for body {name} (part {part})"))
                        .and_then(|instance| {
                            renderer.preserve_measured_stl(&instance.stl);
                            scad_mesh::load(&instance.stl)
                                .map_err(|error| format!("{}: {error}", instance.stl.display()))
                        });
                    (name.clone(), result)
                })
                .collect()
        } else {
            let jobs = names
                .iter()
                .filter_map(|name| {
                    let spec = &bodies[name];
                    let is_static = spec.get("static").is_some_and(truth);
                    (!is_static || !static_cache.contains_key(name))
                        .then(|| (name.clone(), spec.clone(), pose.clone(), is_static))
                })
                .collect::<Vec<_>>();
            render_pose_bodies(&renderer, jobs).map_err(|error| {
                fail(vec![format!("FAIL render: a body did not render, nothing about it is known -- Hint: fix the OpenSCAD error below in the body's scad / render parameters in behavior.json:\n{error}"), "BEHAVIOR: render failure".into()])
            })?
        };
        for (name, result) in rendered {
            let m = match result {
                Ok(mesh) => mesh,
                Err(error) if positioned_only => {
                    return Err(Outcome::new(
                        Verdict::Inconclusive("positioned geometry unavailable".into()),
                        vec![format!(
                            "INCONCLUSIVE behavior: no validation record for body {name}: {error}"
                        )],
                    ));
                }
                Err(error) => {
                    return Err(fail(vec![
                        format!(
                            "FAIL render: a body did not render, nothing about it is known -- Hint: fix the OpenSCAD error below in the body's scad / render parameters in behavior.json:\n{error}"
                        ),
                        "BEHAVIOR: render failure".into(),
                    ]));
                }
            };
            let is_static = bodies[&name].get("static").is_some_and(truth);
            let body = Rc::new(BodyMesh::new(m));
            if is_static {
                static_cache.insert(name.clone(), Rc::clone(&body));
            }
            meshes.insert(name, body);
        }
        for n in &names {
            if let Some(body) = static_cache.get(n) {
                meshes.entry(n.clone()).or_insert_with(|| Rc::clone(body));
            }
        }
        if *pose == dof_pose {
            dof_meshes = meshes.clone();
        }
        for j in joints {
            let (a, b) = (s(j, "a"), s(j, "b"));
            let gap = checked_measurement(mesh_distance(&meshes[a], &meshes[b]), || {
                format!("holds: distance for {a} <-> {b} at {ptxt}")
            })?;
            let k = pair_key(a, b);
            if worst_joint.get(&k).is_none_or(|x| gap > x.0) {
                worst_joint.insert(k.clone(), (gap, ptxt.clone()));
            }
            let max = num(j.get("max_gap"), 0.0);
            if gap > max {
                add(
                    "holds",
                    k.clone(),
                    gap,
                    format!(
                        "{a} <-> {b}: gap {gap:.2} mm > max_gap {} at {ptxt} -- they do not touch; the part that joins them is missing or misplaced -- Hint: move the parts together or add the part that bridges them",
                        j.get("max_gap").unwrap_or(&Value::Null)
                    ),
                );
            }
            if bounds_overlap(meshes[a].metrics.bounds, meshes[b].metrics.bounds) {
                let limit = num(j.get("max_overlap_mm3"), VOL_EPS);
                let overlap = checked_measurement(
                    mesh_intersection(&meshes[a], &meshes[b])
                        .map(|mesh| mesh.metrics().volume.abs()),
                    || format!("moves: joint overlap for {a} <-> {b} at {ptxt}"),
                )?;
                if overlap > limit {
                    add(
                        "moves",
                        k,
                        overlap,
                        format!(
                            "{a} <-> {b} (joint): interpenetrate {overlap:.2} mm3 > max_overlap_mm3 {limit} at {ptxt} -- Hint: change the geometry or motion so the joint bodies do not interpenetrate, or declare a derived max_overlap_mm3 for the modelled fit"
                        ),
                    );
                }
            }
        }
        for x in &names {
            let loose = loose_pieces(x, &meshes, joints).map_err(|error| {
                geometry_unavailable(
                    format!("holds: component distances for {x} at {ptxt}"),
                    error,
                )
            })?;
            for (index, piece, partners) in loose {
                if let Some([lo, hi]) = piece.metrics.bounds {
                    add(
                        "holds",
                        format!("{x}\0piece\0{index}"),
                        1.0,
                        format!(
                            "{x}: separate piece {} at [{:.0}..{:.0}, {:.0}..{:.0}, {:.0}..{:.0}] reaches none of its joint partners ({}), not even through the body's other pieces, at {ptxt} -- Hint: connect the piece to its joint partner, or split it into its own body in behavior.json",
                            index + 1,
                            lo[0],
                            hi[0],
                            lo[1],
                            hi[1],
                            lo[2],
                            hi[2],
                            partners.join(", ")
                        ),
                    );
                }
            }
        }
        for i in 0..names.len() {
            for k in i + 1..names.len() {
                let (a, b) = (&names[i], &names[k]);
                let pair = pair_key(a, b);
                if joint_pairs.contains(&pair) {
                    continue;
                }
                let limit = *pair_clear.get(&pair).unwrap_or(&default_clear);
                let dist = checked_measurement(mesh_distance(&meshes[a], &meshes[b]), || {
                    format!("moves: clearance for {a} <-> {b} at {ptxt}")
                })?;
                if bounds_overlap(meshes[a].metrics.bounds, meshes[b].metrics.bounds) {
                    let vol = checked_measurement(
                        mesh_intersection(&meshes[a], &meshes[b])
                            .map(|mesh| mesh.metrics().volume.abs()),
                        || format!("moves: overlap for {a} <-> {b} at {ptxt}"),
                    )?;
                    if vol > VOL_EPS {
                        add(
                            "moves",
                            pair.clone(),
                            vol,
                            format!(
                                "{a} <-> {b}: interfere {vol:.2} mm3 at {ptxt} -- Hint: change the geometry or the motion range so they clear, or declare the pair as a joint"
                            ),
                        );
                        worst_pair.insert(pair, (0.0, ptxt.clone()));
                        continue;
                    }
                }
                if pair_clear.contains_key(&pair)
                    && worst_pair.get(&pair).is_none_or(|x| dist < x.0)
                {
                    worst_pair.insert(pair.clone(), (dist, ptxt.clone()));
                }
                if dist < limit {
                    add(
                        "moves",
                        pair,
                        limit - dist,
                        format!(
                            "{a} <-> {b}: {dist:.2} mm < {limit} at {ptxt} -- Hint: open the clearance in the geometry or the motion range"
                        ),
                    );
                }
            }
        }
        if let Some(g) = ground {
            let at = g.get("at").and_then(Value::as_object);
            if at.is_none_or(|a| a.iter().all(|(k, v)| pose.get(k) == Some(v))) {
                let gz = num(g.get("z"), 0.0);
                let tol = num(g.get("tol"), 0.5);
                let mut contacts = Vec::new();
                for body in arr(g.get("bodies")) {
                    let n = name(body);
                    let m = &meshes[&n];
                    let Some([lo, _]) = m.metrics.bounds else {
                        continue;
                    };
                    if (lo[2] - gz).abs() > tol {
                        add(
                            "stands",
                            n.clone(),
                            (lo[2] - gz).abs(),
                            format!(
                                "{n}: lowest point z={:.2}, ground z={gz} (tol {tol}) at {ptxt} -- it does not rest on the ground -- Hint: move the body to the declared ground z or correct ground.z / tol in behavior.json",
                                lo[2]
                            ),
                        );
                    }
                    for p in &m.mesh.vertices {
                        if p[2] <= gz + tol {
                            contacts.push([p[0], p[1]]);
                        }
                    }
                }
                for n in &names {
                    if arr(g.get("bodies")).iter().any(|v| name(v) == *n) {
                        continue;
                    }
                    if let Some([lo, _]) = meshes[n].metrics.bounds
                        && lo[2] < gz - tol
                    {
                        add(
                            "stands",
                            n.clone(),
                            gz - lo[2],
                            format!(
                                "{n}: lowest point z={:.2} is {:.2} mm below the ground z={gz} at {ptxt} -- the assembly would rest on it, not on the ground bodies -- Hint: raise the body, or add it to ground.bodies if it really is a foot",
                                lo[2],
                                gz - lo[2]
                            ),
                        );
                    }
                }
                let mut total = 0.0;
                let mut moment = [0.0; 3];
                // Bodies with neither mass_g nor density: their density is unknown, so the whole range is judged.
                let mut open: Vec<(String, f64, [f64; 3])> = Vec::new();
                for n in &names {
                    let m = &meshes[n];
                    let spec = &bodies[n];
                    let undeclared = spec.get("mass_g").is_none() && spec.get("density").is_none();
                    if undeclared {
                        default_density.insert(n.clone());
                    }
                    let Some(c) = m.metrics.center_mass.or_else(|| {
                        m.metrics
                            .bounds
                            .map(|[a, b]| std::array::from_fn(|i| (a[i] + b[i]) / 2.0))
                    }) else {
                        continue;
                    };
                    if undeclared {
                        open.push((n.clone(), m.metrics.volume.abs() / 1000.0, c));
                        continue;
                    }
                    let mass = num(
                        spec.get("mass_g"),
                        m.metrics.volume.abs() / 1000.0 * num(spec.get("density"), 1.0),
                    );
                    total += mass;
                    for i in 0..3 {
                        moment[i] += mass * c[i];
                    }
                }
                if let Some(tip) = tip_margin(total, moment, &open, &contacts) {
                    let (margin, com) = (tip.worst, tip.centre);
                    if margin_best.as_ref().is_none_or(|x| margin < x.0) {
                        margin_best = Some((margin, ptxt.clone(), com));
                    }
                    let bodies_text = open
                        .iter()
                        .map(|(name, _, _)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    if tip.always_tips {
                        let assumed = if open.is_empty() {
                            String::new()
                        } else {
                            format!(
                                " for every density from {DENSITY_LOW} to {DENSITY_HIGH} g/cm3 of {bodies_text}"
                            )
                        };
                        add(
                            "stands",
                            "com".into(),
                            -margin,
                            format!(
                                "mass centre ({:.1}, {:.1}) lies outside the support polygon by {:.1} mm at {ptxt}{assumed} -- it tips over -- Hint: widen the base or move the mass inside the support polygon (or correct mass_g / density in behavior.json)",
                                com[0], com[1], -margin
                            ),
                        );
                    } else if margin < 0.0 {
                        tip_undecided.insert(format!(
                            "mass centre leaves the support polygon at {ptxt} for some densities between {DENSITY_LOW} and {DENSITY_HIGH} g/cm3 of {bodies_text} (worst {:.1} mm outside) -- Hint: set mass_g or density for these bodies",
                            -margin
                        ));
                    }
                } else {
                    add(
                        "stands",
                        "hull".into(),
                        0.0,
                        format!(
                            "no support polygon at {ptxt}: ground contact points are fewer than 3 or collinear -- Hint: let at least three ground bodies' points reach the ground plane, or fix ground.bodies"
                        ),
                    );
                }
            }
        }
    }
    let typed = joints.iter().any(|j| j.get("type").is_some());
    let dofd = d.get("dof").filter(|x| !x.is_null());
    let mut lines = Vec::new();
    if typed && dofd.is_none() {
        fails.entry("kinematics").or_default().push("joints have a \"type\" but behavior.json has no \"dof\" -- declare the motions the mechanism must have (count, why, idle) -- Hint: add \"dof\" to behavior.json".into());
    }
    if typed && let Some(dof) = dofd {
        let mut moving: Vec<String> = names
            .iter()
            .filter(|n| !bodies[*n].get("static").is_some_and(truth))
            .cloned()
            .collect();
        let note = if moving.len() == names.len() {
            let fixed = moving.remove(0);
            format!(" ({fixed} taken as the fixed world: no static body)")
        } else {
            String::new()
        };
        let scale = joints
            .iter()
            .filter_map(|j| j.get("at").and_then(Value::as_array))
            .map(|a| {
                point_dist(
                    std::array::from_fn(|i| {
                        a.get(i)
                            .and_then(|v| scad_core::num::finite(v, "at").ok())
                            .unwrap_or(0.0)
                    }),
                    [0.0; 3],
                )
            })
            .fold(1.0, f64::max);
        let matrix = dof_matrix(joints, &moving, scale);
        let ndof = moving.len() * 6 - rank(matrix.clone(), moving.len() * 6);
        let count = dof.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let idle = arr(dof.get("idle"));
        let want = count + idle.len();
        let why = arr(dof.get("why"))
            .iter()
            .map(name)
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!(
            "DOF: computed {ndof}, declared {count} + {} idle ({why}) at {}{note}",
            idle.len(),
            pose_text(&dof_pose)
        ));
        let mut free = BTreeMap::new();
        for (i, n) in moving.iter().enumerate() {
            let sub: Vec<Vec<f64>> = matrix
                .iter()
                .map(|r| r[i * 6..i * 6 + 6].to_vec())
                .collect();
            free.insert(n.clone(), 6 - rank(sub, 6));
        }
        let mut idle_count = BTreeMap::<String, usize>::new();
        for i in idle {
            *idle_count.entry(s(i, "body").to_string()).or_default() += 1;
        }
        for (n, c) in &idle_count {
            if !free.contains_key(n) {
                fails.entry("kinematics").or_default().push(format!("dof.idle names {n}, but {n} is static (or the fixed world) -- it cannot move -- Hint: name the body that really spins idle, or drop the entry"));
            } else if *c > free[n] {
                fails.entry("kinematics").or_default().push(format!("dof.idle: {n} declared {c} idle DOF, but with every other body held it has {} -- the idle list hides a loose body elsewhere -- Hint: name the body that really moves, or constrain the loose one",free[n]));
            }
        }
        if ndof > want {
            let alone = free
                .iter()
                .filter(|(_, k)| **k > 0)
                .map(|(n, k)| {
                    format!(
                        "{n} ({k} DOF{})",
                        if idle_count.contains_key(n) {
                            " idle"
                        } else {
                            ""
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            fails.entry("kinematics").or_default().push(format!("{ndof} DOF > declared {want}: with every other body held, these still move: {} -- a joint is missing or too free -- Hint: constrain the listed body with a joint type, or declare the extra motion in dof.idle",if alone.is_empty(){"none alone (a chain is loose)"}else{&alone}));
        } else if ndof < want {
            fails.entry("kinematics").or_default().push(format!("{ndof} DOF < declared {want}: the mechanism locks -- the declared motion ({why}) is impossible with these joints -- Hint: free a joint (change its type) or lower dof.count"));
        }
        for j in joints {
            let t = j.get("type").and_then(Value::as_str).unwrap_or("fixed");
            if t == "fixed" {
                continue;
            }
            for body in [s(j, "a"), s(j, "b")] {
                let pieces = dof_meshes[body].mesh.split();
                let substantial = pieces
                    .iter()
                    .filter(|piece| {
                        piece.metrics().bounds.is_some_and(|[lo, hi]| {
                            (0..3)
                                .map(|axis| hi[axis] - lo[axis])
                                .fold(f64::INFINITY, f64::min)
                                > PIECE_MIN
                        })
                    })
                    .count();
                if substantial > 1 {
                    fails.entry("kinematics").or_default().push(format!(
                            "{body}: {} separate pieces in a {t} joint -- one rigid body per piece (studs that move with different parts are different bodies) -- Hint: split the pieces into separate bodies in behavior.json",
                            pieces.len()
                        ));
                }
            }
            let at: Point = j
                .get("at")
                .and_then(Value::as_array)
                .map(|a| {
                    std::array::from_fn(|i| {
                        a.get(i)
                            .and_then(|v| scad_core::num::finite(v, "at").ok())
                            .unwrap_or(0.0)
                    })
                })
                .unwrap_or([0.0; 3]);
            let (a, b) = (s(j, "a"), s(j, "b"));
            let da = checked_measurement(point_mesh_distance(&dof_meshes[a], at), || {
                format!(
                    "kinematics: anchor distance for {a} at {}",
                    pose_text(&dof_pose)
                )
            })?;
            let db = checked_measurement(point_mesh_distance(&dof_meshes[b], at), || {
                format!(
                    "kinematics: anchor distance for {b} at {}",
                    pose_text(&dof_pose)
                )
            })?;
            let mut ds = [da, db];
            ds.sort_by(f64::total_cmp);
            if ds[0] > num(j.get("max_gap"), 0.0) || ds[1] > 5.0 {
                fails.entry("kinematics").or_default().push(format!("{} <-> {}: anchor ({}, {}, {}) is {:.2} mm from {} and {:.2} mm from {} at {} (want <= max_gap {} on one body, <= 5 mm on the other) -- the joint point is not on the parts -- Hint: correct the joint's \"at\" in behavior.json or move the parts to the anchor",s(j,"a"),s(j,"b"),crate::scad_render::general_six(at[0]),crate::scad_render::general_six(at[1]),crate::scad_render::general_six(at[2]),da,s(j,"a"),db,s(j,"b"),pose_text(&dof_pose),j.get("max_gap").unwrap_or(&Value::Null)));
            }
        }
    }
    // Pose-local angles that are explicitly driven by OpenSCAD echoes are checked against the declared cap.
    let angle_names: BTreeSet<String> = joints
        .iter()
        .filter_map(|j| {
            j.get("angle")
                .and_then(|a| a.get("echo"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let angle_geo: Vec<&Value> = joints
        .iter()
        .filter(|j| {
            j.get("angle").is_some_and(|a| {
                j.get("type").and_then(Value::as_str) == Some("revolute") || a.get("axis").is_some()
            })
        })
        .collect();
    let mut ref_meshes = BTreeMap::<String, Mesh>::new();
    for j in &angle_geo {
        for n in [s(j, "a"), s(j, "b")] {
            if !ref_meshes.contains_key(n) {
                let spec = &bodies[n];
                let mesh = render_body(
                    &mut renderer,
                    spec,
                    &dof_pose,
                    spec.get("static").is_some_and(truth),
                )
                .map_err(|e| {
                    fail(vec![
                        format!("FAIL render: {e} -- Hint: fix the OpenSCAD error at the dof pose"),
                        "BEHAVIOR: render failure".into(),
                    ])
                })?;
                ref_meshes.insert(n.to_string(), mesh);
            }
        }
    }
    let mut ref_echo = BTreeMap::<String, f64>::new();
    if !angle_names.is_empty() && !angle_geo.is_empty() {
        let mut sources = BTreeSet::new();
        sources.insert(
            d.get("scad")
                .and_then(Value::as_str)
                .unwrap_or("assembly.scad")
                .to_string(),
        );
        for j in &angle_geo {
            for n in [s(j, "a"), s(j, "b")] {
                if let Some(src) = bodies[n].get("scad").and_then(Value::as_str) {
                    sources.insert(src.to_string());
                }
            }
        }
        for source in sources {
            let (_, text) = renderer
                .render(Some(&source), &dof_pose, true)
                .map_err(|e| {
                    fail(vec![
                        format!("FAIL render: {e} -- Hint: fix the OpenSCAD error at the dof pose"),
                        "BEHAVIOR: render failure".into(),
                    ])
                })?;
            for (n, v) in parse_echoes(&text, &angle_names) {
                if ref_echo.get(&n).is_none_or(|old| v.abs() > old.abs()) {
                    ref_echo.insert(n, v);
                }
            }
        }
    }
    let mut worst_angle = BTreeMap::<String, (f64, String, f64)>::new();
    for pose in &poses {
        let ptxt = pose_text(pose);
        let mut current = BTreeMap::<String, Mesh>::new();
        for j in &angle_geo {
            for n in [s(j, "a"), s(j, "b")] {
                if !current.contains_key(n) {
                    let spec = &bodies[n];
                    let mesh = render_body(
                        &mut renderer,
                        spec,
                        pose,
                        spec.get("static").is_some_and(truth),
                    )
                    .map_err(|e| {
                        fail(vec![
                            format!("FAIL render: {e} -- Hint: fix the OpenSCAD error at {ptxt}"),
                            "BEHAVIOR: render failure".into(),
                        ])
                    })?;
                    current.insert(n.to_string(), mesh);
                }
            }
        }
        let mut geometry = BTreeMap::<String, f64>::new();
        for j in &angle_geo {
            let key = pair_key(s(j, "a"), s(j, "b"));
            let ra = rigid_rotation(&ref_meshes[s(j, "a")], &current[s(j, "a")]);
            let rb = rigid_rotation(&ref_meshes[s(j, "b")], &current[s(j, "b")]);
            if let (Some(ra), Some(rb)) = (ra, rb) {
                let an = j.get("angle").unwrap_or(&Value::Null);
                let g = if let Some(axis) = an.get("axis").and_then(Value::as_array) {
                    let v: Point = std::array::from_fn(|i| {
                        axis.get(i)
                            .and_then(|v| scad_core::num::finite(v, "angle.axis").ok())
                            .unwrap_or(0.0)
                    });
                    let len = point_dist(v, [0.0; 3]).max(1e-12);
                    let v = v.map(|x| x / len);
                    let a = rotate(ra, v);
                    let b = rotate(rb, v);
                    ((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0))
                        .acos()
                        .to_degrees()
                } else {
                    let rel: [[f64; 3]; 3] = std::array::from_fn(|i| {
                        std::array::from_fn(|k| (0..3).map(|z| rb[i][z] * ra[k][z]).sum())
                    });
                    rotation_degrees(rel)
                };
                geometry.insert(key, g);
            } else if s(j.get("angle").unwrap_or(&Value::Null), "echo").is_empty() {
                let bad = if ra.is_none() { s(j, "a") } else { s(j, "b") };
                fails.entry("kinematics").or_default().push(format!("{bad} changes shape between poses ({ptxt}): the angle of {} <-> {} cannot be measured from the parts -- Hint: render a body as one rigid part, or add an angle echo",s(j,"a"),s(j,"b")));
            }
        }
        let mut sources = BTreeSet::new();
        sources.insert(
            d.get("scad")
                .and_then(Value::as_str)
                .unwrap_or("assembly.scad")
                .to_string(),
        );
        for j in joints {
            if j.get("angle").is_some() {
                for n in [s(j, "a"), s(j, "b")] {
                    if let Some(src) = bodies[n].get("scad").and_then(Value::as_str) {
                        sources.insert(src.to_string());
                    }
                }
            }
        }
        let mut values = BTreeMap::new();
        if !angle_names.is_empty() {
            for source in sources {
                let(_,text)=renderer.render(Some(&source),pose,true).map_err(|e|fail(vec![format!("FAIL render: {e} -- Hint: fix the OpenSCAD error in the joint's or the top-level scad that prints the angle echo"),"BEHAVIOR: render failure".into()]))?;
                for (n, v) in parse_echoes(&text, &angle_names) {
                    if values.get(&n).is_none_or(|old: &f64| v.abs() > old.abs()) {
                        values.insert(n, v);
                    }
                }
            }
        }
        for j in joints {
            let Some(an) = j.get("angle") else { continue };
            let key = pair_key(s(j, "a"), s(j, "b"));
            let max = num(an.get("max_deg"), 0.0);
            let echo = s(an, "echo");
            let Some(g) = geometry.get(&key).copied() else {
                continue;
            };
            let mut value = g;
            if !echo.is_empty() {
                let Some(v) = values.get(echo).copied() else {
                    continue;
                };
                let lb = g - ref_echo.get(echo).copied().unwrap_or(0.0);
                if v.abs() < lb - 1.0 {
                    add(
                        "kinematics",
                        format!("{key}\0echo"),
                        lb,
                        format!(
                            "{} <-> {}: {echo} = {v:.1} deg, but the parts turn {g:.1} deg from the dof pose at {ptxt} -- the echo understates the angle -- Hint: echo the angle the geometry actually uses (the same variable as the rotate())",
                            s(j, "a"),
                            s(j, "b")
                        ),
                    );
                }
                if lb > v.abs() {
                    value = lb;
                } else {
                    value = v;
                }
            }
            if worst_angle
                .get(&key)
                .is_none_or(|x| value.abs() > x.0.abs())
            {
                worst_angle.insert(key.clone(), (value, ptxt.clone(), max));
            }
            if echo.is_empty() && g > max {
                add(
                    "kinematics",
                    format!("{key}\0angle"),
                    g,
                    format!(
                        "{} <-> {}: angle measured from the parts: {g:.1} deg > {max} at {ptxt} ({}) -- the joint cannot swing that far -- Hint: reduce the swing in the scad or choose a joint with a larger max_deg",
                        s(j, "a"),
                        s(j, "b"),
                        s(an, "source")
                    ),
                );
            }
            if !echo.is_empty()
                && value.abs() > max
                && values.get(echo).is_some_and(|raw: &f64| raw.abs() <= max)
            {
                add(
                    "kinematics",
                    format!("{key}\0angle"),
                    value.abs(),
                    format!(
                        "{} <-> {}: {echo} = {value:.1} deg > {max} at {ptxt} ({}) -- the purchased joint cannot swing that far -- Hint: reduce the swing in the scad or choose a joint with a larger max_deg",
                        s(j, "a"),
                        s(j, "b"),
                        s(an, "source")
                    ),
                );
            }
        }
    }
    if !angle_names.is_empty() {
        for pose in &poses {
            let mut sources = BTreeSet::new();
            sources.insert(
                d.get("scad")
                    .and_then(Value::as_str)
                    .unwrap_or("assembly.scad")
                    .to_string(),
            );
            for j in joints {
                if j.get("angle").is_some() {
                    for n in [s(j, "a"), s(j, "b")] {
                        if let Some(src) = bodies[n].get("scad").and_then(Value::as_str) {
                            sources.insert(src.to_string());
                        }
                    }
                }
            }
            let mut values = BTreeMap::<String, f64>::new();
            for source in sources {
                let(_,text)=renderer.render(Some(&source),pose,true).map_err(|e|fail(vec![format!("FAIL render: {e} -- Hint: fix the OpenSCAD error in the joint's or the top-level \"scad\" that prints the angle echo"),"BEHAVIOR: render failure".into()]))?;
                for line in text.lines() {
                    for token in line.split([',', '\n']) {
                        let token = token.trim().trim_start_matches("ECHO: ");
                        if let Some((n, v)) = token.split_once(" = ")
                            && angle_names.contains(n)
                            && let Ok(x) = v.trim().trim_end_matches(';').parse::<f64>()
                            && values.get(n).is_none_or(|old| x.abs() > old.abs())
                        {
                            values.insert(n.to_string(), x);
                        }
                    }
                }
            }
            for j in joints {
                let Some(an) = j.get("angle") else { continue };
                let echo = s(an, "echo");
                if echo.is_empty() {
                    continue;
                }
                let max = num(an.get("max_deg"), 0.0);
                let key = pair_key(s(j, "a"), s(j, "b"));
                let ptxt = pose_text(pose);
                if let Some(v) = values.get(echo) {
                    if worst_angle.get(&key).is_none_or(|x| v.abs() > x.0.abs()) {
                        worst_angle.insert(key.clone(), (*v, ptxt.clone(), max));
                    }
                    if v.abs() > max {
                        add(
                            "kinematics",
                            format!("{key}\0angle"),
                            v.abs(),
                            format!(
                                "{} <-> {}: {echo} = {v:.1} deg > {max} at {ptxt} ({}) -- the purchased joint cannot swing that far -- Hint: reduce the swing in the scad or choose a joint with a larger max_deg",
                                s(j, "a"),
                                s(j, "b"),
                                s(an, "source")
                            ),
                        );
                    }
                } else {
                    fails.entry("kinematics").or_default().push(format!("{} <-> {}: OpenSCAD printed no `ECHO: {echo} = ..` at {ptxt} -- the angle is not checked; add echo({echo}=...) -- Hint: print that echo from the scad named in behavior.json",s(j,"a"),s(j,"b")));
                }
            }
        }
    }
    for st in arr(d.get("stops")) {
        let stop = st.get("pose").and_then(Value::as_object);
        let Some(stop) = stop else {
            fails.entry("moves").or_default().push("stops: pose must name grid parameters -- Hint: use a pose that is in the grid, or drop the stop from behavior.json".into());
            continue;
        };
        let bad: Vec<_> = stop.keys().filter(|k| !keys.contains(k)).cloned().collect();
        if stop.is_empty() || !bad.is_empty() {
            return Err(usage(format!(
                "stops: pose {} must name grid parameters ({})",
                Value::Object(stop.clone()),
                if keys.is_empty() {
                    "none".into()
                } else {
                    keys.join(", ")
                }
            )));
        }
        let mut pose = dof_pose.clone();
        for (k, v) in stop {
            pose.insert(k.clone(), v.clone());
        }
        let ptxt = pose_text(stop);
        let mut meshes = BTreeMap::new();
        for n in &names {
            if let Some(body) = static_cache.get(n) {
                meshes.insert(n.clone(), Rc::clone(body));
                continue;
            }
            let spec = &bodies[n];
            let m = render_body(
                &mut renderer,
                spec,
                &pose,
                spec.get("static").is_some_and(truth),
            )
            .map_err(|e| {
                fail(vec![
                    format!("FAIL render: {e}"),
                    "BEHAVIOR: render failure".into(),
                ])
            })?;
            meshes.insert(n.clone(), Rc::new(BodyMesh::new(m)));
        }
        let mut best: Option<(f64, String, String)> = None;
        for i in 0..names.len() {
            for j in i + 1..names.len() {
                let (a, b) = (&names[i], &names[j]);
                if joint_pairs.contains(&pair_key(a, b)) {
                    continue;
                }
                let dist = checked_measurement(mesh_distance(&meshes[a], &meshes[b]), || {
                    format!("stops: distance for {a} <-> {b} at {ptxt}")
                })?;
                if best.as_ref().is_none_or(|x| dist < x.0) {
                    best = Some((dist, a.clone(), b.clone()));
                }
            }
        }
        if let Some((dist, a, b)) = best {
            if dist <= STOP_TOUCH {
                lines.push(format!("stop at {ptxt}: {a} <-> {b} meet"));
            } else {
                fails.entry("moves").or_default().push(format!("nothing stops the motion at {ptxt}: no two non-joint bodies meet (closest {a} <-> {b} {dist:.2} mm; {}) -- Hint: model the end stop, or drop the stop from behavior.json",st.get("why").and_then(Value::as_str).unwrap_or("no why")));
            }
        } else {
            fails.entry("moves").or_default().push(format!("nothing stops the motion at {ptxt}: no two non-joint bodies meet (no non-joint pair; {}) -- Hint: model the end stop, or drop the stop from behavior.json",st.get("why").and_then(Value::as_str).unwrap_or("no why")));
        }
    }
    drop(add);
    for (k, (v, pt, l)) in &worst_angle {
        let mut p = k.split('\0');
        let (a, b) = (p.next().unwrap_or(""), p.next().unwrap_or(""));
        lines.push(format!(
            "angle {a:12} <-> {b:12} worst {v:6.1} deg (limit {l:.1}) at {pt}"
        ));
    }
    for (k, (gap, pt)) in &worst_joint {
        let mut p = k.split('\0');
        lines.push(format!(
            "joint {:12} <-> {:12} widest gap {gap:6.2} mm at {pt}",
            p.next().unwrap_or(""),
            p.next().unwrap_or("")
        ));
    }
    for (k, (dist, pt)) in &worst_pair {
        let mut p = k.split('\0');
        let (a, b) = (p.next().unwrap_or(""), p.next().unwrap_or(""));
        lines.push(format!(
            "pair  {:12} <-> {:12} min {dist:6.2} mm (limit {}) at {pt}",
            a,
            b,
            pair_clear.get(k).unwrap_or(&default_clear)
        ));
    }
    if let Some((m, pt, c)) = margin_best {
        lines.push(format!(
            "mass centre ({:.1}, {:.1}, {:.1}), smallest support margin {m:.1} mm at {pt}",
            c[0], c[1], c[2]
        ));
    }
    if !default_density.is_empty() {
        lines.push(format!(
            "NOTE: no mass_g or density for {}: tip-over judged for every density from {DENSITY_LOW} to {DENSITY_HIGH} g/cm3 -- set mass_g or density",
            default_density
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(g) = ground {
        let at = g.get("at").and_then(Value::as_object);
        if at.is_some_and(|a| {
            !poses
                .iter()
                .any(|p| a.iter().all(|(k, v)| p.get(k) == Some(v)))
        }) {
            fails.entry("stands").or_default().push(format!("ground.at {} matches no pose of the grid -- nothing was checked -- Hint: use a pose that is in the grid, or drop ground.at",g.get("at").unwrap_or(&Value::Null)));
        }
    }
    let mut total = 0;
    let mut judged_gates = Vec::new();
    for gate in ["holds", "moves", "stands", "kinematics"] {
        let list = fails.entry(gate).or_default();
        for (_, (_, msg, count)) in per_pose.iter().filter(|((g, _), _)| g == gate) {
            list.push(if pose_count > 1 {
                format!("{msg} (worst of {count}/{pose_count} failing poses)")
            } else {
                msg.clone()
            });
        }
        let mut seen = BTreeSet::new();
        for f in list.iter() {
            if seen.insert(f.clone()) {
                lines.push(format!("FAIL {gate}: {f}"));
                total += 1;
            }
        }
        let state = if gate == "stands" && ground.is_none() {
            "SKIP (no ground declared)"
        } else if gate == "kinematics" && !typed && angle_names.is_empty() {
            "SKIP (no joint \"type\", no \"angle\")"
        } else if list.is_empty() && gate == "stands" && !tip_undecided.is_empty() {
            "INCONCLUSIVE (tip-over depends on the unknown density of some bodies)"
        } else if list.is_empty() {
            "PASS"
        } else {
            "FAIL"
        };
        if !state.starts_with("SKIP") {
            judged_gates.push((gate, list.is_empty(), seen.len()));
        }
        lines.push(format!("{}: {state}", gate.to_uppercase()));
    }
    lines.push(format!("BEHAVIOR: {pose_count} pose(s), {} bodies, {} joints, {} declared clearance pair(s), {total} failure(s)",names.len(),joints.len(),pair_clear.len()));
    let judged_item_count = pose_count.saturating_mul(judged_gates.len());
    let mut records = Vec::new();
    let mut untraceable = Vec::new();
    for (gate, passed, failures) in judged_gates {
        let count = failures as f64;
        let requirement_source = fs::read(&bp).ok().map(|bytes| Source {
            name: bp
                .strip_prefix(project)
                .unwrap_or(&bp)
                .display()
                .to_string(),
            sha256: Some(format!("{:x}", Sha256::digest(bytes))),
        });
        let geometry = renderer.geometry_evidence();
        let interval = Interval {
            lo: count,
            hi: count,
            bound: Bound::Empirical,
            basis: format!("observed over {pose_count} sampled poses"),
        };
        let mut record = sampled_gate_record(
            gate,
            count,
            "failing sampled findings",
            interval,
            0.0,
            geometry,
            requirement_source,
        );
        // A tip-over that depends on an unknown density is not a PASS (a FAIL stays a FAIL).
        if gate == "stands" && !tip_undecided.is_empty() && record.verdict == Judged::Pass {
            record.verdict = Judged::Inconclusive;
            record.assumptions.push(format!(
                "density of bodies without mass_g or density unknown: from {DENSITY_LOW} to {DENSITY_HIGH} g/cm3 the mass centre leaves the support polygon for some"
            ));
        }
        // A FAIL stays reportable when its input geometry hash is unavailable.
        if record.verdict == Judged::Inconclusive {
            let reason = if passed {
                "the sampled result is not traceable to a geometry hash"
            } else {
                "the sampled interval straddles the declared limit"
            };
            untraceable.push(format!(
                "INCONCLUSIVE: behavior: gate {gate}: {reason}; restore readable behavior source and measured STL evidence, or refine the sample, then rerun validate"
            ));
        }
        if let Err(message) = scad_core::record::push(&record, &mut records) {
            untraceable.push(message);
        }
    }
    let verdict = if total > 0 {
        Verdict::Fail
    } else if untraceable.is_empty() && tip_undecided.is_empty() {
        if judged_item_count == 0 {
            Verdict::Done
        } else {
            judged_pass(judged_item_count)
        }
    } else {
        lines.extend(
            tip_undecided
                .iter()
                .map(|finding| format!("INCONCLUSIVE: behavior: gate stands: {finding}")),
        );
        let reason = if untraceable.is_empty() {
            "behavior-assumed-density"
        } else {
            "behavior-untraceable"
        };
        lines.extend(untraceable);
        Verdict::Inconclusive(reason.to_owned())
    };
    Ok(Outcome {
        json: Some(json!({"records": records})),
        ..Outcome::new(verdict, lines)
    })
}
pub fn run(
    project_dir: &Path,
    behavior_file: &Path,
    model: &Model,
    extra_defines: &[(String, String)],
) -> Outcome {
    run_inner(project_dir, behavior_file, model, extra_defines).unwrap_or_else(|e| e)
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}

#[cfg(test)]
mod behavior_declaration_tests {
    use super::*;
    use scad_core::{
        Verdict,
        record::{Bound, EvidenceClass, Geometry, Interval, Judged, Source},
    };
    use scad_mesh::{Mesh, boolean};
    use sha2::{Digest, Sha256};
    use std::{collections::BTreeSet, env, fs, path::PathBuf};

    #[test]
    fn one_pose_and_two_enabled_gates_pin_two_behavior_judgements() {
        let root = env::temp_dir().join(format!("behavior-count-{}", scad_core::unique_suffix()));
        fs::create_dir_all(root.join("parts")).unwrap();
        fs::write(root.join("parts/peg.scad"), "cube(10);\n").unwrap();
        fs::write(root.join("assembly.scad"), "cube(10);\n").unwrap();
        let stl = root.join("peg.stl");
        let vertices = [
            [0., 0., 0.],
            [10., 0., 0.],
            [10., 10., 0.],
            [0., 10., 0.],
            [0., 0., 10.],
            [10., 0., 10.],
            [10., 10., 10.],
            [0., 10., 10.],
        ];
        let faces = [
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
        let mut mesh = String::from("solid box\n");
        for face in faces {
            mesh.push_str("facet normal 0 0 1\n outer loop\n");
            for index in face {
                let [x, y, z] = vertices[index];
                mesh.push_str(&format!(" vertex {x} {y} {z}\n"));
            }
            mesh.push_str(" endloop\nendfacet\n");
        }
        mesh.push_str("endsolid box\n");
        fs::write(&stl, mesh).unwrap();
        let file = root.join("behavior.json");
        fs::write(
            &file,
            r#"{"bodies":{"body":{"render":[{"MODE":"part","PART":"peg"}]}}}"#,
        )
        .unwrap();
        let model = scad_core::model::Model {
            parts: vec![scad_core::model::Part {
                id: scad_core::model::PartId("peg".into()),
                scad: root.join("parts/peg.scad"),
                material: None,
            }],
            instances: vec![scad_core::model::Instance {
                id: scad_core::model::InstanceId("peg".into()),
                part: Some(scad_core::model::PartId("peg".into())),
                stl,
            }],
            ..Default::default()
        };
        let outcome = super::run(&root, &file, &model, &[]);
        assert_eq!(
            outcome.verdict,
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        ); // 1 pose x holds + moves gates
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn truncated_behavior_renderer_output_fails_even_after_success_exit() {
        use std::{process::Command, time::Duration};

        let run = crate::process::run_with_timeout_test_cap(
            Command::new("sh").args(["-c", "printf 123456789"]),
            Duration::from_secs(5),
            4,
        )
        .unwrap();
        assert!(run.status.success());
        assert!(run.truncated);
        assert!(!behavior_render_succeeded(&run, true));
    }

    #[test]
    fn behavior_render_names_reject_ambiguous_parts_and_exact_names_resolve() {
        let root = env::temp_dir().join(format!("behavior-name-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("behavior.json");
        let model = scad_core::model::Model {
            parts: ["Arm", "arm"]
                .into_iter()
                .map(|name| scad_core::model::Part {
                    id: scad_core::model::PartId(name.into()),
                    scad: root.join(format!("{name}.scad")),
                    material: None,
                })
                .collect(),
            ..Default::default()
        };
        fs::write(&file, r#"{"bodies":{"body":{"render":[{"PART":"ARM"}]}}}"#).unwrap();
        let ambiguous = super::run(&root, &file, &model, &[]);
        assert!(
            matches!(ambiguous.verdict, Verdict::Usage(_)),
            "{ambiguous:?}"
        );
        assert!(ambiguous.stderr_lines.join("\n").contains("ambiguous"));

        fs::write(&file, r#"{"bodies":{"body":{"render":[{"PART":"arm"}]}}}"#).unwrap();
        let exact = super::run(&root, &file, &model, &[]);
        assert!(
            !exact.stderr_lines.join("\n").contains("ambiguous"),
            "{exact:?}"
        );
        let _ = fs::remove_dir_all(root);
    }

    const SQUARE: [[f64; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

    fn body(volume: f64, x: f64, y: f64) -> (String, f64, Point) {
        ("body".to_owned(), volume, [x, y, 0.0])
    }

    #[test]
    fn tip_over_with_unknown_densities_is_undecided_when_only_some_combinations_tip() {
        // Equal densities stand (com x = 9.5, inside the 10 mm edge); a steel motor on a plastic base does not (12.98).
        let open = [body(1.0, 5.0, 5.0), body(1.0, 14.0, 5.0)];
        let tip = tip_margin(0.0, [0.0; 3], &open, &SQUARE).unwrap();
        assert!(
            (tip.worst - (10.0 - (5.0 + 7.85 * 14.0) / 8.85)).abs() < 1e-9,
            "{}",
            tip.worst
        );
        assert!(!tip.always_tips);
        // The same with five tiny bodies on top: more than six open bodies are judged as strictly.
        let mut many = open.to_vec();
        many.extend((0..5).map(|_| body(1e-6, 5.0, 5.0)));
        let tip = tip_margin(0.0, [0.0; 3], &many, &SQUARE).unwrap();
        assert!(tip.worst < -2.9 && !tip.always_tips, "{}", tip.worst);
    }

    #[test]
    fn tip_over_fails_only_when_every_density_tips() {
        // 1000 g declared at x = 30 pulls the mass centre out whatever the motor weighs.
        let open = [body(1.0, 14.0, 5.0)];
        let tip = tip_margin(1000.0, [30_000.0, 5_000.0, 0.0], &open, &SQUARE).unwrap();
        assert!(tip.worst < 0.0 && tip.always_tips);
        // One body swings the mass centre from left of the square to right of it: both extremes tip, a density between
        // them stands, so this is not a proven FAIL.
        let swing = [body(1.0, 20.0, 5.0)];
        let tip = tip_margin(3.0, [-24.0, 15.0, 0.0], &swing, &SQUARE).unwrap();
        assert!(tip.worst < 0.0 && !tip.always_tips);
    }

    #[test]
    fn tip_over_passes_when_no_density_tips_and_declared_masses_decide_alone() {
        let open = [body(1.0, 5.0, 5.0), body(1.0, 6.0, 4.0)];
        let tip = tip_margin(0.0, [0.0; 3], &open, &SQUARE).unwrap();
        assert!(tip.worst > 0.0 && !tip.always_tips);
        let tip = tip_margin(10.0, [140.0, 50.0, 0.0], &[], &SQUARE).unwrap();
        assert!((tip.worst + 4.0).abs() < 1e-9 && tip.always_tips);
        // Fewer than three ground points: no polygon, whatever the densities.
        assert!(tip_margin(0.0, [0.0; 3], &open, &SQUARE[..2]).is_none());
    }

    /// Brute force over a density grid never finds a smaller margin than the judged one.
    #[test]
    fn tip_margin_bounds_every_density_on_a_grid() {
        let open = [
            body(1.0, 2.0, 9.0),
            body(3.0, 12.0, 4.0),
            body(0.5, -6.0, 3.0),
            body(2.0, 7.0, 13.0),
        ];
        let tip = tip_margin(4.0, [20.0, 24.0, 0.0], &open, &SQUARE).unwrap();
        let mut smallest = f64::INFINITY;
        for n in 0..6_i32.pow(4) {
            let (mut total, mut x, mut y) = (4.0, 20.0, 24.0);
            for (k, (_, volume, centre)) in (0_u32..).zip(&open) {
                let share = f64::from(n / 6_i32.pow(k) % 6) / 5.0;
                let mass = volume * (DENSITY_LOW + share * (DENSITY_HIGH - DENSITY_LOW));
                total += mass;
                x += mass * centre[0];
                y += mass * centre[1];
            }
            let (x, y) = (x / total, y / total);
            smallest = smallest.min(x.min(10.0 - x).min(y).min(10.0 - y));
        }
        assert!(
            (tip.worst - smallest).abs() < 1e-9,
            "{} {smallest}",
            tip.worst
        );
    }

    fn temp_file(json: &str) -> PathBuf {
        let stamp = scad_core::unique_suffix();
        let path = env::temp_dir().join(format!(
            "scad-behavior-declaration-{}-{stamp}.json",
            std::process::id()
        ));
        assert!(fs::write(&path, json).is_ok());
        path
    }

    fn sample_interval(lo: f64, hi: f64) -> Interval {
        Interval {
            lo,
            hi,
            bound: Bound::Empirical,
            basis: "observed over 1 sampled poses".into(),
        }
    }

    fn hashed_geometry() -> Vec<Geometry> {
        vec![Geometry {
            path: "build/positioned/link.stl".into(),
            sha256: Some("a".repeat(64)),
            repaired: false,
        }]
    }

    fn behavior_source() -> Option<Source> {
        Some(Source {
            name: "behavior.json".into(),
            sha256: Some("b".repeat(64)),
        })
    }

    #[test]
    fn behavior_sample_pass_record_contains_measurement_limit_source_and_hash() {
        let record = sampled_gate_record(
            "holds",
            0.0,
            "failing sampled findings",
            sample_interval(0.0, 0.0),
            0.0,
            hashed_geometry(),
            behavior_source(),
        );
        assert_eq!(record.verdict, Judged::Pass);
        assert_eq!(record.evidence_class, EvidenceClass::Sampled);
        assert_eq!(record.checker_version, env!("CARGO_PKG_VERSION"));
        let mut records = Vec::new();
        assert_eq!(scad_core::record::push(&record, &mut records), Ok(()));
        let value = &records[0];
        assert_eq!(value["evidence_class"], "SAMPLED");
        assert_eq!(value["measured"]["value"], 0.0);
        assert_eq!(value["measured"]["limit"], 0.0);
        assert_eq!(value["measured"]["sense"], "at_most");
        assert_eq!(value["measured"]["uncertainty"]["bound"], "empirical");
        assert_eq!(
            value["measured"]["uncertainty"]["basis"],
            "observed over 1 sampled poses"
        );
        assert_eq!(
            value["derived_from"]["solver"],
            "scad-mesh behavior pose sampling"
        );
        assert_eq!(
            value["derived_from"]["requirement_source"]["name"],
            "behavior.json"
        );
        assert_eq!(value["resolve"]["limit_source"], "behavior.json");
        assert_eq!(
            value["derived_from"]["geometry"][0]["sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
    }

    #[test]
    fn behavior_sample_fail_record_stays_fail_without_geometry_hash() {
        let mut geometry = hashed_geometry();
        geometry[0].sha256 = None;
        let record = sampled_gate_record(
            "kinematics",
            1.0,
            "deg",
            sample_interval(1.0, 1.0),
            0.0,
            geometry,
            behavior_source(),
        );
        assert_eq!(record.verdict, Judged::Fail);
        let mut records = Vec::new();
        assert_eq!(scad_core::record::push(&record, &mut records), Ok(()));
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["verdict"], "FAIL");
        assert!(records[0]["derived_from"]["geometry"][0]["sha256"].is_null());
    }

    #[test]
    fn behavior_sample_interval_straddling_limit_is_inconclusive_exit_five() {
        let record = sampled_gate_record(
            "kinematics",
            5.0,
            "deg",
            sample_interval(4.5, 5.5),
            5.0,
            hashed_geometry(),
            behavior_source(),
        );
        assert_eq!(record.verdict, Judged::Inconclusive);
        assert_eq!(
            EXIT_MAP.code_for(&Verdict::Inconclusive("behavior-untraceable".into())),
            5
        );
        assert_eq!(record.to_value().unwrap()["verdict"], "INCONCLUSIVE");
        assert!(
            record.to_value().unwrap()["resolve"]["hint"]
                .as_str()
                .unwrap()
                .contains("finer pose step")
        );
    }

    #[test]
    fn behavior_sample_pass_with_missing_hash_is_inconclusive_record() {
        let mut geometry = hashed_geometry();
        geometry[0].sha256 = None;
        let record = sampled_gate_record(
            "holds",
            0.0,
            "failing sampled findings",
            sample_interval(0.0, 0.0),
            0.0,
            geometry,
            behavior_source(),
        );
        assert_eq!(record.verdict, Judged::Inconclusive);
        let value = record.to_value().unwrap();
        assert_eq!(value["verdict"], "INCONCLUSIVE");
        assert!(value["derived_from"]["geometry"][0]["sha256"].is_null());
    }

    #[test]
    fn behavior_sample_pass_without_requirement_source_is_inconclusive() {
        let record = sampled_gate_record(
            "holds",
            0.0,
            "failing sampled findings",
            sample_interval(0.0, 0.0),
            0.0,
            hashed_geometry(),
            None,
        );
        assert_eq!(record.verdict, Judged::Inconclusive);
        assert!(record.to_value().unwrap()["resolve"]["limit_source"].is_null());
    }

    #[test]
    fn invalid_distance_is_inconclusive() {
        let empty = BodyMesh::new(Mesh::default());
        for result in [mesh_distance(&empty, &empty), Ok(f64::INFINITY)] {
            let outcome =
                checked_measurement(result, || "moves: clearance for a <-> b at nominal".into())
                    .unwrap_err();
            assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 5);
            assert!(
                outcome.lines[0]
                    .starts_with("INCONCLUSIVE moves: clearance for a <-> b at nominal")
            );
        }
    }

    #[test]
    fn failed_boolean_is_inconclusive_even_with_measurable_surfaces() {
        let surface = BodyMesh::new(Mesh {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            faces: vec![[0, 1, 2]],
        });
        assert_eq!(mesh_distance(&surface, &surface), Ok(0.0));
        let result =
            boolean::intersection(&surface.mesh, &surface.mesh).map(|mesh| mesh.metrics().volume);
        let outcome =
            checked_measurement(result, || "moves: overlap at nominal".into()).unwrap_err();
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 5);
        assert!(outcome.lines[0].starts_with("INCONCLUSIVE moves: overlap at nominal"));
    }

    #[test]
    fn derived_joint_overlap_must_be_nonnegative_number_and_justified_above_default() {
        let valid = temp_file(
            r#"{"bodies":{"a":{"render":[{}]},"b":{"render":[{}]}},"joints":[{"a":"a","b":"b","max_gap":0.2,"max_overlap_mm3":1,"derivation":"measured fit"}]}"#,
        );
        assert!(read_behavior(&valid).is_ok());
        let _ = fs::remove_file(valid);
        for bad in [
            r#"{"bodies":{"a":{"render":[{}]},"b":{"render":[{}]}},"joints":[{"a":"a","b":"b","max_gap":0.2,"max_overlap_mm3":-1}]}"#,
            r#"{"bodies":{"a":{"render":[{}]},"b":{"render":[{}]}},"joints":[{"a":"a","b":"b","max_gap":0.2,"max_overlap_mm3":1}]}"#,
        ] {
            let path = temp_file(bad);
            let result = read_behavior(&path);
            assert!(matches!(result, Err(ref o) if matches!(o.verdict, Verdict::Usage(_))));
            assert_eq!(EXIT_MAP.usage, 4);
            let _ = fs::remove_file(path);
        }
    }

    #[test]
    fn behavior_cache_dependency_key_tracks_include_and_rejects_missing_include() {
        let stamp = scad_core::unique_suffix();
        let dir = env::temp_dir().join(format!("scad-behavior-cache-{stamp}"));
        assert!(fs::create_dir_all(&dir).is_ok());
        let source = dir.join("assembly.scad");
        let library = dir.join("lib.scad");
        assert!(fs::write(&source, "include <lib.scad>\ncube(1);\n").is_ok());
        assert!(fs::write(&library, "cube(10);\n").is_ok());
        let mut renderer = Renderer::new(&dir, "assembly.scad".into(), vec![]).unwrap();
        let mut first = Sha256::new();
        assert!(renderer.dependency_hash(&source, &mut BTreeSet::new(), &mut first));
        assert!(fs::write(&library, "cube(5);\n").is_ok());
        let mut second = Sha256::new();
        assert!(renderer.dependency_hash(&source, &mut BTreeSet::new(), &mut second));
        assert_ne!(first.finalize(), second.finalize());
        assert!(fs::write(&source, "include /* text(\"ignored\") */ <lib.scad>\n").is_ok());
        for (contents, expected) in [
            ("cube(rands(min(9,10),20,1,42)[0]);", true),
            ("cube(rands(min(9,10),20,1)[0]);", false),
            ("cube(rands(10,20,1,seed_variable)[0]);", false),
            ("/* import(\"hidden.stl\"); */ cube(1);", true),
            (
                "echo(\"text(\\\"literal\\\"); include <unknown.scad>\");",
                true,
            ),
            ("textmetrics(\"live font\");", false),
            ("import /* external asset */ (\"mutable.stl\");", false),
        ] {
            fs::write(&library, contents).unwrap();
            assert_eq!(
                renderer.dependency_hash(&source, &mut BTreeSet::new(), &mut Sha256::new()),
                expected,
                "{contents}"
            );
        }
        assert!(fs::write(&source, "include <not-found.scad>\ncube(1);\n").is_ok());
        let mut missing = Sha256::new();
        assert!(!renderer.dependency_hash(&source, &mut BTreeSet::new(), &mut missing));
        drop(renderer);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn run_dir_names_never_repeat() {
        let names = (0..1000)
            .map(|_| super::run_dir_name())
            .collect::<BTreeSet<_>>();
        assert_eq!(
            names.len(),
            1000,
            "parallel workers would share and delete a run cache"
        );
    }
}
