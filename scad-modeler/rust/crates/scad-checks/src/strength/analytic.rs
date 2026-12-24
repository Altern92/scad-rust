use super::{CaseReport, dot, number, read_vec, required_number, unit};
use serde_json::Value;
use std::f64::consts::PI;

pub(super) const SHEAR_RULE: &str = "0.6 x min(X-Y, Z) strength";

pub(super) fn values<const N: usize>(entry: &Value, fields: [&str; N]) -> Result<[f64; N], String> {
    let mut result = [0.0; N];
    for (index, key) in fields.into_iter().enumerate() {
        result[index] = if entry.get(key).is_none() {
            return Err(format!("missing field '{key}'"));
        } else {
            required_number(entry, key)?
        };
    }
    Ok(result)
}

/// Sizes, moduli and pitches: finite and > 0, or the formulas give NaN or a negative stress.
fn positive<const N: usize>(entry: &Value, fields: [&str; N]) -> Result<[f64; N], String> {
    let result = values(entry, fields)?;
    if let Some((key, _)) = fields.iter().zip(result).find(|(_, value)| *value <= 0.0) {
        return Err(format!("{key} must be > 0"));
    }
    Ok(result)
}

/// A NaN/inf result compares false against every limit, so it must never reach a verdict.
pub(super) fn finite(results: &[(&str, f64)]) -> Result<(), String> {
    match results.iter().find(|(_, value)| !value.is_finite()) {
        Some((name, value)) => Err(format!(
            "computed {name} is {value}: the inputs are outside the numeric range"
        )),
        None => Ok(()),
    }
}

pub(super) fn real(entry: &Value, key: &str) -> Option<f64> {
    entry
        .get(key)
        .filter(|value| !value.is_null())
        .and_then(|_| required_number(entry, key).ok())
}

pub(super) fn along_layers_normal(
    entry: &Value,
    axis: &str,
    default: [f64; 3],
) -> Result<bool, String> {
    let axis = if entry.get(axis).is_some() {
        read_vec(entry, axis)?
    } else {
        default
    };
    along_vector(entry, axis)
}

pub(super) fn along_vector(entry: &Value, axis: [f64; 3]) -> Result<bool, String> {
    let up = if entry.get("print_up").is_some() {
        read_vec(entry, "print_up")?
    } else {
        [0.0, 0.0, 1.0]
    };
    let axis = unit(axis).ok_or("axis cannot be zero")?;
    let up = unit(up).ok_or("print_up cannot be zero")?;
    Ok(dot(axis, up).abs() >= 30_f64.to_radians().cos())
}

pub(super) fn shear_limit(
    entry: &Value,
    material: &Value,
    safety: f64,
) -> Result<(f64, bool), String> {
    if let Some(value) = real(entry, "shear_mpa") {
        Ok((value / safety, true))
    } else {
        let [xy, z] = values(material, ["xy_mpa", "z_mpa"])?;
        Ok((0.6 * xy.min(z) / safety, false))
    }
}

fn allowance_note(given: bool) -> String {
    if given {
        String::new()
    } else {
        format!(", {SHEAR_RULE}, not a datasheet value")
    }
}

pub(super) fn pullout(entry: &Value, material: &Value) -> Result<CaseReport, String> {
    let [diameter, pitch, engagement, force] = positive(
        entry,
        ["thread_d_mm", "pitch_mm", "engagement_mm", "force_N"],
    )?;
    let safety = number(entry, "safety", 2.0);
    let threads_per_mm = 1.0 / pitch;
    let basic_pitch_diameter = diameter - 0.649519 * pitch;
    if basic_pitch_diameter <= 0.0 {
        return Err(
            "pitch_mm too coarse for thread_d_mm: pitch diameter D - 0.649519 P must be > 0".into(),
        );
    }
    // NBS H28 App. 5 internal-thread shear area.
    let h28_area = PI
        * threads_per_mm
        * engagement
        * diameter
        * (1.0 / (2.0 * threads_per_mm) + 0.57735 * (diameter - basic_pitch_diameter));
    // NASA RP-1228 p. 21: P = pi d_m F_s L / 3 (empirical 1/3 for thread mismatch).
    let rp1228_area = PI * basic_pitch_diameter * engagement / 3.0;
    // The smaller area is the lower capacity: never less conservative than either model.
    let area = h28_area.min(rp1228_area);
    let tau = force / area;
    finite(&[("tau", tau)])?;
    let (allow, given) = shear_limit(entry, material, safety)?;
    let mut report = CaseReport::new(format!(
        "tau {tau:.2} MPa (allow {allow:.1}{})",
        allowance_note(given)
    ));
    if tau > allow {
        if given {
            report.add(true, format!("tau {tau:.2} MPa > {allow:.1} (shear area {area:.1} mm2) -- Hint: lengthen the engagement or use a larger thread, or lower the load in loads.json"));
        } else {
            report.inconclusive = true;
            report.warnings.push(format!("tau {tau:.2} MPa exceeds default {SHEAR_RULE} {allow:.1} MPa; default rule cannot establish a material limit"));
        }
    } else if !given {
        report.unjudged = true;
        report.warnings.push(format!("screw pullout not checked: no shear_mpa limit; default {SHEAR_RULE} is only a screening rule"));
    }
    Ok(report)
}

