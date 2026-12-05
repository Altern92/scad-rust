use scad_core::model::{ResolveError, resolve_name};
use scad_core::{Outcome, Verdict};
use scad_mesh::query::{QueryMesh, QueryPose};
use scad_mesh::sampling::sample_surface_seed_zero;
use scad_mesh::{Containment, Mesh, Point};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 0)],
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

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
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
    edges: &[(Value, Value)],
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
        if let Some(via) = via {
            info.push(format!(
                "INFO: contact_geometry, {left} and {right} are {gap:.1} mm apart, bridged by purchased {via} (behavior.json; the behavior gate measures those joints)"
            ));
        } else if gap > MAX_GAP_MM {
            failures.push(format!(
                "FAIL: contact_geometry, {left} and {right} are declared joined but are {gap:.1} mm apart (cap {MAX_GAP_MM:.1} mm) -- Hint: move the part onto its support or add the part that bridges the gap"
            ));
        }
    }
    if failures.is_empty() {
        info.push(format!(
            "PASS: contact_geometry, {measured} declared joint(s) touch within {MAX_GAP_MM:.1} mm or are bridged by modelled purchased parts (INFO lines)"
        ));
        Outcome::new(Verdict::Pass, info)
    } else {
        info.extend(failures);
        Outcome::new(Verdict::Fail, info)
    }
}

pub fn run(project: &Path, geometry: Option<&Path>) -> Outcome {
    run_with_assets(project, geometry, None)
}

pub(crate) fn run_with_assets(
    project: &Path,
    geometry: Option<&Path>,
    assets: Option<&mut crate::mesh_assets::MeshAssets>,
) -> Outcome {
    let mut built = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(project.join("build")) {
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
        return contact_geometry(&edges, positioned, behavior.as_ref(), assets);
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
    let missing: Vec<_> = parts
        .iter()
        .filter(|p| !joined.contains(*p) && !excused.contains(*p))
        .cloned()
        .collect();
    let retained: BTreeSet<_> = holders.iter().flat_map(hits).collect();
    let unretained: Vec<_> = parts
        .iter()
        .filter(|p| !retained.contains(*p) && !ret_excused.contains(*p))
        .cloned()
        .collect();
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
    Outcome::new(Verdict::Pass, lines)
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}

#[cfg(test)]
mod tests {
    use super::run;
    use scad_core::Verdict;
    use std::fs;
    use std::path::{Path, PathBuf};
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
        assert_eq!(o.verdict, Verdict::Pass);
        assert!(o.lines[0].contains("each have a joint"));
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
