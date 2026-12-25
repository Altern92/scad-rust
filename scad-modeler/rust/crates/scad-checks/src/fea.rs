mod calculix;
mod element;
mod mesh;
pub(crate) mod modal;
mod solve;

use scad_core::record::{
    self, Environment, EvidenceClass, Geometry, Judged, Record, UncertaintyKind,
};
use scad_core::{Checked, ExitMap, Outcome, Verdict, convergence, num};
use scad_mesh::Point;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(5),
    usage: 4,
    extra: &[("none", 2), ("solver-missing", 2)],
};

struct Selector {
    shape: Region,
    tolerance: f64,
}

enum Region {
    Plane(usize, f64),
    Box(Point, Point),
    EllipticSide { a: f64, b: f64, z: [f64; 2] },
}

fn finite(value: &Value) -> Option<f64> {
    num::finite(value, "").ok()
}

fn positive(value: &Value, key: &str) -> Result<f64, String> {
    num::finite(&value[key], key).and_then(|x| num::positive(x, key))
}

fn point(value: &Value) -> Option<Point> {
    let rows = value.as_array().filter(|row| row.len() == 3)?;
    Some([finite(&rows[0])?, finite(&rows[1])?, finite(&rows[2])?])
}

fn thermal_temperature_guard(load: ThermalLoad) -> bool {
    load.tg_c
        .map(|tg| load.initial_c >= tg - 5.0 || load.final_c >= tg - 5.0)
        .unwrap_or(load.initial_c.max(load.final_c) > 50.0)
}

fn thermal_is_orthotropic(load: &ThermalLoad) -> bool {
    load.alpha[0].to_bits() != load.alpha[1].to_bits()
        || load.alpha[1].to_bits() != load.alpha[2].to_bits()
}

impl Selector {
    fn parse(value: &Value) -> Result<Self, String> {
        let tolerance = match value.get("tol") {
            Some(value) => finite(value)
                .filter(|number| *number >= 0.0)
                .ok_or("selector tol must be finite and nonnegative")?,
            None => 0.01,
        };
        let shape = if let Some(axis) = value.get("plane") {
            let axis = match axis.as_str() {
                Some("x") => 0,
                Some("y") => 1,
                Some("z") => 2,
                _ => return Err("selector plane must be x, y or z".into()),
            };
            Region::Plane(
                axis,
                finite(&value["at"]).ok_or("plane selector needs a finite at value")?,
            )
        } else if let Some(ellipse) = value.get("ellipse") {
            let [a, b] = ellipse
                .as_array()
                .filter(|axes| axes.len() == 2)
                .and_then(|axes| Some([finite(&axes[0])?, finite(&axes[1])?]))
                .ok_or("ellipse selector needs two positive axes")?;
            if a <= 0.0 || b <= 0.0 {
                return Err("ellipse selector needs two positive axes".into());
            }
            let z = match value.get("z") {
                Some(range) => {
                    let [low, high] = range
                        .as_array()
                        .filter(|range| range.len() == 2)
                        .and_then(|range| Some([finite(&range[0])?, finite(&range[1])?]))
                        .ok_or("ellipse selector z needs [min, max]")?;
                    if low > high {
                        return Err("ellipse selector z has reversed bounds".into());
                    }
                    [low, high]
                }
                None => [f64::NEG_INFINITY, f64::INFINITY],
            };
            Region::EllipticSide { a, b, z }
        } else {
            let region = value["box"]
                .as_array()
                .filter(|range| range.len() == 2)
                .ok_or("selector needs plane or box")?;
            let bottom = point(&region[0]).ok_or("invalid box lower corner")?;
            let top = point(&region[1]).ok_or("invalid box upper corner")?;
            if (0..3).any(|axis| bottom[axis] > top[axis]) {
                return Err("selector box has reversed bounds".into());
            }
            Region::Box(bottom, top)
        };
        Ok(Self { shape, tolerance })
    }

    fn contains(&self, point: Point) -> bool {
        match self.shape {
            Region::Plane(axis, at) => (point[axis] - at).abs() <= self.tolerance,
            Region::Box(min, max) => (0..3).all(|axis| {
                (min[axis] - self.tolerance..=max[axis] + self.tolerance).contains(&point[axis])
            }),
            Region::EllipticSide { a, b, z } => {
                ((point[0] / a).powi(2) + (point[1] / b).powi(2) - 1.0).abs() <= self.tolerance
                    && (z[0]..=z[1]).contains(&point[2])
            }
        }
    }

    fn contains_boundary_face(&self, center: Point, corners: [Point; 3]) -> bool {
        match self.shape {
            Region::EllipticSide { a, b, z } => {
                let longest_edge_sq = (0..3)
                    .map(|i| {
                        let delta = element::subtract(corners[i], corners[(i + 1) % 3]);
                        element::dot(delta, delta)
                    })
                    .fold(0.0, f64::max);
                // A chord can sit inside the analytic ellipse by its facet sagitta. Bound
                // the normalized implicit-equation error using the smallest ellipse radius.
                let sagitta = longest_edge_sq / (2.0 * a.min(b).powi(2));
                ((center[0] / a).powi(2) + (center[1] / b).powi(2) - 1.0).abs()
                    <= self.tolerance + sagitta
                    && (z[0] - self.tolerance..=z[1] + self.tolerance).contains(&center[2])
            }
            _ => self.contains(center),
        }
    }
}

fn yield_strength(value: &Value) -> Result<(f64, String, Option<record::Source>), String> {
    if value.get("yield_mpa").is_some() {
        let yield_mpa = positive(value, "yield_mpa")?;
        return Ok((yield_mpa, yield_mpa.to_string(), None));
    }
    let name = value["material"]
        .as_str()
        .filter(|name| !name.starts_with('_'))
        .ok_or("give yield_mpa or a material from references/materials.json")?;
    let root = crate::strength::skill_root().ok_or("cannot locate references/materials.json")?;
    let path = root.join("references/materials.json");
    let bytes = fs::read(&path).map_err(|error| error.to_string())?;
    let database: Value = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let material = database
        .get(name)
        .ok_or_else(|| format!("unknown material {name}"))?;
    let yield_mpa = positive(material, "xy_mpa")?.min(positive(material, "z_mpa")?);
    Ok((
        yield_mpa,
        format!("{yield_mpa} = min(X-Y, Z) of {name}"),
        Some(record::Source {
            name: "references/materials.json".into(),
            sha256: file_hash(&path),
        }),
    ))
}

struct Case<'a> {
    name: &'a str,
    stl: PathBuf,
    young: f64,
    poisson: f64,
    safety: f64,
    model_form_factor: Option<f64>,
    yield_mpa: f64,
    yield_source: String,
    material_source: Option<record::Source>,
    max_disp: Option<f64>,
    sizes: Vec<f64>,
    refinements: Vec<mesh::Refinement>,
    fixed: &'a [Value],
    loads: &'a [Value],
    cap: usize,
    singular: f64,
    benchmark: Option<BenchmarkTargets>,
    solver: Solver,
    thermal: Option<ThermalLoad>,
    gap: Option<ThermalGap>,
}

pub(super) struct ThermalGap {
    a: Selector,
    b: Selector,
    axis: usize,
    min_mm: Option<f64>,
    max_mm: Option<f64>,
}