pub(super) fn press_fit(entry: &Value, material: &Value) -> Result<CaseReport, String> {
    let [shaft, hub, hub_modulus, shaft_modulus] = positive(
        entry,
        ["shaft_d_mm", "hub_od_mm", "hub_E_mpa", "shaft_E_mpa"],
    )?;
    let [interference, hub_poisson, shaft_poisson] =
        values(entry, ["interference_mm", "hub_nu", "shaft_nu"])?;
    if hub <= shaft || interference < 0.0 {
        return Err("need hub_od_mm > shaft_d_mm and interference_mm >= 0".into());
    }
    if ![hub_poisson, shaft_poisson]
        .iter()
        .all(|nu| (0.0..=0.5).contains(nu))
    {
        return Err("hub_nu and shaft_nu must be in 0..0.5".into());
    }
    let safety = number(entry, "safety", 2.0);
    let ratio = (hub.powi(2) + shaft.powi(2)) / (hub.powi(2) - shaft.powi(2));
    let pressure = interference
        / (shaft * ((ratio + hub_poisson) / hub_modulus + (1.0 - shaft_poisson) / shaft_modulus));
    let hoop = pressure * ratio;
    finite(&[("contact pressure", pressure), ("hoop", hoop)])?;
    let along = along_layers_normal(entry, "axis", [0.0, 0.0, 1.0])?;
    let (field, label, direction) = if along {
        ("xy_mpa", "X-Y", "X-Y")
    } else {
        ("z_mpa", "Z", "Z (hoop crosses layers)")
    };
    let allow = required_number(material, field)? / safety;
    let mut report = CaseReport::new(format!(
        "contact {pressure:.2} MPa, hoop {hoop:.1} MPa (allow {allow:.1}, {label})"
    ));
    if hoop > allow {
        report.add(true, format!("hoop {hoop:.1} MPa > {allow:.1} MPa = {direction} strength / safety {safety:?} -- Hint: loosen the interference or thicken the wall around the press fit"));
    }
    Ok(report)
}

pub(super) fn shaft(entry: &Value, material: &Value) -> Result<CaseReport, String> {
    let [outer, torque] = values(entry, ["od_mm", "torque_Nmm"])?;
    let inner = number(entry, "id_mm", 0.0);
    // A negative torque or moment is only a direction: judge the magnitude.
    let (torque, moment) = (torque.abs(), number(entry, "moment_Nmm", 0.0).abs());
    if !(0.0 <= inner && inner < outer) {
        return Err(format!(
            "id_mm {inner} must be >= 0 and smaller than od_mm {outer}"
        ));
    }
    let safety = number(entry, "safety", 2.0);
    let polar = PI * (outer.powi(4) - inner.powi(4));
    let tau = 16.0 * torque * outer / polar;
    let sigma = 32.0 * moment * outer / polar;
    let von_mises = (sigma.powi(2) + 3.0 * tau.powi(2)).sqrt();
    finite(&[("tau", tau), ("sigma", sigma), ("von Mises", von_mises)])?;
    let upright = along_layers_normal(entry, "axis", [0.0, 0.0, 1.0])?;
    let (field, label, direction) = if upright {
        ("z_mpa", "Z", "Z (axis upright: bending crosses layers)")
    } else {
        ("xy_mpa", "X-Y", "X-Y")
    };
    let allow = required_number(material, field)? / safety;
    let (shear, given) = shear_limit(entry, material, safety)?;
    let mut report = CaseReport::new(format!(
        "D {outer} d {inner}, tau {tau:.2} MPa, sigma {sigma:.2} MPa, von Mises {von_mises:.2} MPa (allow {allow:.1}, {label}; shear allow {shear:.1}{})",
        allowance_note(given)
    ));
    if von_mises > allow {
        report.add(true, format!("von Mises {von_mises:.2} MPa > {allow:.1} MPa = {direction} strength / safety {safety:?} -- Hint: a larger outside diameter (stress falls with D^3), a smaller bore, or print the shaft lying down"));
    }
    if tau > shear {
        if given {
            report.add(true, format!("tau {tau:.2} MPa > shear allow {shear:.1} -- Hint: enlarge the outside diameter or lower the torque in loads.json"));
        } else {
            report.inconclusive = true;
            report.warnings.push(format!("tau {tau:.2} MPa exceeds default {SHEAR_RULE} {shear:.1} MPa; default rule cannot establish a material limit"));
        }
    }
    Ok(report)
}

