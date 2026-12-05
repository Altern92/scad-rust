//! Rigid-body mass properties and actuator sizing from declared dynamics data.
//!
//! Geometry is measured from closed, consistently wound STL solids. Flexible
//! modal analysis uses the native tetrahedral FEA backend.

use crate::scad_render::significant;
use scad_core::{ExitMap, Outcome, Verdict};
use scad_mesh::{Mesh, load};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const NO_CASES: &str = "none";
const INCONCLUSIVE: &str = "inconclusive";

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[(NO_CASES, 2), (INCONCLUSIVE, 5)],
};

#[derive(Clone, Copy, Debug)]
struct Body {
    mass: f64,
    com: [f64; 3],
    inertia: [[f64; 3]; 3],
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}
fn vec3(v: Option<&Value>, key: &str, name: &str) -> Result<[f64; 3], String> {
    let a = v
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{name}: {key} needs [x, y, z]"))?;
    if a.len() != 3 {
        return Err(format!("{name}: {key} needs [x, y, z]"));
    }
    let mut out = [0.0; 3];
    for (i, x) in a.iter().enumerate() {
        out[i] = x
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("{name}: {key} values must be finite numbers"))?;
    }
    Ok(out)
}
fn number(
    v: &Value,
    key: &str,
    name: &str,
    zero_ok: bool,
    default: Option<f64>,
) -> Result<f64, String> {
    let Some(value) = v.get(key) else {
        return default.ok_or_else(|| {
            format!("{name}: missing or bad {key} (no default: take it from the datasheet)")
        });
    };
    let n = value.as_f64().filter(|n| n.is_finite()).ok_or_else(|| {
        format!("{name}: missing or bad {key} (no default: take it from the datasheet)")
    })?;
    if n < 0.0 || (!zero_ok && n == 0.0) {
        return Err(format!(
            "{name}: {key} must be {}",
            if zero_ok { ">= 0" } else { "> 0" }
        ));
    }
    Ok(n)
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn p3(v: [f64; 3]) -> String {
    format!("({:.2}, {:.2}, {:.2})", v[0], v[1], v[2])
}

/// Solid mass properties from signed tetrahedra, in kg, mm, and kg m².
fn mass_props(mesh: &Mesh, rho: f64, label: &str) -> Result<Body, String> {
    let topology = mesh.topology();
    if !topology.is_volume {
        return Err(format!(
            "{label} is not a closed, consistently wound mesh: mass and inertia would be meaningless"
        ));
    }
    // Signed first moments about the global origin.
    let mut volume = 0.0;
    let mut first = [0.0; 3];
    for face in &mesh.faces {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        let cross = [
            b[1] * c[2] - b[2] * c[1],
            b[2] * c[0] - b[0] * c[2],
            b[0] * c[1] - b[1] * c[0],
        ];
        let v = dot(a, cross) / 6.0;
        volume += v;
        for i in 0..3 {
            first[i] += v * (a[i] + b[i] + c[i]) / 4.0;
        }
    }
    if !volume.is_finite() || volume.abs() < 1e-12 {
        return Err(format!("{label} has zero or invalid enclosed volume"));
    }
    let com = first.map(|x| x / volume);
    // Second central moments; each face with origin at COM forms a signed tetrahedron.
    let mut second = [[0.0; 3]; 3];
    let mut volume_cm = 0.0;
    for face in &mesh.faces {
        let [p0, p1, p2] = face.map(|i| mesh.vertices[i as usize]);
        let a = sub(p0, com);
        let b = sub(p1, com);
        let c = sub(p2, com);
        let cross = [
            b[1] * c[2] - b[2] * c[1],
            b[2] * c[0] - b[0] * c[2],
            b[0] * c[1] - b[1] * c[0],
        ];
        let vol = dot(a, cross) / 6.0;
        volume_cm += vol;
        let sum = [a[0] + b[0] + c[0], a[1] + b[1] + c[1], a[2] + b[2] + c[2]];
        for i in 0..3 {
            for j in 0..3 {
                second[i][j] +=
                    vol / 20.0 * (sum[i] * sum[j] + a[i] * a[j] + b[i] * b[j] + c[i] * c[j]);
            }
        }
    }
    let mass = volume.abs() * rho * 1e-9;
    // Inertia in kg m²; mesh coordinates and second moments are mm.
    let scale = rho * 1e-15 * volume.signum();
    let tr = second[0][0] + second[1][1] + second[2][2];
    let inertia = std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            (if i == j {
                tr - second[i][j]
            } else {
                -second[i][j]
            }) * scale
        })
    });
    if !mass.is_finite() || !volume_cm.is_finite() || !com.iter().all(|x| x.is_finite()) {
        return Err(format!("{label} has invalid mass properties"));
    }
    Ok(Body { mass, com, inertia })
}
fn body_path(project: &Path, build: &Path, part: &str) -> PathBuf {
    let p = Path::new(part);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    if part.ends_with(".stl") {
        project.join(p)
    } else {
        // `build` is already resolved against the project directory.
        build.join("positioned").join(format!("{part}.stl"))
    }
}
fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
fn current_input(path: &Path, stls: Option<&[PathBuf]>) -> bool {
    stls.is_none_or(|paths| paths.iter().any(|candidate| same_path(path, candidate)))
}
fn inertia_axis(body: Body, point: [f64; 3], direction: [f64; 3]) -> f64 {
    let norm = dot(direction, direction).sqrt();
    let d = direction.map(|x| x / norm);
    let r = sub(body.com, point).map(|x| x * 1e-3);
    let rp = std::array::from_fn(|i| r[i] - dot(r, d) * d[i]);
    let id =
        std::array::from_fn::<_, 3, _>(|i| (0..3).map(|j| body.inertia[i][j] * d[j]).sum::<f64>());
    dot(d, id) + body.mass * dot(rp, rp)
}
fn modal_validate(c: &Value) -> Result<String, String> {
    let name = c.get("name").and_then(Value::as_str).unwrap_or("?");
    let part = c
        .get("part")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("modal {name}: no part"))?;
    number(c, "E_mpa", name, false, None)?;
    number(c, "density_kg_m3", name, false, None)?;
    number(c, "min_freq_hz", name, false, None)?;
    let nu = c.get("nu").and_then(Value::as_f64).unwrap_or(-1.0);
    if !(0.0..0.5).contains(&nu) {
        return Err(format!("modal {name}: nu must be in [0, 0.5)"));
    }
    let hs = c
        .get("h_mm")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("modal {name}: h_mm needs >= 3 mesh levels (coarse to fine)"))?;
    if hs.len() < 3
        || hs
            .iter()
            .any(|h| h.as_f64().is_none_or(|v| !v.is_finite() || v <= 0.0))
    {
        return Err(format!(
            "modal {name}: h_mm needs >= 3 positive mesh levels (coarse to fine)"
        ));
    }
    if let Some(refine) = c.get("refine")
        && refine
            .get("h_mm")
            .and_then(Value::as_array)
            .is_none_or(|v| v.len() != hs.len())
    {
        return Err(format!(
            "modal {name}: refine.h_mm needs one size per level ({})",
            hs.len()
        ));
    }
    let fixed = c
        .get("fixed")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| {
            format!("modal {name}: no fixed region (a free body has zero-frequency rigid modes)")
        })?;
    for selector in fixed {
        let plane = selector
            .get("plane")
            .and_then(Value::as_str)
            .is_some_and(|p| matches!(p, "x" | "y" | "z"))
            && selector.get("at").is_some();
        let box_selector = selector
            .get("box")
            .and_then(Value::as_array)
            .is_some_and(|b| b.len() == 2);
        if !plane && !box_selector {
            return Err(format!(
                "modal {name}: fixed needs selector {{\"plane\": \"x\", \"at\": v}} or {{\"box\": [[lo], [hi]]}}"
            ));
        }
    }
    if let Some(cap) = c.get("max_dofs")
        && cap.as_u64().is_none_or(|v| v == 0)
    {
        return Err(format!("modal {name}: max_dofs must be a positive integer"));
    }
    Ok(part.to_owned())
}