#[derive(Clone)]
struct ThermalLoad {
    initial_c: f64,
    final_c: f64,
    alpha: [f64; 3],
    tg_c: Option<f64>,
    profile: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Solver {
    Internal,
    Calculix,
}

#[derive(Clone, Copy)]
struct BenchmarkTargets {
    displacement_mm: Option<f64>,
    stress_mpa: Option<f64>,
    stress_at_mm: Option<f64>,
    stress_at_point_mm: Option<Point>,
    stress_component: element::StressComponent,
    tolerance_rel: f64,
}

struct Judgement {
    verdict: Verdict,
    safety_factor: Option<f64>,
    gci_fine: Option<f64>,
    max_displacement: Option<f64>,
    thermal_gap_final: Option<f64>,
}

impl Judgement {
    fn without_measurement(verdict: Verdict) -> Self {
        Self {
            verdict,
            safety_factor: None,
            gci_fine: None,
            max_displacement: None,
            thermal_gap_final: None,
        }
    }
}

impl<'a> Case<'a> {
    fn parse(project: &Path, build: &Path, case: &'a Value) -> Result<Self, String> {
        let name = case["name"].as_str().unwrap_or("?");
        let thermal = if case.get("type").and_then(Value::as_str) == Some("thermal") {
            let initial_c =
                finite(&case["t_initial_c"]).ok_or("thermal needs finite t_initial_c")?;
            let final_c = finite(&case["t_final_c"]).ok_or("thermal needs finite t_final_c")?;
            let profile_id = case.get("profile").and_then(Value::as_str);
            let profiles = if profile_id.is_some() {
                let path = project.join("scad-modeler/materials/materials.toml");
                let text = fs::read_to_string(&path).map_err(|error| {
                    format!("cannot read material profiles {}: {error}", path.display())
                })?;
                Some(
                    scad_core::materials::load_materials(&text)
                        .map_err(|error| format!("invalid material profiles: {error}"))?,
                )
            } else {
                None
            };
            let profile = profile_id
                .map(|id| {
                    profiles
                        .as_ref()
                        .and_then(|items| items.iter().find(|item| item.id == id))
                        .ok_or_else(|| format!("unknown material profile {id}"))
                })
                .transpose()?;
            let profile_alpha =
                profile.map(|p| [p.alpha_1_per_k, p.alpha_2_per_k, p.alpha_3_per_k]);
            let alpha = if let Some(value) = case.get("alpha_per_k") {
                let a = finite(value).ok_or("alpha_per_k must be finite")?;
                [a; 3]
            } else if case.get("alpha_1").is_some()
                || case.get("alpha_1_per_k").is_some()
                || profile_alpha.is_some()
            {
                let mut values = profile_alpha.unwrap_or([None; 3]);
                for (axis, key) in ["alpha_1", "alpha_2", "alpha_3"].into_iter().enumerate() {
                    if let Some(value) = case.get(key).or_else(|| case.get(format!("{key}_per_k")))
                    {
                        values[axis] =
                            Some(finite(value).ok_or_else(|| format!("{key} must be finite"))?);
                    }
                }
                values.map(|value| value.unwrap_or(f64::NAN))
            } else {
                return Err(
                    "thermal needs alpha_per_k, alpha_1/alpha_2/alpha_3, or profile".into(),
                );
            };
            if alpha.iter().any(|a| !a.is_finite() || *a < 0.0) {
                return Err("thermal alpha values must be finite and nonnegative".into());
            }
            let tg_c = case
                .get("tg_c")
                .map(|v| finite(v).ok_or("tg_c must be finite"))
                .transpose()?
                .or_else(|| {
                    profile.and_then(|p| p.values.get("tg_c").and_then(toml::Value::as_float))
                });
            Some(ThermalLoad {
                initial_c,
                final_c,
                alpha,
                tg_c,
                profile: profile_id.map(str::to_owned),
            })
        } else {
            None
        };
        let gap = case
            .get("gap")
            .filter(|_| thermal.is_some())
            .map(|value| {
                let a_value = value.get("a").ok_or("thermal gap needs selector a")?;
                let b_value = value.get("b").ok_or("thermal gap needs selector b")?;
                let a = Selector::parse(a_value)
                    .map_err(|error| format!("thermal gap selector a: {error}"))?;
                let b = Selector::parse(b_value)
                    .map_err(|error| format!("thermal gap selector b: {error}"))?;
                let axis = match value.get("axis").and_then(Value::as_str) {
                    Some("x") => 0,
                    Some("y") => 1,
                    Some("z") => 2,
                    _ => return Err("thermal gap axis must be x, y or z".into()),
                };
                let bound = |key| {
                    value
                        .get(key)
                        .map(|v| {
                            finite(v).ok_or_else(|| format!("thermal gap {key} must be finite"))
                        })
                        .transpose()
                };
                let min_mm = bound("min_mm")?;
                let max_mm = bound("max_mm")?;
                if min_mm.zip(max_mm).is_some_and(|(min, max)| min > max) {
                    return Err("thermal gap min_mm exceeds max_mm".into());
                }
                Ok::<_, String>(ThermalGap {
                    a,
                    b,
                    axis,
                    min_mm,
                    max_mm,
                })
            })
            .transpose()?;
        let solver = match case
            .get("solver")
            .and_then(Value::as_str)
            .unwrap_or("internal")
        {
            "internal" => Solver::Internal,
            "calculix" => Solver::Calculix,
            other => {
                return Err(format!(
                    "unsupported FEA solver '{other}' (expected internal or calculix)"
                ));
            }
        };
        let part = case["part"]
            .as_str()
            .filter(|part| !part.is_empty())
            .ok_or("no part")?;
        let stl = if part.to_ascii_lowercase().ends_with(".stl") {
            project.join(part)
        } else {
            build.join(format!("{part}.stl"))
        };
        let young = positive(case, "E_mpa")?;
        let poisson = finite(&case["nu"])
            .filter(|num| (0.0..0.5).contains(num))
            .ok_or("nu must be in [0, 0.5)")?;
        let safety = positive(case, "safety")?;
        let model_form_factor = case
            .get("model_form_factor")
            .map(|value| {
                serde_json::from_value::<f64>(value.clone())
                    .ok()
                    .filter(|number| number.is_finite() && *number >= 1.0)
                    .ok_or("model_form_factor must be a finite number >= 1.0")
            })
            .transpose()?;
        let (yield_mpa, yield_source, material_source) = yield_strength(case)?;
        let max_disp = case
            .get("max_disp_mm")
            .map(|_| positive(case, "max_disp_mm"))
            .transpose()?;
        let invalid_sizes = || "h_mm needs at least 3 positive finite mesh levels";
        let sizes = case["h_mm"]
            .as_array()
            .filter(|levels| levels.len() >= 3)
            .ok_or_else(invalid_sizes)?
            .iter()
            .map(|size| {
                finite(size)
                    .filter(|num| *num > 0.0)
                    .ok_or_else(invalid_sizes)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let refinements = if let Some(refinement) = case.get("refine").filter(|v| !v.is_null()) {
            let center =
                point(&refinement["center"]).ok_or("refine needs a finite center [x,y,z]")?;
            let radius = positive(refinement, "radius")?;
            let steps = refinement["h_mm"]
                .as_array()
                .filter(|levels| levels.len() == sizes.len())
                .ok_or("refine.h_mm needs one size per level")?;
            steps
                .iter()
                .map(|value| {
                    let step = finite(value)
                        .filter(|number| *number > 0.0)
                        .ok_or("refine.h_mm must be positive")?;
                    Ok::<_, String>(mesh::Refinement {
                        center,
                        radius,
                        step,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        let fixed = case["fixed"]
            .as_array()
            .filter(|entries| thermal.is_some() || !entries.is_empty())
            .ok_or("no fixed region")?;
        let loads = case["loads"]
            .as_array()
            .filter(|entries| thermal.is_some() || !entries.is_empty())
            .ok_or("no load")?;
        for item in fixed {
            Selector::parse(item)?;
            if let Some(components) = item.get("dof")
                && !components.as_str().is_some_and(|text| {
                    !text.is_empty() && text.chars().all(|ch| matches!(ch, 'x' | 'y' | 'z'))
                })
            {
                return Err("fixed dof must contain x, y or z".into());
            }
        }
        for load in loads {
            Selector::parse(load)?;
            if load.get("force_N").is_some() {
                point(&load["force_N"]).ok_or("load needs finite force_N [fx, fy, fz]")?;
            } else {
                finite(&load["pressure_mpa"])
                    .filter(|pressure| *pressure != 0.0)
                    .ok_or("pressure_mpa must be finite and nonzero (positive inward, negative outward)")?;
            }
        }
        let cap = match case.get("max_dofs") {
            Some(number) => number
                .as_u64()
                .and_then(|value| usize::try_from(value).ok())
                .filter(|value| *value > 0)
                .ok_or("max_dofs must be a positive integer")?,
            None => 400_000,
        };
        let singular = match case.get("singular_mm") {
            Some(value) => finite(value)
                .filter(|number| *number >= 0.0)
                .ok_or("singular_mm must be finite and nonnegative")?,
            None => 2.0 * sizes[0],
        };
        let benchmark = case
            .get("benchmark")
            .map(|target| -> Result<BenchmarkTargets, String> {
                let tolerance_rel = positive(target, "tolerance_rel")?;
                let displacement_mm = target
                    .get("target_displacement_mm")
                    .map(|_| positive(target, "target_displacement_mm"))
                    .transpose()?;
                let stress_mpa = target
                    .get("target_stress_mpa")
                    .map(|value| {
                        finite(value)
                            .filter(|number| *number != 0.0)
                            .ok_or("benchmark target_stress_mpa must be finite and nonzero")
                    })
                    .transpose()?;
                let stress_at_mm = target
                    .get("stress_at_mm")
                    .map(|value| finite(value).ok_or("benchmark stress_at_mm must be finite"))
                    .transpose()?;
                let stress_at_point_mm = target
                    .get("stress_at_point_mm")
                    .map(|value| point(value).ok_or("benchmark stress_at_point_mm must be [x,y,z]"))
                    .transpose()?;
                let stress_component = match target.get("stress_component") {
                    None => element::StressComponent::VonMises,
                    Some(value) => element::StressComponent::from_name(
                        value
                            .as_str()
                            .ok_or("benchmark stress_component must be a string")?,
                    )?,
                };
                if displacement_mm.is_none() && stress_mpa.is_none() {
                    return Err("benchmark needs a displacement or stress target".into());
                }
                Ok(BenchmarkTargets {
                    displacement_mm,
                    stress_mpa,
                    stress_at_mm,
                    stress_at_point_mm,
                    stress_component,
                    tolerance_rel,
                })
            })
            .transpose()?;
        Ok(Self {
            name,
            stl,
            young,
            poisson,
            safety,
            model_form_factor,
            yield_mpa,
            yield_source,
            material_source,
            max_disp,
            sizes,
            refinements,
            fixed,
            loads,
            cap,
            singular,
            benchmark,
            solver,
            thermal,
            gap,
        })
    }
}

#[allow(clippy::float_cmp)]
fn pair_changes(values: &[solve::Level], get: impl Fn(&solve::Level) -> f64) -> [f64; 2] {
    let change = |left: &solve::Level, right: &solve::Level| {
        let left = get(left);
        let right = get(right);
        if left == right {
            0.0
        } else {
            (right - left).abs() / right.abs()
        }
    };
    if values.len() < 2 {
        return [0.0; 2];
    }
    if values.len() == 2 {
        return [0.0, change(&values[0], &values[1])];
    }
    let start = values.len() - 3;
    std::array::from_fn(|i| change(&values[start + i], &values[start + i + 1]))
}

fn location([x, y, z]: Point) -> String {
    format!("({x:.1}, {y:.1}, {z:.1})")
}

fn level_displacement(level: &solve::Level) -> f64 {
    level.displacement
}

fn level_stress(level: &solve::Level) -> f64 {
    level.stress_probe.unwrap_or(level.stress)
}

fn judge_verdict(
    case: &Case<'_>,
    measurements: &[solve::Level],
    lines: &mut Vec<String>,
) -> Verdict {
    let Some(fin) = measurements.last() else {
        return Verdict::Degraded("no levels".into());
    };
    let stress_changes = pair_changes(measurements, |level| level.stress);
    let displacement_changes = pair_changes(measurements, |level| level.displacement);
    let change_text = |[a, b]: [f64; 2]| format!("{:.1} %, {:.1} %", 100.0 * a, 100.0 * b);
    let dofs = measurements
        .iter()
        .map(|level| level.dofs.to_string())
        .collect::<Vec<_>>()
        .join("/");
    let limit = case
        .max_disp
        .map_or(String::new(), |limit| format!(" (limit {limit})"));
    let convergence_pairs = measurements
        .iter()
        .rev()
        .take(3)
        .map(|level| {
            (
                (level.mesh_volume / level.element_count as f64).cbrt(),
                level.stress,
            )
        })
        .collect::<Vec<_>>();
    let convergence_result = convergence::analyze(&convergence_pairs);
    let head = format!(
        "fea {}: {} levels, DOFs {dofs}; peak von Mises {:.2} MPa at {} (changes {}), max |u| {:.4} mm{limit} (changes {}); singular_mm {:.3}, highest excluded stress {:.2} MPa",
        case.name,
        measurements.len(),
        fin.stress,
        location(fin.stress_at),
        change_text(stress_changes),
        fin.displacement,
        change_text(displacement_changes),
        fin.singular_mm,
        fin.excluded_peak
    );
    let factor = if fin.stress == 0.0 {
        f64::INFINITY
    } else {
        case.yield_mpa / fin.stress
    };
    let mut failures = Vec::new();
    if factor < case.safety {
        failures.push(format!(
            "safety factor {factor:.2} < target {} (peak von Mises {:.2} MPa at {}) -- Hint: thicken or fillet the section at the peak, lower the load, or use a stronger material",
            case.safety,
            fin.stress,
            location(fin.stress_at)
        ));
    }
    let mut judged_count = 1 + usize::from(case.max_disp.is_some());
    if let Some(limit) = case.max_disp
        && fin.displacement > limit
    {
        failures.push(format!(
            "max |u| {:.4} mm > max_disp_mm {limit} mm (peak at {}) -- Hint: stiffen the part along the load path (thicker section, rib, shorter span), or lower the load",
            fin.displacement,
            location(fin.displacement_at)
        ));
    }
    if !failures.is_empty() {
        lines.push(format!(
            "FAIL {head}; safety factor {:.2} (yield {}, target {})",
            factor, case.yield_source, case.safety
        ));
        lines.extend(failures.iter().map(|message| format!("       {message}")));
        return Verdict::Fail;
    }
    let excluded_allow = case.yield_mpa / case.safety;
    let hidden = if fin.excluded_peak > excluded_allow {
        Some(format!(
            "support/load exclusion reaches {:.2} MPa > allowable {excluded_allow:.2} MPa",
            fin.excluded_peak
        ))
    } else if fin.singular_mm > 0.0 {
        match fin.support_stress {
            Some(stress) if stress <= excluded_allow => None,
            Some(stress) => Some(format!(
                "stress extrapolated to the support from outside the exclusion reaches {stress:.2} MPa > allowable {excluded_allow:.2} MPa"
            )),
            None => Some(
                "stress at the support could not be extrapolated from outside the exclusion".into(),
            ),
        }
    } else {
        None
    };
    if case.benchmark.is_none()
        && let Some(hidden) = hidden
    {
        lines.push(format!(
            "INCONCLUSIVE {head}; {hidden}; singular_mm must not hide this stress"
        ));
        return Verdict::Inconclusive("singular_mm".into());
    }
    if let Some(targets) = case.benchmark {
        let convergence_for = |get: fn(&solve::Level) -> f64| {
            let grids = measurements
                .iter()
                .rev()
                .take(3)
                .map(|level| {
                    (
                        (level.mesh_volume / level.element_count as f64).cbrt(),
                        get(level),
                    )
                })
                .collect::<Vec<_>>();
            convergence::analyze(&grids)
        };
        let mut benchmark_failed = false;
        let mut benchmark_inconclusive = false;
        for (label, target, get) in [
            (
                "deflection",
                targets.displacement_mm,
                level_displacement as fn(&solve::Level) -> f64,
            ),
            (
                "stress",
                targets.stress_mpa,
                level_stress as fn(&solve::Level) -> f64,
            ),
        ] {
            let Some(target) = target else { continue };
            judged_count += 1;
            let label = if label == "stress" {
                let component = match targets.stress_component {
                    element::StressComponent::VonMises => None,
                    element::StressComponent::Xx => Some("sigma_xx"),
                    element::StressComponent::Yy => Some("sigma_yy"),
                    element::StressComponent::Zz => Some("sigma_zz"),
                    element::StressComponent::Xy => Some("sigma_xy"),
                    element::StressComponent::Yz => Some("sigma_yz"),
                    element::StressComponent::Zx => Some("sigma_zx"),
                };
                targets.stress_at_point_mm.map_or_else(
                    || {
                        targets.stress_at_mm.map_or_else(
                            || label.to_owned(),
                            |x| {
                                component.map_or_else(
                                    || format!("stress at x={x:.3} mm"),
                                    |component| format!("{component} at x={x:.3} mm"),
                                )
                            },
                        )
                    },
                    |[x, y, z]| {
                        component.map_or_else(
                            || format!("stress near ({x:.3}, {y:.3}, {z:.3}) mm"),
                            |component| format!("{component} near ({x:.3}, {y:.3}, {z:.3}) mm"),
                        )
                    },
                )
            } else {
                label.to_owned()
            };
            match convergence_for(get) {
                Ok(result) if result.status == convergence::Status::Monotone => {
                    let Some(extrapolated) = result.extrapolated else {
                        benchmark_inconclusive = true;
                        lines.push(format!(
                            "INCONCLUSIVE FEA benchmark {label}: extrapolation unavailable"
                        ));
                        continue;
                    };
                    let relative_error = (extrapolated - target).abs() / target;
                    let measured = get(fin);
                    let gci = result.gci_fine_percent.unwrap_or(f64::NAN);
                    let passed = relative_error <= targets.tolerance_rel;
                    lines.push(format!(
                        "{} FEA benchmark {label}: measured {measured:.6}, extrapolated {extrapolated:.6}, target {target:.6}, relative error {:.3} %, GCI {:.3} % (tolerance {:.3} %) ",
                        if passed { "PASS" } else { "FAIL" },
                        relative_error * 100.0,
                        gci,
                        targets.tolerance_rel * 100.0
                    ));
                    benchmark_failed |= !passed;
                }
                Ok(result) => {
                    let samples = measurements.iter().map(get).collect::<Vec<_>>();
                    // Oscillatory convergence: uncertainty is half the oscillation band (Stern, Wilson,
                    // Coleman & Paterson 2001, J. Fluids Eng. 123:793). A PASS needs the finest level
                    // plus that band inside the tolerance; anything else falls through unchanged.
                    if result.status == convergence::Status::Oscillatory {
                        let (lo, hi) = samples
                            .iter()
                            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                                (lo.min(*v), hi.max(*v))
                            });
                        let band = (hi - lo) / 2.0;
                        let measured = get(fin);
                        let bound = ((measured - target).abs() + band) / target.abs();
                        if bound.is_finite() && bound <= targets.tolerance_rel {
                            lines.push(format!(
                                "PASS FEA benchmark {label}: measured {measured:.6}, target {target:.6}, oscillatory band +/-{band:.6}, error bound {:.3} % (tolerance {:.3} %) ",
                                bound * 100.0,
                                targets.tolerance_rel * 100.0
                            ));
                            continue;
                        }
                    }
                    let all_above = samples
                        .iter()
                        .all(|value| *value > target * (1.0 + targets.tolerance_rel));
                    let all_below = samples
                        .iter()
                        .all(|value| *value < target * (1.0 - targets.tolerance_rel));
                    // An unconverged series is a FAIL only if every level misses on one side and refining
                    // moves it further away; one still closing in stays INCONCLUSIVE.
                    let moving_away = match (samples.first(), samples.last()) {
                        (Some(first), Some(last)) => {
                            (last - target).abs() >= (first - target).abs()
                        }
                        _ => false,
                    };
                    let verdict = if (all_above || all_below) && moving_away {
                        benchmark_failed = true;
                        "FAIL"
                    } else {
                        benchmark_inconclusive = true;
                        "INCONCLUSIVE"
                    };
                    let samples_text = samples
                        .iter()
                        .map(|value| format!("{value:.6}"))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    if verdict == "FAIL" {
                        lines.push(format!(
                            "FAIL FEA benchmark {label}: convergence status {:?}; measured {samples_text}, target {target:.6}, tolerance {:.3} %",
                            result.status,
                            targets.tolerance_rel * 100.0
                        ));
                    } else {
                        lines.push(format!(
                            "INCONCLUSIVE FEA benchmark {label}: convergence status {:?}; measured {samples_text}",
                            result.status
                        ));
                    }
                }
                Err(error) => {
                    benchmark_inconclusive = true;
                    lines.push(format!("INCONCLUSIVE FEA benchmark {label}: {error}"));
                }
            }
        }
        if benchmark_failed {
            return Verdict::Fail;
        }
        if benchmark_inconclusive {
            return Verdict::Degraded("benchmark convergence unavailable".into());
        }
        // A benchmark validates its named response quantities. Peak stress can
        // remain mesh-sensitive at the clamped edge even when a nonsingular
        // midspan stress probe and tip deflection both converge.
        return Checked::new(judged_count).map_or(Verdict::Done, Verdict::Passed);
    }
    let divergent = match convergence_result {
        Ok(result) => {
            match result.status {
                convergence::Status::Divergent => true,
                convergence::Status::Oscillatory => {
                    lines.push(format!(
                        "WARN INCONCLUSIVE {head}; Richardson mesh sequence is oscillatory"
                    ));
                    return Verdict::Degraded("oscillatory mesh convergence".into());
                }
                convergence::Status::NotEnoughRefinement(reason) => {
                    lines.push(format!("WARN INCONCLUSIVE {head}; Richardson mesh convergence unavailable: {reason}"));
                    return Verdict::Degraded("insufficient mesh refinement".into());
                }
                convergence::Status::Monotone => false,
            }
        }
        Err(error) => {
            lines.push(format!(
                "WARN INCONCLUSIVE {head}; Richardson mesh convergence unavailable: {error}"
            ));
            return Verdict::Degraded("invalid mesh convergence input".into());
        }
    };
    if stress_changes
        .into_iter()
        .chain(displacement_changes)
        .any(|change| !change.is_finite() || change >= 0.05)
    {
        let peaks = measurements
            .iter()
            .map(|level| format!("{:.1}", level.stress))
            .collect::<Vec<_>>()
            .join(" / ");
        lines.push(format!("WARN NOT CONVERGED {head}; peak von Mises {peaks} MPa -- Hint: refine the sampled levels and review the supports and loads (limit 5 % on both of the last two pairs)"));
        return Verdict::Degraded("not converged".into());
    }
    if divergent {
        lines.push(format!(
            "WARN INCONCLUSIVE {head}; Richardson mesh sequence is divergent"
        ));
        return Verdict::Degraded("divergent mesh convergence".into());
    }
    let state = if failures.is_empty() { "OK  " } else { "FAIL" };
    lines.push(format!(
        "{state} {head}; safety factor {factor:.2} (yield {}, target {})",
        case.yield_source, case.safety
    ));
    lines.extend(failures.iter().map(|message| format!("       {message}")));
    Checked::new(3 + usize::from(case.max_disp.is_some())).map_or(Verdict::Done, Verdict::Passed)
}

fn judge(case: &Case<'_>, measurements: &[solve::Level], lines: &mut Vec<String>) -> Judgement {
    let safety_factor = measurements.last().map(|level| {
        if level.stress == 0.0 {
            f64::INFINITY
        } else {
            case.yield_mpa / level.stress
        }
    });
    let convergence_pairs = measurements
        .iter()
        .rev()
        .take(3)
        .map(|level| {
            (
                (level.mesh_volume / level.element_count as f64).cbrt(),
                level.stress,
            )
        })
        .collect::<Vec<_>>();
    let gci_fine = convergence::analyze(&convergence_pairs)
        .ok()
        .and_then(|result| result.gci_fine_percent)
        .map(|percent| percent / 100.0);
    Judgement {
        verdict: judge_verdict(case, measurements, lines),
        safety_factor,
        gci_fine,
        max_displacement: measurements.last().map(|level| level.displacement),
        thermal_gap_final: None,
    }
}

fn judge_cap(
    case: &Case<'_>,
    level: usize,
    step: f64,
    dofs: usize,
    lines: &mut Vec<String>,
) -> Verdict {
    lines.push(format!("WARN NOT CHECKED: DOF cap fea {}: level {level} (h {step}) has at least {dofs} DOFs > cap {} -- Hint: use coarser h_mm or narrow the refinement region", case.name, case.cap));
    Verdict::Degraded("DOF cap".into())
}

fn evaluate(case: &Case<'_>, lines: &mut Vec<String>) -> Judgement {
    if let Some(thermal) = &case.thermal {
        if thermal_temperature_guard(thermal.clone()) {
            lines.push(format!("INCONCLUSIVE thermal {}: linear CTE invalid near/above Tg; printed PLA shrinks irreversibly above ~60 C", case.name));
            return Judgement::without_measurement(Verdict::Degraded(
                "thermal temperature guard".into(),
            ));
        }
        if case.solver != Solver::Calculix {
            lines.push(format!(
                "INCONCLUSIVE thermal {}: thermal needs CalculiX",
                case.name
            ));
            return Judgement::without_measurement(Verdict::Degraded(
                "thermal needs CalculiX".into(),
            ));
        }
    }
    let mut measurements = Vec::new();
    let mut gap_measurements = Vec::new();
    for (index, &step) in case.sizes.iter().enumerate() {
        let level = index + 1;
        let mut linear = match mesh::generate(&case.stl, step, case.refinements.get(index)) {
            Ok(linear) => linear,
            Err(error) => {
                lines.push(format!(
                    "WARN NOT CHECKED fea {}: level {level} (h {step}): {error}",
                    case.name
                ));
                if missing_solver(&error) && measurements.is_empty() {
                    if case.thermal.is_some() {
                        lines.push(format!(
                            "INCONCLUSIVE thermal {}: CalculiX is required",
                            case.name
                        ));
                        return Judgement::without_measurement(Verdict::Degraded(
                            "thermal needs CalculiX".into(),
                        ));
                    }
                    return Judgement::without_measurement(Verdict::NotApplicable(
                        "solver-missing".into(),
                    ));
                }
                return Judgement::without_measurement(Verdict::Degraded("mesh generation".into()));
            }
        };
        if case.solver == Solver::Calculix {
            calculix::orient_positive(&mut linear);
        }
        let model = match element::QuadraticMesh::from_linear(linear, case.cap) {
            Ok(model) => model,
            Err(count) => {
                return Judgement::without_measurement(judge_cap(case, level, step, count, lines));
            }
        };
        let probe = case.benchmark.and_then(|target| {
            target
                .stress_at_point_mm
                .map(|point| solve::StressProbe::Point(point, target.stress_component))
                .or_else(|| {
                    target
                        .stress_at_mm
                        .map(|x| solve::StressProbe::XPlane(x, target.stress_component))
                })
        });
        let result = if case.solver == Solver::Calculix {
            calculix::level(
                &model,
                case.young,
                case.poisson,
                case.fixed,
                case.loads,
                case.thermal.clone(),
                case.singular,
                probe,
            )
        } else {
            solve::level(
                &model,
                case.young,
                case.poisson,
                case.fixed,
                case.loads,
                case.singular,
                probe,
            )
        };
        match result {
            Ok(measurement) => {
                if let Some(gap) = &case.gap {
                    match thermal_gap(&model.points, &measurement.displacements, gap) {
                        Ok((initial, final_gap)) => gap_measurements.push((initial, final_gap)),
                        Err(selector) => {
                            lines.push(format!(
                                "ERROR thermal gap selector {selector} matched no mesh nodes"
                            ));
                            return Judgement::without_measurement(Verdict::Usage(format!(
                                "thermal gap selector {selector} matched no mesh nodes"
                            )));
                        }
                    }
                }
                if case.benchmark.is_some_and(|targets| {
                    !matches!(targets.stress_component, element::StressComponent::VonMises)
                }) {
                    lines.push(format!(
                        "FEA applied force level {level}: Fx {:.3} N, Fy {:.3} N, Fz {:.3} N",
                        measurement.applied_force_n[0],
                        measurement.applied_force_n[1],
                        measurement.applied_force_n[2]
                    ));
                }
                measurements.push(measurement);
            }
            Err(error) => {
                lines.push(format!(
                    "WARN NOT CHECKED fea {}: level {level} (h {step}): {error}",
                    case.name
                ));
                if missing_solver(&error) && measurements.is_empty() {
                    if case.thermal.is_some() {
                        lines.push(format!(
                            "INCONCLUSIVE thermal {}: CalculiX is required",
                            case.name
                        ));
                        return Judgement::without_measurement(Verdict::Degraded(
                            "thermal needs CalculiX".into(),
                        ));
                    }
                    return Judgement::without_measurement(Verdict::NotApplicable(
                        "solver-missing".into(),
                    ));
                }
                return Judgement::without_measurement(Verdict::Degraded("solver".into()));
            }
        }
    }
    let mut judgement = judge(case, &measurements, lines);
    if let Some(gap) = &case.gap {
        judgement.thermal_gap_final = gap_measurements.last().map(|(_, final_gap)| *final_gap);
        judgement.verdict = judge_thermal_gap(
            gap,
            &gap_measurements,
            &measurements,
            judgement.verdict.clone(),
            case.name,
            lines,
        );
        judgement.verdict = add_thermal_gap_checks(judgement.verdict, gap);
    }
    judgement
}

fn add_thermal_gap_checks(verdict: Verdict, gap: &ThermalGap) -> Verdict {
    let Verdict::Passed(count) = verdict else {
        return verdict;
    };
    let gap_checks = usize::from(gap.min_mm.is_some()) + usize::from(gap.max_mm.is_some());
    Checked::new(gap_checks).map_or(Verdict::Passed(count), |extra| {
        Verdict::Passed(count.add(extra))
    })
}

pub(super) fn thermal_gap(
    points: &[Point],
    displacements: &std::collections::BTreeMap<usize, Point>,
    gap: &ThermalGap,
) -> Result<(f64, f64), &'static str> {
    // Mean of the selected nodes along the axis, before and after the displacement.
    let mean = |selector: &Selector, label| {
        let (mut count, mut initial, mut deformed) = (0usize, 0.0, 0.0);
        for (index, point) in points.iter().enumerate() {
            if selector.contains(*point) {
                count += 1;
                initial += point[gap.axis];
                deformed +=
                    point[gap.axis] + displacements.get(&index).map_or(0.0, |u| u[gap.axis]);
            }
        }
        if count == 0 {
            return Err(label);
        }
        Ok((initial / count as f64, deformed / count as f64))
    };
    let (a_initial, a_final) = mean(&gap.a, "a")?;
    let (b_initial, b_final) = mean(&gap.b, "b")?;
    Ok((b_initial - a_initial, b_final - a_final))
}

fn judge_thermal_gap(
    gap: &ThermalGap,
    values: &[(f64, f64)],
    levels: &[solve::Level],
    base: Verdict,
    name: &str,
    lines: &mut Vec<String>,
) -> Verdict {
    let Some((initial, final_gap)) = values.last().copied() else {
        return Verdict::Degraded("thermal gap unavailable".into());
    };
    let displacement_changes = pair_changes(levels, level_displacement);
    let convergence_pairs = levels
        .iter()
        .rev()
        .take(3)
        .map(|level| {
            (
                (level.mesh_volume / level.element_count as f64).cbrt(),
                level.displacement,
            )
        })
        .collect::<Vec<_>>();
    let converged = displacement_changes
        .into_iter()
        .all(|change| change.is_finite() && change < 0.05)
        && convergence::analyze(&convergence_pairs)
            .is_ok_and(|result| result.status == convergence::Status::Monotone);
    if !converged {
        lines.push(format!("INCONCLUSIVE thermal gap {name}: initial {initial:.6} mm, final {final_gap:.6} mm; displacement mesh convergence unavailable"));
        return if base == Verdict::Fail {
            base
        } else {
            Verdict::Degraded("thermal gap convergence unavailable".into())
        };
    }
    let outside = gap.min_mm.is_some_and(|min| final_gap < min)
        || gap.max_mm.is_some_and(|max| final_gap > max);
    lines.push(format!(
        "{} thermal gap {name}: initial {initial:.6} mm, final {final_gap:.6} mm{}",
        if outside { "FAIL" } else { "PASS" },
        gap.min_mm
            .zip(gap.max_mm)
            .map_or(String::new(), |(min, max)| format!(
                " (range {min}..{max} mm)"
            ))
    ));
    if outside { Verdict::Fail } else { base }
}

fn missing_solver(error: &str) -> bool {
    error.starts_with("cannot start Gmsh") || error.starts_with("cannot start ccx")
}

#[allow(clippy::ptr_arg)]
fn preserve_head_on_inconclusive(lines: &mut Vec<String>, start: usize, name: &str, detail: &str) {
    let ok_line = format!("OK   fea {name}:");
    if let Some(line) = lines[start..]
        .iter_mut()
        .find(|line| line.starts_with(&ok_line))
    {
        let head = line.strip_prefix("OK   ").unwrap_or(line).to_owned();
        *line = format!("INCONCLUSIVE {head}; {detail}");
    } else {
        lines.push(format!("INCONCLUSIVE fea {name}: {detail}"));
    }
}

fn file_hash(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| format!("{:x}", Sha256::digest(bytes)))
}

#[allow(clippy::too_many_arguments)]
fn record_for(
    case: &Case<'_>,
    verdict: &Verdict,
    safety_factor: Option<f64>,
    gci_fine: Option<f64>,
    max_displacement: Option<f64>,
    thermal_gap_final: Option<f64>,
    project: &Path,
    declaration: &Path,
) -> Record {
    let judged = match verdict {
        Verdict::Passed(_) => Judged::Pass,
        Verdict::Done => Judged::Skipped,
        Verdict::Fail => Judged::Fail,
        _ => Judged::Inconclusive,
    };
    let mut record = Record::new(
        case.name,
        "fea",
        env!("CARGO_PKG_VERSION"),
        judged,
        EvidenceClass::Simulated,
    );
    if case.benchmark.is_none() {
        record.uncertainty_kind = Some(UncertaintyKind::ModelFormUnquantified);
        if let Some(value) = safety_factor.filter(|value| value.is_finite()) {
            let uncertainty = case.model_form_factor.map(|factor| {
                let gci = gci_fine.unwrap_or(0.0);
                record::Interval {
                    lo: value * (1.0 - gci) / factor,
                    hi: value * (1.0 + gci),
                    bound: record::Bound::Empirical,
                    basis: "fine-level GCI with declared model-form factor".into(),
                }
            });
            record.measured = Some(record::Measured {
                value,
                unit: "1".into(),
                uncertainty,
                limit: case.safety,
                sense: record::Sense::AtLeast,
            });
        }
    }
    if *verdict == Verdict::Fail
        && let (Some(limit), Some(value)) = (case.max_disp, max_displacement)
        && value > limit
    {
        record.measured = Some(record::Measured {
            value,
            unit: "mm".into(),
            uncertainty: None,
            limit,
            sense: record::Sense::AtMost,
        });
    }
    // Only when nothing else (SF, displacement) already explains the FAIL.
    if *verdict == Verdict::Fail
        && !record.measured.as_ref().is_some_and(|m| match m.sense {
            record::Sense::AtLeast => m.value < m.limit,
            record::Sense::AtMost => m.value > m.limit,
        })
        && let (Some(gap), Some(value)) = (&case.gap, thermal_gap_final)
    {
        if let Some(limit) = gap.min_mm.filter(|limit| value < *limit) {
            record.measured = Some(record::Measured {
                value,
                unit: "mm".into(),
                uncertainty: None,
                limit,
                sense: record::Sense::AtLeast,
            });
        } else if let Some(limit) = gap.max_mm.filter(|limit| value > *limit) {
            record.measured = Some(record::Measured {
                value,
                unit: "mm".into(),
                uncertainty: None,
                limit,
                sense: record::Sense::AtMost,
            });
        }
    }
    let geometry_path = case.stl.strip_prefix(project).unwrap_or(&case.stl);
    record.derived_from.geometry = vec![Geometry {
        path: geometry_path.display().to_string(),
        sha256: file_hash(&case.stl),
        repaired: false,
    }];
    let (label, exe, arg) = if case.solver == Solver::Calculix {
        (
            "CalculiX",
            std::env::var_os("CCX").unwrap_or_else(|| "ccx".into()),
            "-v",
        )
    } else {
        (
            "Gmsh",
            std::env::var_os("GMSH").unwrap_or_else(|| "gmsh".into()),
            "--version",
        )
    };
    let version = std::process::Command::new(exe)
        .arg(arg)
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| "unknown".into());
    record.derived_from.solver = Some(format!(
        "{label} {version}; scad-checks fea quadratic tetrahedral solver"
    ));
    record.derived_from.requirement_source = Some(record::Source {
        name: declaration
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        sha256: file_hash(declaration),
    });
    record.derived_from.material_source = case.material_source.clone();
    if !has_material_source(record.derived_from.material_source.as_ref()) {
        record.verdict = Judged::Inconclusive;
    }
    record.environment = Environment {
        openscad: None,
        libs_lock_sha256: file_hash(&project.join("libs.lock")),
    };
    record.assumptions = vec![
        "linear elastic isotropic material; declared supports and loads".into(),
        "code verification: not done".into(),
        "solution verification: mesh convergence checked on the last two refinements".into(),
        "validation: not done".into(),
        if record
            .measured
            .as_ref()
            .is_some_and(|measured| measured.uncertainty.is_some())
        {
            "uncertainty: interval estimated from fine-level GCI and declared model-form factor"
                .into()
        } else {
            "uncertainty: not quantified".into()
        },
    ];
    if case.benchmark.is_some() {
        record.uncertainty_kind = None;
        record
            .assumptions
            .push("benchmark: response vs declared reference, not a strength claim".into());
    } else if let Some(factor) = case.model_form_factor {
        record.assumptions.push(format!(
            "declared model_form_factor = {factor}; fine-level GCI {}",
            gci_fine.map_or_else(
                || "unavailable (treated as 0)".into(),
                |gci| format!("{:.3}%", gci * 100.0)
            )
        ));
    }
    if let Some(thermal) = &case.thermal {
        record.assumptions.push(format!(
            "thermal alpha [1/K] = {:?}; Tg = {:?} C{}",
            thermal.alpha,
            thermal.tg_c,
            thermal
                .profile
                .as_ref()
                .map(|id| format!("; material profile {id}"))
                .unwrap_or_default()
        ));
    }
    record
}

#[cfg(test)]
fn record_for_without_measurement(
    case: &Case<'_>,
    verdict: &Verdict,
    project: &Path,
    declaration: &Path,
) -> Record {
    record_for(case, verdict, None, None, None, None, project, declaration)
}

fn apply_record_readback(
    verdict: Verdict,
    records: &[Value],
    push_failed: bool,
    lines: &mut Vec<String>,
) -> Verdict {
    let downgraded = verdict.is_pass() && record::downgraded(records);
    let verdict = record::apply_readback(verdict, records, push_failed, "record-inconclusive");
    if downgraded {
        lines.push("INCONCLUSIVE FEA validation record readback downgraded a PASS".into());
    }
    match verdict {
        Verdict::Inconclusive(reason) if reason == "record-inconclusive" => {
            Verdict::Degraded(reason)
        }
        verdict => verdict,
    }
}

fn has_material_source(source: Option<&record::Source>) -> bool {
    source.is_some_and(|source| {
        source.sha256.as_ref().is_some_and(|sha256| {
            sha256.len() == 64 && sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    })
}

pub fn run(project: &Path, build: &Path, declaration: &Path) -> Outcome {
    run_positioned(
        project,
        &project.join(build),
        &project.join(declaration),
        None,
    )
}

pub(crate) fn run_positioned(
    project: &Path,
    build: &Path,
    declaration: &Path,
    stls: Option<&[PathBuf]>,
) -> Outcome {
    let model = crate::model::instances(project, stls);
    run_positioned_with_model(project, build, declaration, stls, &model)
}

pub(crate) fn run_positioned_with_model(
    project: &Path,
    build: &Path,
    declaration: &Path,
    stls: Option<&[PathBuf]>,
    model: &scad_core::model::Model,
) -> Outcome {
    let unavailable = |message: &str| {
        Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![format!("SKIP fea: {message}")],
        )
    };
    let usage = |message: String| {
        Outcome::new(Verdict::Usage(message.clone()), vec![])
            .with_stderr(vec![format!("ERROR: {message}")])
    };
    let bytes = match fs::read(declaration) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return unavailable("no fea.json");
        }
        Err(error) => return usage(format!("{}: {error}", declaration.display())),
    };
    let document: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(error) => return usage(format!("{}: {error}", declaration.display())),
    };
    let entries = match document.get("cases") {
        Some(Value::Array(entries)) if !entries.is_empty() => entries,
        Some(Value::Array(_)) | None if document.is_object() => {
            return unavailable("fea.json declares no cases");
        }
        _ => return usage("fea.json requires a cases array".into()),
    };
    let mut cases = Vec::new();
    for entry in entries {
        match Case::parse(project, build, entry) {
            Ok(mut case) => {
                let part = entry["part"].as_str().unwrap_or_default();
                let name = part.strip_suffix(".stl").unwrap_or(part);
                match model.resolve(name) {
                    Ok(instance) => case.stl = instance.stl.clone(),
                    Err(scad_core::model::ResolveError::Ambiguous(_, matches)) => {
                        return usage(format!(
                            "case {}: part: '{}' matches positioned instances [{}]",
                            case.name,
                            name,
                            matches.join(", ")
                        ));
                    }
                    Err(scad_core::model::ResolveError::Missing(_)) => {}
                }
                if stls.is_none() && !case.stl.is_file() {
                    return usage(format!(
                        "case {}: no STL {} (render the part first)",
                        case.name,
                        case.stl.display()
                    ));
                }
                cases.push(case);
            }
            Err(error) => {
                return usage(format!(
                    "case {}: {error}",
                    entry["name"].as_str().unwrap_or("?")
                ));
            }
        }
    }
    let mut lines = Vec::new();
    let mut failures = 0;
    let mut unverified = 0;
    let mut judged_count: usize = 0;
    let mut solver_missing = 0;
    let mut record_push_failed = false;
    let mut records = Vec::new();
    let mut readback_downgraded_count = 0;
    for case in &cases {
        if stls.is_some_and(|paths| !paths.contains(&case.stl)) {
            lines.push(format!(
                "WARN NOT CHECKED fea {}: no current render for {}",
                case.name,
                case.stl.display()
            ));
            unverified += 1;
            continue;
        }
        let case_lines_start = lines.len();
        let evaluated = evaluate(case, &mut lines);
        if let Verdict::Passed(count) = &evaluated.verdict {
            judged_count = judged_count.saturating_add(count.get());
        }
        if let Verdict::Usage(message) = &evaluated.verdict {
            return usage(format!("case {}: {message}", case.name));
        }
        let case_verdict = if has_material_source(case.material_source.as_ref()) {
            evaluated.verdict.clone()
        } else {
            Verdict::Inconclusive("material-source-missing".into())
        };
        if case_verdict.is_pass() && case.benchmark.is_none() {
            let detail = match (evaluated.safety_factor, case.model_form_factor) {
                (Some(_), None) => {
                    Some("declare model_form_factor to bound model-form uncertainty".to_owned())
                }
                (Some(sf), Some(factor)) => {
                    let gci = evaluated.gci_fine.unwrap_or(0.0);
                    let lower = sf * (1.0 - gci) / factor;
                    (lower < case.safety).then(|| format!(
                        "lower bound {lower:.1} = SF {sf:.1} x (1-GCI {gci:.4}) / factor {factor:.1} < target {}",
                        case.safety
                    ))
                }
                _ => Some("safety factor not finite (zero peak stress), no measurement".into()),
            };
            if let Some(detail) = detail {
                // Only this case's own OK line: another case's name may share the prefix.
                preserve_head_on_inconclusive(&mut lines, case_lines_start, case.name, &detail);
            }
        }
        let record = record_for(
            case,
            &case_verdict,
            evaluated.safety_factor,
            evaluated.gci_fine,
            evaluated.max_displacement,
            evaluated.thermal_gap_final,
            project,
            declaration,
        );
        if let Err(message) = record::push(&record, &mut records) {
            lines.push(message);
            unverified += 1;
            record_push_failed = true;
        } else if let Some(value) = records.last_mut() {
            add_verification_status(value);
            if case_verdict.is_pass() && value["verdict"] == "INCONCLUSIVE" {
                readback_downgraded_count += 1;
            }
        }
        match case_verdict {
            Verdict::Passed(_) => {}
            Verdict::Done => unverified += 1,
            Verdict::Fail => failures += 1,
            Verdict::NotApplicable(_) => {
                unverified += 1;
                solver_missing += 1;
            }
            _ => unverified += 1,
        }
    }
    let verdict = if failures > 0 {
        Verdict::Fail
    } else if solver_missing == cases.len() {
        // Nothing was measured at all: not checked (2), not inconclusive (5).
        Verdict::NotApplicable("solver-missing".into())
    } else if unverified > 0 {
        Verdict::Degraded("unverified".into())
    } else {
        Checked::new(judged_count).map_or(Verdict::Done, Verdict::Passed)
    };
    let verdict = apply_record_readback(verdict, &records, record_push_failed, &mut lines);
    unverified += readback_downgraded_count;
    lines.push(format!(
        "FEA: {} case(s), {failures} failure(s), {unverified} not checked",
        cases.len()
    ));
    Outcome {
        json: Some(serde_json::json!({"records": records})),
        ..Outcome::new(verdict, lines)
    }
}

fn add_verification_status(record: &mut Value) {
    record["code_verification"] = serde_json::json!("not done");
    record["solution_verification"] =
        serde_json::json!("mesh convergence checked on the last two refinements");
    record["validation"] = serde_json::json!("not done");
    record["uncertainty"] = serde_json::json!("not done");
}

#[cfg(test)]
mod verdict_tests {
    use super::*;

