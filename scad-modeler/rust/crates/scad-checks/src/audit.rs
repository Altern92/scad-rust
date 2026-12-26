//! Informational audit of measured feature candidates against project declarations.

use crate::scad_render::Scratch;
use scad_core::{ExitMap, Outcome, Verdict, components};
use scad_mesh::Point;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 0,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

const CLEARANCE: &[(f64, &str)] = &[(3.4, "M3"), (4.5, "M4"), (5.5, "M5"), (6.6, "M6")];
const TAP: &[(f64, &str)] = &[(2.5, "M3"), (3.3, "M4"), (4.2, "M5"), (5.0, "M6")];
const DIAMETER_TOL_MM: f64 = 0.2;
const SCENARIO_KINDS: &[&str] = &[
    "normal",
    "max_load",
    "min_temperature",
    "max_temperature",
    "emergency_stop",
    "jammed",
    "transport",
    "assembly",
    "maintenance",
];

#[derive(Clone)]
struct MeasuredFeature {
    part: String,
    kind: String,
    point: Point,
    axis: Point,
    diameter: f64,
    depth: f64,
}

#[derive(Clone)]
struct FastenerAxis {
    point: Point,
    axis: Point,
    diameter: f64,
}

fn read_json(path: &Path) -> Value {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null)
}

fn vec3(value: &Value) -> Option<Point> {
    scad_core::num::finite_array::<3>(value, "vector").ok()
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn bolt_size(diameter: f64) -> Option<(&'static str, &'static str)> {
    CLEARANCE
        .iter()
        .map(|(value, size)| (*value, *size, "clearance"))
        .chain(TAP.iter().map(|(value, size)| (*value, *size, "tap")))
        .find(|(value, _, _)| (diameter - value).abs() <= DIAMETER_TOL_MM)
        .map(|(_, size, fit)| (size, fit))
}

fn axes_match(point: Point, axis: Point, fastener: &FastenerAxis) -> bool {
    let axis_norm = dot(axis, axis).sqrt();
    let fast_norm = dot(fastener.axis, fastener.axis).sqrt();
    if axis_norm <= 1e-12 || fast_norm <= 1e-12 {
        return false;
    }
    let cosine = (dot(axis, fastener.axis) / (axis_norm * fast_norm))
        .abs()
        .clamp(0.0, 1.0);
    let angle = cosine.acos().to_degrees();
    let unit_axis = [
        axis[0] / axis_norm,
        axis[1] / axis_norm,
        axis[2] / axis_norm,
    ];
    let delta = sub(point, fastener.point);
    let perpendicular = sub(
        delta,
        [
            unit_axis[0] * dot(delta, unit_axis),
            unit_axis[1] * dot(delta, unit_axis),
            unit_axis[2] * dot(delta, unit_axis),
        ],
    );
    angle <= 2.0 && dot(perpendicular, perpendicular).sqrt() <= 0.2
}

fn fastener_axes(value: &Value) -> Vec<FastenerAxis> {
    value["fasteners"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|fastener| {
            Some(FastenerAxis {
                point: vec3(&fastener["start"])?,
                axis: vec3(&fastener["axis"])?,
                diameter: scad_core::num::finite(&fastener["d"], "d").ok()?,
            })
        })
        .collect()
}

fn fastener_diameter_matches(hole: f64, fastener_d: f64, size: &str, fit: &str) -> bool {
    if fit == "clearance" {
        // fasteners.json d is the nominal thread diameter; the kit table is the
        // catalogued ISO 273 medium-clearance bore for that designation.
        let expected = CLEARANCE
            .iter()
            .find(|(_, candidate)| *candidate == size)
            .map(|(d, _)| *d);
        expected.is_some_and(|expected| {
            (hole - expected).abs() <= DIAMETER_TOL_MM
                && (fastener_d - thread_diameter(size)).abs() <= 0.2
        })
    } else {
        let expected = TAP
            .iter()
            .find(|(_, candidate)| *candidate == size)
            .map(|(d, _)| *d);
        expected.is_some_and(|expected| {
            (hole - expected).abs() <= DIAMETER_TOL_MM
                && (fastener_d - thread_diameter(size)).abs() <= 0.2
        })
    }
}

fn thread_diameter(size: &str) -> f64 {
    match size {
        "M3" => 3.0,
        "M4" => 4.0,
        "M5" => 5.0,
        "M6" => 6.0,
        _ => f64::NAN,
    }
}

fn part_has_load_case(project: &Path, part: &str) -> bool {
    let matches_case = |case: &Value| {
        case["part"].as_str().is_some_and(|name| {
            Path::new(name)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| stem.eq_ignore_ascii_case(part))
        })
    };
    ["fea.json", "loads.json", "behavior.json"]
        .iter()
        .map(|name| read_json(&project.join(name)))
        .any(|value| {
            ["cases", "load_cases", "loads"]
                .iter()
                .filter_map(|key| value[key].as_array())
                .flatten()
                .any(matches_case)
        })
}

fn finding(kind: &str, part: &str, message: String, measured: Value) -> Value {
    json!({"kind":kind,"part":part,"message":message,"measured":measured})
}