pub(super) fn spring(entry: &Value) -> Result<CaseReport, String> {
    let [wire, mean, active, total, modulus, free, installed, working] = values(
        entry,
        [
            "wire_d_mm",
            "mean_d_mm",
            "active_coils",
            "total_coils",
            "G_mpa",
            "free_length_mm",
            "installed_length_mm",
            "working_length_mm",
        ],
    )?;
    let valid_coils = wire > 0.0 && mean > wire && active > 0.0 && total >= active && modulus > 0.0;
    let valid_travel = free >= installed && installed >= working && working > 0.0;
    if !(valid_coils && valid_travel) {
        return Err("need G_mpa > 0, wire_d > 0, mean_d > wire_d, total_coils >= active_coils > 0 and free >= installed >= working length > 0".into());
    }
    let stiffness = modulus * wire.powi(4) / (8.0 * mean.powi(3) * active);
    // Solid length: ground ends N_t d; plain or closed (squared, not ground) ends (N_t + 1) d.
    let (solid, ends_note) = match entry.get("ends") {
        None => (
            (total + 1.0) * wire,
            ", ends not declared: the longer (N_t + 1) d is used -- add \"ends\": \"ground\" | \"plain\" | \"closed\"",
        ),
        Some(value) => match value.as_str() {
            Some("ground") => (total * wire, ", ground ends"),
            Some("plain" | "closed") => ((total + 1.0) * wire, ", plain/closed ends"),
            _ => {
                return Err(format!(
                    "spring 'ends' must be \"ground\", \"plain\" or \"closed\", got {value}"
                ));
            }
        },
    };
    let installed_force = stiffness * (free - installed);
    let working_force = stiffness * (free - working);
    let ratio = mean / wire;
    let wahl = (4.0 * ratio - 1.0) / (4.0 * ratio - 4.0) + 0.615 / ratio;
    let tau = wahl * 8.0 * working_force * mean / (PI * wire.powi(3));
    finite(&[
        ("stiffness", stiffness),
        ("working force", working_force),
        ("tau", tau),
    ])?;
    let limit = real(entry, "max_shear_mpa");
    let limit_text = limit.map_or_else(String::new, |limit| format!(", allow {limit}"));
    let mut report = CaseReport::new(format!(
        "k {stiffness:.3} N/mm, F {installed_force:.2} N at {installed}, {working_force:.2} N at {working}, solid {solid:.2} mm{ends_note}, tau {tau:.1} MPa (Wahl {wahl:.3}{limit_text})"
    ));
    if let Some(limit) = limit {
        report.governing = Some((tau, limit, "MPa"));
    }
    if working <= solid {
        report.add(true, format!("coil bind: working length {working:.2} < solid length {solid:.2} mm ({total} total coils, wire {wire} mm{ends_note}) -- Hint: a longer free length, fewer total coils or a thinner wire, or stop the travel earlier"));
    }
    match limit {
        Some(limit) if tau > limit => report.add(true, format!("tau {tau:.1} MPa > {limit} MPa (datasheet max_shear_mpa) at the working length -- Hint: a larger mean diameter ratio, thicker wire or less travel")),
        None => report.add(false, "no max_shear_mpa: the wire stress is printed but not judged -- Hint: add the wire's allowable shear from its datasheet".into()),
        _ => {}
    }
    if let Some(minimum) = real(entry, "min_force_N").filter(|minimum| installed_force < *minimum) {
        report.add(true, format!("installed force {installed_force:.2} N < min_force_N {minimum} -- Hint: more preload (shorter installed length) or a stiffer spring"));
    }
    Ok(report)
}