    #[test]
    fn missing_factor_keeps_safety_factor_peak_and_dofs_on_inconclusive_line() {
        let mut lines = vec!["OK   fea bracket: 3 levels, DOFs 4821; peak von Mises 42.50 MPa at (1, 2, 3), max |u| 0.1250 mm".into()];
        preserve_head_on_inconclusive(
            &mut lines,
            0,
            "bracket",
            "declare model_form_factor to bound model-form uncertainty",
        );
        assert!(lines[0].starts_with("INCONCLUSIVE fea bracket:"));
        assert!(lines[0].contains("DOFs 4821"));
        assert!(lines[0].contains("peak von Mises 42.50 MPa"));
        assert!(lines[0].contains("model_form_factor"));
    }

    #[test]
    fn thermal_gap_uses_mean_deformed_coordinates_and_rejects_empty_selectors() {
        let selector =
            |x| Selector::parse(&serde_json::json!({"box":[[x,0,0],[x,1,1]],"tol":0.0})).unwrap();
        let gap = ThermalGap {
            a: selector(9.0),
            b: selector(11.0),
            axis: 0,
            min_mm: None,
            max_mm: None,
        };
        let points = vec![
            [9.0, 0.0, 0.0],
            [9.0, 1.0, 0.0],
            [11.0, 0.0, 0.0],
            [11.0, 1.0, 0.0],
        ];
        let displacements = [
            (0, [0.0, 0.0, 0.0]),
            (1, [0.0, 0.0, 0.0]),
            (2, [0.00192, 0.0, 0.0]),
            (3, [0.00192, 0.0, 0.0]),
        ]
        .into_iter()
        .collect();
        let (initial, final_gap) = thermal_gap(&points, &displacements, &gap).unwrap();
        assert_eq!(initial, 2.0);
        assert!((final_gap - 2.00192).abs() < 1e-12);
        let empty = ThermalGap {
            a: selector(100.0),
            ..gap
        };
        assert_eq!(
            thermal_gap(&points, &displacements, &empty).unwrap_err(),
            "a"
        );
    }

