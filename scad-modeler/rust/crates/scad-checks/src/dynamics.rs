//! Rigid-body mass properties and actuator sizing from declared dynamics data.
//!
//! Geometry is measured from closed, consistently wound STL solids. Flexible
//! modal analysis uses the native tetrahedral FEA backend.

use crate::check_fits::push_record;
use crate::scad_render::significant;
use scad_core::formula;
use scad_core::model::Model;
use scad_core::record::{EvidenceClass, Geometry, Judged, Measured, Record, Sense, Source};
use scad_core::{Checked, ExitMap, Outcome, Verdict, num};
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
pub(crate) struct Body {
    pub(crate) mass: f64,
    pub(crate) com: [f64; 3],
    pub(crate) inertia: [[f64; 3]; 3],
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}
fn vec3(v: Option<&Value>, key: &str, name: &str) -> Result<[f64; 3], String> {
    num::finite_array::<3>(v.unwrap_or(&Value::Null), key)
        .map_err(|e| format!("{name}: {key} needs [x, y, z]: {e}"))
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
    let n = num::finite(value, key).map_err(|e| {
        format!("{name}: missing or bad {key} (no default: take it from the datasheet): {e}")
    })?;
    if zero_ok {
        num::nonneg(n, key)
    } else {
        num::positive(n, key)
    }
    .map_err(|e| format!("{name}: {e}"))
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
pub(crate) fn mass_props(mesh: &Mesh, rho: f64, label: &str) -> Result<Body, String> {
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
fn resolve_dynamic_part(
    model: &Model,
    name: &str,
) -> Result<String, scad_core::model::ResolveError> {
    if name.ends_with(".stl") {
        Ok(name.to_owned())
    } else {
        crate::model::resolve_part_or_name(model, name)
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
/// A dynamics.json record: id `<file> <list>[<name>]`, one rule for bodies, axes and modal cases.
fn record(
    spec: &Source,
    list: &str,
    name: &str,
    verdict: Judged,
    class: EvidenceClass,
    geometry: Vec<Geometry>,
) -> Record {
    let mut r = Record::new(
        format!("{} {list}[{name}]", spec.name),
        "dynamics",
        env!("CARGO_PKG_VERSION"),
        verdict,
        class,
    );
    if spec.sha256.is_none() && verdict == Judged::Pass {
        r.verdict = Judged::Inconclusive;
    }
    r.derived_from.geometry = geometry;
    r.derived_from.requirement_source = Some(spec.clone());
    r.derived_from.material_source = Some(Source {
        name: format!("{} (declared density / material values)", spec.name),
        sha256: spec.sha256.clone(),
    });
    r
}

fn ratio(value: f64, limit: f64) -> Measured {
    Measured {
        value,
        unit: "1".into(),
        uncertainty: None,
        limit,
        sense: Sense::AtLeast,
    }
}

/// The outcome with its records. A PASS record that cannot be written (missing geometry hash)
/// makes the check INCONCLUSIVE, never PASS; a FAIL stays a FAIL.
fn finish(mut lines: Vec<String>, records: &[Record], failures: usize, warnings: usize) -> Outcome {
    let mut values = Vec::new();
    let untraceable: Vec<String> = records
        .iter()
        .filter_map(|r| push_record(r, &mut values).err())
        .collect();
    let warnings = warnings + untraceable.len();
    lines.extend(untraceable);
    let judged_count = records
        .iter()
        .filter(|record| {
            matches!(
                record.verdict,
                Judged::Pass | Judged::Fail | Judged::Inconclusive
            )
        })
        .count();
    let verdict = if failures > 0 {
        Verdict::Fail
    } else if warnings > 0 {
        Verdict::Inconclusive(INCONCLUSIVE.into())
    } else if judged_count == 0 {
        Verdict::NotApplicable(NO_CASES.into())
    } else {
        Checked::new(judged_count).map_or(Verdict::Done, Verdict::Passed)
    };
    Outcome {
        json: Some(serde_json::json!({ "records": values })),
        ..Outcome::new(verdict, lines)
    }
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
    if let Some(excitations) = c.get("excitations") {
        let rows = excitations
            .as_array()
            .ok_or_else(|| format!("modal {name}: excitations must be an array"))?;
        for (i, excitation) in rows.iter().enumerate() {
            let label = format!("modal {name} excitations[{i}]");
            if excitation
                .get("scenario")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                return Err(format!("{label}: scenario must be non-empty"));
            }
            if excitation
                .get("source")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                return Err(format!("{label}: source must be non-empty"));
            }
            if excitation
                .get("reason")
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim().is_empty())
            {
                return Err(format!("{label}: reason is required and must be non-empty"));
            }
            let rpm = excitation.get("rpm");
            let hz = excitation.get("hz");
            if rpm.is_some() == hz.is_some() {
                return Err(format!("{label}: exactly one of rpm or hz is required"));
            }
            let speed_key = if rpm.is_some() { "rpm" } else { "hz" };
            num::finite(&excitation[speed_key], speed_key)
                .and_then(|v| num::positive(v, speed_key))
                .map_err(|e| format!("{label}: {speed_key} must be positive and finite: {e}"))?;
            let separation = num::finite(&excitation["separation"], "separation")
                .map_err(|e| format!("{label}: separation is required: {e}"))?;
            if !(0.0..1.0).contains(&separation) {
                return Err(format!("{label}: separation must be in (0, 1)"));
            }
            if let Some(orders) = excitation.get("orders") {
                let orders = orders.as_array().filter(|a| !a.is_empty()).ok_or_else(|| {
                    format!("{label}: orders must be a non-empty array of positive integers")
                })?;
                if orders
                    .iter()
                    .any(|order| order.as_u64().is_none_or(|n| n == 0))
                {
                    return Err(format!("{label}: orders must be positive integers"));
                }
            }
        }
    }
    if let Some(targets) = c.get("target_frequencies_hz") {
        let targets = targets
            .as_array()
            .filter(|values| values.len() == 3)
            .ok_or_else(|| format!("modal {name}: target_frequencies_hz needs three values"))?;
        if targets.iter().any(|value| {
            num::finite(value, "target_frequencies_hz")
                .and_then(|value| num::positive(value, "target_frequencies_hz"))
                .is_err()
        }) {
            return Err(format!(
                "modal {name}: target_frequencies_hz needs three positive values"
            ));
        }
        let tolerances = c
            .get("tolerance_rel")
            .and_then(Value::as_array)
            .filter(|values| values.len() == 3)
            .ok_or_else(|| format!("modal {name}: tolerance_rel needs three values"))?;
        if tolerances.iter().any(|value| {
            num::finite(value, "tolerance_rel")
                .and_then(|value| num::positive(value, "tolerance_rel"))
                .is_err()
        }) {
            return Err(format!(
                "modal {name}: tolerance_rel needs three positive values"
            ));
        }
    }
    let nu = num::finite(&c["nu"], "nu").map_err(|e| format!("modal {name}: {e}"))?;
    if !(0.0..0.5).contains(&nu) {
        return Err(format!("modal {name}: nu must be in [0, 0.5)"));
    }
    let hs = c
        .get("h_mm")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("modal {name}: h_mm needs >= 3 mesh levels (coarse to fine)"))?;
    if hs.len() < 3
        || hs.iter().any(|h| {
            num::finite(h, "h_mm")
                .and_then(|v| num::positive(v, "h_mm"))
                .is_err()
        })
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

/// Relative change of each mode over the last two refinements: the criterion that judges mode 1,
/// applied to every mode. A mode missing at some level has no figure (infinite).
fn mode_convergence(sets: &[Vec<f64>]) -> Vec<f64> {
    let Some(last) = sets.last() else {
        return Vec::new();
    };
    (0..last.len())
        .map(|mode| {
            let values: Option<Vec<f64>> = sets.iter().map(|set| set.get(mode).copied()).collect();
            values
                .filter(|values| values.len() >= 3)
                .map_or(f64::INFINITY, |values| {
                    values
                        .windows(2)
                        .rev()
                        .take(2)
                        .map(|pair| (pair[1] - pair[0]).abs() / pair[1].abs().max(1e-30))
                        .fold(0.0, f64::max)
                })
        })
        .collect()
}

/// Judge each mode against the excitations. `convergence[k]` is mode k+1's own figure (relative change
/// over the last two refinements); the separation band is widened by it. A mode with a figure of 5 % or
/// more whose widened band touches the excitation is not decided (second flag), unless the plain band
/// is already touched (failure).
fn judge_excitations(
    name: &str,
    excitations: &[Value],
    natural: &[f64],
    convergence: &[f64],
    lines: &mut Vec<String>,
) -> (bool, bool) {
    let mut failed = false;
    let mut unverified = false;
    for excitation in excitations {
        let scenario = excitation["scenario"].as_str().unwrap_or("?");
        // Fields were checked by `modal_validate`; these reads only pick rpm or hz.
        let source = if let Ok(rpm) = num::finite(&excitation["rpm"], "rpm") {
            rpm / 60.0
        } else {
            num::finite(&excitation["hz"], "hz").unwrap_or_default()
        };
        let orders: Vec<u64> = excitation
            .get("orders")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).collect::<Vec<u64>>())
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| vec![1]);
        let separation = num::finite(&excitation["separation"], "separation").unwrap_or_default();
        for order in orders {
            let fe = source * order as f64;
            if natural.is_empty() || fe > natural.iter().copied().fold(0.0_f64, f64::max) {
                lines.push(format!("UNVERIFIED modal {name}: excitation {fe:.6} Hz (order {order}, scenario {scenario}) is above highest computed mode"));
                unverified = true;
                continue;
            }
            for (index, fn_hz) in natural.iter().enumerate() {
                let figure = convergence.get(index).copied().unwrap_or(f64::INFINITY);
                let gap = (fn_hz - fe).abs();
                if gap < separation * fe {
                    lines.push(format!("FAIL modal {name}: mode {} f_n {fn_hz:.6} Hz conflicts with f_e {fe:.6} Hz, order {order}, scenario {scenario}", index + 1));
                    failed = true;
                } else if gap < (separation + figure) * fe {
                    if figure < 0.05 {
                        lines.push(format!("FAIL modal {name}: mode {} f_n {fn_hz:.6} Hz conflicts with f_e {fe:.6} Hz, order {order}, scenario {scenario} (separation {separation} widened by this mode's convergence figure {:.2} %)", index + 1, 100.0 * figure));
                        failed = true;
                    } else {
                        lines.push(format!("UNVERIFIED modal {name}: mode {} f_n {fn_hz:.6} Hz is not converged (changes {:.1} % over the last refinements); its widened band touches f_e {fe:.6} Hz, order {order}, scenario {scenario} -- Hint: a finer h_mm for this mode", index + 1, 100.0 * figure));
                        unverified = true;
                    }
                }
            }
        }
    }
    (failed, unverified)
}