fn audit_features(
    project: &Path,
    features: &[MeasuredFeature],
) -> (Vec<Value>, usize, usize, usize) {
    let fasteners = fastener_axes(&read_json(&project.join("fasteners.json")));
    let joints = read_json(&project.join("joints.json"));
    // A bore on its own part's motion axis is a declared shaft seat, not an undeclared bolt hole.
    let motion_drivers = joints["motion"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|motion| motion["drivers"].as_array().into_iter().flatten())
        .collect::<Vec<_>>();
    let driver_axes: Vec<(String, FastenerAxis)> = motion_drivers
        .iter()
        .copied()
        .filter_map(|driver| {
            Some((
                driver["part"].as_str()?.to_owned(),
                FastenerAxis {
                    point: vec3(&driver["origin"]).unwrap_or([0.0; 3]),
                    axis: vec3(&driver["axis"])?,
                    diameter: 0.0,
                },
            ))
        })
        .collect();
    let bearing_axes: Vec<(String, FastenerAxis)> = motion_drivers
        .into_iter()
        .filter(|driver| matches!(driver["type"].as_str(), Some("bearing" | "revolute")))
        .filter_map(|driver| {
            Some((
                driver["part"].as_str()?.to_owned(),
                FastenerAxis {
                    point: vec3(&driver["origin"]).unwrap_or([0.0; 3]),
                    axis: vec3(&driver["axis"])?,
                    diameter: 0.0,
                },
            ))
        })
        .collect();
    let bolt_holes = features
        .iter()
        .filter_map(|feature| {
            if feature.kind != "hole"
                || driver_axes.iter().any(|(part, axis)| {
                    *part == feature.part && axes_match(feature.point, feature.axis, axis)
                })
            {
                return None;
            }
            let (size, fit) = bolt_size(feature.diameter)?;
            Some((feature, size, fit))
        })
        .collect::<Vec<_>>();
    let mut matched = vec![false; bolt_holes.len()];
    for (index, (hole, size, fit)) in bolt_holes.iter().enumerate() {
        matched[index] = fasteners.iter().any(|fastener| {
            axes_match(hole.point, hole.axis, fastener)
                && fastener_diameter_matches(hole.diameter, fastener.diameter, size, fit)
        });
    }
    let mut findings = Vec::new();
    for seat in features
        .iter()
        .filter(|feature| feature.kind == "bearing_seat_candidate")
    {
        for bearing in components::matches_bearing_seat(seat.diameter, seat.depth) {
            let declared = bearing_axes
                .iter()
                .any(|(part, axis)| *part == seat.part && axes_match(seat.point, seat.axis, axis));
            if !declared {
                findings.push(finding(
                    "undeclared_bearing_joint",
                    &seat.part,
                    format!(
                        "bearing seat for {} in {} has no declared bearing joint",
                        bearing.id, seat.part
                    ),
                    json!({"bearing_id":bearing.id,"diameter_mm":seat.diameter,"depth_mm":seat.depth,"axis_point_mm":seat.point,"axis_direction":seat.axis}),
                ));
            }
        }
    }
    for (index, (hole, _, _)) in bolt_holes.iter().enumerate() {
        if !matched[index] {
            let message = format!(
                "hole Ø{:.1} at [{:.2}, {:.2}, {:.2}] in {} has no fasteners.json entry",
                hole.diameter, hole.point[0], hole.point[1], hole.point[2], hole.part
            );
            findings.push(finding(
                "undeclared_hole",
                &hole.part,
                message,
                json!({"diameter_mm":hole.diameter,"axis_point_mm":hole.point,"axis_direction":hole.axis}),
            ));
        }
    }
    for motion in joints["motion"].as_array().into_iter().flatten() {
        let drivers = motion["drivers"]
            .as_array()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        let id = motion["id"].as_str().unwrap_or("?");
        if !drivers.is_empty()
            && motion.get("range_deg").is_none()
            && motion.get("end_stops").is_none()
        {
            findings.push(finding(
                "motion_without_end_positions",
                "",
                format!("motion '{id}' has no end positions"),
                json!({}),
            ));
        }
        for driver in drivers {
            let part = driver["part"].as_str().unwrap_or("?");
            if !part_has_load_case(project, part) {
                findings.push(finding(
                    "driven_part_without_load_case",
                    part,
                    format!("driven part '{part}' has no load case"),
                    json!({}),
                ));
            }
        }
    }
    let count = bolt_holes.len();
    let declared = matched.iter().filter(|is_matched| **is_matched).count();
    (findings, count, declared, count - declared)
}

fn project_sources(project: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(project.join("parts"))
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("scad"))
        })
        .collect()
}

fn report(findings: Vec<Value>, bolt_count: usize, declared: usize, undeclared: usize) -> Outcome {
    let mut lines = vec![format!(
        "{bolt_count} bolt-size holes found, {declared} declared, {undeclared} undeclared"
    )];
    lines.extend(
        findings
            .iter()
            .filter_map(|finding| finding["message"].as_str())
            .map(|message| format!("UNVERIFIED: {message}")),
    );
    let mut outcome = Outcome::new(Verdict::Done, lines);
    outcome.json = Some(json!({"data":{"audit":findings}}));
    outcome
}

const FMEA_MODES: &[&str] = &[
    "shaft fracture",
    "gear jam",
    "bearing overload",
    "bolt loosening",
    "resonance",
    "overheating",
    "fatigue",
    "other",
];

fn fmea_verdict(names: &[&str], checks: &Value) -> (&'static str, Option<String>, Option<String>) {
    // A named failed check remains a failure even when another named check is administrative
    // or was not run. Missing/administrative coverage must never mask FAIL.
    if let Some(name) = names.iter().find(|name| {
        checks
            .get(**name)
            .and_then(|value| value["status"].as_str())
            == Some("FAIL")
    }) {
        return ("FAIL", Some((*name).to_owned()), None);
    }
    let names = names
        .iter()
        .copied()
        .filter(|name| !matches!(*name, "env" | "receipt" | "declarations" | "limits"))
        .collect::<Vec<_>>();
    let statuses = names
        .iter()
        .map(|name| {
            (
                *name,
                checks.get(*name).and_then(|value| value["status"].as_str()),
            )
        })
        .collect::<Vec<_>>();
    if let Some((name, _)) = statuses.iter().find(|(_, status)| *status == Some("FAIL")) {
        return ("FAIL", Some((*name).to_owned()), None);
    }
    if let Some((name, status)) = statuses.iter().find(|(_, status)| *status != Some("PASS")) {
        return (
            "UNVERIFIED",
            Some((*name).to_owned()),
            Some(format!("check {name} is {}", status.unwrap_or("NOT RUN"))),
        );
    }
    if names.is_empty() {
        return ("UNVERIFIED", None, Some("no executed check".to_owned()));
    }
    ("PASS", names.first().map(|name| (*name).to_owned()), None)
}