    #[test]
    fn thermal_gap_bounds_fail_only_with_displacement_convergence_evidence() {
        let make_gap = |min_mm, max_mm| ThermalGap {
            a: Selector::parse(&serde_json::json!({"plane":"x","at":9.0})).unwrap(),
            b: Selector::parse(&serde_json::json!({"plane":"x","at":11.0})).unwrap(),
            axis: 0,
            min_mm,
            max_mm,
        };
        let levels = levels([10.0, 9.0, 8.5], [1.01, 1.005, 1.002], [30, 90, 300]);
        let mut lines = Vec::new();
        assert!(matches!(
            judge_thermal_gap(
                &make_gap(None, Some(2.0015)),
                &[(2.0, 2.00192); 3],
                &levels,
                Verdict::Passed(Checked::new(1).unwrap()),
                "thermal",
                &mut lines
            ),
            Verdict::Fail
        ));
        let mut lines = Vec::new();
        assert!(matches!(
            judge_thermal_gap(
                &make_gap(Some(2.0025), None),
                &[(2.0, 2.00192); 3],
                &levels,
                Verdict::Passed(Checked::new(1).unwrap()),
                "thermal",
                &mut lines
            ),
            Verdict::Fail
        ));
        let mut lines = Vec::new();
        let no_evidence = judge_thermal_gap(
            &make_gap(None, Some(2.0015)),
            &[(2.0, 2.00192); 3],
            &[],
            Verdict::Passed(Checked::new(1).unwrap()),
            "thermal",
            &mut lines,
        );
        assert!(matches!(no_evidence, Verdict::Degraded(_)));
    }