fn judge_modal_benchmark(
    name: &str,
    hs: &[Value],
    per_level: &[Vec<f64>],
    targets: &[Value],
    tolerances: &[Value],
    lines: &mut Vec<String>,
) -> (bool, bool) {
    let mut failed = false;
    let mut inconclusive = false;
    for (mode, (target, tolerance)) in targets.iter().zip(tolerances).enumerate() {
        // A square beam has two equal bending frequencies for each bending order.
        // Compare the lowest frequency in each pair (indices 0, 2 and 4).
        // shortcut: assumes no torsional/axial mode below bending mode 3 (here torsion ~737 Hz > 712 Hz),
        // classify modes by shape before reusing this for other sections.
        let index = 2 * mode;
        let values = per_level
            .iter()
            .filter_map(|set| set.get(index).copied())
            .collect::<Vec<_>>();
        let grids = hs
            .iter()
            .rev()
            .zip(values.iter().rev())
            .map(|(h, value)| (num::finite(h, "h_mm").unwrap_or(f64::NAN), *value))
            .collect::<Vec<_>>();
        let target = num::finite(target, "target_frequencies_hz").unwrap_or(f64::NAN);
        let tolerance = num::finite(tolerance, "tolerances").unwrap_or(f64::NAN);
        match scad_core::convergence::analyze(&grids) {
            Ok(result) if result.status == scad_core::convergence::Status::Monotone => {
                if let Some(extrapolated) = result.extrapolated {
                    let error = (extrapolated - target).abs() / target;
                    let passed = error <= tolerance;
                    lines.push(format!(
                        "{} FEA modal benchmark mode {}: measured {:.6} Hz, extrapolated {:.6} Hz, target {:.6} Hz, relative error {:.3} %, GCI {:.3} % (tolerance {:.3} %) [lowest of bending pair]",
                        if passed { "PASS" } else { "FAIL" }, mode + 1,
                        values.last().copied().unwrap_or_default(), extrapolated, target,
                        100.0 * error, result.gci_fine_percent.unwrap_or(f64::NAN), 100.0 * tolerance
                    ));
                    failed |= !passed;
                } else {
                    inconclusive = true;
                    lines.push(format!(
                        "INCONCLUSIVE FEA modal benchmark mode {}: extrapolation unavailable",
                        mode + 1
                    ));
                }
            }
            Ok(result) => {
                inconclusive = true;
                lines.push(format!(
                    "INCONCLUSIVE FEA modal benchmark mode {}: convergence status {:?}",
                    mode + 1,
                    result.status
                ));
            }
            Err(error) => {
                inconclusive = true;
                lines.push(format!(
                    "INCONCLUSIVE FEA modal benchmark mode {}: {error}",
                    mode + 1
                ));
            }
        }
    }
    let _ = name;
    (failed, inconclusive)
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
    let model = crate::model::instances(project_dir, None);
    run_with_artifacts(project_dir, build_dir, dynamics_file, &model, None)
}