fn judge_modal(
    name: &str,
    hs: &[Value],
    dofs: &[usize],
    frequencies: &[f64],
    min_freq: f64,
    lines: &mut Vec<String>,
) -> (bool, bool) {
    let changes = frequencies
        .windows(2)
        .map(|p| (p[1] - p[0]).abs() / p[1].abs().max(1e-30))
        .collect::<Vec<_>>();
    let tail = &changes[changes.len() - 2..];
    let freq_text = frequencies
        .iter()
        .map(|v| format!("{v:.2}"))
        .collect::<Vec<_>>()
        .join(" / ");
    let dof_text = dofs
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("/");
    let change_text = tail
        .iter()
        .map(|v| format!("{:.1} %", 100.0 * v))
        .collect::<Vec<_>>()
        .join(", ");
    let line = format!(
        "modal {name}: {} levels, DOFs {dof_text}; f1 {freq_text} Hz (changes {change_text}); minimum {min_freq} Hz",
        hs.len()
    );
    if tail.iter().any(|v| *v >= 0.05) {
        lines.push(format!(
            "WARN NOT CONVERGED {line} -- f1 changes must be < 5 % on both last two pairs"
        ));
        (false, true)
    } else if frequencies.last().copied().unwrap_or(f64::INFINITY) < min_freq {
        lines.push(format!("FAIL {line}\n       f1 {:.2} Hz < minimum {min_freq} Hz -- Hint: stiffen the part or move mass toward the support", frequencies.last().copied().unwrap_or_default()));
        (true, false)
    } else {
        lines.push(format!("OK   {line}"));
        (false, false)
    }
}