    #[test]
    fn thermal_load_is_orthotropic_only_when_axes_differ() {
        let isotropic = ThermalLoad {
            initial_c: 20.0,
            final_c: 30.0,
            alpha: [96e-6; 3],
            tg_c: None,
            profile: None,
        };
        let orthotropic = ThermalLoad {
            alpha: [96e-6, 99e-6, 74.36e-6],
            ..isotropic.clone()
        };
        assert!(!thermal_is_orthotropic(&isotropic));
        assert!(thermal_is_orthotropic(&orthotropic));
    }

    #[test]
    fn thermal_profile_supplies_directional_cte_and_explicit_axes_override_it() {
        let project = std::env::temp_dir().join(format!("fea-profile-{}", std::process::id()));
        let materials = project.join("scad-modeler/materials");
        fs::create_dir_all(&materials).unwrap();
        let source = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../materials/materials.toml"),
        )
        .unwrap();
        fs::write(
            materials.join("materials.toml"),
            source.replace(
                "id = \"pla_issabayeva_2023_cte\"\nmaterial =",
                "id = \"pla_issabayeva_2023_cte\"\ntg_c = 55.0\nmaterial =",
            ),
        )
        .unwrap();
        let base = serde_json::json!({
            "name":"profile_cte", "type":"thermal", "t_initial_c":20, "t_final_c":30,
            "profile":"pla_issabayeva_2023_cte", "part":"cube.stl", "E_mpa":1000,
            "nu":0.3, "yield_mpa":100, "safety":1, "h_mm":[5,2.5,1.25],
            "fixed":[{"plane":"x","at":0,"dof":"xyz"}], "loads":[]
        });
        let parsed = Case::parse(&project, &project, &base).unwrap();
        let thermal = parsed.thermal.unwrap();
        assert_eq!(thermal.alpha, [71.37e-6, 69.9e-6, 74.36e-6]);
        assert_eq!(thermal.tg_c, Some(55.0));
        assert_eq!(thermal.profile.as_deref(), Some("pla_issabayeva_2023_cte"));
        let record_json = serde_json::json!({
            "name":"profile_record", "type":"thermal", "t_initial_c":20, "t_final_c":30,
            "profile":"pla_issabayeva_2023_cte", "part":"cube.stl", "E_mpa":1000,
            "nu":0.3, "yield_mpa":100, "safety":1, "h_mm":[5,2.5,1.25],
            "fixed":[{"plane":"x","at":0,"dof":"xyz"}], "loads":[]
        });
        let record_case = Case::parse(&project, &project, &record_json).unwrap();
        let assumptions = record_for_without_measurement(
            &record_case,
            &Verdict::Passed(Checked::new(1).unwrap()),
            &project,
            &project.join("fea.json"),
        )
        .assumptions;
        assert!(assumptions.iter().any(|text| {
            text.contains("thermal alpha [1/K] = [7.137e-5, 6.99e-5, 7.436e-5]")
                && text.contains("Tg = Some(55.0) C")
                && text.contains("material profile pla_issabayeva_2023_cte")
        }));

        let mut explicit = base;
        explicit["alpha_1"] = serde_json::json!(96e-6);
        explicit["alpha_3_per_k"] = serde_json::json!(80e-6);
        explicit["tg_c"] = serde_json::json!(62.0);
        let parsed = Case::parse(&project, &project, &explicit).unwrap();
        let thermal = parsed.thermal.unwrap();
        assert_eq!(thermal.alpha, [96e-6, 69.9e-6, 80e-6]);
        assert_eq!(thermal.tg_c, Some(62.0));

        explicit["alpha_1"] = serde_json::json!("bad value");
        assert!(matches!(
            Case::parse(&project, &project, &explicit),
            Err(message) if message.contains("alpha_1 must be finite")
        ));

        let missing = serde_json::json!({
            "name":"missing_cte", "type":"thermal", "t_initial_c":20, "t_final_c":30,
            "part":"cube.stl", "E_mpa":1000, "nu":0.3, "yield_mpa":100,
            "safety":1, "h_mm":[5,2.5,1.25],
            "fixed":[{"plane":"x","at":0,"dof":"xyz"}], "loads":[]
        });
        assert!(matches!(
            Case::parse(&project, &project, &missing),
            Err(message) if message.contains("thermal needs alpha")
        ));
        let _ = fs::remove_dir_all(project);
    }
    use crate::fea::solve::Level;
    use std::path::PathBuf;

