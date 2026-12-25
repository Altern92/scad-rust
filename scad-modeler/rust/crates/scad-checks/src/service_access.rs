//! Declared, straight-line maintenance tool access checks.
//!
//! Tool meshes are supplied in their engagement pose, in the same world frame as
//! `build/positioned`. Translation samples use the regular (uneroded) mesh queries.

use scad_core::record::{Bound, EvidenceClass, Interval, Judged, Measured, Record, Sense};
use scad_core::{Outcome, Verdict};
use scad_mesh::{
    Mesh,
    query::{QueryMesh, QueryPose, distance, intersects},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[
        ("service-access-unresolved", 5),
        ("unresolved-service-access", 5),
    ],
};

#[derive(Clone, Debug)]
struct PathDecl {
    id: String,
    direction: [f64; 3],
    length: f64,
    reverse: bool,
    actuation: Option<PathBuf>,
    actuation_over_approximation: bool,
}
#[derive(Clone, Debug)]
struct Item {
    id: String,
    part: String,
    removed: BTreeSet<String>,
    tools: Vec<PathBuf>,
    tip: Option<PathBuf>,
    paths: Vec<PathDecl>,
    clearance: f64,
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(
        Verdict::Usage(message.clone()),
        vec![format!("ERROR: {message}")],
    )
    .with_stderr(vec![format!("ERROR: {message}")])
}
fn degraded(message: impl Into<String>) -> Outcome {
    Outcome::new(
        Verdict::Inconclusive("service-access-unresolved".into()),
        vec![message.into()],
    )
}
fn vec3(v: &Value, label: &str) -> Result<[f64; 3], String> {
    let a = v
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| format!("{label} must have three numbers"))?;
    let mut out = [0.0; 3];
    for (i, x) in a.iter().enumerate() {
        out[i] = scad_core::num::finite(x, label)?;
    }
    let norm = out.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm <= 0.0 || !norm.is_finite() {
        return Err(format!("{label} must be non-zero"));
    }
    Ok(out.map(|x| x / norm))
}
fn rel_path(root: &Path, v: &Value, label: &str) -> Result<PathBuf, String> {
    let s = v
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{label} must name a mesh"))?;
    let p = PathBuf::from(s);
    Ok(if p.is_absolute() { p } else { root.join(p) })
}
fn parse(path: &Path, root: &Path) -> Result<Vec<Item>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let entries = doc
        .get("items")
        .and_then(Value::as_array)
        .ok_or("maintenance.json requires items[]")?;
    let mut items = Vec::new();
    let mut ids = BTreeSet::new();
    for entry in entries {
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or("item requires id")?
            .to_owned();
        if !ids.insert(id.clone()) {
            return Err(format!("duplicate maintenance item id: {id}"));
        }
        let part = entry
            .get("part")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or("item requires part")?
            .to_owned();
        let removed = entry
            .get("service_state")
            .and_then(|v| v.get("removed_parts"))
            .and_then(Value::as_array)
            .ok_or("service_state.removed_parts must be an array")?
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or("removed_parts entries must be strings")
            })
            .collect::<Result<_, _>>()?;
        let tool = entry.get("tool").ok_or("item requires tool")?;
        let mut tools = vec![rel_path(
            root,
            tool.get("mesh").ok_or("tool.mesh required")?,
            "tool.mesh",
        )?];
        if let Some(hand) = tool.get("hand_envelope") {
            tools.push(rel_path(
                root,
                hand.get("mesh").unwrap_or(hand),
                "tool.hand_envelope",
            )?);
        }
        let tip = Some(rel_path(
            root,
            entry
                .get("allowed_contact")
                .and_then(|v| v.get("mesh"))
                .ok_or("allowed_contact.mesh required")?,
            "allowed_contact.mesh",
        )?);
        let clearance = entry
            .get("min_clearance_mm")
            .and_then(|v| scad_core::num::finite(v, "min_clearance_mm").ok())
            .filter(|x| x.is_finite() && *x >= 0.0)
            .ok_or("min_clearance_mm must be finite and nonnegative")?;
        let paths_json = entry
            .get("paths")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
            .ok_or("item requires paths[]")?;
        let mut paths = Vec::new();
        for (index, p) in paths_json.iter().enumerate() {
            let approach = p.get("approach").ok_or("path requires approach")?;
            let direction = vec3(
                approach
                    .get("direction")
                    .ok_or("approach.direction required")?,
                "approach.direction",
            )?;
            let length = approach
                .get("length_mm")
                .and_then(|v| scad_core::num::finite(v, "approach.length_mm").ok())
                .filter(|x| x.is_finite() && *x >= 0.0)
                .ok_or("approach.length_mm must be finite and nonnegative")?;
            let reverse = p
                .get("withdrawal")
                .and_then(|v| v.get("reverse_approach"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let actuation = p
                .get("actuation")
                .and_then(|v| v.get("mesh"))
                .map(|v| rel_path(root, v, "actuation.mesh"))
                .transpose()?;
            let actuation_over_approximation = p
                .get("actuation")
                .and_then(|v| v.get("over_approximation"))
                .map(|v| {
                    v.as_bool()
                        .ok_or("actuation.over_approximation must be boolean")
                })
                .transpose()?
                .unwrap_or(false);
            paths.push(PathDecl {
                id: p
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("path-{}", index + 1)),
                direction,
                length,
                reverse,
                actuation,
                actuation_over_approximation,
            });
        }
        items.push(Item {
            id,
            part,
            removed,
            tools,
            tip,
            paths,
            clearance,
        });
    }
    Ok(items)
}
fn translated(direction: [f64; 3], offset: f64) -> QueryPose {
    QueryPose::translation(
        direction[0] * offset,
        direction[1] * offset,
        direction[2] * offset,
    )
}
fn hash(path: &Path) -> Option<String> {
    crate::validate::hash(path)
}

