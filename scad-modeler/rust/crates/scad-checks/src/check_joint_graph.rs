use scad_core::model::{ResolveError, resolve_name};
use scad_core::{Outcome, Verdict};
use scad_mesh::query::{QueryMesh, QueryPose};
use scad_mesh::sampling::sample_surface_seed_zero;
use scad_mesh::{Containment, Mesh, Point};
use serde_json::Value;
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 0), ("record-inconclusive", 5)],
};

fn json(path: &Path) -> Result<Option<Value>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| e.to_string())
}

fn part_files(project: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(project.join("parts")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "scad") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn positioned_files(project: &Path) -> Vec<PathBuf> {
    fs::read_dir(project.join("build/positioned"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "stl"))
        .collect()
}

fn basestem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn string_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

fn expected_interference(declaration: &Value) -> (f64, f64) {
    let values = key(declaration, "expected_interference_mm").and_then(Value::as_array);
    (
        values
            .and_then(|values| values.first())
            .and_then(|v| scad_core::num::finite(v, "expected_interference_mm").ok())
            .unwrap_or(0.0),
        values
            .and_then(|values| values.get(1))
            .and_then(|v| scad_core::num::finite(v, "expected_interference_mm").ok())
            .unwrap_or(0.0),
    )
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(_) => scad_core::num::produced(v).is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn array(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn key<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.as_object().and_then(|o| o.get(k))
}

/// Declared (a, b) edges; the first `usize` of them come from joints.json contacts.
type Edges = Vec<(Value, Value)>;

fn edges_and_holders(
    joints: &Value,
    attachments: &Value,
) -> (Edges, Vec<Value>, Vec<Value>, usize) {
    let contacts = if joints.is_object() {
        array(key(joints, "contacts"))
    } else {
        array(Some(joints))
    };
    let mut edges = Vec::new();
    let mut singles = Vec::new();
    let mut holders = Vec::new();
    for contact in contacts {
        if let Some(pair) = key(contact, "pair")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 2)
        {
            edges.push((pair[0].clone(), pair[1].clone()));
        }
    }
    let contact_edges = edges.len();
    for attachment in array(Some(attachments)) {
        if !attachment.is_object() {
            continue;
        }
        let Some(part) = key(attachment, "part").filter(|v| truthy(v)) else {
            continue;
        };
        let name = key(attachment, "name")
            .map(string_value)
            .unwrap_or_default();
        if name.starts_with('_') {
            continue;
        }
        if let Some(to) = key(attachment, "to").filter(|v| truthy(v)) {
            edges.push((part.clone(), to.clone()));
        } else {
            singles.push(part.clone());
        }
        holders.push(part.clone());
    }
    (edges, singles, holders, contact_edges)
}

const MAX_GAP_MM: f64 = 1.0;
const CONTACT_MESH_DEVIATION_MM: f64 = 0.005;

fn length(vector: Point) -> f64 {
    vector
        .iter()
        .map(|coordinate| coordinate * coordinate)
        .sum::<f64>()
        .sqrt()
}

fn mesh_gap(
    left: &Mesh,
    left_path: &Path,
    right: &Mesh,
    right_path: &Path,
    assets: Option<&crate::mesh_assets::MeshAssets>,
) -> Result<f64, String> {
    let [a_min, a_max] = left.metrics().bounds.ok_or("empty positioned mesh")?;
    let [b_min, b_max] = right.metrics().bounds.ok_or("empty positioned mesh")?;
    let bounds_gap = length(std::array::from_fn(|i| {
        (a_min[i].max(b_min[i]) - a_max[i].min(b_max[i])).max(0.0)
    }));
    if bounds_gap > MAX_GAP_MM {
        return Ok(bounds_gap);
    }
    let mut best = f64::INFINITY;
    for (source, target, target_path) in [(left, right, right_path), (right, left, left_path)] {
        let query = if let Some(assets) = assets {
            assets
                .query(target_path, target)
                .map_err(|error| error.to_string())?
        } else {
            std::rc::Rc::new(QueryMesh::new(target).map_err(|error| error.to_string())?)
        };
        let containment = if target.topology().is_watertight {
            Containment::new(target)
        } else {
            None
        };
        let samples = source
            .vertices
            .iter()
            .copied()
            .chain(sample_surface_seed_zero(source, 4000));
        for point in samples {
            if containment
                .as_ref()
                .is_some_and(|mesh| mesh.contains(point))
            {
                return Ok(0.0);
            }
            if let Some(projection) = query
                .closest_point(&QueryPose::IDENTITY, point, false, None)
                .map_err(|error| error.to_string())?
            {
                best = best.min(length(std::array::from_fn(|i| {
                    point[i] - projection.point[i]
                })));
                if best == 0.0 {
                    return Ok(best);
                }
            }
        }
    }
    Ok(best)
}

#[derive(Default)]
struct PurchasedBridges {
    adjacency: BTreeMap<String, BTreeSet<String>>,
    printed: BTreeSet<String>,
}

impl PurchasedBridges {
    fn new(positioned: &BTreeMap<String, PathBuf>, behavior: Option<&Value>) -> Self {
        let mut bridges = Self {
            printed: positioned.keys().cloned().collect(),
            ..Self::default()
        };
        let Some(behavior) = behavior else {
            return bridges;
        };
        for joint in array(key(behavior, "joints")) {
            let name = |field| {
                key(joint, field)
                    .map(string_value)
                    .unwrap_or_default()
                    .to_lowercase()
            };
            let (left, right) = (name("a"), name("b"));
            bridges
                .adjacency
                .entry(left.clone())
                .or_default()
                .insert(right.clone());
            bridges.adjacency.entry(right).or_default().insert(left);
        }
        if let Some(bodies) = key(behavior, "bodies").and_then(Value::as_object) {
            for (name, body) in bodies {
                if array(key(body, "render")).iter().any(|render| {
                    key(render, "MODE")
                        .and_then(Value::as_str)
                        .is_some_and(|mode| matches!(mode.trim_matches('"'), "part" | "assembly"))
                }) {
                    bridges.printed.insert(name.to_lowercase());
                }
            }
        }
        bridges
    }

    fn between<'a>(&'a self, from: &'a str, to: &str) -> Option<String> {
        let mut seen = BTreeSet::from([from]);
        let mut queue = VecDeque::from([(from, Vec::new())]);
        while let Some((current, route)) = queue.pop_front() {
            for neighbor in self
                .adjacency
                .get(current)
                .into_iter()
                .flatten()
                .map(String::as_str)
            {
                if neighbor == to && current != from {
                    return Some(route.join(" -> "));
                }
                if !self.printed.contains(neighbor) && seen.insert(neighbor) {
                    let mut next = route.clone();
                    next.push(neighbor);
                    queue.push_back((neighbor, next));
                }
            }
        }
        None
    }
}