    #[test]
    fn thermal_guard_inconclusive_at_tg_minus_five_or_when_tg_is_missing_above_50c() {
        let load = |initial_c, final_c, tg_c| ThermalLoad {
            initial_c,
            final_c,
            alpha: [1e-6; 3],
            tg_c,
            profile: None,
        };
        assert!(thermal_temperature_guard(load(20.0, 55.0, Some(60.0))));
        assert!(thermal_temperature_guard(load(55.0, 30.0, Some(60.0))));
        assert!(thermal_temperature_guard(load(20.0, 70.0, None)));
        assert!(!thermal_temperature_guard(load(20.0, 54.9, Some(60.0))));
        assert!(!thermal_temperature_guard(load(20.0, 50.0, None)));
    }

    #[test]
    fn elliptic_boundary_selector_includes_facet_centroids_by_sagitta() {
        let selector = Selector::parse(&serde_json::json!({
            "ellipse": [100.0, 80.0], "z": [0.0, 100.0], "tol": 1e-8
        }))
        .unwrap();
        let point = |angle: f64, z: f64| [100.0 * angle.cos(), 80.0 * angle.sin(), z];
        let corners = [point(0.0, 0.0), point(0.0, 100.0), point(0.1, 100.0)];
        let center = std::array::from_fn(|axis| {
            corners.iter().map(|corner| corner[axis]).sum::<f64>() / 3.0
        });
        let residual = ((center[0] / 100.0).powi(2) + (center[1] / 80.0).powi(2) - 1.0).abs();
        assert!(residual > selector.tolerance);
        assert!(selector.contains_boundary_face(center, corners));
    }

    #[test]
    fn elliptic_side_selector_selects_the_curved_wall_and_excludes_end_faces() {
        let selector = Selector::parse(&serde_json::json!({
            "ellipse": [3250.0, 2750.0],
            "z": [1.0, 99.0],
            "tol": 0.001
        }))
        .unwrap();
        assert!(selector.contains([3250.0, 0.0, 50.0]));
        assert!(!selector.contains([3250.0, 0.0, 0.0]));
        assert!(!selector.contains([2000.0, 0.0, 50.0]));
    }

    #[test]
    fn invalid_stress_component_is_rejected_as_configuration_error() {
        assert!(element::StressComponent::from_name("yy_wrong").is_err());
    }