fn fmea(
    project: &Path,
    features: &[MeasuredFeature],
) -> Result<(Vec<Value>, Vec<String>, usize), String> {
    let path = project.join("fmea.json");
    if !path.is_file() {
        let joints = read_json(&project.join("joints.json"));
        let driven = joints["motion"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| m["drivers"].as_array().is_some_and(|d| !d.is_empty()));
        let lines = if driven {
            vec![
                "UNVERIFIED candidate: gear jam".into(),
                "UNVERIFIED candidate: resonance".into(),
            ]
        } else {
            Vec::new()
        };
        return Ok((Vec::new(), lines, 0));
    }
    let declaration: Value =
        serde_json::from_slice(&std::fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("fmea.json: {e}"))?;
    let entries = declaration
        .as_array()
        .or_else(|| declaration["failure_modes"].as_array())
        .ok_or("fmea.json must be an array or have a failure_modes array")?;
    let parts: Vec<String> = project_sources(project)
        .iter()
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .collect();
    let receipt_project = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf());
    let receipt =
        crate::validate::verified_receipt(&receipt_project, &receipt_project.join("build"));
    let (checks, receipt_reason) = match receipt {
        Ok((record, _)) => (record["checks"].clone(), None),
        Err(reason) => (Value::Null, Some(reason)),
    };
    let mut result = Vec::new();
    let mut lines = Vec::new();
    let mut unverified = 0;
    for entry in entries {
        let id = entry["id"].as_str().ok_or("fmea entry missing id")?;
        let mode = entry["failure_mode"]
            .as_str()
            .ok_or_else(|| format!("fmea entry {id} missing failure_mode"))?;
        if !FMEA_MODES.contains(&mode) {
            return Err(format!("fmea entry {id} has invalid failure_mode {mode}"));
        }
        let part = entry["part"]
            .as_str()
            .ok_or_else(|| format!("fmea entry {id} missing part"))?;
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(part)) {
            return Err(format!("fmea entry {id}: dangling part id {part}"));
        }
        if let Some(feature) = entry["feature"].as_str()
            && !features.iter().any(|f| {
                f.part.eq_ignore_ascii_case(part) && format!("{}:{}", f.part, f.kind) == feature
            })
            && !read_json(&project.join("features.json"))
                .as_array()
                .into_iter()
                .flatten()
                .any(|f| f["id"] == feature && f["part"] == part)
        {
            return Err(format!("fmea entry {id}: dangling feature id {feature}"));
        }
        let names = entry["covered_by"]
            .as_array()
            .ok_or_else(|| format!("fmea entry {id} missing covered_by array"))?;
        let declared_names = names.iter().filter_map(Value::as_str).collect::<Vec<_>>();
        let (verdict, covered, check, reason) = if let Some(reason) = receipt_reason {
            ("UNVERIFIED", false, None, Some(reason.to_owned()))
        } else {
            let (verdict, check, reason) = fmea_verdict(&declared_names, &checks);
            (verdict, verdict == "PASS", check, reason)
        };
        if verdict == "UNVERIFIED" {
            unverified += 1;
            if let Some(reason) = receipt_reason {
                if lines.is_empty() {
                    lines.push(format!(
                        "UNVERIFIED: FMEA coverage needs a fresh validate --all receipt ({reason})"
                    ));
                }
            } else if reason.as_deref() == Some("no executed check") {
                lines.push(format!(
                    "UNVERIFIED: failure mode {id} ({mode}) on {part} has no executed check"
                ));
            } else if let Some(reason) = &reason {
                lines.push(format!(
                    "UNVERIFIED: failure mode {id} ({mode}) on {part}: {reason}"
                ));
            } else {
                lines.push(format!(
                    "UNVERIFIED: failure mode {id} ({mode}) on {part} has no executed check"
                ));
            }
        }
        let mut row = json!({"id":id,"failure_mode":mode,"part":part,"feature":entry.get("feature"),"effect":entry["effect"],"covered_by":names,"severity":entry["severity"],"verdict":verdict,"covered":covered,"check":check});
        if let Some(reason) = reason {
            row["reason"] = json!(reason);
        }
        result.push(row);
    }
    Ok((result, lines, unverified))
}

fn scenarios(project: &Path) -> Result<(Vec<Value>, Vec<String>, usize), String> {
    scenarios_from_inputs(project, None)
}

fn scenarios_from_inputs(
    project: &Path,
    injected_records: Option<&[Value]>,
) -> Result<(Vec<Value>, Vec<String>, usize), String> {
    let path = project.join("scenarios.json");
    if !path.is_file() {
        return Ok((Vec::new(), Vec::new(), 0));
    }
    let required: Value = serde_json::from_slice(&std::fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("scenarios.json: {e}"))?;
    let required = required["required"]
        .as_array()
        .ok_or("scenarios.json must contain required array")?;
    let mut declared = Vec::new();
    for row in required {
        let id = row["id"].as_str().ok_or("scenario missing id")?;
        let kind = row["kind"]
            .as_str()
            .ok_or_else(|| format!("scenario {id} missing kind"))?;
        if !SCENARIO_KINDS.contains(&kind) {
            return Err(format!("scenario {id} has invalid kind {kind}"));
        }
        if row["reason"].as_str().is_none() {
            return Err(format!("scenario {id} missing reason"));
        }
        declared.push((id.to_owned(), kind.to_owned()));
    }
    let mut cover = Vec::<(String, String, String)>::new();
    for file in ["loads.json", "metal_loads.json"] {
        let value = read_json(&project.join(file));
        for case in value["cases"].as_array().into_iter().flatten() {
            let name = case["name"].as_str().unwrap_or("None");
            for id in case["scenarios"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                cover.push((id.into(), format!("{file} cases[{name}]"), file.into()));
            }
        }
    }
    let joints = read_json(&project.join("joints.json"));
    for motion in joints["motion"].as_array().into_iter().flatten() {
        let name = motion["id"].as_str().unwrap_or("None");
        for id in motion["scenarios"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            cover.push((
                id.into(),
                format!("joints.json motion[{name}]"),
                "motion".into(),
            ));
        }
    }
    let dynamics = read_json(&project.join("dynamics.json"));
    for case in dynamics["modal"].as_array().into_iter().flatten() {
        let name = case["name"].as_str().unwrap_or("None");
        for id in case["excitations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|exc| exc["scenario"].as_str())
        {
            cover.push((
                id.into(),
                format!("dynamics.json modal[{name}]"),
                "dynamics".into(),
            ));
        }
    }
    for (id, _, _) in &cover {
        if !declared.iter().any(|(required, _)| required == id) {
            return Err(format!("scenario reference names unknown id {id}"));
        }
    }
    let receipt_project = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf());
    let receipt =
        crate::validate::verified_receipt(&receipt_project, &receipt_project.join("build"));
    let (receipt, mut receipt_reason) = match receipt {
        Ok((r, _)) => (Some(r), None),
        Err(e) => (None, Some(e.to_owned())),
    };
    if injected_records.is_some() {
        receipt_reason = None;
    }
    let records = injected_records.or_else(|| {
        receipt
            .as_ref()
            .and_then(|r| r["records"].as_array())
            .map(Vec::as_slice)
    });
    let mut rows = Vec::new();
    let mut lines = Vec::new();
    let mut unverified = 0;
    for (id, kind) in declared {
        let named = cover
            .iter()
            .filter(|(scenario, _, _)| scenario == &id)
            .collect::<Vec<_>>();
        let names = named
            .iter()
            .map(|(_, name, _)| name.clone())
            .collect::<Vec<_>>();
        let temperature = matches!(kind.as_str(), "min_temperature" | "max_temperature");
        let reason = if temperature {
            Some("no temperature-dependent material data".to_owned())
        } else if named.is_empty() {
            Some("has no load case or motion".to_owned())
        } else {
            receipt_reason.clone()
        };
        let mut verdict = "UNVERIFIED";
        let mut worst_case = None;
        let mut utilisation: Option<(f64, String)> = None;
        if reason.is_none() {
            let mut found = false;
            let mut failed = false;
            let mut all_pass = true;
            for (_, name, source) in named {
                if source == "motion" {
                    let status = receipt
                        .as_ref()
                        .and_then(|r| r["checks"]["mechanics"]["status"].as_str());
                    match status {
                        Some("FAIL") => {
                            found = true;
                            failed = true;
                        }
                        Some("PASS") => found = true,
                        _ => all_pass = false,
                    }
                    continue;
                }
                let check = if source == "loads.json" {
                    "strength"
                } else if source == "dynamics" {
                    "dynamics"
                } else {
                    "metal"
                };
                let record_id = if source == "dynamics" {
                    name.strip_prefix("dynamics.json modal[")
                        .and_then(|name| name.strip_suffix(']'))
                        .unwrap_or(name)
                } else {
                    name
                };
                let record = records
                    .into_iter()
                    .flatten()
                    .find(|r| r["check"] == check && r["id"].as_str() == Some(record_id));
                if let Some(record) = record {
                    found = true;
                    match scenario_record_verdict(record) {
                        "FAIL" => failed = true,
                        "PASS" => {}
                        _ => all_pass = false,
                    }
                    if source == "loads.json" {
                        let Some((stress, allow)) = record["measured"]
                            .as_object()
                            .and_then(|m| {
                                Some((
                                    scad_core::num::produced(m.get("value")?)?,
                                    scad_core::num::produced(m.get("limit")?)?,
                                ))
                            })
                            .filter(|(_, allow)| *allow > 0.0)
                        else {
                            all_pass = false;
                            continue;
                        };
                        let ratio = stress / allow;
                        if utilisation.as_ref().is_none_or(|(best, _)| ratio > *best) {
                            utilisation = Some((ratio, name.clone()));
                        }
                    }
                } else {
                    all_pass = false;
                }
            }
            verdict = if failed {
                "FAIL"
            } else if found && all_pass {
                "PASS"
            } else {
                "UNVERIFIED"
            };
            worst_case = utilisation.map(|(_, name)| name);
        }
        let reason = match (verdict, reason) {
            ("UNVERIFIED", None) => {
                Some("a covering check has no PASS record in the receipt".to_owned())
            }
            (_, reason) => reason,
        };
        if verdict == "FAIL" {
            lines.push(format!(
                "FAIL: scenario {id} ({kind}): a covering case or motion failed"
            ));
        }
        if let Some(reason) = &reason {
            unverified += 1;
            if names.is_empty() {
                lines.push(format!(
                    "UNVERIFIED: scenario {id} ({kind}) has no load case or motion"
                ));
            } else {
                lines.push(format!("UNVERIFIED: scenario {id} ({kind}): {reason}"));
            }
        }
        rows.push(json!({"id":id,"kind":kind,"covered_by":names,"verdict":verdict,"worst_case":worst_case,"reason":reason}));
    }
    Ok((rows, lines, unverified))
}