#[derive(Debug)]
struct Sweep {
    verdict: Judged,
    min_clearance: f64,
    /// Smallest proven lower bound over the certified intervals (infinite when nothing was in reach).
    certified: f64,
    witness: Option<(String, f64)>,
}

/// Recursively subdivide intervals until their Lipschitz lower bound certifies clearance,
/// an actual mesh intersection proves blockage, or the shared time budget expires.
#[allow(clippy::too_many_arguments)]
fn sweep(
    tool: &QueryMesh,
    obstacles: &[(String, &QueryMesh)],
    direction: [f64; 3],
    length: f64,
    limit: f64,
    eps: f64,
    step: f64,
    started: Instant,
    budget: f64,
) -> Sweep {
    let mut min_clearance = f64::INFINITY;
    let mut certified = f64::INFINITY;
    let mut unresolved = false;
    let mut witness = None;
    let mut todo = vec![(0.0, length)];
    while let Some((a, b)) = todo.pop() {
        if started.elapsed().as_secs_f64() > budget {
            unresolved = true;
            break;
        }
        let mid = (a + b) * 0.5;
        let mut endpoint_min = f64::INFINITY;
        for offset in [a, mid, b] {
            let pose = translated(direction, offset);
            for (name, obstacle) in obstacles {
                let hit = match intersects(tool, &pose, obstacle, &QueryPose::IDENTITY) {
                    Ok(value) => value,
                    Err(_) => {
                        unresolved = true;
                        continue;
                    }
                };
                let d = match distance(tool, &pose, obstacle, &QueryPose::IDENTITY) {
                    Ok(value) => value,
                    Err(_) => {
                        unresolved = true;
                        continue;
                    }
                };
                min_clearance = min_clearance.min(d);
                endpoint_min = endpoint_min.min(d);
                if hit || d < limit {
                    witness = Some((name.clone(), offset));
                    return Sweep {
                        verdict: Judged::Fail,
                        min_clearance,
                        certified,
                        witness,
                    };
                }
            }
        }
        // The middle sample halves the maximum travel to a sampled pose.
        let bound = endpoint_min - (b - a) * 0.25 - eps;
        if bound >= limit {
            certified = certified.min(bound);
            continue;
        }
        if b - a <= step {
            unresolved = true;
            continue;
        }
        todo.push((mid, b));
        todo.push((a, mid));
    }
    let verdict = if unresolved {
        Judged::Inconclusive
    } else {
        Judged::Pass
    };
    Sweep {
        verdict,
        min_clearance,
        certified,
        witness,
    }
}

fn handle_proxy(tool: &Mesh, tip: &Mesh) -> Option<Mesh> {
    scad_mesh::boolean::difference(tool, tip).ok()
}