fn contact_geometry(
    project: &Path,
    edges: &[(Value, Value)],
    contacts: &[Value],
    positioned: &Path,
    behavior: Option<&Value>,
    mut assets: Option<&mut crate::mesh_assets::MeshAssets>,
) -> Outcome {
    let stls: BTreeMap<_, _> = fs::read_dir(positioned)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "stl"))
        .map(|path| (basestem(&path), path))
        .collect();
    let lowered: BTreeMap<_, _> = stls
        .iter()
        .map(|(name, path)| (name.to_lowercase(), path.clone()))
        .collect();
    let bridges = PurchasedBridges::new(&lowered, behavior);
    let mut seen = BTreeSet::new();
    let mut meshes: BTreeMap<String, std::rc::Rc<Mesh>> = BTreeMap::new();
    let mut info = Vec::new();
    let mut failures = Vec::new();
    let mut records = Vec::new();
    let mut readback_records = Vec::new();
    let mut readback_push_failed = false;
    let mut measured = 0;
    for (left, right) in edges {
        // Exact stem wins, else one case-insensitive match; an unknown name stays as written.
        let mut pair = [string_value(left), string_value(right)];
        for name in &mut pair {
            match resolve_name(stls.keys().map(String::as_str), name) {
                Ok(found) => *name = found.to_owned(),
                Err(ResolveError::Missing(_)) => {}
                Err(error) => return usage(format!("joints.json contacts: {error}")),
            }
        }
        pair.sort();
        if !seen.insert(pair.clone()) {
            continue;
        }
        let [left, right] = pair.each_ref().map(String::as_str);
        let gone: Vec<_> = [left, right]
            .into_iter()
            .filter(|name| !stls.contains_key(*name))
            .collect();
        if !gone.is_empty() {
            let dir = positioned.display();
            failures.push(format!(
                "FAIL: contact_geometry, {left} <-> {right}: no part named {} in {dir} -- a declaration must name a real part exactly. Hint: correct the name in joints.json to a part in {dir}",
                gone.join(", ")
            ));
            continue;
        }
        for name in [left, right] {
            if let std::collections::btree_map::Entry::Vacant(slot) = meshes.entry(name.to_owned())
            {
                let path = &stls[name];
                match if let Some(assets) = assets.as_deref_mut() {
                    assets.load(path)
                } else {
                    scad_mesh::load(path).map(std::rc::Rc::new)
                } {
                    Ok(mesh) => {
                        slot.insert(mesh);
                    }
                    Err(error) => return usage(format!("cannot load {}: {error}", path.display())),
                }
            }
        }
        let gap = match mesh_gap(
            &meshes[left],
            &stls[left],
            &meshes[right],
            &stls[right],
            assets.as_deref(),
        ) {
            Ok(gap) => gap,
            Err(error) => return usage(format!("cannot measure {left} <-> {right}: {error}")),
        };
        measured += 1;
        let via = (gap > MAX_GAP_MM)
            .then(|| bridges.between(&left.to_lowercase(), &right.to_lowercase()))
            .flatten();
        let bridged = via.is_some();
        if let Some(via) = via {
            info.push(format!(
                "INFO: contact_geometry, {left} and {right} are {gap:.1} mm apart, bridged by purchased {via} (behavior.json; the behavior gate measures those joints)"
            ));
        } else if gap > MAX_GAP_MM {
            failures.push(format!(
                "FAIL: contact_geometry, {left} and {right} are declared joined but are {gap:.1} mm apart (cap {MAX_GAP_MM:.1} mm) -- Hint: move the part onto its support or add the part that bridges the gap"
            ));
        }
        // The legacy contact geometry verdict is based on the sampled unsigned gap and must
        // remain unchanged. The record carries the signed triangle-mesh contact measurement.
        if let Some(declaration) = contacts.iter().find(|contact| {
            let Some(names) = key(contact, "pair").and_then(Value::as_array) else {
                return false;
            };
            names.len() == 2
                && ((string_value(&names[0]).eq_ignore_ascii_case(left)
                    && string_value(&names[1]).eq_ignore_ascii_case(right))
                    || (string_value(&names[0]).eq_ignore_ascii_case(right)
                        && string_value(&names[1]).eq_ignore_ascii_case(left)))
        }) {
            let a_path = &stls[left];
            let b_path = &stls[right];
            let a_query = match QueryMesh::new(&meshes[left]) {
                Ok(query) => query,
                Err(error) => return usage(format!("cannot query {}: {error}", a_path.display())),
            };
            let b_query = match QueryMesh::new(&meshes[right]) {
                Ok(query) => query,
                Err(error) => return usage(format!("cannot query {}: {error}", b_path.display())),
            };
            let query_distance = match scad_mesh::query::contact(
                &a_query,
                &QueryPose::IDENTITY,
                &b_query,
                &QueryPose::IDENTITY,
                MAX_GAP_MM,
            ) {
                Ok(Some(contact)) => contact.signed_distance,
                Ok(None) => gap,
                Err(error) => return usage(format!("cannot measure {left} <-> {right}: {error}")),
            };
            let overlap = (gap <= 1e-8)
                .then(|| scad_mesh::boolean::intersection(&meshes[left], &meshes[right]).ok())
                .flatten();
            let signed_distance = overlap
                .as_ref()
                .and_then(|intersection| {
                    crate::collisions::bounded_depth(
                        None,
                        Some(intersection),
                        &meshes[left],
                        &meshes[right],
                    )
                })
                .filter(|depth| *depth > 0.0)
                .map_or(query_distance, |depth| -depth);
            info.push(format!(
                "INFO: joint-contact, {left} <-> {right}: signed distance {signed_distance:.3} mm (negative = interference)"
            ));
            let (declared_lo, declared_hi) = expected_interference(declaration);
            let has_range = key(declaration, "expected_interference_mm").is_some();
            // The verdict is the existing contact rule (gap <= MAX_GAP_MM or bridged), so the record's limit is that
            // rule too; the declared interference window is context in `resolve`, not the pass/fail line.
            let limit = MAX_GAP_MM;
            let verdict = if gap <= MAX_GAP_MM || bridged {
                scad_core::record::Judged::Pass
            } else {
                scad_core::record::Judged::Fail
            };
            // STL coordinates are stored as f32. Carry the repository's empirical 0.005 mm
            // mesh deviation floor so rounded contact dimensions remain inside the interval.
            let resolution = CONTACT_MESH_DEVIATION_MM;
            let mut record = scad_core::record::Record::new(
                format!("joint-contact:{left}:{right}"),
                "joint-contact",
                env!("CARGO_PKG_VERSION"),
                verdict,
                scad_core::record::EvidenceClass::Measured,
            );
            record.derived_from.geometry = [a_path, b_path]
                .iter()
                .map(|path| scad_core::record::Geometry {
                    path: path.display().to_string(),
                    sha256: crate::validate::hash(path),
                    repaired: false,
                })
                .collect();
            record.derived_from.solver = Some("scad-mesh contact and distance queries".into());
            record.derived_from.requirement_source = Some(scad_core::record::Source {
                name: "joints.json".into(),
                sha256: crate::validate::hash(&project.join("joints.json")),
            });
            record.assumptions = vec!["rigid bodies".into(), "nominal mesh geometry".into()];
            let interval = scad_core::record::Interval {
                lo: signed_distance - resolution,
                hi: signed_distance + resolution,
                bound: scad_core::record::Bound::Empirical,
                basis: "empirical 0.005 mm mesh deviation floor".into(),
            };
            record.measured = Some(scad_core::record::Measured {
                value: signed_distance,
                unit: "mm".into(),
                uncertainty: Some(interval),
                limit,
                sense: scad_core::record::Sense::AtMost,
            });
            record.resolve = serde_json::json!({
                "declared_interference_range_mm": if has_range { serde_json::json!([declared_lo, declared_hi]) } else { Value::Null },
                "signed_distance_window_mm": if has_range { serde_json::json!([-declared_hi, -declared_lo]) } else { serde_json::json!([0.0, 0.0]) },
                "mesh_resolution_mm": resolution,
                "verdict_source": "existing contact_geometry result",
            });
            let record_count = records.len();
            if let Err(message) = scad_core::record::push(&record, &mut records)
                && record.verdict == scad_core::record::Judged::Pass
            {
                readback_push_failed |= !bridged;
                record.verdict = scad_core::record::Judged::Inconclusive;
                info.push(message);
                let _ = scad_core::record::push(&record, &mut records);
            }
            if !bridged
                && records.len() > record_count
                && let Some(serialized) = records.last()
            {
                readback_records.push(serialized.clone());
            }
        }
    }
    if failures.is_empty() {
        info.push(format!(
            "PASS: contact_geometry, {measured} declared joint(s) touch within {MAX_GAP_MM:.1} mm or are bridged by modelled purchased parts (INFO lines)"
        ));
        let input_verdict = if measured == 0 {
            Verdict::Done
        } else {
            judged_pass(measured)
        };
        let verdict = scad_core::record::apply_readback(
            input_verdict,
            &readback_records,
            readback_push_failed,
            "record-inconclusive",
        );
        let mut outcome = Outcome::new(verdict, info);
        outcome.json = Some(serde_json::json!({"records": records}));
        outcome
    } else {
        info.extend(failures);
        let mut outcome = Outcome::new(Verdict::Fail, info);
        outcome.json = Some(serde_json::json!({"records": records}));
        outcome
    }
}