fn scenario_record_verdict(record: &Value) -> &str {
    crate::requirements::effective_verdict(record)
}

/// Render project part sources, discover their measured mesh features, and compare them to declarations.
pub fn run(project: &Path) -> Outcome {
    if !project.is_dir() {
        return Outcome::new(
            Verdict::Usage(format!(
                "project directory not found: {}",
                project.display()
            )),
            Vec::new(),
        );
    }
    let sources = project_sources(project);
    let Ok(scratch) = Scratch::new() else {
        return Outcome::new(
            Verdict::Degraded("audit could not render any parts".into()),
            vec!["NOT CHECKED: scratch directory unavailable".into()],
        );
    };
    let mut features = Vec::new();
    let mut rendered = 0usize;
    let mut notes = Vec::new();
    // Fastener and motion axes are in the assembly frame: use validate's positioned meshes when they exist.
    let mut positioned: Vec<PathBuf> = std::fs::read_dir(project.join("build/positioned"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("stl"))
        })
        .collect();
    positioned.sort();
    for path in &positioned {
        let Ok(mesh) = scad_mesh::load(path) else {
            continue;
        };
        rendered += 1;
        let part = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("part")
            .to_owned();
        features.extend(
            scad_mesh::feature_discovery::discover(&mesh)
                .into_iter()
                .map(|feature| MeasuredFeature {
                    part: part.clone(),
                    kind: feature.kind.to_owned(),
                    point: feature.axis_point,
                    axis: feature.axis_direction,
                    diameter: feature.diameter_mm,
                    depth: feature.depth_mm,
                }),
        );
    }
    if rendered == 0 {
        notes.push("NOTE: part-local frames (no build/positioned; run validate first): fastener and motion axes are matched as if every part sat at the origin".to_owned());
    }
    for (index, source) in sources.iter().enumerate() {
        if !positioned.is_empty() {
            break;
        }
        let stl = scratch.join(format!("part-{index}.stl"));
        if scratch
            .render(source, &stl, None, std::time::Duration::from_secs(300))
            .is_err()
        {
            continue;
        }
        let Ok(mesh) = scad_mesh::load(&stl) else {
            continue;
        };
        rendered += 1;
        let part = source
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("part")
            .to_owned();
        features.extend(
            scad_mesh::feature_discovery::discover(&mesh)
                .into_iter()
                .map(|feature| MeasuredFeature {
                    part: part.clone(),
                    kind: feature.kind.to_owned(),
                    point: feature.axis_point,
                    axis: feature.axis_direction,
                    diameter: feature.diameter_mm,
                    depth: feature.depth_mm,
                }),
        );
    }
    if rendered == 0 {
        return Outcome::new(
            Verdict::Degraded("audit could not render any parts".into()),
            vec!["NOT CHECKED: no rendered part meshes available".into()],
        );
    }
    let (findings, bolt_count, declared, undeclared) = audit_features(project, &features);
    let mut outcome = report(findings, bolt_count, declared, undeclared);
    match scenarios(project) {
        Ok((rows, lines, unverified)) => {
            outcome.lines.extend(lines);
            outcome.json.get_or_insert_with(|| json!({"data":{}}))["data"]["scenarios"] =
                json!({"required":rows,"coverage":{"unverified":unverified}});
        }
        Err(error) => return usage(error),
    }
    match fmea(project, &features) {
        Ok((entries, lines, unverified)) => {
            outcome.lines.extend(lines);
            outcome.json.get_or_insert_with(|| json!({"data":{}}))["data"]["fmea"] =
                json!({"entries":entries,"coverage":{"unverified":unverified}});
        }
        Err(error) => return usage(error),
    }
    outcome.lines.splice(0..0, notes);
    outcome
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), Vec::new())
        .with_stderr(vec![format!("ERROR: {message}")])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn informational_audit_report_returns_done() {
        assert_eq!(report(vec![], 0, 0, 0).verdict, Verdict::Done);
    }

    #[test]
    fn scenarios_apply_effective_verdict_to_stored_dynamics_records() {
        let dir = project();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("scenarios.json"),
            r#"{"required":[{"id":"normal","kind":"normal","reason":"test"}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("dynamics.json"),
            r#"{"modal":[{"name":"beam_modal","excitations":[{"scenario":"normal"}]}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("loads.json"), r#"{"cases":[]}"#).unwrap();
        // Exercise the scenario loop with each stored record by substituting the receipt reader.
        for (record, expected) in [
            (
                json!({"check":"dynamics","id":"beam_modal","verdict":"PASS","measured":{"uncertainty":{"hi":2},"limit":1,"sense":"at_least"}}),
                "UNVERIFIED",
            ),
            (
                json!({"check":"dynamics","id":"beam_modal","verdict":"PASS","measured":{"uncertainty":{"lo":1.1,"hi":1.2,"bound":"proven"},"limit":1,"sense":"at_least"}}),
                "PASS",
            ),
            (
                json!({"check":"dynamics","id":"beam_modal","verdict":"PASS","measured":{"uncertainty":null,"limit":1,"sense":"at_least"}}),
                "PASS",
            ),
        ] {
            let (rows, _, _) = scenarios_with_records(&dir, Some(&[record])).unwrap();
            assert_eq!(rows[0]["verdict"], expected);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scenarios_with_records(
        project: &Path,
        injected: Option<&[Value]>,
    ) -> Result<(Vec<Value>, Vec<String>, usize), String> {
        scenarios_from_inputs(project, injected)
    }

    #[test]
    fn scenario_record_verdict_preserves_fail_precedence() {
        let damaged = json!({
            "check":"dynamics", "id":"beam_modal", "verdict":"PASS",
            "measured":{"uncertainty":{"hi":2},"limit":1,"sense":"at_least"}
        });
        assert_eq!(scenario_record_verdict(&damaged), "INCONCLUSIVE");
        let complete = json!({
            "check":"dynamics", "id":"beam_modal", "verdict":"PASS",
            "measured":{"uncertainty":{"lo":1.1,"hi":1.2,"bound":"proven"},"limit":1,"sense":"at_least"}
        });
        assert_eq!(scenario_record_verdict(&complete), "PASS");
        let no_interval = json!({
            "check":"dynamics", "id":"beam_modal", "verdict":"PASS",
            "measured":{"uncertainty":null,"limit":1,"sense":"at_least"}
        });
        assert_eq!(scenario_record_verdict(&no_interval), "PASS");
    }

    static NEXT_PROJECT: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn audit_usage_error_prints_its_reason() {
        let outcome = super::usage("scenarios.json is malformed");
        assert!(matches!(outcome.verdict, Verdict::Usage(_)));
        assert_eq!(outcome.stderr_lines, ["ERROR: scenarios.json is malformed"]);
    }

    #[test]
    fn scenarios_report_missing_coverage_and_reject_unknown_references() {
        let dir = project();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("scenarios.json"),
            r#"{"required":[{"id":"normal","kind":"normal","reason":"daily use"}]}"#,
        )
        .unwrap();
        let (rows, lines, count) = scenarios(&dir).unwrap();
        assert_eq!(rows[0]["verdict"], "UNVERIFIED");
        assert_eq!(count, 1);
        assert!(
            lines[0].contains("UNVERIFIED: scenario normal (normal) has no load case or motion")
        );
        std::fs::write(
            dir.join("loads.json"),
            r#"{"cases":[{"name":"c1","scenarios":["ghost"]}]}"#,
        )
        .unwrap();
        assert!(scenarios(&dir).unwrap_err().contains("unknown id ghost"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn temperature_scenarios_are_unverified_even_with_named_case() {
        let dir = project();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("scenarios.json"),
            r#"{"required":[{"id":"hot","kind":"max_temperature","reason":"hot environment"}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("loads.json"),
            r#"{"cases":[{"name":"c1","scenarios":["hot"]}]}"#,
        )
        .unwrap();
        let (rows, lines, count) = scenarios(&dir).unwrap();
        assert_eq!(rows[0]["verdict"], "UNVERIFIED");
        assert_eq!(rows[0]["reason"], "no temperature-dependent material data");
        assert_eq!(count, 1);
        assert!(lines[0].contains("no temperature-dependent material data"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scenarios_reject_kinds_outside_closed_list() {
        let dir = project();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("scenarios.json"),
            r#"{"required":[{"id":"x","kind":"whatever","reason":"test"}]}"#,
        )
        .unwrap();
        assert!(
            scenarios(&dir)
                .unwrap_err()
                .contains("scenario x has invalid kind whatever")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fmea_reports_unexecuted_check_and_keeps_fail_over_missing_data() {
        let dir = project();
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(dir.join("parts/gear.scad"), "cube(1);").unwrap();
        std::fs::create_dir_all(dir.join("build")).unwrap();
        std::fs::write(
            dir.join("build/.validation_state.json"),
            r#"{"checks":{"dimensions":{"status":"FAIL"}}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("fmea.json"), r#"[{"id":"FM-1","failure_mode":"gear jam","part":"gear","effect":"jam","covered_by":["absent","dimensions"],"severity":8}]"#).unwrap();
        let (entries, lines, count) = fmea(&dir, &[]).unwrap();
        assert_eq!(entries[0]["verdict"], "UNVERIFIED");
        assert!(!entries[0]["covered"].as_bool().unwrap());
        assert_eq!(count, 1);
        assert!(lines[0].contains("fresh validate --all receipt"));
        std::fs::write(
            dir.join("build/.validation_state.json"),
            r#"{"checks":{"dimensions":{"status":"PASS"}}}"#,
        )
        .unwrap();
        let (entries, _, _) = fmea(&dir, &[]).unwrap();
        assert_eq!(entries[0]["verdict"], "UNVERIFIED");
        assert_eq!(entries[0]["covered"], false);
        std::fs::write(dir.join("fmea.json"), r#"[{"id":"FM-2","failure_mode":"fatigue","part":"gear","effect":"break","covered_by":["absent"],"severity":4}]"#).unwrap();
        let (_, lines, count) = fmea(&dir, &[]).unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            lines[0],
            "UNVERIFIED: FMEA coverage needs a fresh validate --all receipt (no signed validation receipt)"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fmea_check_verdict_requires_all_pass_and_keeps_fail_precedence() {
        let checks =
            json!({"A":{"status":"PASS"},"B":{"status":"INCONCLUSIVE"},"C":{"status":"FAIL"}});
        assert_eq!(fmea_verdict(&["A", "B"], &checks).0, "UNVERIFIED");
        assert_eq!(fmea_verdict(&["A", "missing"], &checks).0, "UNVERIFIED");
        assert_eq!(fmea_verdict(&["A", "C"], &checks).0, "FAIL");
        assert_eq!(fmea_verdict(&["A"], &checks).0, "PASS");
    }

    #[test]
    fn fmea_administrative_checks_do_not_cover_and_cannot_mask_failures() {
        let checks = json!({"receipt":{"status":"PASS"},"fits":{"status":"FAIL"}});
        assert_eq!(fmea_verdict(&["receipt"], &checks).0, "UNVERIFIED");
        assert_eq!(
            fmea_verdict(&["receipt", "fits", "missing"], &checks).0,
            "FAIL"
        );
        assert_eq!(
            fmea_verdict(&["receipt", "fits", "missing"], &checks)
                .1
                .as_deref(),
            Some("fits")
        );
    }

    #[test]
    fn fmea_requires_fresh_signed_receipt_for_pass_and_rejects_edited_sources() {
        // validate --all writes a receipt only after rendering; probe the configured binary or PATH.
        let openscad_ok = std::process::Command::new(crate::process::openscad())
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success());
        if !openscad_ok {
            assert!(
                std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
                "OpenSCAD is required"
            );
            eprintln!("skipping: OpenSCAD is unavailable");
            return;
        }
        let dir = if std::env::var_os("SCAD_AUDIT_FMEA_CHILD").is_some() {
            PathBuf::from(std::env::var_os("SCAD_AUDIT_TEST_DIR").unwrap())
        } else {
            let dir = project();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg("audit::tests::fmea_requires_fresh_signed_receipt_for_pass_and_rejects_edited_sources")
                .env("SCAD_AUDIT_FMEA_CHILD", "1")
                .env("SCAD_AUDIT_TEST_DIR", &dir)
                .env("SCAD_RECEIPT_KEY", dir.join("test-state/receipt.key"))
                .env("SCAD_MODELER_LOG_DIR", dir.join("test-state/logs"))
                .status()
                .unwrap();
            assert!(status.success(), "isolated receipt test failed");
            return;
        };
        std::fs::create_dir_all(dir.join("test-state")).unwrap();
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(dir.join("parts/gear.scad"), "cube(10);\n").unwrap();
        std::fs::create_dir_all(dir.join("build")).unwrap();
        std::fs::write(
            dir.join("fmea.json"),
            r#"[{"id":"FM-1","failure_mode":"gear jam","part":"gear","effect":"jam","covered_by":["connectivity"],"severity":8}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("build/.validation_state.json"),
            r#"{"checks":{"dimensions":{"status":"PASS"}}}"#,
        )
        .unwrap();
        let (entries, lines, count) = fmea(&dir, &[]).unwrap();
        assert_eq!(entries[0]["verdict"], "UNVERIFIED");
        assert_eq!(count, 1);
        assert!(lines[0].contains("fresh validate --all receipt"));

        crate::validate::run(&dir, None);
        let canonical_dir = dir.canonicalize().unwrap();
        crate::validate::verified_receipt(&canonical_dir, &canonical_dir.join("build"))
            .expect("validate --all should create a current signed receipt");
        let (entries, _, _) = fmea(&dir, &[]).unwrap();
        assert_eq!(entries[0]["verdict"], "PASS");
        assert_eq!(entries[0]["check"], "connectivity");

        let part = dir.join("parts/gear.scad");
        let mut source = std::fs::read_to_string(&part).unwrap();
        source.push_str("\n// changed after validation\n");
        std::fs::write(part, source).unwrap();
        let (entries, lines, count) = fmea(&dir, &[]).unwrap();
        assert_eq!(entries[0]["verdict"], "UNVERIFIED");
        assert_eq!(count, 1);
        assert!(lines[0].contains("SCAD sources changed"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn driven_project_without_fmea_suggests_unverified_modes() {
        let dir = project();
        std::fs::write(
            dir.join("joints.json"),
            r#"{"motion":[{"drivers":[{"part":"gear"}]}]}"#,
        )
        .unwrap();
        let (_, lines, count) = fmea(&dir, &[]).unwrap();
        assert_eq!(count, 0);
        assert_eq!(
            lines,
            [
                "UNVERIFIED candidate: gear jam",
                "UNVERIFIED candidate: resonance"
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fmea_rejects_dangling_part_and_feature_ids() {
        let dir = project();
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(dir.join("parts/gear.scad"), "cube(1);").unwrap();
        std::fs::write(dir.join("fmea.json"), r#"[{"id":"FM-1","failure_mode":"other","part":"missing","effect":"x","covered_by":[],"severity":1}]"#).unwrap();
        assert!(fmea(&dir, &[]).unwrap_err().contains("missing"));
        std::fs::write(dir.join("fmea.json"), r#"[{"id":"FM-1","failure_mode":"other","part":"gear","feature":"gear:hole","effect":"x","covered_by":[],"severity":1}]"#).unwrap();
        assert!(fmea(&dir, &[]).unwrap_err().contains("gear:hole"));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn project() -> PathBuf {
        let id = NEXT_PROJECT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("scad-audit-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_default();
        path
    }

    fn triangle(mesh: &mut scad_mesh::Mesh, points: [Point; 3]) {
        let start = u32::try_from(mesh.vertices.len()).unwrap_or_default();
        mesh.vertices.extend(points);
        mesh.faces.push([start, start + 1, start + 2]);
    }

    #[test]
    fn bore_on_its_own_motion_axis_is_not_an_undeclared_bolt_hole() {
        let dir = project();
        std::fs::write(
            dir.join("joints.json"),
            r#"{"motion":[{"id":"m","range_deg":[0,360],"drivers":[{"part":"gear","type":"revolute","axis":[0,0,1],"origin":[38.8,0,0]}]}]}"#,
        )
        .unwrap();
        let hole = |part: &str| MeasuredFeature {
            part: part.into(),
            kind: "hole".into(),
            point: [38.8, 0.0, 4.0],
            axis: [0.0, 0.0, 1.0],
            diameter: 5.0,
            depth: 7.0,
        };
        let (findings, _, _, undeclared) = audit_features(&dir, &[hole("gear"), hole("frame")]);
        assert_eq!(undeclared, 1, "{findings:?}");
        assert!(
            findings.iter().any(|f| f["part"] == "frame"),
            "{findings:?}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn bearing_seat() -> MeasuredFeature {
        MeasuredFeature {
            part: "shaft".into(),
            kind: "bearing_seat_candidate".into(),
            point: [4.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            diameter: 22.03,
            depth: 7.0,
        }
    }

    #[test]
    fn matched_bearing_seat_without_joint_is_reported_unverified() {
        let dir = project();
        let (findings, _, _, _) = audit_features(&dir, &[bearing_seat()]);
        assert!(
            findings.iter().any(|finding| {
                finding["message"] == "bearing seat for 608 in shaft has no declared bearing joint"
                    && finding["kind"] == "undeclared_bearing_joint"
            }),
            "{findings:?}"
        );
        let outcome = report(findings, 0, 0, 0);
        assert!(outcome.lines.iter().any(|line| {
            line == "UNVERIFIED: bearing seat for 608 in shaft has no declared bearing joint"
        }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn matched_bearing_seat_with_revolute_on_same_axis_has_no_finding() {
        let dir = project();
        std::fs::write(
            dir.join("joints.json"),
            r#"{"motion":[{"drivers":[{"part":"shaft","type":"revolute","axis":[0,0,1],"origin":[4,0,0]}]}]}"#,
        )
        .expect("write joints declaration");
        let (findings, _, _, _) = audit_features(&dir, &[bearing_seat()]);
        assert!(
            findings
                .iter()
                .all(|finding| finding["kind"] != "undeclared_bearing_joint"),
            "{findings:?}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn plate_with_holes(diameters: &[f64]) -> scad_mesh::Mesh {
        let mut mesh = scad_mesh::Mesh::default();
        let (xmin, xmax, ymin, ymax, zmin, zmax) = (-100.0, 100.0, -20.0, 20.0, 0.0, 10.0);
        for points in [
            [[xmin, ymin, zmin], [xmin, ymin, zmax], [xmax, ymin, zmax]],
            [[xmin, ymin, zmin], [xmax, ymin, zmax], [xmax, ymin, zmin]],
            [[xmax, ymax, zmin], [xmax, ymax, zmax], [xmin, ymax, zmax]],
            [[xmax, ymax, zmin], [xmin, ymax, zmax], [xmin, ymax, zmin]],
            [[xmin, ymax, zmin], [xmin, ymax, zmax], [xmin, ymin, zmax]],
            [[xmin, ymax, zmin], [xmin, ymin, zmax], [xmin, ymin, zmin]],
            [[xmax, ymin, zmin], [xmax, ymin, zmax], [xmax, ymax, zmax]],
            [[xmax, ymin, zmin], [xmax, ymax, zmax], [xmax, ymax, zmin]],
        ] {
            triangle(&mut mesh, points);
        }
        let segments = 48usize;
        for (index, diameter) in diameters.iter().enumerate() {
            let x = if diameters.len() == 1 {
                0.0
            } else {
                (index as f64 - (diameters.len() - 1) as f64 / 2.0) * 40.0
            };
            let radius = diameter / 2.0;
            for i in 0..segments {
                let j = (i + 1) % segments;
                let angle = std::f64::consts::TAU * i as f64 / segments as f64;
                let next = std::f64::consts::TAU * j as f64 / segments as f64;
                let bottom = [x + radius * angle.cos(), radius * angle.sin(), zmin];
                let top = [bottom[0], bottom[1], zmax];
                let next_bottom = [x + radius * next.cos(), radius * next.sin(), zmin];
                let next_top = [next_bottom[0], next_bottom[1], zmax];
                triangle(&mut mesh, [bottom, top, next_bottom]);
                triangle(&mut mesh, [next_bottom, top, next_top]);
            }
        }
        mesh
    }

    fn discovered_holes(diameters: &[f64]) -> Vec<MeasuredFeature> {
        scad_mesh::feature_discovery::discover(&plate_with_holes(diameters))
            .into_iter()
            .filter(|feature| feature.kind == "hole")
            .map(|feature| MeasuredFeature {
                part: "plate".into(),
                kind: feature.kind.into(),
                point: feature.axis_point,
                axis: feature.axis_direction,
                diameter: feature.diameter_mm,
                depth: feature.depth_mm,
            })
            .collect()
    }

    fn write_fasteners(root: &Path, features: &[MeasuredFeature]) {
        let fasteners = features
            .iter()
            .map(|feature| json!({"start":feature.point,"axis":feature.axis,"d":3.0}))
            .collect::<Vec<_>>();
        std::fs::write(
            root.join("fasteners.json"),
            json!({"fasteners":fasteners}).to_string(),
        )
        .unwrap_or_default();
    }

    #[test]
    fn reports_only_unmatched_catalog_sized_holes_with_positions() {
        let root = project();
        let features = discovered_holes(&[3.4, 3.4, 3.4, 3.4]);
        assert_eq!(
            features.len(),
            4,
            "mesh feature discovery should find all four holes"
        );
        write_fasteners(&root, &features[..2]);
        let (findings, total, declared, undeclared) = audit_features(&root, &features);
        assert_eq!((total, declared, undeclared), (4, 2, 2));
        assert!(findings.iter().all(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains(" at ["))
                && scad_core::num::produced(&item["measured"]["diameter_mm"]).is_some()
                && item["measured"]["axis_point_mm"].as_array().is_some()
        }));
        assert!(
            findings
                .iter()
                .all(|item| item["kind"] == "undeclared_hole"),
            "{findings:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn all_declared_holes_and_non_fastener_diameter_are_not_reported() {
        let root = project();
        let features = discovered_holes(&[3.4, 3.4, 20.0]);
        assert!(features.iter().any(|feature| feature.diameter > 19.0));
        write_fasteners(&root, &features[..2]);
        let (findings, total, declared, undeclared) = audit_features(&root, &features);
        assert_eq!((total, declared, undeclared), (2, 2, 0));
        assert!(findings.is_empty(), "{findings:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn motion_without_range_and_driver_without_load_case_are_reported() {
        let root = project();
        std::fs::write(
            root.join("joints.json"),
            r#"{"motion":[{"id":"lift","drivers":[{"part":"motor"}]}]}"#,
        )
        .unwrap_or_default();
        let (findings, _, _, _) = audit_features(&root, &[]);
        assert!(
            findings
                .iter()
                .any(|item| item["message"] == "motion 'lift' has no end positions")
        );
        assert!(
            findings
                .iter()
                .any(|item| item["message"] == "driven part 'motor' has no load case")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn driver_load_case_in_fea_json_suppresses_load_finding() {
        let root = project();
        std::fs::write(
            root.join("joints.json"),
            r#"{"motion":[{"id":"lift","range_deg":[0,90],"drivers":[{"part":"motor"}]}]}"#,
        )
        .unwrap_or_default();
        std::fs::write(root.join("fea.json"), r#"{"cases":[{"part":"motor"}]}"#)
            .unwrap_or_default();
        let (findings, _, _, _) = audit_features(&root, &[]);
        assert!(findings.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn gear_reduction_declarations_report_drivers_without_load_cases() {
        let root = project();
        std::fs::write(
            root.join("joints.json"),
            include_str!("../../../../examples/gear_reduction/joints.json"),
        )
        .unwrap_or_default();
        let (findings, _, _, _) = audit_features(&root, &[]);
        assert!(
            findings
                .iter()
                .any(|item| { item["message"] == "driven part 'pinion' has no load case" })
        );
        assert!(
            findings
                .iter()
                .any(|item| { item["message"] == "driven part 'spur' has no load case" })
        );
        assert!(
            !findings
                .iter()
                .any(|item| item["kind"] == "motion_without_end_positions")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn report_keeps_findings_unverified_and_exposes_audit_json() {
        let item = finding(
            "undeclared_hole",
            "plate",
            "hole Ø3.4 at [1.00, 2.00, 3.00] in plate has no fasteners.json entry".into(),
            json!({"diameter_mm":3.4,"axis_point_mm":[1.0,2.0,3.0]}),
        );
        let outcome = report(vec![item], 4, 2, 2);
        assert_eq!(outcome.verdict, Verdict::Done);
        assert!(outcome.lines[0].contains("4 bolt-size holes found, 2 declared, 2 undeclared"));
        assert!(outcome.lines[1].starts_with("UNVERIFIED:"));
        assert_eq!(
            outcome
                .json
                .as_ref()
                .and_then(|value| value["data"]["audit"].as_array())
                .map(Vec::len),
            Some(1)
        );
        assert_eq!(
            outcome
                .json
                .as_ref()
                .and_then(|value| scad_core::num::produced(
                    &value["data"]["audit"][0]["measured"]["diameter_mm"]
                )),
            Some(3.4)
        );
    }
    #[test]
    fn scenario_covered_by_a_modal_excitation_follows_the_signed_dynamics_record() {
        let gmsh_ok =
            std::process::Command::new(std::env::var_os("GMSH").unwrap_or_else(|| "gmsh".into()))
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success());
        if std::env::var_os("OPENSCAD").is_none() || !gmsh_ok {
            assert!(
                std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
                "OpenSCAD and Gmsh are required"
            );
            eprintln!("skipping: OPENSCAD or Gmsh missing");
            return;
        }
        // Steel cantilever 1000 x 50 x 50 mm: mode 1 ~41.8 Hz (fea_gmsh modal benchmark).
        let dir = project();
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(
            dir.join("parts/beam.scad"),
            "// NO_BBOX: test beam\n// NO_THROUGH_HOLES_CHECK: solid beam\n// NO_RETENTION: clamped by the test\nmodule beam() { cube([1000, 50, 50]); }\nbeam();\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("assembly.scad"),
            "use <parts/beam.scad>\nbeam();\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("scenarios.json"),
            r#"{"required":[{"id":"motor","kind":"normal","reason":"motor running"}]}"#,
        )
        .unwrap();
        let dynamics = |rpm: f64| {
            format!(
                r#"{{"modal":[{{"name":"beam_modal","part":"beam","E_mpa":210000,"nu":0.3,"density_kg_m3":7850,"min_freq_hz":1,"h_mm":[40,20,10],"max_dofs":500000,"fixed":[{{"plane":"x","at":0,"dof":"xyz"}}],"excitations":[{{"scenario":"motor","source":"test motor","rpm":{rpm},"orders":[1,2],"separation":0.2,"reason":"test margin"}}]}}]}}"#
            )
        };
        // 600 rpm (10 and 20 Hz) is clear of 41.8 Hz -> the scenario passes
        std::fs::write(dir.join("dynamics.json"), dynamics(600.0)).unwrap();
        crate::validate::run(&dir, None);
        let (rows, lines, _) = scenarios(&dir).unwrap();
        assert_eq!(rows[0]["verdict"], "PASS", "{rows:?} {lines:?}");
        assert_eq!(rows[0]["covered_by"][0], "dynamics.json modal[beam_modal]");
        // 2500 rpm (41.7 Hz) sits on mode 1 -> the scenario fails
        std::fs::write(dir.join("dynamics.json"), dynamics(2500.0)).unwrap();
        crate::validate::run(&dir, None);
        let (rows, lines, _) = scenarios(&dir).unwrap();
        assert_eq!(rows[0]["verdict"], "FAIL", "{rows:?} {lines:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn scenario_worst_case_and_verdict_come_from_a_fresh_signed_receipt() {
        let openscad_ok = std::process::Command::new(crate::process::openscad())
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success());
        if !openscad_ok {
            assert!(
                std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
                "OpenSCAD is required"
            );
            eprintln!("skipping: OpenSCAD is unavailable");
            return;
        }
        // stress = F * 50 mm * 2 mm / (10 * 4^3 / 12 mm^4): 5 N -> 9.4 MPa, 8 N -> 15.0 MPa, 20 N -> 37.5 MPa;
        // PETG X-Y allowable 21.5 MPa at safety 2 (strength.rs); hand-checked against the CHECK lines.
        let dir = if std::env::var_os("SCAD_AUDIT_SCENARIO_CHILD").is_some() {
            PathBuf::from(std::env::var_os("SCAD_AUDIT_TEST_DIR").unwrap())
        } else {
            let dir = project();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg("audit::tests::scenario_worst_case_and_verdict_come_from_a_fresh_signed_receipt")
                .env("SCAD_AUDIT_SCENARIO_CHILD", "1")
                .env("SCAD_AUDIT_TEST_DIR", &dir)
                .env("SCAD_RECEIPT_KEY", dir.join("test-state/receipt.key"))
                .env("SCAD_MODELER_LOG_DIR", dir.join("test-state/logs"))
                .status()
                .unwrap();
            assert!(status.success(), "isolated scenario receipt test failed");
            return;
        };
        std::fs::create_dir_all(dir.join("test-state")).unwrap();
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(dir.join("params.scad"), "bar_t = 4;\n").unwrap();
        std::fs::write(
            dir.join("parts/bar.scad"),
            "include <../params.scad>\n// NO_BBOX: test bar\n// NO_THROUGH_HOLES_CHECK: solid bar\n// NO_RETENTION: held by the test support\nmodule bar() { cube([60, 10, bar_t]); }\nbar();\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("assembly.scad"),
            "include <params.scad>\nuse <parts/bar.scad>\nbar();\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("scenarios.json"),
            r#"{"required":[{"id":"use","kind":"normal","reason":"everyday handling"}]}"#,
        )
        .unwrap();
        let loads = |heavy: f64| {
            format!(
                r#"{{"cases":[{{"name":"light","part":"bar","support":[0,5,2],"at":[50,5,2],"force_N":[0,0,-5],"print_up":[0,0,1],"material":"PETG Basic","safety":2.0,"scenarios":["use"]}},{{"name":"heavy","part":"bar","support":[0,5,2],"at":[50,5,2],"force_N":[0,0,-{heavy}],"print_up":[0,0,1],"material":"PETG Basic","safety":2.0,"scenarios":["use"]}}]}}"#
            )
        };
        // AC-4: no receipt yet -> UNVERIFIED with the receipt reason
        std::fs::write(dir.join("loads.json"), loads(8.0)).unwrap();
        let (rows, lines, count) = scenarios(&dir).unwrap();
        assert_eq!(rows[0]["verdict"], "UNVERIFIED");
        assert_eq!(count, 1);
        assert!(lines[0].contains("scenario use (normal)"), "{lines:?}");
        // AC-2: both cases pass -> PASS, worst case is the 8 N case
        crate::validate::run(&dir, None);
        let (rows, lines, count) = scenarios(&dir).unwrap();
        assert_eq!(rows[0]["verdict"], "PASS", "{rows:?} {lines:?}");
        assert_eq!(rows[0]["worst_case"], "loads.json cases[heavy]");
        assert_eq!(count, 0);
        // AC-3: one case fails -> FAIL, never PASS
        std::fs::write(dir.join("loads.json"), loads(20.0)).unwrap();
        crate::validate::run(&dir, None);
        let (rows, lines, _) = scenarios(&dir).unwrap();
        assert_eq!(rows[0]["verdict"], "FAIL", "{rows:?}");
        assert!(
            lines.iter().any(|l| l.starts_with("FAIL: scenario use")),
            "{lines:?}"
        );
        // AC-4: a source edited after validation -> UNVERIFIED again
        std::fs::write(dir.join("params.scad"), "bar_t = 5;\n").unwrap();
        let (rows, _, count) = scenarios(&dir).unwrap();
        assert_eq!(rows[0]["verdict"], "UNVERIFIED");
        assert_eq!(count, 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