/// Evaluate dynamics.json. Relative input paths are resolved under project_dir.
pub fn run(project_dir: &Path, build_dir: &Path, dynamics_file: &Path) -> Outcome {
    run_with_artifacts(project_dir, build_dir, dynamics_file, None)
}

pub(crate) fn run_with_artifacts(
    project_dir: &Path,
    build_dir: &Path,
    dynamics_file: &Path,
    stls: Option<&[PathBuf]>,
) -> Outcome {
    let project = project_dir;
    let build = if build_dir.is_absolute() {
        build_dir.to_path_buf()
    } else {
        project.join(build_dir)
    };
    let file = if dynamics_file.is_absolute() {
        dynamics_file.to_path_buf()
    } else {
        project.join(dynamics_file)
    };
    if !file.is_file() {
        return Outcome::new(
            Verdict::NotApplicable(NO_CASES.into()),
            vec!["SKIP dynamics: no dynamics.json".into()],
        );
    }
    let parsed = fs::read_to_string(&file)
        .map_err(|e| format!("{}: {e}", file.display()))
        .and_then(|s| {
            serde_json::from_str::<Value>(&s).map_err(|e| format!("{}: {e}", file.display()))
        });
    let spec = match parsed {
        Ok(v) => v,
        Err(e) => return usage(e),
    };
    let bodies_in = spec
        .get("bodies")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let axes = spec
        .get("axes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let modals = spec
        .get("modal")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if bodies_in.is_empty() && axes.is_empty() && modals.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable(NO_CASES.into()),
            vec!["SKIP dynamics: dynamics.json declares no bodies, axes or modal cases".into()],
        );
    }
    let mut lines = Vec::new();
    let mut bodies = BTreeMap::<String, Body>::new();
    for b in &bodies_in {
        let part = b
            .get("part")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "body without part".to_owned());
        let part = match part {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        let rho = match number(b, "density_kg_m3", part, false, None) {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        let path = body_path(project, &build, part);
        if !current_input(&path, stls) {
            return Outcome::new(
                Verdict::Inconclusive(INCONCLUSIVE.into()),
                vec![format!(
                    "WARN NOT CHECKED dynamics: no current render for {}",
                    path.display()
                )],
            );
        }
        let mesh = match load(&path) {
            Ok(m) => m,
            Err(e) => return usage(format!("no STL {} ({e})", path.display())),
        };
        let body = match mass_props(&mesh, rho, &path.display().to_string()) {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        let inertia = [
            body.inertia[0][0],
            body.inertia[1][1],
            body.inertia[2][2],
            body.inertia[0][1],
            body.inertia[1][2],
            body.inertia[0][2],
        ]
        .map(|value| significant(value, 4))
        .join(" ");
        lines.push(format!(
            "INFO mass {part}: {} kg, centre of mass {} mm, inertia about it [Ixx Iyy Izz Ixy Iyz Ixz] [{inertia}] kg m2 (density {rho} kg/m3)",
            significant(body.mass, 4), p3(body.com)
        ));
        bodies.insert(part.to_owned(), body);
    }
    if !bodies.is_empty() {
        let mass: f64 = bodies.values().map(|b| b.mass).sum();
        let cm =
            std::array::from_fn(|i| bodies.values().map(|b| b.mass * b.com[i]).sum::<f64>() / mass);
        lines.push(format!(
            "INFO assembly: {} bodies, mass {} kg, centre of mass {} mm",
            bodies.len(),
            significant(mass, 4),
            p3(cm)
        ));
    }
    let mut failures = 0usize;
    for ax in &axes {
        let name = ax.get("name").and_then(Value::as_str).unwrap_or("?");
        let parts = ax
            .get("parts")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
            .ok_or_else(|| {
                format!("axis {name}: parts [] are not declared in bodies (each needs a density)")
            });
        let parts = match parts {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        let mut selected = Vec::new();
        for p in parts {
            let p = p.as_str().unwrap_or("");
            match bodies.get(p) {
                Some(b) => selected.push((p, *b)),
                None => {
                    return usage(format!(
                        "axis {name}: parts [{p}] are not declared in bodies (each needs a density)"
                    ));
                }
            }
        }
        let safety = match number(ax, "safety", name, false, None) {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
        match ax.get("type").and_then(Value::as_str) {
            Some("rotary") => {
                let point = match vec3(ax.get("point_mm"), "point_mm", name) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let direction = match vec3(ax.get("dir"), "dir", name) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let n = dot(direction, direction).sqrt();
                if n == 0.0 {
                    return usage(format!("axis {name}: dir is zero"));
                }
                let mut j = selected
                    .iter()
                    .map(|(_, b)| inertia_axis(*b, point, direction))
                    .sum::<f64>();
                let extra = match number(ax, "extra_inertia_kgm2", name, true, Some(0.0)) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                j += extra;
                let alpha = match number(ax, "alpha_rad_s2", name, true, None) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let tl = match number(ax, "load_torque_Nm", name, true, None) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let tf = match number(ax, "friction_Nm", name, true, Some(0.0)) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let jm = match number(ax, "motor_inertia_kgm2", name, true, None) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let tm = match number(ax, "motor_torque_Nm", name, false, None) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let ratio = match number(ax, "gear_ratio", name, false, Some(1.0)) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let eta = if ax.get("gear_ratio").is_some() {
                    match number(ax, "gear_efficiency", name, false, None) {
                        Ok(v) => v,
                        Err(e) => return usage(e),
                    }
                } else {
                    1.0
                };
                if eta > 1.0 {
                    return usage(format!("axis {name}: gear_efficiency must be <= 1"));
                }
                let reflected = j / (ratio * ratio * eta);
                let req = (jm + reflected) * alpha * ratio + (tl + tf) / (ratio * eta);
                let margin = tm / req;
                let line = format!(
                    "axis {name} (rotary): J {} kg m2 about {} dir {}{}; required motor torque {} N m; motor {tm} N m",
                    significant(j, 6),
                    p3(point),
                    p3(direction.map(|v| v / n)),
                    if ax.get("gear_ratio").is_some() {
                        format!(
                            ", gear {ratio}:1 eta {eta} (J reflected {} kg m2)",
                            significant(reflected, 4)
                        )
                    } else {
                        String::new()
                    },
                    significant(req, 4)
                );
                if margin < safety {
                    failures += 1;
                    lines.push(format!(
                        "FAIL {line}\n       motor / required = {margin:.2} < safety {safety} -- Hint: a motor with >= {} N m, a higher gear ratio, a lower alpha, or less inertia far from the axis",
                        significant(safety * req, 3)
                    ));
                } else {
                    lines.push(format!(
                        "OK   {line}; motor / required = {margin:.2} >= safety {safety}"
                    ));
                }
            }
            Some("linear") => {
                let mass = selected.iter().map(|(_, b)| b.mass).sum::<f64>();
                let extra = match number(ax, "extra_mass_kg", name, true, Some(0.0)) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let accel = match number(ax, "accel_m_s2", name, true, None) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let load = match number(ax, "load_N", name, true, None) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let friction = match number(ax, "friction_N", name, true, Some(0.0)) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let have = match number(ax, "motor_force_N", name, false, None) {
                    Ok(v) => v,
                    Err(e) => return usage(e),
                };
                let req = (mass + extra) * accel + load + friction;
                let margin = have / req;
                let line = format!(
                    "axis {name} (linear): moving mass {} kg (mesh {} + extra {extra}), required force {} N = ({} + {extra}) x {accel} + {load} + {friction}; motor {have} N",
                    significant(mass + extra, 4),
                    significant(mass, 4),
                    significant(req, 4),
                    significant(mass, 4)
                );
                if margin < safety {
                    failures += 1;
                    lines.push(format!(
                        "FAIL {line}\n       motor / required = {margin:.2} < safety {safety} -- Hint: an actuator with >= {} N, a lower acceleration, or less moving mass",
                        significant(safety * req, 3)
                    ));
                } else {
                    lines.push(format!(
                        "OK   {line}; motor / required = {margin:.2} >= safety {safety}"
                    ));
                }
            }
            _ => return usage(format!("axis {name}: type must be rotary or linear")),
        }
    }
    let mut modal_valid = Vec::new();
    for c in &modals {
        match modal_validate(c) {
            Ok(part) => {
                let path = if part.ends_with(".stl") {
                    project.join(&part)
                } else {
                    build.join(format!("{part}.stl"))
                };
                if !path.is_file() {
                    return usage(format!(
                        "modal {}: no STL {} (render the part first)",
                        c.get("name").and_then(Value::as_str).unwrap_or("?"),
                        path.display()
                    ));
                }
                if !current_input(&path, stls) {
                    return Outcome::new(
                        Verdict::Inconclusive(INCONCLUSIVE.into()),
                        vec![format!(
                            "WARN NOT CHECKED modal {}: no current render for {}",
                            c.get("name").and_then(Value::as_str).unwrap_or("?"),
                            path.display()
                        )],
                    );
                }
                modal_valid.push((part, path, c.clone()))
            }
            Err(e) => return usage(e),
        }
    }
    let mut warnings = 0usize;
    let mut mode_cache = BTreeMap::new();
    for (_part, path, case) in &modal_valid {
        let name = case.get("name").and_then(Value::as_str).unwrap_or("?");
        let hs = case["h_mm"].as_array().cloned().unwrap_or_default();
        let cap = case
            .get("max_dofs")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(150_000);
        let refine = case.get("refine").filter(|v| !v.is_null());
        let material =
            ["E_mpa", "nu", "density_kg_m3"].map(|field| case[field].as_f64().unwrap_or(f64::NAN));
        let fixed = case["fixed"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let fixed_key = case["fixed"].to_string();
        let refine_key = refine.map(Value::to_string);
        let stl_version = fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok().map(|modified| (modified, meta.len())));
        let mut frequencies = Vec::new();
        let mut dofs = Vec::new();
        let mut incomplete = None;
        for (level, h) in hs.iter().enumerate() {
            let step = h.as_f64().unwrap_or(f64::NAN);
            let key = stl_version.map(|version| {
                (
                    path,
                    version,
                    material.map(f64::to_bits),
                    fixed_key.clone(),
                    refine_key.clone(),
                    level,
                    step.to_bits(),
                    cap,
                )
            });
            let measured = key
                .as_ref()
                .and_then(|key| mode_cache.get(key).cloned())
                .map_or_else(
                    || {
                        crate::fea::modal::solve_level(
                            path,
                            step,
                            cap,
                            material[0],
                            material[1],
                            material[2],
                            fixed,
                            1,
                            level,
                            refine,
                        )
                    },
                    Ok,
                );
            match measured {
                Ok(result) => {
                    if let Some(key) = key {
                        mode_cache.entry(key).or_insert_with(|| result.clone());
                    }
                    dofs.push(result.dofs);
                    if let Some(values) = result.frequencies_hz {
                        frequencies.push(values[0]);
                    } else {
                        incomplete = Some(format!(
                            "WARN NOT CHECKED: DOF cap modal {name}: level {} (h {step}) has at least {} DOFs > cap {cap} -- Hint: use coarser h_mm or narrow the refinement region",
                            level + 1,
                            result.dofs
                        ));
                        break;
                    }
                }
                Err(error) => {
                    incomplete = Some(format!(
                        "WARN NOT CHECKED modal {name}: solver at level {} (h {step}): {error}",
                        level + 1
                    ));
                    break;
                }
            }
        }
        if let Some(reason) = incomplete {
            warnings += 1;
            lines.push(reason);
            continue;
        }
        let min_freq = case["min_freq_hz"].as_f64().unwrap_or_default();
        let (failed, warned) = judge_modal(name, &hs, &dofs, &frequencies, min_freq, &mut lines);
        failures += usize::from(failed);
        warnings += usize::from(warned);
    }
    lines.push(format!("DYNAMICS: {} bodies, {} axes, {} modal case(s); {failures} failure(s), {warnings} not checked",bodies_in.len(),axes.len(),modals.len()));
    let verdict = if failures > 0 {
        Verdict::Fail
    } else if warnings > 0 {
        Verdict::Inconclusive(INCONCLUSIVE.into())
    } else {
        Verdict::Pass
    };
    Outcome::new(verdict, lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frozen_modal_stub_series_verdicts() {
        let hs = vec![
            serde_json::json!(5.0),
            serde_json::json!(2.5),
            serde_json::json!(1.6),
        ];
        let dofs = vec![8000, 40000, 120000];
        let mut lines = vec![];
        let (failed, warned) =
            judge_modal("ok", &hs, &dofs, &[209.4, 209.1, 209.0], 150.0, &mut lines);
        assert_eq!((failed, warned), (false, false));
        assert!(lines.join("\n").contains("f1 209.40 / 209.10 / 209.00 Hz"));
        lines.clear();
        let (failed, warned) =
            judge_modal("ok", &hs, &dofs, &[209.4, 209.1, 209.0], 250.0, &mut lines);
        assert_eq!((failed, warned), (true, false));
        assert!(lines.join("\n").contains("Hint: stiffen"));
        lines.clear();
        let (failed, warned) = judge_modal(
            "jitter",
            &hs,
            &dofs,
            &[300.0, 240.0, 232.0],
            150.0,
            &mut lines,
        );
        assert_eq!((failed, warned), (false, true));
        assert!(lines.join("\n").contains("25.0 %, 3.4 %"));
        assert_eq!(EXIT_MAP.code_for(&Verdict::Pass), 0);
        assert_eq!(EXIT_MAP.code_for(&Verdict::Fail), 3);
        assert_eq!(
            EXIT_MAP.code_for(&Verdict::Inconclusive(INCONCLUSIVE.into())),
            5
        );
        assert_eq!(
            EXIT_MAP.code_for(&Verdict::NotApplicable(NO_CASES.into())),
            2
        );
        assert_eq!(EXIT_MAP.code_for(&Verdict::Usage("bad config".into())), 4);
    }
    fn tetra() -> Mesh {
        Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            faces: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        }
    }
    #[test]
    fn closed_tetra_mass_and_center_are_exact() {
        let b = match mass_props(&tetra(), 1000.0, "tetra") {
            Ok(body) => body,
            Err(error) => panic!("expected tetra mass properties, got {error}"),
        };
        assert!((b.mass - 1000.0 / 6e9).abs() < 1e-15);
        assert!(
            (b.com[0] - 0.25).abs() < 1e-12
                && (b.com[1] - 0.25).abs() < 1e-12
                && (b.com[2] - 0.25).abs() < 1e-12
        );
        assert!(b.inertia[0][0] > 0.0 && b.inertia[0][1].abs() > 0.0);
    }
    #[test]
    fn rotary_axis_inertia_includes_parallel_axis_term() {
        let b = Body {
            mass: 2.0,
            com: [1000.0, 0.0, 0.0],
            inertia: [[1.0, 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        };
        assert!((inertia_axis(b, [0., 0., 0.], [0., 0., 2.]) - 3.0).abs() < 1e-12);
    }
    #[test]
    fn modal_config_requires_three_levels_and_a_fixed_selector() {
        let valid = serde_json::json!({"name":"m","part":"x.stl","E_mpa":1,"nu":0.3,"density_kg_m3":1,"min_freq_hz":1,"h_mm":[3,2,1],"fixed":[{"plane":"x","at":0,"dof":"x"}]});
        assert!(modal_validate(&valid).is_ok());
        let mut missing_location = valid;
        missing_location["fixed"][0] = serde_json::json!({"dof":"x"});
        assert!(modal_validate(&missing_location).is_err());
        assert!(modal_validate(&serde_json::json!({"name":"m","part":"x.stl","E_mpa":1,"nu":0.3,"density_kg_m3":1,"min_freq_hz":1,"h_mm":[2,1]})).is_err());
    }
}