pub fn run(project: &Path, geometry: Option<&Path>) -> Outcome {
    run_with_assets(project, &project.join("build"), geometry, None)
}

/// Compute the spatial Grübler–Kutzbach estimate from declared joint types.
/// Declared motion values are inputs only; no mesh-derived evidence is claimed.
fn kinematics(joints: &Value, parts: &[String]) -> (Value, Vec<String>, bool) {
    let contacts = array(key(joints, "contacts"));
    let mut parent: BTreeMap<String, String> =
        parts.iter().map(|p| (p.clone(), p.clone())).collect();
    fn root(parent: &mut BTreeMap<String, String>, n: &str) -> String {
        let p = parent.get(n).cloned().unwrap_or_else(|| n.to_owned());
        if p == n {
            return p;
        }
        let r = root(parent, &p);
        parent.insert(n.to_owned(), r.clone());
        r
    }
    let mut rows = Vec::new();
    let mut unknown = false;
    for c in contacts {
        let Some(pair) = key(c, "pair")
            .and_then(Value::as_array)
            .filter(|p| p.len() == 2)
        else {
            continue;
        };
        let a = string_value(&pair[0]);
        let b = string_value(&pair[1]);
        let ty = key(c, "joint_type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let dof = match ty.as_str() {
            "fixed" | "press_fit" | "glued" | "snap" => Some(0),
            "revolute" | "hinge" | "prismatic" => Some(1),
            "cylindrical" => Some(2),
            "ball" => Some(3),
            "planar" => Some(3),
            "gear_mesh" | "external_gear_mesh" | "internal_gear_mesh" => Some(6),
            _ => None,
        };
        // `touching` is a unilateral contact, not a joint: like an empty type it adds no constraint.
        if ty == "touching" {
            continue;
        }
        if dof.is_none() && !ty.is_empty() {
            unknown = true;
        }
        if parent.contains_key(&a) && parent.contains_key(&b) {
            let ra = root(&mut parent, &a);
            let rb = root(&mut parent, &b);
            parent.insert(ra, rb);
        }
        rows.push((a, b, ty, dof));
    }
    let mut drivers: BTreeMap<String, usize> = BTreeMap::new();
    for motion in array(key(joints, "motion")) {
        for d in array(key(motion, "drivers")) {
            if let Some(part) = key(d, "part").and_then(Value::as_str)
                && parent.contains_key(part)
            {
                let r = root(&mut parent, part);
                *drivers.entry(r).or_default() += 1;
            }
        }
    }
    let static_names: BTreeSet<String> = array(key(joints, "static"))
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let mut comps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in parts {
        let r = root(&mut parent, p);
        comps.entry(r).or_default().push(p.clone());
    }
    let mut findings = Vec::new();
    let mut output = Vec::new();
    for (r, members) in comps {
        let es: Vec<_> = rows
            .iter()
            .filter(|(a, _, _, _)| members.contains(a))
            .collect();
        if es.is_empty() {
            continue;
        }
        let mut fsum = 0i32;
        let mut unknown_here = false;
        let mut gear_couplings = 0i32;
        for (_, _, ty, f) in &es {
            if matches!(
                ty.as_str(),
                "gear_mesh" | "external_gear_mesh" | "internal_gear_mesh"
            ) {
                gear_couplings += 1;
            } else if let Some(f) = f {
                fsum += 6 - *f;
            } else if !ty.is_empty() {
                unknown_here = true;
                findings.push(format!("ADVISORY: kinematics, unknown joint type '{ty}' in {} -- mobility cannot be computed",members.join(", ")));
            }
        }
        let n = i32::try_from(members.len()).unwrap_or(i32::MAX);
        let m = 6 * (n - 1) - fsum - gear_couplings;
        let l = i32::try_from(es.len()).unwrap_or(i32::MAX) - n + 1;
        let d = i32::try_from(drivers.get(&r).copied().unwrap_or(0)).unwrap_or(i32::MAX);
        let grounded = members.iter().any(|p| static_names.contains(p))
            || key(joints, "frame")
                .and_then(Value::as_str)
                .is_some_and(|f| members.contains(&f.to_owned()));
        if !grounded {
            continue;
        } // Existing floating-part rule owns this case.
        let msg = if m < 0 {
            Some("statically indeterminate (over-constrained)".to_owned())
        } else if m > d {
            Some(format!("under-constrained: {} uncontrolled DOF", m - d))
        } else if m < d {
            Some("over-constrained or redundant drivers".to_owned())
        } else {
            None
        };
        if let Some(msg) = msg {
            findings.push(format!("ADVISORY: kinematics, {msg} (M={m}, drivers={d}, loops={l}) -- The Grübler estimate assumes generic geometry; parallel axes, coincident constraints, and paradoxical linkages can change actual mobility, so this mismatch is inconclusive without geometric analysis."));
        }
        output.push(serde_json::json!({"parts":members,"nodes":n,"edges":es.len(),"mobility":m,"loops":l,"drivers":d,"grounded":grounded,"unknown_joint_types":unknown_here}));
    }
    (serde_json::json!({"components":output}), findings, unknown)
}