pub(crate) fn run_with_artifacts(
    project_dir: &Path,
    build_dir: &Path,
    dynamics_file: &Path,
    model: &Model,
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
    let source = Source {
        name: file
            .file_name()
            .map_or_else(|| file.to_string_lossy(), |n| n.to_string_lossy())
            .into_owned(),
        sha256: crate::validate::hash(&file),
    };
    let mut records = Vec::new();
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
    let mut bodies = BTreeMap::<String, (Body, Geometry)>::new();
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
        let resolved = match resolve_dynamic_part(model, part) {
            Ok(part) => part,
            Err(error) => return usage(format!("{}: {error}", file.display())),
        };
        let path = body_path(project, &build, &resolved);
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
        let geometry = Geometry {
            path: path.display().to_string(),
            sha256: crate::validate::hash(&path),
            repaired: false,
        };
        // Informational: mass properties are reported, not judged against a limit.
        let mut r = record(
            &source,
            "bodies",
            part,
            Judged::NotApplicable,
            EvidenceClass::Estimated,
            vec![geometry.clone()],
        );
        r.severity = "info".into();
        r.applicability = "informational".into();
        r.formulas = vec![
            formula::MASS_007,
            formula::MASS_011,
            formula::MASS_012,
            formula::MASS_013,
        ];
        r.assumptions =
            vec!["uniform density from dynamics.json, closed consistently wound mesh".into()];
        r.derived_from.solver = Some("signed tetrahedra (mass properties)".into());
        records.push(r);
        bodies.insert(resolved, (body, geometry));
    }
    if !bodies.is_empty() {
        let mass: f64 = bodies.values().map(|(b, _)| b.mass).sum();
        let cm = std::array::from_fn(|i| {
            bodies.values().map(|(b, _)| b.mass * b.com[i]).sum::<f64>() / mass
        });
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
            let p = match resolve_dynamic_part(model, p) {
                Ok(part) => part,
                Err(error) => return usage(format!("{}: {error}", file.display())),
            };
            match bodies.get_key_value(&p) {
                Some((name, (b, g))) => selected.push((name.as_str(), *b, g.clone())),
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
                    .map(|(_, b, _)| inertia_axis(*b, point, direction))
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
                records.push(axis_record(&source, name, &selected, margin, safety, true));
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
                let mass = selected.iter().map(|(_, b, _)| b.mass).sum::<f64>();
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
                records.push(axis_record(&source, name, &selected, margin, safety, false));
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
    let scenario_ids = if modals.iter().any(|c| c.get("excitations").is_some()) {
        let scenario_file = project.join("scenarios.json");
        let parsed = fs::read_to_string(&scenario_file)
            .map_err(|e| format!("{}: {e}", scenario_file.display()))
            .and_then(|s| {
                serde_json::from_str::<Value>(&s).map_err(|e| format!("scenarios.json: {e}"))
            });
        let parsed = match parsed {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
        let Some(required) = parsed["required"].as_array() else {
            return usage("scenarios.json must contain required array");
        };
        required
            .iter()
            .filter_map(|row| row["id"].as_str().map(str::to_owned))
            .collect::<std::collections::BTreeSet<_>>()
    } else {
        std::collections::BTreeSet::new()
    };
    for c in &modals {
        match modal_validate(c) {
            Ok(part) => {
                for excitation in c
                    .get("excitations")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let id = excitation["scenario"].as_str().unwrap_or("");
                    if !scenario_ids.contains(id) {
                        return usage(format!(
                            "modal {}: excitation names unknown scenario id {id}",
                            c["name"].as_str().unwrap_or("?")
                        ));
                    }
                }
                let part = match resolve_dynamic_part(model, &part) {
                    Ok(part) => part,
                    Err(error) => return usage(format!("{}: {error}", file.display())),
                };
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
        let material = ["E_mpa", "nu", "density_kg_m3"]
            .map(|field| num::finite(&case[field], field).unwrap_or(f64::NAN));
        let fixed = case["fixed"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let fixed_key = case["fixed"].to_string();
        let refine_key = refine.map(Value::to_string);
        let stl_version = fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok().map(|modified| (modified, meta.len())));
        let mut frequencies = Vec::new();
        let mut frequency_sets = Vec::new();
        let mut dofs = Vec::new();
        let mut incomplete = None;
        for (level, h) in hs.iter().enumerate() {
            let step = num::finite(h, "h_mm").unwrap_or(f64::NAN);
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
                            if case.get("target_frequencies_hz").is_some() {
                                6
                            } else if case.get("excitations").is_some() {
                                // modal::solve_level computes at most 10 eigenpairs and asks for 2 spare.
                                8
                            } else {
                                1
                            },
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
                        frequency_sets.push(values);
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
        let min_freq = num::finite(&case["min_freq_hz"], "min_freq_hz").unwrap_or_default();
        let mut r = record(
            &source,
            "modal",
            name,
            Judged::Inconclusive,
            EvidenceClass::Simulated,
            vec![Geometry {
                path: path.display().to_string(),
                sha256: crate::validate::hash(path),
                repaired: false,
            }],
        );
        r.derived_from.solver = Some("scad-checks fea::modal (tetrahedral FEA)".into());
        r.assumptions = vec![
            "linear elastic isotropic material from dynamics.json; fixed regions as declared"
                .into(),
            "converged when f1 changes < 5 % on both last two refinements".into(),
            "FEA modal formulas (docs/formulas.md F17, F18) have no formula registry entry yet"
                .into(),
        ];
        if let Some(reason) = incomplete {
            warnings += 1;
            lines.push(reason);
            records.push(r);
            continue;
        }
        let (mut failed, mut warned) = if let (Some(targets), Some(tolerances)) = (
            case.get("target_frequencies_hz").and_then(Value::as_array),
            case.get("tolerance_rel").and_then(Value::as_array),
        ) {
            judge_modal_benchmark(name, &hs, &frequency_sets, targets, tolerances, &mut lines)
        } else {
            judge_modal(name, &hs, &dofs, &frequencies, min_freq, &mut lines)
        };
        if let Some(excitations) = case.get("excitations").and_then(Value::as_array) {
            let natural = frequency_sets.last().map(Vec::as_slice).unwrap_or(&[]);
            let convergence = mode_convergence(&frequency_sets);
            let (excitation_failed, excitation_unverified) =
                judge_excitations(name, excitations, natural, &convergence, &mut lines);
            failed |= excitation_failed;
            warned |= excitation_unverified;
        }
        r.verdict = if failed {
            Judged::Fail
        } else if warned {
            Judged::Inconclusive
        } else {
            Judged::Pass
        };
        r.measured = frequencies.last().map(|f1| Measured {
            value: *f1,
            unit: "Hz".into(),
            uncertainty: None,
            limit: min_freq,
            sense: Sense::AtLeast,
        });
        records.push(r);
        failures += usize::from(failed);
        warnings += usize::from(warned);
    }
    lines.push(format!("DYNAMICS: {} bodies, {} axes, {} modal case(s); {failures} failure(s), {warnings} not checked",bodies_in.len(),axes.len(),modals.len()));
    finish(lines, &records, failures, warnings)
}

/// Record of one actuator axis: an ESTIMATED rigid-body sizing from mesh mass properties.
fn axis_record(
    spec: &Source,
    name: &str,
    selected: &[(&str, Body, Geometry)],
    margin: f64,
    safety: f64,
    rotary: bool,
) -> Record {
    let mut r = record(
        spec,
        "axes",
        name,
        if margin < safety {
            Judged::Fail
        } else {
            Judged::Pass
        },
        EvidenceClass::Estimated,
        selected.iter().map(|(_, _, g)| g.clone()).collect(),
    );
    // An infinite margin (nothing to drive) has no JSON number; the verdict still says PASS.
    r.measured = margin.is_finite().then(|| ratio(margin, safety));
    r.derived_from.solver = Some("rigid body (signed tetrahedra)".into());
    if rotary {
        r.formulas = vec![
            formula::MASS_007,
            formula::MASS_011,
            formula::MASS_012,
            formula::MASS_013,
            formula::MASS_014,
        ];
        r.assumptions = vec![
            "rigid bodies, uniform density; J about the axis by the parallel-axis theorem".into(),
            "required torque (J_motor + J / (i^2 eta)) alpha i + (T_load + T_friction) / (i eta); motor, load and gear values are declared, not measured".into(),
        ];
    } else {
        r.formulas = vec![formula::MASS_007, formula::MASS_011];
        r.assumptions = vec![
            "rigid bodies, uniform density".into(),
            "required force (m + m_extra) a + F_load + F_friction; motor and load values are declared, not measured".into(),
        ];
    }
    r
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
        assert_eq!(EXIT_MAP.code_for(&Verdict::Done), 0);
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

    #[test]
    fn modal_excitation_judge_fails_resonance_passes_safe_band_and_marks_uncovered() {
        let close = serde_json::json!({"scenario":"run","rpm":2500.0,"orders":[1],"separation":0.2,"reason":"motor operating range","source":"motor datasheet"});
        let safe = serde_json::json!({"scenario":"run","rpm":600.0,"orders":[1,2],"separation":0.2,"reason":"motor operating range","source":"motor datasheet"});
        let mut lines = vec![];
        let settled = [0.0, 0.0];
        let (failed, unverified) =
            judge_excitations("beam", &[close], &[41.8, 260.0], &settled, &mut lines);
        assert!(failed && !unverified);
        assert!(
            lines.join("\n").contains("mode 1")
                && lines.join("\n").contains("order 1")
                && lines.join("\n").contains("scenario run")
        );
        lines.clear();
        let (failed, unverified) =
            judge_excitations("beam", &[safe], &[41.8, 260.0], &settled, &mut lines);
        assert!(!failed && !unverified, "{}", lines.join("\n"));
        let high = serde_json::json!({"scenario":"run","hz":300.0,"separation":0.2,"reason":"range","source":"datasheet"});
        let (failed, unverified) =
            judge_excitations("beam", &[high], &[41.8, 260.0], &settled, &mut lines);
        assert!(!failed && unverified);
        assert!(lines.last().unwrap().contains("UNVERIFIED"));
    }

    fn excitation_at(hz: f64, separation: f64) -> Value {
        serde_json::json!({"scenario":"run","hz":hz,"separation":separation,"reason":"range","source":"datasheet"})
    }

    #[test]
    fn mode_convergence_is_the_last_two_changes_of_each_mode() {
        let sets = vec![vec![100.0, 300.0], vec![101.0, 270.0], vec![101.0, 255.0]];
        let figures = mode_convergence(&sets);
        assert!((figures[0] - 0.01 / 1.01).abs() < 1e-12, "{figures:?}");
        assert!((figures[1] - 30.0 / 270.0).abs() < 1e-12, "{figures:?}");
        // A mode missing from one level has no figure.
        let ragged = vec![vec![100.0, 300.0], vec![101.0], vec![101.0, 255.0]];
        assert!(mode_convergence(&ragged)[1].is_infinite());
    }

    #[test]
    fn an_unconverged_mode_near_the_excitation_is_inconclusive_not_pass() {
        // Mode 2 sits 7 % above the excitation: outside the 2 % band, but it still moves 6 % per refinement.
        let excitation = excitation_at(100.0, 0.02);
        let natural = [300.0, 107.0];
        let mut lines = vec![];
        let (failed, unverified) = judge_excitations(
            "m",
            std::slice::from_ref(&excitation),
            &natural,
            &[0.01, 0.06],
            &mut lines,
        );
        assert!(!failed && unverified, "{}", lines.join("\n"));
        assert!(lines.join("\n").contains("mode 2"), "{lines:?}");
        // Control: the same modes with mode 2 converged to 1 % stay PASS (7 % > 2 % + 1 %).
        lines.clear();
        let (failed, unverified) = judge_excitations(
            "m",
            std::slice::from_ref(&excitation),
            &natural,
            &[0.01, 0.01],
            &mut lines,
        );
        assert!(!failed && !unverified, "{}", lines.join("\n"));
        // Control: an unconverged mode whose widened band (2 % + 6 %) stays clear of the excitation passes.
        lines.clear();
        let (failed, unverified) = judge_excitations(
            "m",
            &[excitation],
            &[300.0, 109.0],
            &[0.01, 0.06],
            &mut lines,
        );
        // (9 % clear of the excitation; widened band 2 % + 6 % = 8 %.)
        assert!(!failed && !unverified, "{}", lines.join("\n"));
    }

    #[test]
    fn a_converged_mode_widens_the_band_by_its_own_figure_and_fail_beats_inconclusive() {
        let excitation = excitation_at(100.0, 0.02);
        let mut lines = vec![];
        // 3 % away, figure 2 %: widened band 4 % touches it, the mode is converged: conflict.
        let (failed, unverified) = judge_excitations(
            "m",
            std::slice::from_ref(&excitation),
            &[103.0],
            &[0.02],
            &mut lines,
        );
        assert!(failed && !unverified, "{}", lines.join("\n"));
        // Plain band touched by one mode, an unconverged neighbour only widened: FAIL stays reported.
        lines.clear();
        let (failed, unverified) = judge_excitations(
            "m",
            &[excitation],
            &[101.0, 107.0],
            &[0.01, 0.06],
            &mut lines,
        );
        assert!(failed && unverified, "{}", lines.join("\n"));
    }

    #[test]
    fn modal_excitation_trust_boundary_rejects_bad_fields() {
        let base = serde_json::json!({"name":"m","part":"x.stl","E_mpa":1,"nu":0.3,"density_kg_m3":1,"min_freq_hz":1,"h_mm":[3,2,1],"fixed":[{"plane":"x","at":0}],"excitations":[{"scenario":"run","source":"datasheet","rpm":600,"separation":0.2,"reason":"operating range"}]});
        assert!(modal_validate(&base).is_ok());
        for (field, value) in [
            ("reason", serde_json::json!("")),
            ("separation", serde_json::json!(1.0)),
            ("rpm", serde_json::json!(-1.0)),
        ] {
            let mut bad = base.clone();
            bad["excitations"][0][field] = value;
            assert!(modal_validate(&bad).is_err(), "field {field}");
        }
        let mut bad_order = base.clone();
        bad_order["excitations"][0]["orders"] = serde_json::json!([1.5]);
        assert!(modal_validate(&bad_order).is_err());
    }

    #[test]
    fn cantilever_modal_benchmark_accepts_targets_and_rejects_ten_percent_density_mutation() {
        let hs = vec![
            serde_json::json!(40.0),
            serde_json::json!(20.0),
            serde_json::json!(10.0),
        ];
        let targets = vec![
            serde_json::json!(41.78),
            serde_json::json!(261.80),
            serde_json::json!(733.06),
        ];
        let tolerances = vec![
            serde_json::json!(0.01),
            serde_json::json!(0.03),
            serde_json::json!(0.03),
        ];
        let base = [
            vec![41.9, 41.9, 261.9, 261.9, 733.2, 733.2],
            vec![41.84, 41.84, 261.85, 261.85, 733.12, 733.12],
            vec![41.80, 41.80, 261.82, 261.82, 733.08, 733.08],
        ];
        let mut lines = vec![];
        let (failed, inconclusive) =
            judge_modal_benchmark("beam", &hs, &base, &targets, &tolerances, &mut lines);
        assert_eq!((failed, inconclusive), (false, false));
        assert!(lines.join("\n").contains("mode 1"));
        assert!(lines.join("\n").contains("lowest of bending pair"));

        let rho_scaled = base.map(|level| {
            level
                .into_iter()
                .map(|frequency| frequency / 1.1_f64.sqrt())
                .collect::<Vec<_>>()
        });
        lines.clear();
        let (failed, _) =
            judge_modal_benchmark("beam", &hs, &rho_scaled, &targets, &tolerances, &mut lines);
        assert!(failed, "rho x 1.1 must fail mode 1: {}", lines.join("\n"));
        assert!(lines.join("\n").contains("FAIL FEA modal benchmark mode 1"));
    }

    /// Mirtich (1996) Table 1 test tetrahedron: convex hull of the origin, 5i, 4j and 3k.
    fn mirtich_tetra() -> Mesh {
        Mesh {
            vertices: vec![[0., 0., 0.], [5., 0., 0.], [0., 4., 0.], [0., 0., 3.]],
            faces: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        }
    }

    // Formula registry MASS-007/011/012/013/014 reference: Mirtich (1996) Table 1 gives for this
    // tetrahedron T1 = 10, Tx = 12.5, Ty = 10, Tz = 7.5, Tx2 = 25, Ty2 = 16, Tz2 = 9, Txy = 10,
    // Tyz = 6, Tzx = 7.5 (mm units). The code integrates about the centre of mass directly; the
    // expected central values here come from Mirtich eqs. (6-17) (transfer of axis).
    #[test]
    fn formula_mass_011_014_reference_mirtich_tetrahedron() {
        let rho = 1000.0;
        let b = mass_props(&mirtich_tetra(), rho, "tetra").unwrap_or_else(|e| panic!("{e}"));
        let (t1, tx, ty, tz) = (10.0, 12.5, 10.0, 7.5);
        let (tx2, ty2, tz2, txy, tyz, tzx) = (25.0, 16.0, 9.0, 10.0, 6.0, 7.5);
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * b.abs().max(1e-30);
        // MASS-007 m = rho V, MASS-011 V = T1 (mm3 -> m3 is 1e-9).
        assert!(close(b.mass, rho * t1 * 1e-9), "{}", b.mass);
        // MASS-012 centre of mass (Tx, Ty, Tz) / T1.
        for (c, want) in b.com.iter().zip([tx / t1, ty / t1, tz / t1]) {
            assert!((c - want).abs() < 1e-12, "{c} {want}");
        }
        // MASS-013 + MASS-014: central tensor = origin integrals minus the transfer term (kg m2).
        let k = rho * 1e-15;
        let m = rho * t1;
        let r = [tx / t1, ty / t1, tz / t1];
        let want = [
            [
                ty2 + tz2 - m / rho * (r[1] * r[1] + r[2] * r[2]),
                -(txy - m / rho * r[0] * r[1]),
                -(tzx - m / rho * r[2] * r[0]),
            ],
            [
                -(txy - m / rho * r[0] * r[1]),
                tz2 + tx2 - m / rho * (r[2] * r[2] + r[0] * r[0]),
                -(tyz - m / rho * r[1] * r[2]),
            ],
            [
                -(tzx - m / rho * r[2] * r[0]),
                -(tyz - m / rho * r[1] * r[2]),
                tx2 + ty2 - m / rho * (r[0] * r[0] + r[1] * r[1]),
            ],
        ];
        for i in 0..3 {
            for j in 0..3 {
                assert!(
                    (b.inertia[i][j] - want[i][j] * k).abs() < 1e-12 * k,
                    "I[{i}][{j}] {} vs {}",
                    b.inertia[i][j],
                    want[i][j] * k
                );
            }
        }
        // MASS-014 back to the origin z axis: rho (Tx2 + Ty2).
        let jz = inertia_axis(b, [0.0; 3], [0.0, 0.0, 1.0]);
        assert!(close(jz, rho * (tx2 + ty2) * k / rho), "{jz}");
    }

    #[test]
    fn formula_mass_011_014_negative_open_or_flat_mesh_is_rejected() {
        let mut open = mirtich_tetra();
        open.faces.pop();
        assert!(mass_props(&open, 1000.0, "open").is_err());
        // Without the parallel-axis term the origin-axis inertia would be the central one only.
        let b = mass_props(&mirtich_tetra(), 1000.0, "tetra").unwrap_or_else(|e| panic!("{e}"));
        assert!(inertia_axis(b, [0.0; 3], [0.0, 0.0, 1.0]) > b.inertia[2][2] * 1.5);
    }

    fn scratch(spec: &serde_json::Value) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("scad-dyn-rec-{}", scad_core::unique_suffix()));
        let stl = "solid t\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 0 40 0\nvertex 50 0 0\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 50 0 0\nvertex 0 0 30\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 0 0 30\nvertex 0 40 0\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 50 0 0\nvertex 0 40 0\nvertex 0 0 30\nendloop\nendfacet\nendsolid t\n";
        fs::create_dir_all(&root).unwrap_or_default();
        fs::create_dir_all(root.join("parts")).unwrap_or_default();
        fs::write(root.join("parts/arm.stl.scad"), "cube(1);").unwrap_or_default();
        fs::write(root.join("arm.stl"), stl).unwrap_or_default();
        fs::write(root.join("dynamics.json"), spec.to_string()).unwrap_or_default();
        root
    }

    fn axis(name: &str, torque: f64) -> serde_json::Value {
        serde_json::json!({"name": name, "type": "rotary", "parts": ["arm.stl"], "point_mm": [0, 0, 0], "dir": [0, 0, 1], "alpha_rad_s2": 10, "load_torque_Nm": 0.01, "motor_inertia_kgm2": 0, "motor_torque_Nm": torque, "safety": 2})
    }

    #[test]
    fn dynamics_records_are_schema_valid_and_share_dynamics_json() {
        let spec = serde_json::json!({"bodies": [{"part": "arm.stl", "density_kg_m3": 1240}],
            "axes": [axis("ok", 1.0), axis("weak", 0.001)]});
        let root = scratch(&spec);
        let outcome = run(&root, Path::new("build"), Path::new("dynamics.json"));
        let _ = fs::remove_dir_all(&root);
        assert_eq!(outcome.verdict, Verdict::Fail);
        let records = outcome.json.unwrap_or_default()["records"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(records.len(), 3, "{records:#?}");
        assert!(crate::records_schema_valid("check-dynamics", &records));
        assert_eq!(records[0]["id"], "dynamics.json bodies[arm.stl]");
        assert_eq!(records[0]["verdict"], "NOT_APPLICABLE");
        let ok = &records[1];
        assert_eq!(ok["id"], "dynamics.json axes[ok]");
        assert_eq!(ok["check"], "dynamics");
        assert_eq!(ok["verdict"], "PASS");
        assert_eq!(ok["evidence_class"], "ESTIMATED");
        assert_eq!(
            ok["formulas"],
            serde_json::json!(["MASS-007", "MASS-011", "MASS-012", "MASS-013", "MASS-014"])
        );
        assert_eq!(ok["measured"]["limit"], 2.0);
        assert_eq!(
            ok["derived_from"]["requirement_source"]["name"],
            "dynamics.json"
        );
        assert_eq!(
            ok["derived_from"]["requirement_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
        let geometry = &ok["derived_from"]["geometry"][0];
        assert_eq!(geometry["sha256"].as_str().map(str::len), Some(64));
        assert_eq!(
            ok["derived_from"]["material_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
        assert_eq!(records[2]["verdict"], "FAIL");
        let failed = &records[2];
        assert!(failed["derived_from"]["requirement_source"]["name"].is_string());
        assert_eq!(
            failed["derived_from"]["requirement_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
        assert!(failed["derived_from"]["material_source"]["name"].is_string());
        assert_eq!(
            failed["derived_from"]["material_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );

        let unhashed = Source {
            name: "dynamics.json".into(),
            sha256: None,
        };
        for verdict in [Judged::Pass, Judged::Fail] {
            let expected = if verdict == Judged::Pass {
                Judged::Inconclusive
            } else {
                Judged::Fail
            };
            assert_eq!(
                record(
                    &unhashed,
                    "axes",
                    "unsourced",
                    verdict,
                    EvidenceClass::Estimated,
                    vec![]
                )
                .verdict,
                expected
            );
        }
    }

    #[test]
    fn dynamics_rejects_case_ambiguous_part_names_but_accepts_exact_name() {
        let root =
            std::env::temp_dir().join(format!("scad-dyn-name-{}", scad_core::unique_suffix()));
        fs::create_dir_all(root.join("parts")).unwrap();
        fs::create_dir_all(root.join("build")).unwrap();
        let model = scad_core::model::Model {
            parts: ["Arm", "arm"]
                .into_iter()
                .map(|name| scad_core::model::Part {
                    id: scad_core::model::PartId(name.into()),
                    scad: root.join(format!("parts/{name}.scad")),
                    material: None,
                })
                .collect(),
            ..Default::default()
        };
        let spec = serde_json::json!({"bodies": [{"part":"ARM", "density_kg_m3":1000}]});
        fs::write(root.join("dynamics.json"), spec.to_string()).unwrap();
        let ambiguous = run_with_artifacts(
            &root,
            Path::new("build"),
            Path::new("dynamics.json"),
            &model,
            None,
        );
        assert!(
            matches!(ambiguous.verdict, Verdict::Usage(_)),
            "{ambiguous:?}"
        );
        assert!(ambiguous.stderr_lines.join("\n").contains("ambiguous"));

        fs::write(
            root.join("dynamics.json"),
            spec.to_string().replace("ARM", "arm"),
        )
        .unwrap();
        let exact = run_with_artifacts(
            &root,
            Path::new("build"),
            Path::new("dynamics.json"),
            &model,
            None,
        );
        assert!(
            !exact.stderr_lines.join("\n").contains("ambiguous"),
            "{exact:?}"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn dynamics_axes_sharing_dynamics_json_are_not_independent() {
        let spec = Source {
            name: "dynamics.json".into(),
            sha256: Some("a".repeat(64)),
        };
        let a = record(
            &spec,
            "axes",
            "a",
            Judged::Pass,
            EvidenceClass::Estimated,
            vec![],
        );
        let b = record(
            &spec,
            "axes",
            "b",
            Judged::Pass,
            EvidenceClass::Estimated,
            vec![],
        );
        assert!(!scad_core::record::independent(&a, &b));
        let other = Source {
            name: "other.json".into(),
            sha256: Some("b".repeat(64)),
        };
        let c = record(
            &other,
            "axes",
            "c",
            Judged::Pass,
            EvidenceClass::Estimated,
            vec![],
        );
        assert!(scad_core::record::independent(&a, &c));
    }

    #[test]
    fn dynamics_pass_record_without_geometry_hash_is_inconclusive_not_pass() {
        let spec = Source {
            name: "dynamics.json".into(),
            sha256: Some("a".repeat(64)),
        };
        let unhashed = Geometry {
            path: "arm.stl".into(),
            sha256: None,
            repaired: false,
        };
        let pass = record(
            &spec,
            "axes",
            "a",
            Judged::Pass,
            EvidenceClass::Estimated,
            vec![unhashed],
        );
        let outcome = finish(vec![], std::slice::from_ref(&pass), 0, 0);
        assert_eq!(outcome.verdict, Verdict::Inconclusive(INCONCLUSIVE.into()));
        assert!(outcome.lines[0].starts_with("INCONCLUSIVE: dynamics: no validation record"));
        let mut fail = pass;
        fail.verdict = Judged::Fail;
        assert_eq!(finish(vec![], &[fail], 1, 0).verdict, Verdict::Fail);
    }

    #[test]
    fn finish_counts_each_record_judged() {
        let rec = record(
            &Source {
                name: "dynamics.json".into(),
                sha256: Some("a".repeat(64)),
            },
            "axes",
            "a",
            Judged::Pass,
            EvidenceClass::Estimated,
            vec![],
        );
        let mut informational = rec.clone();
        informational.verdict = Judged::NotApplicable;
        let outcome = finish(vec![], &[rec.clone(), rec, informational], 0, 0);
        assert_eq!(outcome.verdict, Verdict::Passed(Checked::new(2).unwrap()));
    }

    #[test]
    fn finish_does_not_pass_when_only_informational_records_exist() {
        let rec = record(
            &Source {
                name: "dynamics.json".into(),
                sha256: Some("a".repeat(64)),
            },
            "bodies",
            "arm.stl",
            Judged::NotApplicable,
            EvidenceClass::Estimated,
            vec![],
        );
        assert_eq!(
            finish(vec![], &[rec], 0, 0).verdict,
            Verdict::NotApplicable(NO_CASES.into())
        );
    }
}