pub fn run(
    project: &Path,
    positioned: Option<&Path>,
    maintenance: Option<&Path>,
    step_mm: f64,
    eps_mm: f64,
    time_budget: f64,
) -> Outcome {
    let positioned = positioned
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project.join("build/positioned"));
    let declaration = maintenance
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project.join("maintenance.json"));
    if !declaration.is_file() {
        return Outcome::new(Verdict::NotApplicable("no-maintenance-declarations".into()), vec!["NOT APPLICABLE: maintenance.json is absent; the service-envelope table check is unchanged".into()]);
    }
    if !step_mm.is_finite()
        || step_mm <= 0.0
        || !eps_mm.is_finite()
        || eps_mm < 0.0
        || !time_budget.is_finite()
        || time_budget <= 0.0
    {
        return usage(
            "step, eps and time budget must be finite; step and budget positive, eps nonnegative",
        );
    }
    let items = match parse(&declaration, project) {
        Ok(v) => v,
        Err(e) => return usage(format!("{}: {e}", declaration.display())),
    };
    let stls: BTreeMap<String, PathBuf> = match fs::read_dir(&positioned) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "stl"))
            .filter_map(|p| {
                let name = p.file_stem()?.to_str()?.to_owned();
                Some((name, p))
            })
            .collect(),
        Err(e) => {
            return degraded(format!(
                "INCONCLUSIVE: cannot read positioned parts {}: {e}",
                positioned.display()
            ));
        }
    };
    let names: BTreeSet<_> = stls.keys().map(|s| s.to_lowercase()).collect();
    for item in &items {
        for name in std::iter::once(&item.part).chain(item.removed.iter()) {
            if !names.contains(&name.to_lowercase()) {
                return usage(format!(
                    "maintenance item {} names unknown positioned part {name}",
                    item.id
                ));
            }
        }
    }
    let started = Instant::now();
    let mut loaded = BTreeMap::<PathBuf, QueryMesh>::new();
    let mut item_verdicts = Vec::new();
    let mut records = Vec::new();
    let mut lines = Vec::new();
    if items.is_empty() {
        return usage("maintenance.json items must not be empty");
    }
    for item in &items {
        let mut obstacle_load_failed = false;
        let mut item_pass = false;
        let mut blocked_paths = 0usize;
        let removed_without_path = item.removed.iter().any(|removed| {
            !items.iter().any(|candidate| {
                candidate.part.eq_ignore_ascii_case(removed) && !candidate.paths.is_empty()
            })
        });
        if removed_without_path {
            lines.push(format!(
                "INCONCLUSIVE: {} removes a part without its own declared removal path",
                item.id
            ));
        }
        let mut tool_meshes = Vec::new();
        let mut main_tool_mesh: Option<Mesh> = None;
        for (index, path) in item.tools.iter().enumerate() {
            let mesh: Mesh = match scad_mesh::load(path) {
                Ok(m) => m,
                Err(e) => {
                    lines.push(format!(
                        "INCONCLUSIVE: {} tool mesh {}: {e}",
                        item.id,
                        path.display()
                    ));
                    continue;
                }
            };
            if index == 0 {
                main_tool_mesh = Some(mesh.clone());
            }
            match QueryMesh::new(&mesh) {
                Ok(q) => {
                    loaded.insert(path.clone(), q);
                    tool_meshes.push(path.clone());
                }
                Err(e) => {
                    lines.push(format!(
                        "INCONCLUSIVE: {} invalid tool mesh {}: {e}",
                        item.id,
                        path.display()
                    ));
                }
            }
        }
        let tip_mesh = if let Some(tip_path) = &item.tip {
            match scad_mesh::load(tip_path) {
                Ok(m) => match QueryMesh::new(&m) {
                    Ok(q) => {
                        loaded.insert(tip_path.clone(), q);
                        Some(m)
                    }
                    Err(e) => {
                        lines.push(format!(
                            "INCONCLUSIVE: {} invalid contact tip: {e}",
                            item.id
                        ));
                        None
                    }
                },
                Err(e) => {
                    lines.push(format!(
                        "INCONCLUSIVE: {} contact tip {}: {e}",
                        item.id,
                        tip_path.display()
                    ));
                    None
                }
            }
        } else {
            None
        };
        let contact_load_failed = tip_mesh.is_none();
        // Tool minus the declared contact tip: the only part of the tool that must keep clear of the target.
        let handle: Result<Option<QueryMesh>, ()> = match (&main_tool_mesh, &tip_mesh) {
            (Some(tool), Some(tip)) => match handle_proxy(tool, tip) {
                Some(mesh) if mesh.faces.is_empty() => Ok(None),
                Some(mesh) => QueryMesh::new(&mesh).map(Some).map_err(|_| ()),
                None => Err(()),
            },
            _ => Err(()),
        };
        for path in item.paths.iter().filter_map(|p| p.actuation.as_ref()) {
            if loaded.contains_key(path) {
                continue;
            }
            match scad_mesh::load(path) {
                Ok(mesh) => match QueryMesh::new(&mesh) {
                    Ok(query) => {
                        loaded.insert(path.clone(), query);
                    }
                    Err(e) => {
                        lines.push(format!(
                            "INCONCLUSIVE: {} actuation mesh {}: {e}",
                            item.id,
                            path.display()
                        ));
                    }
                },
                Err(e) => {
                    lines.push(format!(
                        "INCONCLUSIVE: {} actuation mesh {}: {e}",
                        item.id,
                        path.display()
                    ));
                }
            }
        }
        let mut obstacle_paths = Vec::new();
        for (name, path) in &stls {
            if item.removed.iter().any(|r| r.eq_ignore_ascii_case(name)) {
                continue;
            }
            match scad_mesh::load(path) {
                Ok(m) => match QueryMesh::new(&m) {
                    Ok(q) => {
                        loaded.insert(path.clone(), q);
                        obstacle_paths.push((name.clone(), path.clone()));
                    }
                    Err(e) => {
                        obstacle_load_failed = true;
                        lines.push(format!("INCONCLUSIVE: obstacle {name}: {e}"));
                    }
                },
                Err(e) => {
                    obstacle_load_failed = true;
                    lines.push(format!("INCONCLUSIVE: obstacle {name}: {e}"));
                }
            }
        }
        for path in &item.paths {
            let mut phase_verdict = Judged::Pass;
            let mut min_clearance = f64::INFINITY;
            let mut certified = f64::INFINITY;
            let mut block = None;
            let mut phase = "approach";
            let direction = if path.reverse {
                path.direction.map(|x| -x)
            } else {
                path.direction
            };
            let obstacles: Vec<_> = obstacle_paths
                .iter()
                .filter_map(|(name, p)| loaded.get(p).map(|q| (name.clone(), q)))
                .collect();
            if contact_load_failed
                || obstacles.is_empty()
                || obstacle_load_failed
                || tool_meshes.len() != item.tools.len()
                || tool_meshes.is_empty()
            {
                phase_verdict = Judged::Inconclusive;
            }
            if handle.is_err() {
                phase_verdict = Judged::Inconclusive;
            }
            if let (Some(full), Some(tip)) = (
                loaded.get(&item.tools[0]),
                item.tip.as_ref().and_then(|p| loaded.get(p)),
            ) && let Some((target_name, target)) = obstacles
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(&item.part))
            {
                let full_hit = intersects(full, &QueryPose::IDENTITY, target, &QueryPose::IDENTITY)
                    .unwrap_or(false);
                let tip_hit = intersects(tip, &QueryPose::IDENTITY, target, &QueryPose::IDENTITY)
                    .unwrap_or(false);
                let handle_hit = match &handle {
                    Ok(Some(h)) => {
                        match intersects(h, &QueryPose::IDENTITY, target, &QueryPose::IDENTITY) {
                            Ok(value) => value,
                            Err(_) => {
                                phase_verdict = Judged::Inconclusive;
                                false
                            }
                        }
                    }
                    _ => false,
                };
                if full_hit && (!tip_hit || handle_hit) {
                    phase_verdict = Judged::Fail;
                    block = Some((target_name.clone(), 0.0));
                }
            }
            for hand_path in item.tools.iter().skip(1) {
                if let Some(hand) = loaded.get(hand_path)
                    && let Some((name, _)) = obstacles.iter().find(|(name, target)| {
                        name.eq_ignore_ascii_case(&item.part)
                            && intersects(hand, &QueryPose::IDENTITY, target, &QueryPose::IDENTITY)
                                .unwrap_or(false)
                    })
                {
                    phase_verdict = Judged::Fail;
                    block = Some((name.clone(), 0.0));
                    break;
                }
            }
            let (target_only, others): (Vec<_>, Vec<_>) = obstacles
                .iter()
                .cloned()
                .partition(|(name, _)| name.eq_ignore_ascii_case(&item.part));
            // Full tool vs every other part; tip-less handle vs the target; hand envelope vs everything.
            let mut jobs: Vec<(&QueryMesh, &[(String, &QueryMesh)])> = Vec::new();
            if let Some(full) = loaded.get(&item.tools[0]) {
                jobs.push((full, &others));
            }
            if let Ok(Some(h)) = &handle {
                jobs.push((h, &target_only));
            }
            for hand_path in item.tools.iter().skip(1) {
                if let Some(hand) = loaded.get(hand_path) {
                    jobs.push((hand, &obstacles));
                }
            }
            for (tool, against) in jobs {
                if phase_verdict == Judged::Fail {
                    break;
                }
                let result = sweep(
                    tool,
                    against,
                    direction,
                    path.length,
                    item.clearance,
                    eps_mm,
                    step_mm,
                    started,
                    time_budget,
                );
                min_clearance = min_clearance.min(result.min_clearance);
                certified = certified.min(result.certified);
                if result.verdict == Judged::Fail {
                    phase_verdict = Judged::Fail;
                    block = result.witness;
                    break;
                }
                if result.verdict != Judged::Pass {
                    phase_verdict = Judged::Inconclusive;
                }
            }
            if phase_verdict == Judged::Pass
                && let Some(actuation_path) = &path.actuation
            {
                phase = "actuation";
                let act = loaded.get(actuation_path);
                if let Some(act) = act {
                    for (name, obstacle) in &obstacles {
                        let hit = match intersects(
                            act,
                            &QueryPose::IDENTITY,
                            obstacle,
                            &QueryPose::IDENTITY,
                        ) {
                            Ok(v) => v,
                            Err(_) => {
                                phase_verdict = Judged::Inconclusive;
                                continue;
                            }
                        };
                        let d = match distance(
                            act,
                            &QueryPose::IDENTITY,
                            obstacle,
                            &QueryPose::IDENTITY,
                        ) {
                            Ok(v) => v,
                            Err(_) => {
                                phase_verdict = Judged::Inconclusive;
                                continue;
                            }
                        };
                        min_clearance = min_clearance.min(d);
                        certified = certified.min(d);
                        if hit || d < item.clearance {
                            phase_verdict = if path.actuation_over_approximation {
                                Judged::Inconclusive
                            } else {
                                Judged::Fail
                            };
                            block = Some((name.clone(), 0.0));
                            if phase_verdict == Judged::Fail {
                                break;
                            }
                        }
                    }
                } else {
                    phase_verdict = Judged::Inconclusive;
                }
            }
            if phase_verdict == Judged::Fail {
                blocked_paths += 1;
            }
            if !min_clearance.is_finite() || !certified.is_finite() {
                // Nothing within reach of any swept body: no distance was measured, so nothing is proven.
                if phase_verdict == Judged::Pass {
                    phase_verdict = Judged::Inconclusive;
                }
            }
            if !min_clearance.is_finite() {
                min_clearance = 0.0;
            }
            let mut judged = if phase_verdict == Judged::Pass {
                Judged::Pass
            } else if phase_verdict == Judged::Fail {
                Judged::Fail
            } else {
                Judged::Inconclusive
            };
            let mut record = Record::new(
                format!("service-access/{}/{}", item.id, path.id),
                "service-access",
                env!("CARGO_PKG_VERSION"),
                judged,
                if judged == Judged::Pass {
                    EvidenceClass::Bounded
                } else {
                    EvidenceClass::Measured
                },
            );
            let lower_bound = if judged == Judged::Pass {
                certified
            } else {
                min_clearance
            };
            record.measured = Some(Measured {
                value: lower_bound,
                unit: "mm".into(),
                uncertainty: Some(Interval {
                    lo: lower_bound,
                    hi: min_clearance,
                    bound: if judged == Judged::Pass {
                        Bound::Proven
                    } else {
                        Bound::Empirical
                    },
                    basis: "minimum triangle-mesh distance over sampled straight translation"
                        .into(),
                }),
                limit: item.clearance,
                sense: Sense::AtLeast,
            });
            record.resolve = json!({"phase":phase,"minimum_clearance_mm":lower_bound,"sampled_minimum_clearance_mm":min_clearance,"limit_mm":item.clearance,"sense":"at_least","blocker":block.as_ref().map(|(name,_)|name),"witness_offset_mm":block.as_ref().map(|(_,offset)|offset),"reverse_approach":path.reverse,"actuation_over_approximation":path.actuation_over_approximation,"subdivision_step_mm":step_mm,"eps_mm":eps_mm});
            record.derived_from.solver =
                Some("scad-mesh exact triangle distance and translation Lipschitz bound".into());
            record.derived_from.requirement_source = Some(scad_core::record::Source {
                name: declaration.display().to_string(),
                sha256: hash(&declaration),
            });
            record.derived_from.geometry = tool_meshes
                .iter()
                .map(|p| scad_core::record::Geometry {
                    path: p.display().to_string(),
                    sha256: hash(p),
                    repaired: false,
                })
                .chain(
                    obstacle_paths
                        .iter()
                        .map(|(_, p)| scad_core::record::Geometry {
                            path: p.display().to_string(),
                            sha256: hash(p),
                            repaired: false,
                        }),
                )
                .chain(item.tip.iter().map(|p| scad_core::record::Geometry {
                    path: p.display().to_string(),
                    sha256: hash(p),
                    repaired: false,
                }))
                .chain(path.actuation.iter().map(|p| scad_core::record::Geometry {
                    path: p.display().to_string(),
                    sha256: hash(p),
                    repaired: false,
                }))
                .collect();
            if judged == Judged::Pass {
                record.assumptions.push("Straight translation checked with a Lipschitz lower bound from exact triangle-mesh distance samples.".into());
            }
            let push_failed = scad_core::record::push(&record, &mut records).is_err();
            let source_downgraded = judged == Judged::Pass
                && record
                    .derived_from
                    .requirement_source
                    .as_ref()
                    .is_some_and(|source| source.sha256.as_deref().is_none_or(str::is_empty))
                && records
                    .last()
                    .is_some_and(|value| value["verdict"] == "INCONCLUSIVE");
            let mut record_push_failed = push_failed || source_downgraded;
            if record_push_failed && judged == Judged::Pass {
                record.verdict = Judged::Inconclusive;
                record.evidence_class = EvidenceClass::Measured;
                judged = Judged::Inconclusive;
                if !source_downgraded {
                    record_push_failed = scad_core::record::push(&record, &mut records).is_err();
                }
            }
            if record_push_failed {
                lines.push(format!(
                    "INCONCLUSIVE: service-access/{}/{} record lacks traceable evidence",
                    item.id, path.id
                ));
            }
            if judged == Judged::Pass && !record_push_failed {
                item_pass = true;
            }
            lines.push(match (&block, judged) {
                (Some((name, offset)), Judged::Fail) => format!(
                    "FAIL: {} path {} blocked by {name} during {phase} at offset {offset:.3} mm",
                    item.id, path.id
                ),
                (_, Judged::Pass) => format!(
                    "PASS: {} path {} certified clear (minimum sampled clearance {:.3} mm)",
                    item.id, path.id, min_clearance
                ),
                _ => format!(
                    "INCONCLUSIVE: {} path {} could not be bounded",
                    item.id, path.id
                ),
            });
        }
        item_verdicts.push(if item_pass && !removed_without_path {
            Judged::Pass
        } else if blocked_paths == item.paths.len() && !removed_without_path {
            Judged::Fail
        } else {
            Judged::Inconclusive
        });
    }
    let verdict = if item_verdicts.contains(&Judged::Fail) {
        Verdict::Fail
    } else if item_verdicts.contains(&Judged::Inconclusive) {
        Verdict::Inconclusive("unresolved-service-access".into())
    } else {
        judged_pass(item_verdicts.len())
    };
    let mut outcome = Outcome::new(verdict, lines);
    if outcome.json.is_none() {
        outcome.json = Some(json!({}));
    }
    if let Some(json) = outcome.json.as_mut() {
        json["records"] = Value::Array(records);
    }
    outcome
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn box_mesh(x0: f64, x1: f64, y0: f64, y1: f64, z0: f64, z1: f64) -> Mesh {
        let vertices = vec![
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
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
    fn fixture_root() -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("service-access-{}-{nonce}", std::process::id()));
        fs::create_dir_all(root.join("build/positioned")).unwrap();
        root
    }
    fn write_mesh(path: &Path, mesh: &Mesh) {
        scad_mesh::write_stl(&mut fs::File::create(path).unwrap(), mesh).unwrap();
    }
    fn write_declaration(root: &Path, items: Value) {
        fs::write(
            root.join("maintenance.json"),
            serde_json::to_vec(&json!({"items":items})).unwrap(),
        )
        .unwrap();
    }
    fn base_item(paths: Value) -> Value {
        json!({"id":"gear-service","part":"gear","service_state":{"removed_parts":[]},"tool":{"mesh":"tool.stl"},"allowed_contact":{"mesh":"tip.stl"},"paths":paths,"min_clearance_mm":0.1})
    }
    fn setup_target(root: &Path) {
        write_mesh(
            &root.join("tool.stl"),
            &box_mesh(0.0, 1.0, 0.0, 1.0, 0.0, 1.0),
        );
        write_mesh(
            &root.join("tip.stl"),
            &box_mesh(0.75, 1.0, 0.0, 1.0, 0.0, 1.0),
        );
        write_mesh(
            &root.join("build/positioned/gear.stl"),
            &box_mesh(1.0, 2.0, 4.0, 5.0, 0.0, 1.0),
        );
    }
    fn path(id: &str, direction: [f64; 3]) -> Value {
        json!({"id":id,"approach":{"direction":direction,"length_mm":1.0},"withdrawal":{"reverse_approach":false}})
    }
    #[test]
    fn declared_direction_rejects_zero_and_nonfinite() {
        assert!(vec3(&json!([0, 0, 0]), "direction").is_err());
        assert!(vec3(&json!([1.0, 0.0, 0.0]), "direction").is_ok());
        assert!(vec3(&json!(["NaN", 0, 1]), "direction").is_err());
    }

    #[test]
    fn unresolved_service_access_exit_is_inconclusive() {
        assert_eq!(
            EXIT_MAP.code_for(&Verdict::Inconclusive("unresolved-service-access".into())),
            5
        );
        assert_eq!(
            EXIT_MAP.code_for(&Verdict::Inconclusive("service-access-unresolved".into())),
            5
        );
    }
    #[test]
    fn absent_declarations_are_not_applicable_and_unknown_parts_are_usage_errors() {
        let root = fixture_root();
        let absent = run(&root, None, None, 0.4, 0.1, 2.0);
        assert_eq!(
            absent.verdict,
            Verdict::NotApplicable("no-maintenance-declarations".into())
        );
        setup_target(&root);
        let mut item = base_item(json!([path("access", [-1.0, 0.0, 0.0])]));
        item["part"] = json!("ghost");
        write_declaration(&root, json!([item]));
        let unknown = run(&root, None, None, 0.4, 0.1, 2.0);
        assert!(matches!(unknown.verdict, Verdict::Usage(_)));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn segment_clearance_uses_half_step_and_epsilon() {
        // Obstacle a constant 2.0 mm away while the tool slides 0.8 mm along y:
        // samples 0.4 mm apart -> bound 2.0 - 0.4/2 - 0.1 = 1.7 mm.
        let tool = QueryMesh::new(&box_mesh(0.0, 1.0, 0.0, 1.0, 0.0, 1.0)).unwrap();
        let wall = QueryMesh::new(&box_mesh(3.0, 4.0, -5.0, 5.0, 0.0, 1.0)).unwrap();
        let result = sweep(
            &tool,
            &[("wall".into(), &wall)],
            [0.0, 1.0, 0.0],
            0.8,
            1.0,
            0.1,
            0.4,
            Instant::now(),
            1.0,
        );
        assert_eq!(result.verdict, Judged::Pass);
        assert!((result.min_clearance - 2.0).abs() < 1e-9);
        assert!(
            (result.certified - 1.7).abs() < 1e-9,
            "{}",
            result.certified
        );
    }
    #[test]
    fn sampled_path_passes_only_when_the_continuous_bound_meets_clearance() {
        let tool = QueryMesh::new(&box_mesh(0.0, 1.0, 0.0, 1.0, 0.0, 1.0)).unwrap();
        let far_mesh = box_mesh(0.0, 1.0, 4.0, 5.0, 0.0, 1.0);
        let far = QueryMesh::new(&far_mesh).unwrap();
        let clear = sweep(
            &tool,
            &[("far".into(), &far)],
            [1.0, 0.0, 0.0],
            1.0,
            1.0,
            0.1,
            0.4,
            Instant::now(),
            1.0,
        );
        assert_eq!(clear.verdict, Judged::Pass);
        let near_mesh = box_mesh(1.5, 2.5, 0.0, 1.0, 0.0, 1.0);
        let near = QueryMesh::new(&near_mesh).unwrap();
        let blocked = sweep(
            &tool,
            &[("rib".into(), &near)],
            [1.0, 0.0, 0.0],
            1.0,
            0.1,
            0.1,
            0.4,
            Instant::now(),
            1.0,
        );
        assert_eq!(blocked.verdict, Judged::Fail);
        assert_eq!(blocked.witness.as_ref().map(|w| w.0.as_str()), Some("rib"));
    }
    #[test]
    fn end_to_end_clear_and_alternative_paths_emit_schema_valid_records() {
        let root = fixture_root();
        setup_target(&root);
        write_mesh(
            &root.join("build/positioned/rib.stl"),
            &box_mesh(1.5, 2.5, 0.0, 1.0, 0.0, 1.0),
        );
        write_declaration(
            &root,
            json!([base_item(json!([
                path("blocked", [1.0, 0.0, 0.0]),
                path("clear", [-1.0, 0.0, 0.0])
            ]))]),
        );
        let outcome = run(&root, None, None, 0.4, 0.1, 2.0);
        assert!(outcome.verdict.is_pass());
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("blocked by rib"))
        );
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("path clear certified"))
        );
        let records = outcome
            .json
            .as_ref()
            .and_then(|v| v["records"].as_array())
            .unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[1]["id"], "service-access/gear-service/clear");
        let source_sha = records[1]["derived_from"]["requirement_source"]["sha256"].as_str();
        assert!(source_sha.is_some_and(|sha| {
            sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        }));
        assert!(crate::records_schema_valid("check-service-access", records));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn two_clear_service_items_pin_two_judgements() {
        let root = fixture_root();
        setup_target(&root);
        let mut a = base_item(json!([path("access-a", [-1.0, 0.0, 0.0])]));
        let mut b = base_item(json!([path("access-b", [-1.0, 0.0, 0.0])]));
        a["id"] = json!("service-a");
        b["id"] = json!("service-b");
        write_declaration(&root, json!([a, b]));
        let outcome = run(&root, None, None, 0.4, 0.1, 2.0);
        assert_eq!(
            outcome.verdict,
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        ); // 2 service items
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn engaged_tip_touching_the_target_withdraws_clear_with_a_proven_bound() {
        // Real engagement: the tip face touches the target; only the tip may come that close.
        let root = fixture_root();
        setup_target(&root);
        write_mesh(
            &root.join("build/positioned/gear.stl"),
            &box_mesh(1.0, 2.0, 0.0, 1.0, 0.0, 1.0),
        );
        let mut item = base_item(json!([path("withdraw", [-1.0, 0.0, 0.0])]));
        item["paths"][0]["approach"]["length_mm"] = json!(3.0);
        write_declaration(&root, json!([item]));
        let outcome = run(&root, None, None, 0.4, 0.01, 2.0);
        assert!(outcome.verdict.is_pass(), "{:?}", outcome.lines);
        let record = &outcome.json.as_ref().unwrap()["records"][0];
        let value = scad_core::num::produced(&record["measured"]["value"]).unwrap();
        let sampled = scad_core::num::produced(&record["measured"]["uncertainty"]["hi"]).unwrap();
        // Handle (x 0..0.75) sits 0.25 mm from the target at engagement.
        assert!((0.1..=sampled).contains(&value), "{value} {sampled}");
        assert!((sampled - 0.25).abs() < 1e-9, "{sampled}");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn actuation_and_handle_overlap_fail_with_the_target_named() {
        let root = fixture_root();
        setup_target(&root);
        write_mesh(
            &root.join("actuation.stl"),
            &box_mesh(1.2, 1.8, 4.0, 5.0, 0.0, 1.0),
        );
        let mut item = base_item(json!([path("turn", [-1.0, 0.0, 0.0])]));
        item["paths"][0]["actuation"] = json!({"mesh":"actuation.stl"});
        write_declaration(&root, json!([item]));
        let outcome = run(&root, None, None, 0.4, 0.1, 2.0);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("blocked by gear during actuation"))
        );
        item["paths"][0]["actuation"]["over_approximation"] = json!(true);
        write_declaration(&root, json!([item.clone()]));
        let outcome = run(&root, None, None, 0.4, 0.1, 2.0);
        assert!(matches!(outcome.verdict, Verdict::Inconclusive(_)));
        // The target overlaps the handle while the declared tip region is elsewhere.
        write_mesh(
            &root.join("tool.stl"),
            &box_mesh(0.0, 2.0, 0.0, 1.0, 0.0, 1.0),
        );
        write_mesh(
            &root.join("build/positioned/gear.stl"),
            &box_mesh(0.9, 1.5, 0.0, 1.0, 0.0, 1.0),
        );
        write_mesh(
            &root.join("tip.stl"),
            &box_mesh(1.5, 2.0, 0.0, 1.0, 0.0, 1.0),
        );
        item["paths"][0]
            .as_object_mut()
            .unwrap()
            .remove("actuation");
        write_declaration(&root, json!([item]));
        let outcome = run(&root, None, None, 0.4, 0.1, 2.0);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("blocked by gear"))
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn removed_part_without_its_own_path_is_inconclusive() {
        let root = fixture_root();
        setup_target(&root);
        write_mesh(
            &root.join("build/positioned/cover.stl"),
            &box_mesh(3.0, 4.0, 0.0, 1.0, 0.0, 1.0),
        );
        let mut item = base_item(json!([path("access", [-1.0, 0.0, 0.0])]));
        item["service_state"]["removed_parts"] = json!(["cover"]);
        write_declaration(&root, json!([item]));
        let outcome = run(&root, None, None, 0.4, 0.1, 2.0);
        assert!(matches!(outcome.verdict, Verdict::Inconclusive(_)));
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("without its own declared removal path"))
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn definite_blocker_remains_fail_when_another_obstacle_is_unreadable() {
        let root = fixture_root();
        setup_target(&root);
        write_mesh(
            &root.join("build/positioned/rib.stl"),
            &box_mesh(1.5, 2.5, 0.0, 1.0, 0.0, 1.0),
        );
        fs::write(root.join("build/positioned/unreadable.stl"), b"not an STL").unwrap();
        write_declaration(
            &root,
            json!([base_item(json!([path("blocked", [1.0, 0.0, 0.0])]))]),
        );
        let outcome = run(&root, None, None, 0.4, 0.1, 2.0);
        assert_eq!(outcome.verdict, Verdict::Fail);
        let records = outcome.json.as_ref().unwrap()["records"]
            .as_array()
            .unwrap();
        assert_eq!(records[0]["verdict"], "FAIL");
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("blocked by rib"))
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn alternatives_allow_second_clear_path_but_blocked_plus_unknown_is_inconclusive() {
        fn item(paths: &[Judged]) -> Judged {
            if paths.contains(&Judged::Pass) {
                Judged::Pass
            } else if paths.iter().all(|v| *v == Judged::Fail) {
                Judged::Fail
            } else {
                Judged::Inconclusive
            }
        }
        assert_eq!(item(&[Judged::Fail, Judged::Pass]), Judged::Pass);
        assert_eq!(
            item(&[Judged::Fail, Judged::Inconclusive]),
            Judged::Inconclusive
        );
        assert_eq!(item(&[Judged::Fail, Judged::Fail]), Judged::Fail);
    }
    #[test]
    fn record_shape_is_schema_valid() {
        let mut record = Record::new(
            "service access",
            "service-access",
            env!("CARGO_PKG_VERSION"),
            Judged::Pass,
            EvidenceClass::Bounded,
        );
        record.measured = Some(Measured {
            value: 1.5,
            unit: "mm".into(),
            uncertainty: Some(Interval {
                lo: 1.2,
                hi: 1.5,
                bound: Bound::Proven,
                basis: "test bound".into(),
            }),
            limit: 1.0,
            sense: Sense::AtLeast,
        });
        record.derived_from.solver = Some("test mesh query".into());
        let mut records = Vec::new();
        scad_core::record::push(&record, &mut records).unwrap();
        assert!(crate::records_schema_valid(
            "check-service-access",
            &records
        ));
    }

    #[test]
    fn service_access_record_with_an_unhashed_requirement_cannot_pass() {
        let mut record = Record::new(
            "service access",
            "service-access",
            env!("CARGO_PKG_VERSION"),
            Judged::Pass,
            EvidenceClass::Bounded,
        );
        record.derived_from.requirement_source = Some(scad_core::record::Source {
            name: "service-access.json".into(),
            sha256: None,
        });
        let mut records = Vec::new();
        scad_core::record::push(&record, &mut records).unwrap();
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
    }
}