/// `build` is the build directory whose STLs mark which declared parts are built.
pub(crate) fn run_with_assets(
    project: &Path,
    build: &Path,
    geometry: Option<&Path>,
    assets: Option<&mut crate::mesh_assets::MeshAssets>,
) -> Outcome {
    let mut built = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(build) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().is_some_and(|x| x == "stl") {
                built.insert(basestem(&p));
            }
        }
    }
    let no_joint = match scad_core::markers::marker(scad_core::markers::NO_JOINT, true) {
        Ok(r) => r,
        Err(e) => return usage(format!("could not compile marker: {e}")),
    };
    let no_retention = match scad_core::markers::marker(scad_core::markers::NO_RETENTION, true) {
        Ok(r) => r,
        Err(e) => return usage(format!("could not compile marker: {e}")),
    };
    let preview = match scad_core::markers::marker(scad_core::markers::PREVIEW_FILE, false) {
        Ok(r) => r,
        Err(e) => return usage(format!("could not compile marker: {e}")),
    };
    let library = match scad_core::markers::marker(scad_core::markers::LIBRARY_FILE, false) {
        Ok(r) => r,
        Err(e) => return usage(format!("could not compile marker: {e}")),
    };
    let mut parts = Vec::<String>::new();
    let mut excused = BTreeSet::new();
    let mut ret_excused = BTreeSet::new();
    for path in part_files(project) {
        let name = basestem(&path);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => return usage(format!("cannot read part {}: {e}", path.display())),
        };
        let src = String::from_utf8_lossy(&bytes);
        if preview.is_match(&src)
            || library.is_match(&src)
            || (!built.is_empty() && !built.contains(&name))
        {
            continue;
        }
        parts.push(name.clone());
        if no_joint.is_match(&src) {
            excused.insert(name.clone());
        }
        if no_joint.is_match(&src) || no_retention.is_match(&src) {
            ret_excused.insert(name);
        }
    }
    if parts.len() < 2 {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![format!(
                "SKIP: joints, {} printable part(s) -- a joint graph needs 2+",
                parts.len()
            )],
        );
    }
    let joints = match json(&project.join("joints.json")) {
        Ok(v) => v.unwrap_or(Value::Null),
        Err(e) => return usage(format!("cannot read joint declarations: {e}")),
    };
    let attachments = match json(&project.join("attachments.json")) {
        Ok(v) => v.unwrap_or(Value::Null),
        Err(e) => return usage(format!("cannot read joint declarations: {e}")),
    };
    let (edges, singles, holders, contact_edges) = edges_and_holders(&joints, &attachments);
    if let Some(positioned) = geometry.filter(|path| !path.as_os_str().is_empty()) {
        let behavior = json(&project.join("behavior.json")).ok().flatten();
        return contact_geometry(
            project,
            &edges,
            array(key(&joints, "contacts")),
            positioned,
            behavior.as_ref(),
            assets,
        );
    }
    // Every declared name resolves once to a printable part: exact, else one case-insensitive
    // match; case-only duplicates are a usage error. A joints.json contact must also name a
    // real part (printed or not: preview, library, unbuilt, positioned purchased parts); an
    // attachments.json name matching no printable part adds no edge, as before.
    let known: Vec<String> = part_files(project)
        .iter()
        .chain(&positioned_files(project))
        .map(|path| basestem(path))
        .chain(built.iter().cloned())
        .collect();
    let contact_names: BTreeSet<String> = edges[..contact_edges]
        .iter()
        .flat_map(|(x, y)| [string_value(x), string_value(y)])
        .collect();
    let mut resolved = BTreeMap::<String, Vec<String>>::new();
    for label in edges
        .iter()
        .flat_map(|(x, y)| [x, y])
        .chain(&singles)
        .chain(&holders)
    {
        let name = string_value(label);
        let hit = match resolve_name(parts.iter().map(String::as_str), &name) {
            Ok(part) => vec![part.to_owned()],
            Err(ResolveError::Missing(_)) if !contact_names.contains(&name) => Vec::new(),
            Err(ResolveError::Missing(_)) => {
                match resolve_name(known.iter().map(String::as_str), &name) {
                    Ok(_) => Vec::new(),
                    Err(error) => return usage(format!("joints.json contacts: {error}")),
                }
            }
            Err(error) => return usage(format!("joints.json/attachments.json: {error}")),
        };
        resolved.insert(name, hit);
    }
    let hits = |label: &Value| -> Vec<String> {
        resolved
            .get(&string_value(label))
            .cloned()
            .unwrap_or_default()
    };
    let mut joined = BTreeSet::new();
    let mut adj: BTreeMap<String, BTreeSet<String>> =
        parts.iter().map(|p| (p.clone(), BTreeSet::new())).collect();
    for (x, y) in &edges {
        let hx = hits(x);
        let hy = hits(y);
        for p in hx.iter().chain(hy.iter()) {
            joined.insert(p.clone());
        }
        for a in &hx {
            for b in &hy {
                if a != b {
                    if let Some(v) = adj.get_mut(a) {
                        v.insert(b.clone());
                    }
                    if let Some(v) = adj.get_mut(b) {
                        v.insert(a.clone());
                    }
                }
            }
        }
    }
    for value in &singles {
        for p in hits(value) {
            joined.insert(p);
        }
    }
    let mut joint_judged = 0usize;
    let mut missing = Vec::new();
    for part in &parts {
        if excused.contains(part) {
            continue;
        }
        joint_judged = joint_judged.saturating_add(1);
        if !joined.contains(part) {
            missing.push(part.clone());
        }
    }
    let retained: BTreeSet<_> = holders.iter().flat_map(hits).collect();
    let mut retention_judged = 0usize;
    let mut unretained = Vec::new();
    for part in &parts {
        if ret_excused.contains(part) {
            continue;
        }
        retention_judged = retention_judged.saturating_add(1);
        if !retained.contains(part) {
            unretained.push(part.clone());
        }
    }
    let mut seen = BTreeSet::new();
    let mut comps = Vec::<Vec<String>>::new();
    for p in &parts {
        if seen.contains(p) || excused.contains(p) {
            continue;
        }
        let mut stack = vec![p.clone()];
        let mut comp = Vec::new();
        while let Some(q) = stack.pop() {
            if !seen.insert(q.clone()) {
                continue;
            }
            comp.push(q.clone());
            if let Some(neighbors) = adj.get(&q) {
                stack.extend(neighbors.iter().cloned());
            }
        }
        comp.sort();
        comps.push(comp);
    }
    let mut lines = Vec::new();
    if comps.len() > 1 {
        lines.push(format!(
            "INFO: joint graph has {} separate groups: {}",
            comps.len(),
            comps
                .iter()
                .map(|c| c.join(", "))
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
    for p in &missing {
        lines.push(format!("FAIL: joints, parts/{p}.scad is joined to nothing -- add a joints.json contact or an attachments.json entry (\"part\"/\"to\"), or `// NO_JOINT: <reason>` -- Hint: declare it in joints.json"));
    }
    for p in &unretained {
        lines.push(format!("FAIL: retention, parts/{p}.scad: nothing declares what holds it -- a joints.json contact only says it touches. Add an attachments.json entry with \"part\": \"{p}\" (a material point check_attachment.py verifies) or `// NO_RETENTION: <reason>` -- Hint: declare it in attachments.json"));
    }
    if !missing.is_empty() || !unretained.is_empty() {
        return Outcome::new(Verdict::Fail, lines);
    }
    lines.push(format!("PASS: joints, {} part(s) each have a joint ({} excused by NO_JOINT) and a declared retention ({} by NO_JOINT/NO_RETENTION)",parts.len(),excused.len(),ret_excused.len()));
    let (data, findings, unknown) = kinematics(&joints, &parts);
    let mismatch = !findings.is_empty();
    lines.extend(findings);
    // The joints verdict stays the declaration-graph verdict; the Grübler estimate is advisory and its own record is
    // INCONCLUSIVE on any mismatch or unknown type (never PASS), so it cannot turn existing projects into exit 2.
    let judged_parts = joint_judged.saturating_add(retention_judged);
    let mut outcome = Outcome::new(
        if parts.is_empty() {
            Verdict::Done
        } else {
            judged_pass(judged_parts)
        },
        lines,
    );
    let mut result = serde_json::Map::new();
    result.insert("data".into(), serde_json::json!({"kinematics": data}));
    let mut record = scad_core::record::Record::new(
        "declared assembly kinematics",
        "joint-graph",
        env!("CARGO_PKG_VERSION"),
        if unknown || mismatch {
            scad_core::record::Judged::Inconclusive
        } else {
            scad_core::record::Judged::Pass
        },
        scad_core::record::EvidenceClass::Estimated,
    );
    record.derived_from.solver = Some("spatial Grübler–Kutzbach arithmetic".into());
    record.assumptions.push("joint types, static parts, and motion drivers are declared inputs; special geometry can change mobility".into());
    if let Ok(bytes) = fs::read(project.join("joints.json")) {
        record.derived_from.requirement_source = Some(scad_core::record::Source {
            name: "joints.json".into(),
            sha256: Some(format!("{:x}", sha2::Sha256::digest(bytes))),
        });
    }
    let mut records = Vec::new();
    if scad_core::record::push(&record, &mut records).is_ok() {
        result.insert("records".into(), serde_json::Value::Array(records));
    }
    outcome.json = Some(serde_json::Value::Object(result));
    outcome
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}

#[cfg(test)]
mod tests {
    use super::{EXIT_MAP, MAX_GAP_MM, kinematics, run};
    use scad_core::Verdict;
    use std::fs;
    use std::path::{Path, PathBuf};

    // #109 item 7: the built-part filter reads the build directory validate uses (BUILD_DIR), not
    // project/build, which is what the contact_geometry cache key hashes.
    #[test]
    fn built_parts_come_from_the_given_build_directory() {
        let root = std::env::temp_dir().join(format!(
            "joint-graph-build-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        let out = root.join("out");
        for dir in [root.join("parts"), root.join("build"), out.clone()] {
            fs::create_dir_all(dir).unwrap();
        }
        for part in ["a", "b"] {
            fs::write(root.join(format!("parts/{part}.scad")), "cube(1);\n").unwrap();
            fs::write(out.join(format!("{part}.stl")), "solid x\nendsolid x\n").unwrap();
        }
        // A stale default build folder holding only one part.
        fs::write(root.join("build/a.stl"), "solid x\nendsolid x\n").unwrap();
        let stale = super::run_with_assets(&root, &root.join("build"), None, None);
        assert!(matches!(stale.verdict, Verdict::NotApplicable(_)));
        let real = super::run_with_assets(&root, &out, None, None);
        assert!(
            !matches!(real.verdict, Verdict::NotApplicable(_)),
            "{:?} {:?}",
            real.verdict,
            real.lines
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn gear_coupling_gives_one_driven_mobility() {
        let value = serde_json::json!({"static":["frame"],"contacts":[{"pair":["frame","pinion"],"joint_type":"revolute"},{"pair":["frame","spur"],"joint_type":"revolute"},{"pair":["pinion","spur"],"joint_type":"gear_mesh"}],"motion":[{"drivers":[{"part":"pinion","type":"revolute"}]}]});
        let (data, findings, unknown) =
            kinematics(&value, &["frame".into(), "pinion".into(), "spur".into()]);
        assert_eq!(data["components"][0]["mobility"], 1);
        assert_eq!(data["components"][0]["drivers"], 1);
        assert!(findings.is_empty());
        assert!(!unknown);
    }
    #[test]
    fn four_bar_spatial_mismatch_is_inconclusive_with_caveat() {
        let value = serde_json::json!({"static":["a"],"contacts":[{"pair":["a","b"],"joint_type":"revolute"},{"pair":["b","c"],"joint_type":"revolute"},{"pair":["c","d"],"joint_type":"revolute"},{"pair":["d","a"],"joint_type":"revolute"}]});
        let (data, findings, _) =
            kinematics(&value, &["a".into(), "b".into(), "c".into(), "d".into()]);
        assert_eq!(data["components"][0]["mobility"], -2);
        assert_eq!(data["components"][0]["loops"], 1);
        assert!(
            findings
                .iter()
                .any(|f| f.contains("ADVISORY")
                    && f.contains("parallel axes, coincident constraints"))
        );
    }
    #[test]
    fn over_constrained_loop_and_redundant_drivers_are_flagged() {
        let parts: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        let four_bar = serde_json::json!({"static":["a"],"contacts":[{"pair":["a","b"],"joint_type":"revolute"},{"pair":["b","c"],"joint_type":"revolute"},{"pair":["c","d"],"joint_type":"revolute"},{"pair":["d","a"],"joint_type":"revolute"}]});
        let (_, findings, _) = kinematics(&four_bar, &parts);
        assert!(
            findings
                .iter()
                .any(|f| f.contains("statically indeterminate (over-constrained)")),
            "{findings:?}"
        );
        let two_drivers = serde_json::json!({"static":["box"],"contacts":[{"pair":["box","lid"],"joint_type":"hinge"}],"motion":[{"drivers":[{"part":"lid"},{"part":"lid"}]}]});
        let (data, findings, _) = kinematics(&two_drivers, &["box".into(), "lid".into()]);
        assert_eq!(data["components"][0]["mobility"], 1);
        assert_eq!(data["components"][0]["drivers"], 2);
        assert!(
            findings
                .iter()
                .any(|f| f.contains("over-constrained or redundant drivers")),
            "{findings:?}"
        );
        // Exactly constrained: one driver for one DOF is not flagged.
        let one_driver = serde_json::json!({"static":["box"],"contacts":[{"pair":["box","lid"],"joint_type":"hinge"}],"motion":[{"drivers":[{"part":"lid"}]}]});
        let (_, findings, _) = kinematics(&one_driver, &["box".into(), "lid".into()]);
        assert!(findings.is_empty(), "{findings:?}");
    }
    #[test]
    fn undriven_slider_is_under_constrained_and_unknown_never_passes() {
        let slider = serde_json::json!({"static":["base"],"contacts":[{"pair":["base","slider"],"joint_type":"prismatic"}]});
        let (_, findings, _) = kinematics(&slider, &["base".into(), "slider".into()]);
        assert!(
            findings
                .iter()
                .any(|f| f.contains("under-constrained: 1 uncontrolled DOF"))
        );
        let unknown = serde_json::json!({"static":["base"],"contacts":[{"pair":["base","slider"],"joint_type":"screw_mystery"}]});
        let (_, findings, has_unknown) = kinematics(&unknown, &["base".into(), "slider".into()]);
        assert!(has_unknown);
        assert!(
            findings
                .iter()
                .any(|f| f.contains("unknown joint type 'screw_mystery'"))
        );
        let hinge = serde_json::json!({"static":["box"],"contacts":[{"pair":["box","lid"],"joint_type":"hinge"},{"pair":["box","lid"],"joint_type":"touching"}],"motion":[{"drivers":[{"part":"lid"}]}]});
        let (data, findings, has_unknown) = kinematics(&hinge, &["box".into(), "lid".into()]);
        assert!(!has_unknown && findings.is_empty(), "{findings:?}");
        assert_eq!(data["components"][0]["mobility"], 1);
    }
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let n = scad_core::unique_suffix();
            let p =
                std::env::temp_dir().join(format!("scad-joint-graph-{}-{n}", std::process::id()));
            assert!(fs::create_dir_all(p.join("parts")).is_ok());
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_box_stl(path: &Path, x0: f64, x1: f64) {
        let mesh = scad_mesh::Mesh {
            vertices: vec![
                [x0, 0.0, 0.0],
                [x1, 0.0, 0.0],
                [x1, 1.0, 0.0],
                [x0, 1.0, 0.0],
                [x0, 0.0, 1.0],
                [x1, 0.0, 1.0],
                [x1, 1.0, 1.0],
                [x0, 1.0, 1.0],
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
        let mut file = fs::File::create(path).unwrap();
        scad_mesh::write_stl(&mut file, &mesh).unwrap();
    }

    fn geometry_project(a: (f64, f64), b: (f64, f64), joints: &str) -> Temp {
        let project = Temp::new();
        fs::write(project.path().join("parts/a.scad"), "cube(1);\n").unwrap();
        fs::write(project.path().join("parts/b.scad"), "cube(1);\n").unwrap();
        fs::write(project.path().join("joints.json"), joints).unwrap();
        let positioned = project.path().join("build/positioned");
        fs::create_dir_all(&positioned).unwrap();
        write_box_stl(&positioned.join("a.stl"), a.0, a.1);
        write_box_stl(&positioned.join("b.stl"), b.0, b.1);
        project
    }

    #[test]
    fn geometry_contact_records_measured_touching_pair() {
        let p = geometry_project(
            (0.0, 1.0),
            (1.0, 2.0),
            r#"{"contacts":[{"pair":["a","b"],"joint_type":"touching"}]}"#,
        );
        let outcome = run(p.path(), Some(&p.path().join("build/positioned")));
        assert!(outcome.verdict.is_pass());
        let record = &outcome.json.as_ref().unwrap()["records"][0];
        assert_eq!(record["check"], "joint-contact");
        assert_eq!(record["evidence_class"], "MEASURED");
        let source_sha = record["derived_from"]["requirement_source"]["sha256"].as_str();
        assert!(source_sha.is_some_and(|sha| {
            sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        }));
        assert_eq!(record["measured"]["value"], 0.0);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("signed distance 0.000 mm"))
        );
    }

    #[test]
    fn nested_variant_positioning_hashes_project_joints_file() {
        let p = geometry_project(
            (0.0, 1.0),
            (1.25, 2.25),
            r#"{"contacts":[{"pair":["a","b"],"joint_type":"touching"}]}"#,
        );
        let positioned = p.path().join("build/variants/001/positioned");
        fs::create_dir_all(&positioned).unwrap();
        write_box_stl(&positioned.join("a.stl"), 0.0, 1.0);
        write_box_stl(&positioned.join("b.stl"), 1.25, 2.25);
        let outcome = run(p.path(), Some(&positioned));
        assert!(outcome.verdict.is_pass());
        let json = outcome.json.unwrap();
        let sha = json["records"][0]["derived_from"]["requirement_source"]["sha256"]
            .as_str()
            .unwrap();
        assert_eq!(sha.len(), 64);
        assert!(sha.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn declared_contact_near_the_cap_downgrades_the_outcome_and_exit() {
        let p = geometry_project(
            (0.0, 1.0),
            (1.0 + MAX_GAP_MM - 0.001, 2.0 + MAX_GAP_MM - 0.001),
            r#"{"contacts":[{"pair":["a","b"],"joint_type":"touching"}]}"#,
        );
        let outcome = run(p.path(), Some(&p.path().join("build/positioned")));
        assert_eq!(
            outcome.verdict,
            Verdict::Inconclusive("record-inconclusive".into())
        );
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 5);
        assert_eq!(
            outcome.json.as_ref().unwrap()["records"][0]["verdict"],
            "INCONCLUSIVE"
        );
    }

    #[test]
    fn declared_bridged_contact_does_not_downgrade_the_outcome() {
        let p = geometry_project(
            (0.0, 1.0),
            (4.0, 5.0),
            r#"{"contacts":[{"pair":["a","b"],"joint_type":"touching"}]}"#,
        );
        fs::write(
            p.path().join("behavior.json"),
            r#"{"joints":[{"a":"a","b":"spacer"},{"a":"spacer","b":"b"}]}"#,
        )
        .unwrap();
        let outcome = run(p.path(), Some(&p.path().join("build/positioned")));
        assert!(outcome.verdict.is_pass());
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 0);
    }

    #[test]
    fn gear_reduction_contacts_emit_measured_records_without_openscad() {
        let project = Temp::new();
        fs::write(project.path().join("parts/pinion.scad"), "cube(1);\n").unwrap();
        fs::write(project.path().join("parts/spur.scad"), "cube(1);\n").unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../examples/gear_reduction/joints.json");
        fs::copy(fixture, project.path().join("joints.json")).unwrap();
        let positioned = project.path().join("build/positioned");
        fs::create_dir_all(&positioned).unwrap();
        write_box_stl(&positioned.join("pinion.stl"), 0.0, 1.0);
        write_box_stl(&positioned.join("spur.stl"), 1.25, 2.25);

        let outcome = run(project.path(), Some(&positioned));
        assert!(outcome.verdict.is_pass());
        let records = outcome.json.as_ref().unwrap()["records"]
            .as_array()
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["check"], "joint-contact");
        assert_eq!(records[0]["evidence_class"], "MEASURED");
        assert_eq!(records[0]["measured"]["value"], 0.25);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("signed distance 0.250 mm"))
        );
    }

    #[test]
    fn press_fit_records_negative_point_one_mm_interference() {
        let p = geometry_project(
            (0.0, 1.0),
            (0.9, 1.9),
            r#"{"contacts":[{"pair":["a","b"],"joint_type":"press_fit","expected_interference_mm":[0.05,0.15],"derivation":"test overlap"}]}"#,
        );
        let outcome = run(p.path(), Some(&p.path().join("build/positioned")));
        assert!(outcome.verdict.is_pass());
        let measured = &outcome.json.as_ref().unwrap()["records"][0]["measured"];
        assert!(
            (scad_core::num::produced(&measured["value"]).unwrap() + 0.1).abs() < 1e-5,
            "{measured}"
        );
        assert!(scad_core::num::produced(&measured["uncertainty"]["lo"]).unwrap() <= -0.1);
        assert!(scad_core::num::produced(&measured["uncertainty"]["hi"]).unwrap() >= -0.1);
    }

    #[test]
    fn record_limit_agrees_with_its_verdict_when_declared_window_differs() {
        // Declared gear-style interference 0.5–2.0 mm, but the parts sit 0.3 mm apart: the contact rule passes
        // (gap <= 1 mm), so value <= limit must hold on the PASS record.
        let p = geometry_project(
            (0.0, 1.0),
            (1.3, 2.3),
            r#"{"contacts":[{"pair":["a","b"],"joint_type":"gear_mesh","expected_interference_mm":[0.5,2.0],"derivation":"test"}]}"#,
        );
        let outcome = run(p.path(), Some(&p.path().join("build/positioned")));
        let record = &outcome.json.as_ref().unwrap()["records"][0];
        assert_eq!(record["verdict"], "PASS", "{record}");
        let value = scad_core::num::produced(&record["measured"]["value"]).unwrap();
        let limit = scad_core::num::produced(&record["measured"]["limit"]).unwrap();
        assert!(
            value <= limit,
            "PASS record violates its own limit: {value} > {limit}"
        );
        assert_eq!(
            record["resolve"]["declared_interference_range_mm"],
            serde_json::json!([0.5, 2.0])
        );
    }

    #[test]
    fn two_mm_gap_record_fails_exactly_when_geometry_check_fails() {
        let p = geometry_project(
            (0.0, 1.0),
            (3.0, 4.0),
            r#"{"contacts":[{"pair":["a","b"],"joint_type":"touching"}]}"#,
        );
        let outcome = run(p.path(), Some(&p.path().join("build/positioned")));
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.starts_with("FAIL: contact_geometry"))
        );
        assert_eq!(
            outcome.json.as_ref().unwrap()["records"][0]["verdict"],
            "FAIL"
        );
        assert_eq!(
            outcome.json.as_ref().unwrap()["records"][0]["measured"]["value"],
            2.0
        );
    }
    #[test]
    fn connected_and_retained_graph_passes() {
        let p = Temp::new();
        for n in ["a", "b"] {
            assert!(fs::write(p.path().join(format!("parts/{n}.scad")), "cube(1);\n").is_ok());
        }
        assert!(
            fs::write(
                p.path().join("joints.json"),
                r#"{"contacts":[{"pair":["a","b"]}]}"#
            )
            .is_ok()
        );
        assert!(
            fs::write(
                p.path().join("attachments.json"),
                r#"[{"part":"a","to":"b"},{"part":"b","to":"a"}]"#
            )
            .is_ok()
        );
        let o = run(p.path(), None);
        assert!(o.verdict.is_pass());
        assert!(o.lines[0].contains("each have a joint"));
    }
    #[test]
    fn connected_and_retained_graph_pins_both_part_judgements() {
        let p = Temp::new();
        for n in ["a", "b"] {
            fs::write(p.path().join(format!("parts/{n}.scad")), "cube(1);\n").unwrap();
        }
        fs::write(
            p.path().join("joints.json"),
            r#"{"contacts":[{"pair":["a","b"]}]}"#,
        )
        .unwrap();
        fs::write(
            p.path().join("attachments.json"),
            r#"[{"part":"a","to":"b"},{"part":"b","to":"a"}]"#,
        )
        .unwrap();
        let o = run(p.path(), None);
        assert_eq!(
            o.verdict,
            Verdict::Passed(scad_core::Checked::new(4).unwrap())
        ); // 2 parts for joints + 2 parts for retention
    }
    #[test]
    fn unjoined_and_unretained_parts_fail_both_gates() {
        let p = Temp::new();
        for n in ["a", "b"] {
            assert!(fs::write(p.path().join(format!("parts/{n}.scad")), "cube(1);\n").is_ok());
        }
        assert!(
            fs::write(
                p.path().join("joints.json"),
                r#"{"contacts":[{"pair":["a","b"]}]}"#
            )
            .is_ok()
        );
        assert!(fs::write(p.path().join("attachments.json"), "[]").is_ok());
        let o = run(p.path(), None);
        assert_eq!(o.verdict, Verdict::Fail);
        assert!(o.lines.iter().any(|l| l.starts_with("FAIL: retention")));
    }
    #[test]
    fn malformed_joint_declarations_return_usage() {
        let p = Temp::new();
        for n in ["a", "b"] {
            assert!(fs::write(p.path().join(format!("parts/{n}.scad")), "cube(1);\n").is_ok());
        }
        assert!(fs::write(p.path().join("joints.json"), "{").is_ok());
        let o = run(p.path(), None);
        assert!(
            matches!(o.verdict, Verdict::Usage(message) if message.starts_with("cannot read joint declarations"))
        );
        assert!(o.stderr_lines[0].contains("cannot read joint declarations"));
    }

    #[test]
    fn contact_naming_no_part_is_a_usage_error_not_a_joint() {
        let p = Temp::new();
        for n in ["a", "b"] {
            assert!(fs::write(p.path().join(format!("parts/{n}.scad")), "cube(1);\n").is_ok());
        }
        assert!(
            fs::write(
                p.path().join("joints.json"),
                r#"{"contacts":[{"pair":["a","ghost"]},{"pair":["B","ghost"]}]}"#
            )
            .is_ok()
        );
        assert!(
            fs::write(
                p.path().join("attachments.json"),
                r#"[{"part":"a"},{"part":"b"}]"#
            )
            .is_ok()
        );
        let o = run(p.path(), None);
        assert!(
            matches!(&o.verdict, Verdict::Usage(m) if m.contains("no part named 'ghost'")),
            "{o:?}"
        );
    }

    #[test]
    fn geometry_with_no_declared_edges_is_not_applicable() {
        let p = Temp::new();
        let o = run(p.path(), Some(Path::new("build/positioned")));
        assert_eq!(o.verdict, Verdict::NotApplicable("none".into()));
        assert!(o.lines.iter().any(|line| line.starts_with("SKIP")));
    }
}