pub(super) fn snap(entry: &Value, material: &Value) -> Result<CaseReport, String> {
    let [length, height, width, deflection, modulus] = values(
        entry,
        [
            "length_mm",
            "thickness_mm",
            "width_mm",
            "deflection_mm",
            "E_mpa",
        ],
    )?;
    let angle = real(entry, "lead_angle_deg");
    let friction = real(entry, "friction");
    if [length, height, width, deflection, modulus]
        .iter()
        .any(|value| *value <= 0.0)
        || angle.is_some() != friction.is_some()
        || angle.is_some_and(|angle| !(angle > 0.0 && angle < 90.0))
        || friction.is_some_and(|mu| mu < 0.0)
    {
        return Err("length, thickness, width, deflection and E_mpa must be > 0; lead_angle_deg (0..90) and friction (>= 0) go together".into());
    }
    let strain = 1.5 * deflection * height / length.powi(2);
    let force = width * height.powi(2) * modulus * strain / (6.0 * length);
    let mate = angle.zip(friction).map(|(angle, mu)| {
        let tangent = angle.to_radians().tan();
        let denominator = 1.0 - mu * tangent;
        // Self-locking: friction x tan(lead) >= 1, no finite push mates the snap.
        if denominator > 0.0 {
            force * (mu + tangent) / denominator
        } else {
            f64::INFINITY
        }
    });
    finite(&[("strain", strain), ("force", force)])?;
    let upright = along_layers_normal(entry, "beam_axis", [1.0, 0.0, 0.0])?;
    let limit = if let Some(strain) = real(entry, "max_strain").filter(|_| upright) {
        let [xy, z] = values(material, ["xy_mpa", "z_mpa"])?;
        Some(strain * z / xy)
    } else {
        real(entry, "max_strain")
    };
    let judgment = limit.map_or_else(
        || "not judged: no max_strain".into(),
        |limit| {
            let label = if upright {
                ", Z: bends across layers"
            } else {
                ""
            };
            format!("allow {limit:.4}{label}")
        },
    );
    let mate_text = mate.map_or_else(String::new, |mate| {
        if mate.is_finite() {
            format!(", mate {mate:.2} N")
        } else {
            ", mate self-locking".into()
        }
    });
    let mut report = CaseReport::new(format!(
        "strain {strain:.4} ({judgment}), force {force:.2} N{mate_text}"
    ));
    match limit {
        Some(limit) if strain > limit => report.add(true, format!("strain {strain:.4} > {limit:.4} -- Hint: a longer or thinner arm, less undercut, or print the arm lying flat so it bends within the layers")),
        None => report.add(false, "no max_strain: the strain is printed but not judged -- Hint: add the material's allowable strain from its datasheet".into()),
        _ => {}
    }
    let maximum = real(entry, "max_mate_force_N");
    if mate.is_some_and(f64::is_infinite) {
        report.add(maximum.is_some(), "self-locking: friction x tan(lead_angle_deg) >= 1, so no finite mate force pushes the snap on -- Hint: a smaller lead-in angle or a lower-friction surface".into());
    } else if let Some((mate, maximum)) = mate.zip(maximum).filter(|(mate, maximum)| mate > maximum)
    {
        report.add(true, format!("mate force {mate:.2} N > max_mate_force_N {maximum} -- Hint: a smaller lead-in angle, a longer arm or less undercut"));
    }
    Ok(report)
}

pub(super) fn thermal(entry: &Value, material: &Value) -> Result<CaseReport, String> {
    let [temperature] = values(entry, ["env_temp_c"])?;
    let margin = number(entry, "margin_c", 0.0);
    if margin < 0.0 {
        return Err("margin_c must be >= 0".into());
    }
    let name = entry
        .get("material")
        .and_then(Value::as_str)
        .unwrap_or("None");
    let Some(hdt) = real(material, "hdt_c") else {
        let mut report = CaseReport::new(format!("{name} at {temperature} C (no HDT)"));
        report.add(false, format!("{name} has no hdt_c in materials.json: temperature NOT CHECKED -- Hint: add the datasheet heat deflection temperature (ISO 75, 0.45 MPa)"));
        return Ok(report);
    };
    let mut report = CaseReport::new(format!(
        "{name} at {temperature} C (HDT {hdt} C at 0.45 MPa, margin {margin} C)"
    ));
    if temperature > hdt - margin {
        report.add(true, format!("env {temperature} C > HDT {hdt} C - margin {margin} C -- the part softens and creeps -- Hint: a higher-HDT material (PETG, ASA, PC), or keep it away from the heat source"));
    }
    Ok(report)
}