    fn case(name: &'static str, yield_mpa: f64, max_disp: Option<f64>) -> Case<'static> {
        Case {
            name,
            stl: PathBuf::new(),
            young: 1.0,
            poisson: 0.3,
            safety: 2.0,
            model_form_factor: None,
            yield_mpa,
            yield_source: yield_mpa.to_string(),
            material_source: Some(record::Source {
                name: "materials.json".into(),
                sha256: Some("a".repeat(64)),
            }),
            max_disp,
            sizes: vec![5.0, 2.5, 1.25],
            refinements: vec![],
            fixed: &[],
            loads: &[],
            cap: 400_000,
            singular: 0.0,
            benchmark: None,
            solver: Solver::Internal,
            thermal: None,
            gap: None,
        }
    }

    #[test]
    fn fea_records_are_simulated_and_missing_geometry_hash_cannot_pass() {
        use std::{
            fs,
            time::{SystemTime, UNIX_EPOCH},
        };
        let root = std::env::temp_dir().join(format!(
            "fea-record-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let geometry = root.join("part.stl");
        let declaration = root.join("fea.json");
        fs::write(&geometry, b"mesh").unwrap();
        fs::write(&declaration, b"{}").unwrap();
        let mut c = case("record", 100.0, None);
        c.stl = geometry.clone();
        c.material_source = None;
        let pass = record_for_without_measurement(
            &c,
            &Verdict::Passed(Checked::new(1).unwrap()),
            &root,
            &declaration,
        );
        assert_eq!(pass.evidence_class, EvidenceClass::Simulated);
        let mut values = Vec::new();
        record::push(&pass, &mut values).unwrap();
        assert_eq!(values[0]["checker_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(values[0]["uncertainty_kind"], "model_form_unquantified");
        assert_eq!(values[0]["verdict"], "INCONCLUSIVE");
        assert!(values[0]["derived_from"]["material_source"].is_null());
        assert_eq!(
            values[0]["derived_from"]["geometry"][0]["sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        c.material_source = Some(record::Source {
            name: "materials.json".into(),
            sha256: Some("a".repeat(64)),
        });
        c.solver = Solver::Calculix;
        let calculated = record_for_without_measurement(
            &c,
            &Verdict::Passed(Checked::new(1).unwrap()),
            &root,
            &declaration,
        );
        assert!(
            calculated
                .derived_from
                .solver
                .as_deref()
                .is_some_and(|solver| solver.starts_with("CalculiX "))
        );
        let fail = record_for_without_measurement(&c, &Verdict::Fail, &root, &declaration);
        assert_eq!(fail.verdict, Judged::Fail);
        assert_eq!(fail.evidence_class, EvidenceClass::Simulated);
        c.stl = root.join("missing.stl");
        let missing = record_for_without_measurement(
            &c,
            &Verdict::Passed(Checked::new(1).unwrap()),
            &root,
            &declaration,
        );
        assert!(
            record::push(&missing, &mut Vec::new())
                .unwrap_err()
                .starts_with("INCONCLUSIVE: fea:")
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fea_material_value_pass_record_has_a_material_source() {
        use std::{fs, time::SystemTime};

        let root = std::env::temp_dir().join(format!(
            "fea-material-source-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let geometry = root.join("part.stl");
        let declaration = root.join("fea.json");
        fs::write(&geometry, b"mesh").unwrap();
        fs::write(&declaration, b"{}").unwrap();
        let mut c = case("record", 100.0, None);
        c.stl = geometry;
        c.material_source = Some(record::Source {
            name: "references/materials.json".into(),
            sha256: Some("a".repeat(64)),
        });
        let mut records = Vec::new();
        record::push(
            &record_for_without_measurement(
                &c,
                &Verdict::Passed(Checked::new(1).unwrap()),
                &root,
                &declaration,
            ),
            &mut records,
        )
        .unwrap();
        // This assertion previously relied on the PASS-without-measurement bug.
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
        assert_eq!(
            records[0]["derived_from"]["material_source"]["name"],
            "references/materials.json"
        );
        assert_eq!(
            records[0]["derived_from"]["material_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );

        c.material_source.as_mut().unwrap().sha256 = None;
        for verdict in [Verdict::Passed(Checked::new(1).unwrap()), Verdict::Fail] {
            let record = record_for_without_measurement(&c, &verdict, &root, &declaration);
            assert_eq!(record.verdict, Judged::Inconclusive);
        }
        c.material_source = None;
        for verdict in [Verdict::Passed(Checked::new(1).unwrap()), Verdict::Fail] {
            let record = record_for_without_measurement(&c, &verdict, &root, &declaration);
            assert_eq!(record.verdict, Judged::Inconclusive);
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fea_model_form_factor_bounds_strength_claim_and_preserves_failures() {
        use std::{fs, time::SystemTime};

        let root = std::env::temp_dir().join(format!(
            "fea-model-form-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let geometry = root.join("part.stl");
        let declaration = root.join("fea.json");
        fs::write(&geometry, b"mesh").unwrap();
        fs::write(&declaration, b"{}").unwrap();
        let mut c = case("model_form", 100.0, None);
        c.stl = geometry;
        let missing = record_for(
            &c,
            &Verdict::Passed(Checked::new(1).unwrap()),
            Some(10.0),
            Some(0.1),
            None,
            None,
            &root,
            &declaration,
        );
        let mut records = Vec::new();
        record::push(&missing, &mut records).unwrap();
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");

        c.model_form_factor = Some(1.5);
        let bounded = record_for(
            &c,
            &Verdict::Passed(Checked::new(1).unwrap()),
            Some(10.0),
            Some(0.1),
            None,
            None,
            &root,
            &declaration,
        );
        records.clear();
        record::push(&bounded, &mut records).unwrap();
        assert_eq!(records[0]["verdict"], "PASS");
        assert_eq!(records[0]["measured"]["value"], 10.0);
        assert_eq!(records[0]["measured"]["limit"], 2.0);
        let lower_bound =
            serde_json::from_value::<f64>(records[0]["measured"]["uncertainty"]["lo"].clone())
                .unwrap();
        assert!(lower_bound >= 2.0);
        assert_eq!(records[0]["measured"]["uncertainty"]["bound"], "empirical");
        assert!(
            bounded
                .assumptions
                .iter()
                .any(|text| text.contains("model_form_factor = 1.5"))
        );
        assert!(
            bounded
                .assumptions
                .iter()
                .any(|text| text.contains("uncertainty: interval estimated"))
        );
        assert!(
            bounded
                .assumptions
                .iter()
                .all(|text| !text.contains("uncertainty: not done"))
        );

        let no_gci = record_for(
            &c,
            &Verdict::Passed(Checked::new(1).unwrap()),
            Some(10.0),
            None,
            None,
            None,
            &root,
            &declaration,
        );
        records.clear();
        record::push(&no_gci, &mut records).unwrap();
        let lower_bound =
            serde_json::from_value::<f64>(records[0]["measured"]["uncertainty"]["lo"].clone())
                .unwrap();
        assert!((lower_bound - 10.0 / 1.5).abs() < 1e-12);
        assert!(
            no_gci
                .assumptions
                .iter()
                .any(|text| text.contains("unavailable (treated as 0)"))
        );

        let near_limit = record_for(
            &c,
            &Verdict::Passed(Checked::new(1).unwrap()),
            Some(2.5),
            Some(0.1),
            None,
            None,
            &root,
            &declaration,
        );
        records.clear();
        record::push(&near_limit, &mut records).unwrap();
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
        let failed = record_for(
            &c,
            &Verdict::Fail,
            Some(1.5),
            Some(0.1),
            None,
            None,
            &root,
            &declaration,
        );
        records.clear();
        record::push(&failed, &mut records).unwrap();
        assert_eq!(records[0]["verdict"], "FAIL");

        c.benchmark = Some(BenchmarkTargets {
            displacement_mm: None,
            stress_mpa: None,
            stress_at_mm: None,
            stress_at_point_mm: None,
            stress_component: element::StressComponent::VonMises,
            tolerance_rel: 0.01,
        });
        let benchmark = record_for(
            &c,
            &Verdict::Passed(Checked::new(1).unwrap()),
            Some(10.0),
            Some(0.1),
            None,
            None,
            &root,
            &declaration,
        );
        records.clear();
        record::push(&benchmark, &mut records).unwrap();
        assert!(records[0].get("uncertainty_kind").is_none());
        assert!(
            benchmark
                .assumptions
                .iter()
                .any(|text| text.contains("not a strength claim"))
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn displacement_failure_records_displacement_with_at_most_limit() {
        use std::{fs, time::SystemTime};

        let root = std::env::temp_dir().join(format!(
            "fea-displacement-record-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let geometry = root.join("part.stl");
        let declaration = root.join("fea.json");
        fs::write(&geometry, b"mesh").unwrap();
        fs::write(&declaration, b"{}").unwrap();
        let mut c = case("displacement", 100.0, Some(0.5));
        c.stl = geometry;
        let record = record_for(
            &c,
            &Verdict::Fail,
            Some(10.0),
            Some(0.1),
            Some(0.75),
            None,
            &root,
            &declaration,
        );
        let mut values = Vec::new();
        record::push(&record, &mut values).unwrap();
        assert_eq!(values[0]["verdict"], "FAIL");
        assert_eq!(values[0]["measured"]["value"], 0.75);
        assert_eq!(values[0]["measured"]["limit"], 0.5);
        assert_eq!(values[0]["measured"]["sense"], "at_most");
        assert!(values[0]["measured"]["uncertainty"].is_null());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn thermal_gap_failure_records_gap_in_millimeters() {
        use std::{fs, time::SystemTime};

        let root = std::env::temp_dir().join(format!(
            "fea-thermal-gap-record-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let geometry = root.join("part.stl");
        let declaration = root.join("fea.json");
        fs::write(&geometry, b"mesh").unwrap();
        fs::write(&declaration, b"{}").unwrap();
        let mut c = case("thermal_gap", 100.0, None);
        c.stl = geometry;
        c.gap = Some(ThermalGap {
            a: Selector {
                shape: Region::Plane(0, 0.0),
                tolerance: 0.0,
            },
            b: Selector {
                shape: Region::Plane(0, 1.0),
                tolerance: 0.0,
            },
            axis: 0,
            min_mm: Some(1.0),
            max_mm: None,
        });
        let record = record_for(
            &c,
            &Verdict::Fail,
            Some(10.0),
            Some(0.1),
            None,
            Some(0.8),
            &root,
            &declaration,
        );
        // A failing safety factor stays the recorded cause, not the gap.
        let sf_record = record_for(
            &c,
            &Verdict::Fail,
            Some(1.5),
            Some(0.1),
            None,
            Some(0.8),
            &root,
            &declaration,
        );
        let mut sf_values = Vec::new();
        record::push(&sf_record, &mut sf_values).unwrap();
        assert_eq!(sf_values[0]["measured"]["value"], 1.5);
        let mut values = Vec::new();
        record::push(&record, &mut values).unwrap();
        assert_eq!(values[0]["verdict"], "FAIL");
        assert_eq!(values[0]["measured"]["value"], 0.8);
        assert_eq!(values[0]["measured"]["unit"], "mm");
        assert_eq!(values[0]["measured"]["limit"], 1.0);
        assert_eq!(values[0]["measured"]["sense"], "at_least");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fea_record_readback_downgrades_pass_but_keeps_failure() {
        let records = [serde_json::json!({"verdict":"INCONCLUSIVE"})];
        let mut lines = Vec::new();
        assert!(matches!(
            apply_record_readback(
                Verdict::Passed(Checked::new(1).unwrap()),
                &records,
                false,
                &mut lines
            ),
            Verdict::Degraded(_)
        ));
        assert!(
            lines
                .iter()
                .any(|line| line.contains("readback downgraded a PASS"))
        );
        assert_eq!(
            apply_record_readback(Verdict::Fail, &records, false, &mut Vec::new()),
            Verdict::Fail
        );
    }

    #[test]
    fn model_form_factor_requires_a_finite_number_at_least_one() {
        let root = std::env::temp_dir().join(format!("fea-factor-{}", std::process::id()));
        let base = serde_json::json!({
            "name":"factor", "part":"part.stl", "E_mpa":1000, "nu":0.3,
            "yield_mpa":100, "safety":1, "h_mm":[5,2.5,1.25],
            "fixed":[{"plane":"x","at":0}], "loads":[{"plane":"x","at":1,"force_N":[1,0,0]}]
        });
        for invalid in [
            serde_json::json!(0.5),
            serde_json::json!("bad"),
            serde_json::json!(null),
            serde_json::json!(true),
        ] {
            let mut input = base.clone();
            input["model_form_factor"] = invalid;
            assert!(matches!(
                Case::parse(&root, &root, &input),
                Err(message) if message.contains("model_form_factor")
            ));
        }
        let mut valid = serde_json::json!(base);
        valid["model_form_factor"] = serde_json::json!(1.0);
        assert_eq!(
            Case::parse(&root, &root, &valid).unwrap().model_form_factor,
            Some(1.0)
        );
    }

    #[test]
    fn fea_verification_and_convergence_are_reported_as_separate_fields() {
        let mut record = serde_json::json!({"check":"fea"});
        add_verification_status(&mut record);
        assert_eq!(record["code_verification"], "not done");
        assert_eq!(
            record["solution_verification"],
            "mesh convergence checked on the last two refinements"
        );
        assert_eq!(record["validation"], "not done");
        assert_eq!(record["uncertainty"], "not done");
        assert_ne!(record["code_verification"], record["solution_verification"]);
        assert_ne!(record["validation"], record["solution_verification"]);
    }
    fn levels(vm: [f64; 3], u: [f64; 3], dofs: [usize; 3]) -> Vec<Level> {
        (0..3)
            .map(|i| Level {
                dofs: dofs[i],
                element_count: dofs[i] / 3,
                mesh_volume: 1.0,
                stress: vm[i],
                stress_at: [10.0, 0.0, 10.0],
                excluded_peak: 0.0,
                singular_mm: 0.0,
                support_stress: None,
                stress_probe: None,
                displacement: u[i],
                displacement_at: [100.0, 5.0, 0.0],
                applied_force_n: [0.0; 3],
                displacements: Default::default(),
            })
            .collect()
    }

    /// Judged peak 32.9 MPa on every level, yield 72 / safety 2 = 36 MPa allowable, zone of 16 mm.
    fn zone_verdict(
        excluded_peak: f64,
        support_stress: Option<f64>,
        change: fn(&mut Case<'_>),
    ) -> (Verdict, String) {
        let mut c = case("zone", 72.0, None);
        change(&mut c);
        let mut measured = levels([32.0, 32.7, 32.9], [1.0, 1.01, 1.013], [100, 800, 6400]);
        for level in &mut measured {
            level.singular_mm = 16.0;
            level.excluded_peak = excluded_peak;
            level.support_stress = support_stress;
        }
        let mut lines = Vec::new();
        let verdict = judge_verdict(&c, &measured, &mut lines);
        (verdict, lines.join("\n"))
    }

    #[test]
    fn excluded_zone_hiding_a_stress_over_the_allowable_is_inconclusive() {
        for (excluded, support, reason) in [
            (
                39.1,
                Some(35.0),
                "exclusion reaches 39.10 MPa > allowable 36.00",
            ),
            (
                30.0,
                Some(39.1),
                "extrapolated to the support from outside the exclusion reaches 39.10 MPa > allowable 36.00",
            ),
            (30.0, None, "could not be extrapolated"),
        ] {
            let (verdict, text) = zone_verdict(excluded, support, |_| {});
            assert_eq!(
                verdict,
                Verdict::Inconclusive("singular_mm".into()),
                "{text}"
            );
            assert!(text.contains(reason), "{text}");
            assert!(text.contains("singular_mm 16.000"), "{text}");
        }
    }

    #[test]
    fn excluded_zone_under_the_allowable_passes() {
        let (verdict, text) = zone_verdict(35.0, Some(35.9), |_| {});
        assert!(verdict.is_pass(), "{text}");
    }

    #[test]
    fn failure_and_benchmark_keep_their_path_with_an_over_stressed_zone() {
        let (verdict, text) = zone_verdict(39.1, Some(39.1), |c| c.max_disp = Some(0.5));
        assert_eq!(verdict, Verdict::Fail, "{text}");
        let (verdict, text) = zone_verdict(39.1, Some(39.1), |c| {
            c.benchmark = Some(BenchmarkTargets {
                displacement_mm: Some(1.0145),
                stress_mpa: None,
                stress_at_mm: None,
                stress_at_point_mm: None,
                stress_component: element::StressComponent::VonMises,
                tolerance_rel: 0.01,
            });
        });
        assert!(verdict.is_pass(), "{text}");
    }

    #[test]
    fn judge_returns_finest_level_safety_factor_and_gci_when_available() {
        let c = case("judgement-metrics", 920.0, None);
        let measurements = levels([100.0, 95.0, 92.0], [1.0, 0.95, 0.92], [100, 800, 6400]);
        let mut lines = Vec::new();
        let result = judge(&c, &measurements, &mut lines);
        assert_eq!(result.verdict, Verdict::Degraded("not converged".into()));
        assert_eq!(result.safety_factor, Some(10.0));
        assert!(
            result
                .gci_fine
                .is_some_and(|gci| gci.is_finite() && gci >= 0.0)
        );
    }

    #[test]
    fn benchmark_count_includes_max_displacement_comparison() {
        let mut c = case("benchmark-count", 920.0, None);
        c.max_disp = Some(2.0);
        c.benchmark = Some(BenchmarkTargets {
            displacement_mm: Some(1.0145),
            stress_mpa: None,
            stress_at_mm: None,
            stress_at_point_mm: None,
            stress_component: element::StressComponent::VonMises,
            tolerance_rel: 0.01,
        });
        let measurements = levels([32.0, 32.7, 32.9], [1.0, 1.01, 1.013], [100, 800, 6400]);
        let mut lines = Vec::new();
        let result = judge_verdict(&c, &measurements, &mut lines);
        assert_eq!(result, Verdict::Passed(Checked::new(3).unwrap()));
    }

    #[test]
    fn thermal_gap_counts_each_configured_bound() {
        let gap = ThermalGap {
            axis: 0,
            a: Selector {
                shape: Region::Box([0.0; 3], [1.0; 3]),
                tolerance: 0.0,
            },
            b: Selector {
                shape: Region::Box([2.0; 3], [3.0; 3]),
                tolerance: 0.0,
            },
            min_mm: Some(0.9),
            max_mm: Some(1.1),
        };
        let levels = levels([32.0, 32.7, 32.9], [1.0, 1.01, 1.013], [100, 800, 6400]);
        let mut lines = Vec::new();
        let result = judge_thermal_gap(
            &gap,
            &[(1.0, 1.0)],
            &levels,
            Verdict::Passed(Checked::new(3).unwrap()),
            "thermal-gap-count",
            &mut lines,
        );
        assert_eq!(
            add_thermal_gap_checks(result, &gap),
            Verdict::Passed(Checked::new(5).unwrap())
        );
    }

    fn check(
        name: &'static str,
        vm: [f64; 3],
        u: [f64; 3],
        yield_mpa: f64,
        limit: Option<f64>,
        expected: Verdict,
        contains: &[&str],
    ) {
        let mut lines = vec![];
        let verdict = judge_verdict(
            &case(name, yield_mpa, limit),
            &levels(vm, u, [4000, 20000, 110000]),
            &mut lines,
        );
        let text = lines.join("\n");
        if expected.is_pass() {
            assert!(verdict.is_pass(), "{text}");
        } else {
            assert_eq!(verdict, expected, "{text}");
        }
        for needle in contains {
            assert!(text.contains(needle), "missing {needle:?} in {text}");
        }
        let exit = EXIT_MAP.code_for(&verdict);
        assert_eq!(
            exit,
            match verdict {
                Verdict::Passed(_) | Verdict::Done => 0,
                Verdict::Fail => 3,
                Verdict::Degraded(_) => 5,
                _ => 99,
            }
        );
    }

    #[test]
    fn analytic_target_gate_fails_when_extrapolated_result_misses_by_five_percent() {
        let mut c = case("cantilever_tip_load", 1.0e9, None);
        c.benchmark = Some(BenchmarkTargets {
            displacement_mm: Some(49.0),
            stress_mpa: None,
            stress_at_mm: None,
            stress_at_point_mm: None,
            stress_component: element::StressComponent::VonMises,
            tolerance_rel: 0.01,
        });
        let mut lines = Vec::new();
        let verdict = judge_verdict(
            &c,
            &levels(
                [50.0, 51.0, 51.3],
                [0.19, 0.1905, 0.1906],
                [4000, 20000, 110000],
            ),
            &mut lines,
        );
        assert_eq!(verdict, Verdict::Fail, "{}", lines.join("\n"));
        assert!(lines.join("\n").contains("FAIL FEA benchmark deflection"));
    }

    #[test]
    fn five_percent_young_modulus_increase_fails_cantilever_deflection_benchmark() {
        let mut c = case("cantilever_tip_load", 1.0e9, None);
        c.young = 210_000.0;
        c.benchmark = Some(BenchmarkTargets {
            displacement_mm: Some(3.047619),
            stress_mpa: None,
            stress_at_mm: None,
            stress_at_point_mm: None,
            stress_component: element::StressComponent::VonMises,
            tolerance_rel: 0.01,
        });
        let mut measured = levels(
            [24.0, 24.2, 24.3],
            [3.060, 3.050, 3.044],
            [4000, 20000, 110000],
        );
        // For force-controlled linear elasticity, u scales as 1/E. This test-only
        // perturbation models an E input increased by 5% after the baseline solve.
        c.young *= 1.05;
        for level in &mut measured {
            level.displacement *= 210_000.0 / c.young;
        }
        let mut lines = Vec::new();
        let verdict = judge_verdict(&c, &measured, &mut lines);
        assert_eq!(verdict, Verdict::Fail, "{}", lines.join("\n"));
        assert!(lines.join("\n").contains("FAIL FEA benchmark deflection"));
        assert_eq!(EXIT_MAP.code_for(&verdict), 3);
    }

    #[test]
    fn one_mesh_is_inconclusive_for_an_analytic_target() {
        let mut c = case("one_mesh", 1.0e9, None);
        c.benchmark = Some(BenchmarkTargets {
            displacement_mm: Some(0.19),
            stress_mpa: None,
            stress_at_mm: None,
            stress_at_point_mm: None,
            stress_component: element::StressComponent::VonMises,
            tolerance_rel: 0.01,
        });
        let one = levels(
            [50.0, 50.0, 50.0],
            [0.19, 0.19, 0.19],
            [4000, 20000, 110000],
        );
        let mut lines = Vec::new();
        let verdict = judge_verdict(&c, &one[..1], &mut lines);
        assert_eq!(
            verdict,
            Verdict::Degraded("benchmark convergence unavailable".into())
        );
        assert!(
            lines
                .join("\n")
                .contains("INCONCLUSIVE FEA benchmark deflection")
        );
        assert_eq!(EXIT_MAP.code_for(&verdict), 5);
    }

    #[test]
    fn safety_failure_precedes_missing_benchmark_convergence() {
        let mut c = case("fail_and_missing", 1.0, None);
        c.benchmark = Some(BenchmarkTargets {
            displacement_mm: Some(1.0),
            stress_mpa: None,
            stress_at_mm: None,
            stress_at_point_mm: None,
            stress_component: element::StressComponent::VonMises,
            tolerance_rel: 0.01,
        });
        let mut lines = Vec::new();
        let verdict = judge_verdict(
            &c,
            &levels(
                [50.0, 51.0, 51.3],
                [0.19, 0.1905, 0.1906],
                [4000, 20000, 110000],
            ),
            &mut lines,
        );
        assert_eq!(verdict, Verdict::Fail);
        assert!(!lines.join("\n").contains("INCONCLUSIVE FEA benchmark"));
    }

    #[test]
    fn benchmark_miss_fails_even_when_mesh_convergence_is_unavailable() {
        let mut c = case("benchmark_fail_and_missing", 10_000.0, None);
        c.safety = 0.01;
        c.benchmark = Some(BenchmarkTargets {
            displacement_mm: None,
            stress_mpa: Some(200.0),
            stress_at_mm: None,
            stress_at_point_mm: None,
            stress_component: element::StressComponent::VonMises,
            tolerance_rel: 0.03,
        });
        let mut lines = Vec::new();
        let verdict = judge_verdict(
            &c,
            &levels(
                [250.0, 260.0, 280.0],
                [0.19, 0.1905, 0.1906],
                [4000, 20000, 110000],
            ),
            &mut lines,
        );
        assert_eq!(verdict, Verdict::Fail, "{}", lines.join("\n"));
        assert!(lines.join("\n").contains("FAIL FEA benchmark stress"));
        assert!(lines.join("\n").contains("convergence status Divergent"));
        assert_eq!(EXIT_MAP.code_for(&verdict), 3);

        // Same miss on every level, but refining closes in on the target: not a FAIL.
        let mut closing = Vec::new();
        let closing_verdict = judge_verdict(
            &c,
            &levels(
                [280.0, 250.0, 270.0],
                [0.19, 0.1905, 0.1906],
                [4000, 20000, 110000],
            ),
            &mut closing,
        );
        assert_ne!(closing_verdict, Verdict::Fail, "{}", closing.join("\n"));
        assert!(
            closing
                .join("\n")
                .contains("INCONCLUSIVE FEA benchmark stress")
        );

        let root = std::env::temp_dir().join(format!(
            "fea-benchmark-fail-record-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let declaration = root.join("fea.json");
        std::fs::write(&declaration, b"{}").unwrap();
        c.stl = root.join("missing.stl");
        let failed_record = record_for_without_measurement(&c, &verdict, &root, &declaration);
        let mut records = Vec::new();
        record::push(&failed_record, &mut records).unwrap();
        assert_eq!(records[0]["verdict"], "FAIL");
        assert!(records[0]["derived_from"]["geometry"][0]["sha256"].is_null());
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn small_oscillation_inside_tolerance_passes_and_wide_one_stays_inconclusive() {
        let mut c = case("oscillating_probe", 10_000.0, None);
        c.safety = 0.01;
        c.benchmark = Some(BenchmarkTargets {
            displacement_mm: None,
            stress_mpa: Some(24.0),
            stress_at_mm: None,
            stress_at_point_mm: None,
            stress_component: element::StressComponent::VonMises,
            tolerance_rel: 0.01,
        });
        // Linux CI cantilever point probe: 23.9954 / 23.9936 / 24.0039 MPa, target 24.
        let mut lines = Vec::new();
        let verdict = judge_verdict(
            &c,
            &levels(
                [23.9954, 23.9936, 24.0039],
                [0.19, 0.1905, 0.1906],
                [4000, 20000, 110000],
            ),
            &mut lines,
        );
        assert!(verdict.is_pass(), "{}", lines.join("\n"));
        assert!(lines.join("\n").contains("oscillatory band"));
        // Same target, band +/-0.2 MPa (0.8 %) plus a 0.1 MPa miss exceeds 1 %: not a PASS.
        let mut wide = Vec::new();
        let wide_verdict = judge_verdict(
            &c,
            &levels(
                [24.1, 23.7, 24.1],
                [0.19, 0.1905, 0.1906],
                [4000, 20000, 110000],
            ),
            &mut wide,
        );
        assert!(!wide_verdict.is_pass(), "{}", wide.join("\n"));
        assert!(
            wide.join("\n")
                .contains("INCONCLUSIVE FEA benchmark stress")
        );
    }
    #[test]
    fn frozen_fea_stub_series_verdicts() {
        check(
            "ok",
            [50.0, 51.0, 51.3],
            [0.19, 0.1905, 0.1906],
            200.0,
            None,
            Verdict::Passed(Checked::new(1).unwrap()),
            &["changes 2.0 %, 0.6 %", "safety factor 3.90"],
        );
        check(
            "jitter",
            [40.0, 46.0, 46.5],
            [0.19, 0.19, 0.19],
            200.0,
            None,
            Verdict::Degraded("not converged".into()),
            &["changes 13.0 %, 1.1 %", "Hint:"],
        );
        check(
            "clamp",
            [61.0, 71.0, 88.0],
            [0.1902, 0.1904, 0.1906],
            200.0,
            None,
            Verdict::Degraded("not converged".into()),
            &["peak von Mises 61.0 / 71.0 / 88.0 MPa"],
        );
        check(
            "weak",
            [100.0, 101.0, 101.2],
            [0.30, 0.30, 0.30],
            150.0,
            None,
            Verdict::Fail,
            &["safety factor 1.48 < target 2", "(10.0, 0.0, 10.0)"],
        );
        check(
            "bendy",
            [10.0, 10.0, 10.0],
            [1.0, 1.01, 1.012],
            200.0,
            Some(0.5),
            Verdict::Fail,
            &["max |u| 1.0120 mm > max_disp_mm 0.5", "(100.0, 5.0, 0.0)"],
        );
        check(
            "bendy",
            [10.0, 10.0, 10.0],
            [1.0, 1.01, 1.012],
            200.0,
            Some(2.0),
            Verdict::Degraded("insufficient mesh refinement".into()),
            &[
                "max |u| 1.0120 mm (limit 2)",
                "identical adjacent phi values",
            ],
        );
    }

    #[test]
    fn fea_convergence_gap_maps_to_exit_five() {
        let c = case("coarse-ratio", 200.0, None);
        let mut measurements = levels(
            [50.0, 51.0, 51.3],
            [0.19, 0.1905, 0.1906],
            [4000, 20000, 110000],
        );
        measurements[0].element_count = 300;
        measurements[1].element_count = 200;
        measurements[2].element_count = 250;
        let mut lines = vec![];
        let verdict = judge_verdict(&c, &measurements, &mut lines);
        assert_eq!(
            verdict,
            Verdict::Degraded("insufficient mesh refinement".into())
        );
        assert_eq!(EXIT_MAP.code_for(&verdict), 5);
        assert!(
            lines
                .join("\n")
                .contains("mesh levels do not refine enough (r21=")
        );
    }

    #[test]
    fn non_increasing_element_counts_make_mesh_refinement_inconclusive() {
        let mut measurements = levels(
            [50.0, 51.0, 51.3],
            [0.19, 0.1905, 0.1906],
            [4000, 20000, 110000],
        );
        measurements[0].element_count = 300;
        measurements[1].element_count = 200;
        measurements[2].element_count = 250;
        let mut lines = vec![];
        let verdict = judge_verdict(
            &case("non-refining", 200.0, None),
            &measurements,
            &mut lines,
        );
        let output = lines.join("\n");
        assert_eq!(EXIT_MAP.code_for(&verdict), 5, "{output}");
        assert!(
            output.contains("mesh levels do not refine enough (r21="),
            "{output}"
        );
    }

    #[test]
    fn two_grids_and_identical_stresses_map_to_inconclusive_exit_five() {
        let mut two_grid_case = case("two-grids", 200.0, None);
        two_grid_case.sizes = vec![2.5, 1.25];
        let mut lines = vec![];
        let mut two_levels = levels([50.0, 51.0, 0.0], [0.19, 0.1905, 0.0], [4000, 20000, 0]);
        two_levels.truncate(2);
        let verdict = judge_verdict(&two_grid_case, &two_levels, &mut lines);
        assert_eq!(
            verdict,
            Verdict::Degraded("insufficient mesh refinement".into())
        );
        assert_eq!(EXIT_MAP.code_for(&verdict), 5);
        assert!(lines.join("\n").contains("two grids only"));

        let mut lines = vec![];
        let verdict = judge_verdict(
            &case("identical-stress", 200.0, None),
            &levels(
                [50.0, 50.0, 50.0],
                [0.19, 0.1905, 0.1906],
                [4000, 20000, 110000],
            ),
            &mut lines,
        );
        assert_eq!(
            verdict,
            Verdict::Degraded("insufficient mesh refinement".into())
        );
        assert_eq!(EXIT_MAP.code_for(&verdict), 5);
        assert!(lines.join("\n").contains("identical adjacent phi values"));
    }

    #[test]
    fn failure_precedes_oscillatory_mesh_convergence() {
        let mut lines = vec![];
        let verdict = judge_verdict(
            &case("failed-oscillation", 10.0, None),
            &levels(
                [10.0, 12.0, 11.0],
                [0.19, 0.1905, 0.1906],
                [4000, 20000, 110000],
            ),
            &mut lines,
        );
        assert_eq!(verdict, Verdict::Fail);
        assert_eq!(EXIT_MAP.code_for(&verdict), 3);
        assert!(lines.join("\n").contains("FAIL fea failed-oscillation"));
    }

    #[test]
    fn failing_record_survives_missing_geometry_hash() {
        let mut record = Record::new(
            "missing-failed-mesh",
            "fea",
            "test",
            Judged::Fail,
            EvidenceClass::Simulated,
        );
        record.derived_from.geometry = vec![Geometry {
            path: "part.stl".into(),
            sha256: None,
            repaired: false,
        }];
        let mut records = Vec::new();
        record::push(&record, &mut records).unwrap();
        assert_eq!(records[0]["verdict"], "FAIL");
    }

    #[test]
    fn frozen_fea_caps_skips_and_exit_codes() {
        let mut c = case("capped", 200.0, None);
        c.cap = 100_000;
        let mut lines = vec![];
        let verdict = judge_cap(&c, 3, 1.25, 320_000, &mut lines);
        assert_eq!(verdict, Verdict::Degraded("DOF cap".into()));
        assert!(
            lines
                .join("\n")
                .contains("level 3 (h 1.25) has at least 320000 DOFs > cap 100000")
        );
        assert_eq!(EXIT_MAP.code_for(&verdict), 5);
        lines.clear();
        c.cap = 400_000;
        let default_cap = judge_cap(&c, 3, 1.25, 900_000, &mut lines);
        assert_eq!(default_cap, Verdict::Degraded("DOF cap".into()));
        assert!(lines.join("\n").contains("900000 DOFs > cap 400000"));
        assert_eq!(EXIT_MAP.code_for(&Verdict::NotApplicable("none".into())), 2);
        assert_eq!(EXIT_MAP.code_for(&Verdict::Usage("bad config".into())), 4);
    }
}
