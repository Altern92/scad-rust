//! Cited PV limits and Archard wear estimates. The declaration is input, never evidence.

use scad_core::record::{EvidenceClass, Judged, Measured, Record, Sense, Source};
use scad_core::{Checked, ExitMap, Outcome, Verdict};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(5),
    usage: 4,
    extra: &[("wear-data-insufficient", 5), ("record-inconclusive", 5)],
};

fn aggregate_verdict(judged: Judged, item_count: usize) -> Verdict {
    match judged {
        Judged::Pass => Checked::new(item_count).map_or(Verdict::Done, Verdict::Pass),
        Judged::Fail => Verdict::Fail,
        Judged::Inconclusive | Judged::NotApplicable | Judged::Skipped | Judged::Advisory => {
            Verdict::Inconclusive("wear-data-insufficient".into())
        }
    }
}

// RTP sources state no test temperature; 23 C is the repository's ASTM D618 laboratory-condition
// assumption. Ambient differences beyond 10 C in either direction are INCONCLUSIVE.
const UNSTATED_TEST_AMBIENT_C: f64 = 23.0;

const MATERIALS: &str = include_str!("../../../../materials/wear.toml");

#[derive(Clone, Debug)]
struct Materials {
    row: Vec<Row>,
}

#[derive(Clone, Debug)]
struct Row {
    id: String,
    kind: String,
    material: String,
    counterface: String,
    lubrication: String,
    ambient_c: Option<f64>,
    pv_max: Option<f64>,
    pv: Option<f64>,
    pv_unit: Option<String>,
    p_max: Option<f64>,
    v_max_rotating: Option<f64>,
    v_max_oscillating: Option<f64>,
    v_max_linear: Option<f64>,
    wall_mm: Option<f64>,
    housing: Option<String>,
    test: Option<String>,
    test_purpose: Option<String>,
    process: Option<String>,
    speed_m_s: Option<f64>,
    k: Option<f64>,
    k_unit: Option<String>,
    k_convention: Option<String>,
    source: String,
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WearItem {
    #[serde(rename = "id")]
    _id: Option<String>,
    #[serde(rename = "material")]
    _material: Option<String>,
    #[serde(rename = "counterface")]
    _counterface: Option<String>,
    #[serde(rename = "lubrication")]
    _lubrication: Option<String>,
    motion: String,
    process: Option<String>,
    #[serde(rename = "load_N")]
    _load_n: Option<Value>,
    #[serde(rename = "projected_area_mm2")]
    _projected_area_mm2: Option<Value>,
    #[serde(rename = "speed_m_s")]
    _speed_m_s: Option<Value>,
    #[serde(rename = "rpm")]
    _rpm: Option<Value>,
    #[serde(rename = "diameter_mm")]
    _diameter_mm: Option<Value>,
    #[serde(rename = "ambient_C")]
    _ambient_c: Option<Value>,
    #[serde(rename = "life_h")]
    _life_h: Option<Value>,
    #[serde(rename = "max_wear_mm")]
    _max_wear_mm: Option<Value>,
}

fn materials() -> Result<Materials, String> {
    let value: toml::Value =
        toml::from_str(MATERIALS).map_err(|e| format!("invalid built-in wear.toml: {e}"))?;
    let rows = value
        .get("row")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| "invalid built-in wear.toml: missing [[row]] entries".to_owned())?;
    let string = |row: &toml::Value, key: &str| {
        row.get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("invalid built-in wear.toml row: missing {key}"))
    };
    let optional_number = |row: &toml::Value, key: &str| {
        row.get(key).and_then(toml::Value::as_float).or_else(|| {
            row.get(key)
                .and_then(toml::Value::as_integer)
                .map(|n| n as f64)
        })
    };
    let mut parsed = Vec::with_capacity(rows.len());
    for row in rows {
        parsed.push(Row {
            id: string(row, "id")?,
            kind: string(row, "kind")?,
            material: string(row, "material")?,
            counterface: string(row, "counterface")?,
            lubrication: string(row, "lubrication")?,
            ambient_c: optional_number(row, "ambient_C"),
            pv_max: optional_number(row, "pv_max"),
            pv: optional_number(row, "pv"),
            pv_unit: row
                .get("pv_unit")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
            p_max: optional_number(row, "p_max_MPa"),
            v_max_rotating: optional_number(row, "v_max_rotating_m_s"),
            v_max_oscillating: optional_number(row, "v_max_oscillating_m_s"),
            v_max_linear: optional_number(row, "v_max_linear_m_s"),
            wall_mm: optional_number(row, "wall_mm"),
            housing: row
                .get("housing")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
            test: row
                .get("test")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
            test_purpose: row
                .get("test_purpose")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
            process: row
                .get("process")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
            speed_m_s: optional_number(row, "speed_m_s"),
            k: optional_number(row, "K"),
            k_unit: row
                .get("K_unit")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
            k_convention: row
                .get("K_convention")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
            source: string(row, "source")?,
            url: string(row, "url")?,
        });
    }
    Ok(Materials { row: parsed })
}

fn row_pv_mpa(row: &Row) -> f64 {
    let value = row.pv.unwrap_or_default();
    match row.pv_unit.as_deref() {
        Some("kPa*m/s") => value / 1000.0,
        _ => value,
    }
}

fn sha256(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    Some(format!("{:x}", Sha256::digest(bytes)))
}

fn finite_nonnegative(item: &Value, key: &str, required: bool) -> Result<Option<f64>, String> {
    match item.get(key) {
        None if !required => Ok(None),
        Some(value) => {
            let n = scad_core::num::finite(value, key)
                .map_err(|_| format!("{key} must be a finite nonnegative number"))?;
            if !n.is_finite() || n < 0.0 {
                Err(format!("{key} must be a finite nonnegative number"))
            } else {
                Ok(Some(n))
            }
        }
        None => Err(format!("missing {key}")),
    }
}

fn ambient_temperature(item: &Value) -> Result<f64, String> {
    let ambient = item
        .get("ambient_C")
        .and_then(|v| scad_core::num::finite(v, "ambient_C").ok())
        .filter(|value| value.is_finite())
        .ok_or_else(|| "ambient_C must be a finite temperature above absolute zero".to_owned())?;
    if ambient <= -273.15 {
        return Err("ambient_C must be above absolute zero (-273.15 C)".into());
    }
    Ok(ambient)
}

fn text<'a>(item: &'a Value, key: &str) -> Result<&'a str, String> {
    item.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing or invalid {key}"))
}

fn speed(item: &Value) -> Result<f64, String> {
    let m_s = finite_nonnegative(item, "speed_m_s", false)?;
    let rpm = finite_nonnegative(item, "rpm", false)?;
    let diameter = finite_nonnegative(item, "diameter_mm", false)?;
    let value = match (m_s, rpm, diameter) {
        (Some(v), None, None) => v,
        (None, Some(r), Some(d)) => std::f64::consts::PI * d * r / 60_000.0,
        _ => return Err("provide speed_m_s or both rpm and diameter_mm".into()),
    };
    if value.is_finite() {
        Ok(value)
    } else {
        Err("calculated sliding speed must be finite".into())
    }
}

fn validate_item(
    item: &Value,
    budget_required: bool,
) -> Result<(f64, f64, f64, f64, Option<f64>), String> {
    let fields: WearItem = serde_json::from_value(item.clone()).map_err(|e| e.to_string())?;
    if !matches!(
        fields.motion.as_str(),
        "rotating" | "oscillating" | "linear"
    ) {
        return Err("motion must be rotating, oscillating, or linear".into());
    }
    if fields
        .process
        .as_deref()
        .is_some_and(|p| !matches!(p, "machined" | "moulded" | "fdm" | "sla" | "other"))
    {
        return Err("process must be machined, moulded, fdm, sla, or other".into());
    }
    for key in ["id", "material", "counterface", "lubrication"] {
        text(item, key)?;
    }
    let required =
        |key| finite_nonnegative(item, key, true)?.ok_or_else(|| format!("missing {key}"));
    let load = required("load_N")?;
    let area = required("projected_area_mm2")?;
    if area == 0.0 {
        return Err("projected_area_mm2 must be greater than zero".into());
    }
    let spd = speed(item)?;
    let ambient = ambient_temperature(item)?;
    let life = finite_nonnegative(item, "life_h", budget_required)?;
    let wear = finite_nonnegative(item, "max_wear_mm", budget_required)?;
    if life.is_some() != wear.is_some() {
        return Err("life_h and max_wear_mm must be provided together".into());
    }
    Ok((load, area, spd, ambient, life))
}

fn record(
    id: &str,
    verdict: Judged,
    value: Option<(f64, &str, f64)>,
    row: Option<&Row>,
    declaration: &Path,
) -> Record {
    let mut r = Record::new(
        format!("wear {id}"),
        "check-wear",
        env!("CARGO_PKG_VERSION"),
        verdict,
        EvidenceClass::Estimated,
    );
    if let Some((value, unit, limit)) = value {
        r.measured = Some(Measured {
            value,
            unit: unit.into(),
            uncertainty: None,
            limit,
            sense: Sense::AtMost,
        });
        r.assumptions.push(format!(
            "Formula: {}",
            match unit {
                "mm" => "h = K * load_N * speed_m_s * life_s / projected_area_mm2",
                "MPa" => "p = load_N / projected_area_mm2",
                "m/s" => "v = speed_m_s",
                _ => "PV = load_N / projected_area_mm2 * speed_m_s",
            }
        ));
    }
    if let Some(row) = row {
        // Hash the embedded table: the source tree is absent next to an installed binary.
        r.derived_from.material_source = Some(Source {
            name: format!("{} [{}] ({})", row.source, row.id, row.url),
            sha256: Some(format!("{:x}", Sha256::digest(MATERIALS))),
        });
        r.assumptions.push(format!(
            "{} ({}) material row {}; K convention {}",
            row.material,
            row.counterface,
            row.id,
            row.k_convention.as_deref().unwrap_or("not applicable")
        ));
        if row.kind == "pv_limit" {
            if let (Some(wall), Some(housing), Some(temp)) =
                (row.wall_mm, row.housing.as_deref(), row.ambient_c)
            {
                r.assumptions.push(format!(
                    "Test conditions: {wall} mm wall in a {housing} housing, {}, +{temp} C",
                    row.lubrication
                ));
            }
        } else if row.kind == "wear_factor" {
            r.assumptions.push(format!(
                "Test conditions: {}; {}; speed {} m/s, PV {} {}",
                row.test.as_deref().unwrap_or("test conditions not stated"),
                row.test_purpose.as_deref().unwrap_or("purpose not stated"),
                row.speed_m_s
                    .map_or_else(|| "not stated".into(), |v| v.to_string()),
                row.pv
                    .map_or_else(|| "not stated".into(), |v| v.to_string()),
                row.pv_unit.as_deref().unwrap_or("")
            ));
        }
    }
    r.derived_from.requirement_source = Some(Source {
        name: declaration.display().to_string(),
        sha256: sha256(declaration),
    });
    r
}

/// One informational line when the item's PV limit was measured in a named housing. No verdict change.
fn housing_note(item: &Value, rows: &[Row]) -> Option<String> {
    let material = item.get("material")?.as_str()?;
    let row = rows
        .iter()
        .find(|row| row.id == material && row.kind == "pv_limit")?;
    let housing = row.housing.as_deref()?;
    let wall = row
        .wall_mm
        .map_or_else(String::new, |wall| format!("{wall} mm wall in a "));
    Some(format!(
        "NOTE wear {material}: the PV limit was measured with a {wall}{housing} housing; a printed housing removes heat worse, so the limit is optimistic for a bushing pressed into a printed part"
    ))
}

fn judge_item(
    item: &Value,
    rows: &[Row],
    declaration: &Path,
) -> Result<(Judged, String, Vec<Value>), String> {
    let id = text(item, "id")?;
    let fields: WearItem = serde_json::from_value(item.clone()).map_err(|e| e.to_string())?;
    let material_id = text(item, "material")?;
    let counterface = text(item, "counterface")?;
    let lubrication = text(item, "lubrication")?;
    let selected_pv_limit = rows
        .iter()
        .any(|r| r.id == material_id && r.kind == "pv_limit");
    let (load, area, speed, ambient, life) = validate_item(item, !selected_pv_limit)?;
    let max_wear = finite_nonnegative(item, "max_wear_mm", !selected_pv_limit)?;
    let pv = load / area * speed;
    let pressure = load / area;
    if !pv.is_finite() {
        return Err("calculated PV must be finite".into());
    }

    let declared_row = rows.iter().find(|r| r.id == material_id);
    let matched: Vec<&Row> = declared_row
        .map(|base| {
            rows.iter()
                .filter(|r| r.material == base.material && r.counterface == counterface)
                .collect()
        })
        .unwrap_or_default();
    let row = matched.iter().copied().find(|r| r.id == material_id);
    let temperature_reason = row.and_then(|r| {
        if r.kind == "pv_limit" {
            if !(-40.0..=130.0).contains(&ambient) {
                Some(format!(
                    "ambient temperature {ambient} C outside the cited igus range [-40, 130] C"
                ))
            } else {
                let test_ambient = r.ambient_c.unwrap_or(UNSTATED_TEST_AMBIENT_C);
                ((ambient - test_ambient).abs() > 10.0).then(|| {
                    format!(
                        "ambient temperature {ambient} C differs by more than 10 C from the cited PV limit test temperature +{test_ambient:.0} C"
                    )
                })
            }
        } else {
            let test_ambient = r.ambient_c.unwrap_or(UNSTATED_TEST_AMBIENT_C);
            ((ambient - test_ambient).abs() > 10.0).then(|| {
                format!(
                    "ambient temperature {ambient} C differs by more than 10 C from the row's test temperature {test_ambient} C"
                )
            })
        }
    });
    let reason = if let Some(r) = row.filter(|r| r.process.is_some())
        && (fields.process.is_none() || matches!(fields.process.as_deref(), Some("fdm" | "sla")))
    {
        Some(format!(
            "declared process {:?} does not match row-tested process {}",
            fields.process,
            r.process.as_deref().unwrap_or("unknown")
        ))
    } else if fields.process.as_deref().is_some_and(|p| p == "other") {
        Some("process other has no matching cited test row".to_owned())
    } else if fields.process.as_deref().is_some_and(|process| {
        row.is_some_and(|r| r.process.as_deref().is_some_and(|rp| rp != process))
    }) {
        Some(format!(
            "declared process {} does not match the row-tested process",
            fields.process.as_deref().unwrap_or("unknown")
        ))
    } else if row.is_none() {
        Some(format!(
            "no cited row for material {material_id} and counterface {counterface}"
        ))
    } else if row.is_some_and(|r| lubrication != r.lubrication) {
        Some(format!(
            "lubrication {lubrication} does not match row lubrication {}",
            row.map_or("unknown", |r| r.lubrication.as_str())
        ))
    } else {
        temperature_reason
    };

    let mut records = Vec::new();
    let mut add_record = |mut r: Record| {
        if row.is_some_and(|row| row.kind == "wear_factor" && row.ambient_c.is_none()) {
            r.assumptions.push(format!(
                "RTP test temperature assumed to be {UNSTATED_TEST_AMBIENT_C} C (repository assumption; source row does not state a temperature)"
            ));
        }
        if scad_core::record::push(&r, &mut records).is_err() && r.verdict == Judged::Pass {
            r.verdict = Judged::Inconclusive;
            let _ = scad_core::record::push(&r, &mut records);
        }
    };
    // Verdict order is fail-closed: a known PV limit breach remains FAIL even when another
    // declaration dimension (such as lubrication) is unsupported.
    if let Some(limit_row) = rows
        .iter()
        .find(|r| r.id == material_id && r.kind == "pv_limit")
        && let Some(limit) = limit_row.pv_max
        && pv > limit
    {
        add_record(record(
            id,
            Judged::Fail,
            Some((pv, "MPa*m/s", limit)),
            Some(limit_row),
            declaration,
        ));
        return Ok((
            Judged::Fail,
            format!(
                "FAIL wear {id}: PV {pv:.6} MPa*m/s at_most {limit} ({}; {})",
                limit_row.source, limit_row.url
            ),
            records,
        ));
    }
    if let Some(limit_row) = rows
        .iter()
        .find(|r| r.id == material_id && r.kind == "pv_limit")
    {
        if let Some(limit) = limit_row.p_max
            && pressure > limit
        {
            add_record(record(
                id,
                Judged::Fail,
                Some((pressure, "MPa", limit)),
                Some(limit_row),
                declaration,
            ));
            return Ok((
                Judged::Fail,
                format!(
                    "FAIL wear {id}: pressure {pressure:.6} MPa at_most {limit} MPa ({}; {})",
                    limit_row.source, limit_row.url
                ),
                records,
            ));
        }
        let speed_limit = match fields.motion.as_str() {
            "rotating" => limit_row.v_max_rotating,
            "oscillating" => limit_row.v_max_oscillating,
            "linear" => limit_row.v_max_linear,
            _ => None,
        };
        if let Some(limit) = speed_limit
            && speed > limit
        {
            add_record(record(
                id,
                Judged::Fail,
                Some((speed, "m/s", limit)),
                Some(limit_row),
                declaration,
            ));
            return Ok((
                Judged::Fail,
                format!(
                    "FAIL wear {id}: speed {speed:.6} m/s at_most {limit} m/s ({}; {})",
                    limit_row.source, limit_row.url
                ),
                records,
            ));
        }
    }
    let mut wear_condition_mismatch = None;
    if let Some(sample_row) = rows
        .iter()
        .find(|r| r.id == material_id && r.kind == "wear_factor")
    {
        let samples: Vec<&Row> = rows
            .iter()
            .filter(|r| {
                r.material == sample_row.material
                    && r.counterface == counterface
                    && r.kind == "wear_factor"
            })
            .collect();
        let speeds: Vec<f64> = samples.iter().filter_map(|r| r.speed_m_s).collect();
        let pressures: Vec<f64> = samples
            .iter()
            .filter_map(|r| Some(row_pv_mpa(r) / r.speed_m_s?))
            .collect();
        if samples.is_empty() {
            add_record(record(id, Judged::Inconclusive, None, None, declaration));
            return Ok((
                Judged::Inconclusive,
                format!("INCONCLUSIVE wear {id}: no cited row for this material and counterface"),
                records,
            ));
        }
        let min_tested_pv = samples
            .iter()
            .map(|r| row_pv_mpa(r))
            .fold(f64::INFINITY, f64::min);
        let max_tested_pv = samples
            .iter()
            .map(|r| row_pv_mpa(r))
            .fold(f64::NEG_INFINITY, f64::max);
        if pv < min_tested_pv || pv > max_tested_pv {
            add_record(record(
                id,
                Judged::Inconclusive,
                None,
                Some(sample_row),
                declaration,
            ));
            return Ok((
                Judged::Inconclusive,
                format!(
                    "INCONCLUSIVE wear {id}: PV {pv:.6} MPa*m/s lies outside tested window [{min_tested_pv:.2}, {max_tested_pv:.2}] MPa*m/s"
                ),
                records,
            ));
        }
        let min_v = speeds.iter().copied().fold(f64::INFINITY, f64::min);
        let max_v = speeds.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let min_p = pressures.iter().copied().fold(f64::INFINITY, f64::min);
        let max_p = pressures.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if speed < min_v || speed > max_v || pressure < min_p || pressure > max_p {
            wear_condition_mismatch = Some(format!(
                "pressure {pressure:.3} MPa or speed {speed:.3} m/s outside tested RTP conditions (pressure [{min_p:.2}, {max_p:.2}] MPa; speed [{min_v:.2}, {max_v:.2}] m/s)"
            ));
        }
    }
    if speed == 0.0 {
        add_record(record(id, Judged::Inconclusive, None, row, declaration));
        return Ok((
            Judged::Inconclusive,
            format!("INCONCLUSIVE wear {id}: zero speed is a static load, not a wear case"),
            records,
        ));
    }
    if let Some(reason) = reason {
        add_record(record(id, Judged::Inconclusive, None, row, declaration));
        return Ok((
            Judged::Inconclusive,
            format!("INCONCLUSIVE wear {id}: {reason}"),
            records,
        ));
    }
    let Some(row) = row else {
        return Err("wear row unexpectedly missing after applicability checks".into());
    };
    match row.kind.as_str() {
        "pv_limit" => {
            let limit = row.pv_max.ok_or("pv_limit row lacks pv_max")?;
            if life.is_some() {
                add_record(record(
                    id,
                    Judged::Inconclusive,
                    Some((pv, "MPa*m/s", limit)),
                    Some(row),
                    declaration,
                ));
                return Ok((
                    Judged::Inconclusive,
                    format!(
                        "INCONCLUSIVE wear {id}: PV within the cited limit; no wear-rate data for depth"
                    ),
                    records,
                ));
            }
            let verdict = if pv > limit {
                Judged::Fail
            } else {
                Judged::Pass
            };
            let r = record(
                id,
                verdict,
                Some((pv, "MPa*m/s", limit)),
                Some(row),
                declaration,
            );
            add_record(r);
            Ok((
                verdict,
                format!(
                    "{} wear {id}: PV {pv:.6} MPa*m/s at_most {} ({}; {})",
                    verdict.as_str(),
                    limit,
                    row.source,
                    row.url
                ),
                records,
            ))
        }
        "wear_factor" => {
            let mut candidates: Vec<&Row> = matched
                .into_iter()
                .filter(|r| r.kind == "wear_factor")
                .collect();
            candidates.sort_by(|a, b| row_pv_mpa(a).total_cmp(&row_pv_mpa(b)));
            let (selected, bracket) = if let Some(exact) = candidates
                .iter()
                .find(|r| (row_pv_mpa(r) - pv).abs() <= 16.0 * f64::EPSILON * pv.abs().max(1.0))
            {
                (*exact, None)
            } else {
                let upper = candidates
                    .iter()
                    .position(|r| row_pv_mpa(r) > pv)
                    .ok_or("bracketing wear row missing")?;
                let lower_row = candidates[upper - 1];
                let upper_row = candidates[upper];
                let selected = if lower_row.k.unwrap_or_default() >= upper_row.k.unwrap_or_default()
                {
                    lower_row
                } else {
                    upper_row
                };
                (selected, Some((lower_row, upper_row)))
            };
            let k = selected.k.ok_or("wear_factor row lacks K")? * 1e-8;
            // K [mm^3/(N*m)] * load [N] * speed [m/s] * life [s] / area [mm^2] = depth [mm].
            let life = life.ok_or("wear_factor row requires life_h")?;
            let max_wear = max_wear.ok_or("wear_factor row requires max_wear_mm")?;
            let depth = k * load * speed * (life * 3600.0) / area;
            if !depth.is_finite() {
                return Err("calculated Archard depth must be finite".into());
            }
            let verdict = if depth > max_wear {
                Judged::Fail
            } else {
                Judged::Pass
            };
            if verdict != Judged::Fail
                && let Some(condition) = wear_condition_mismatch
            {
                add_record(record(
                    id,
                    Judged::Inconclusive,
                    None,
                    Some(selected),
                    declaration,
                ));
                return Ok((
                    Judged::Inconclusive,
                    format!("INCONCLUSIVE wear {id}: {condition}"),
                    records,
                ));
            }
            let mut depth_record = record(
                id,
                verdict,
                Some((depth, "mm", max_wear)),
                Some(selected),
                declaration,
            );
            if let Some((lower, upper)) = bracket {
                depth_record.assumptions.push(format!(
                    "Conservative bracket: row {} at PV {} {} K={}, and row {} at PV {} {} K={}; used the higher K row {}",
                    lower.id,
                    lower.pv.unwrap_or_default(),
                    lower.pv_unit.as_deref().unwrap_or(""),
                    lower.k.unwrap_or_default(),
                    upper.id,
                    upper.pv.unwrap_or_default(),
                    upper.pv_unit.as_deref().unwrap_or(""),
                    upper.k.unwrap_or_default(),
                    selected.id
                ));
            } else {
                depth_record.assumptions.push(format!(
                    "Exact PV row: {} ({} {})",
                    selected.id,
                    selected.pv.unwrap_or_default(),
                    selected.pv_unit.as_deref().unwrap_or("")
                ));
            }
            add_record(depth_record);
            Ok((
                verdict,
                format!(
                    "{} wear {id}: Archard depth {depth:.9} mm at_most {} mm using {} row {} K={} {} ({})",
                    verdict.as_str(),
                    max_wear,
                    if bracket.is_some() {
                        "conservative bracket"
                    } else {
                        "exact PV"
                    },
                    selected.id,
                    selected.k.unwrap_or_default(),
                    selected.k_unit.as_deref().unwrap_or(""),
                    selected.k_convention.as_deref().unwrap_or("")
                ),
                records,
            ))
        }
        other => Err(format!("unknown wear row kind {other}")),
    }
}

pub fn run(project: &Path, declaration: &Path) -> Outcome {
    let path = project.join(declaration);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => {
            let message = format!("{}: {e}", path.display());
            return Outcome {
                verdict: Verdict::Usage(message.clone()),
                lines: vec![],
                stderr_lines: vec![message],
                json: None,
            };
        }
    };
    let data: Value = match serde_json::from_slice(&bytes) {
        Ok(data) => data,
        Err(e) => {
            let message = format!("bad {}: {e}", path.display());
            return Outcome {
                verdict: Verdict::Usage(message.clone()),
                lines: vec![],
                stderr_lines: vec![message],
                json: None,
            };
        }
    };
    let items = data
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| data.as_array());
    let Some(items) = items else {
        let message = "wear.json must contain items array".to_owned();
        return Outcome {
            verdict: Verdict::Usage(message.clone()),
            lines: vec![],
            stderr_lines: vec![message],
            json: None,
        };
    };
    if items.is_empty() {
        return Outcome {
            verdict: Verdict::Usage("wear items array must not be empty".into()),
            lines: vec![],
            stderr_lines: vec!["wear items array must not be empty".into()],
            json: None,
        };
    }
    let rows = match materials() {
        Ok(m) => m.row,
        Err(e) => {
            return Outcome {
                verdict: Verdict::Usage(e.clone()),
                lines: vec![],
                stderr_lines: vec![e],
                json: None,
            };
        }
    };
    // Validate the whole declaration before judging any item. A malformed sibling is a
    // USAGE error, but must not erase a FAIL already established by another item.
    let mut item_errors = Vec::new();
    let mut valid = vec![true; items.len()];
    for (index, item) in items.iter().enumerate() {
        let material = text(item, "material").ok();
        let budget_required = !material.is_some_and(|id| {
            rows.iter()
                .any(|row| row.id == id && row.kind == "pv_limit")
        });
        if let Err(error) = validate_item(item, budget_required) {
            valid[index] = false;
            item_errors.push(format!("wear.json item {index}: {error}"));
        }
    }

    let mut lines = Vec::new();
    let mut records = Vec::new();
    let mut record_error = false;
    let mut verdict = Judged::Pass;
    for (index, item) in items.iter().enumerate() {
        if !valid[index] {
            continue;
        }
        match judge_item(item, &rows, &path) {
            Ok((result, line, generated)) => {
                lines.push(line);
                if let Some(note) = housing_note(item, &rows)
                    && !lines.contains(&note)
                {
                    lines.push(note);
                }
                records.extend(generated);
                record_error |= scad_core::record::downgraded(&records);
                verdict = combine_judged(verdict, result);
            }
            Err(e) => {
                item_errors.push(format!("wear.json item {index}: {e}"));
            }
        }
    }
    if !item_errors.is_empty() {
        let has_fail = verdict == Judged::Fail;
        return Outcome {
            verdict: if has_fail {
                Verdict::Fail
            } else {
                Verdict::Usage(item_errors.join("; "))
            },
            lines,
            stderr_lines: item_errors,
            json: Some(json!({"records": records})),
        };
    }
    let result = aggregate_verdict(verdict, items.len());
    let result =
        scad_core::record::apply_readback(result, &records, record_error, "record-inconclusive");
    Outcome {
        verdict: result,
        lines,
        stderr_lines: vec![],
        json: Some(json!({"records": records})),
    }
}

fn combine_judged(current: Judged, next: Judged) -> Judged {
    use Judged::{Advisory, Fail, Inconclusive, NotApplicable, Pass, Skipped};
    match (current, next) {
        (Fail, _) | (_, Fail) => Fail,
        (Inconclusive, _) | (_, Inconclusive) => Inconclusive,
        (NotApplicable, _) | (_, NotApplicable) => Inconclusive,
        (Skipped, _) | (_, Skipped) => Inconclusive,
        (Advisory, _) | (_, Advisory) => Inconclusive,
        (Pass, Pass) => Pass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_nonpass_wear_judgment_stays_inconclusive() {
        for judgment in [
            Judged::Inconclusive,
            Judged::NotApplicable,
            Judged::Skipped,
            Judged::Advisory,
        ] {
            assert_eq!(
                aggregate_verdict(judgment, 1),
                Verdict::Inconclusive("wear-data-insufficient".into())
            );
        }
    }

    #[test]
    fn nonpass_record_kinds_cannot_turn_a_wear_aggregate_into_pass() {
        for kind in [Judged::NotApplicable, Judged::Skipped, Judged::Advisory] {
            assert_eq!(combine_judged(Judged::Pass, kind), Judged::Inconclusive);
            assert_eq!(combine_judged(kind, Judged::Pass), Judged::Inconclusive);
        }
        assert_eq!(combine_judged(Judged::Pass, Judged::Fail), Judged::Fail);
    }

    #[test]
    fn record_inconclusive_exit_is_five_and_fail_stays_fail() {
        let mut record = Record::new(
            "case",
            "wear",
            "1.0.0",
            Judged::Pass,
            EvidenceClass::Estimated,
        );
        record.derived_from.requirement_source = Some(Source {
            name: "wear.json".into(),
            sha256: None,
        });
        let mut values = Vec::new();
        scad_core::record::push(&record, &mut values).unwrap();
        let verdict = scad_core::record::apply_readback(
            Verdict::Pass(Checked::new(1).unwrap()),
            &values,
            false,
            "record-inconclusive",
        );
        assert_eq!(verdict, Verdict::Inconclusive("record-inconclusive".into()));
        assert_eq!(EXIT_MAP.code_for(&verdict), 5);

        record.verdict = Judged::Fail;
        let mut failures = Vec::new();
        scad_core::record::push(&record, &mut failures).unwrap();
        assert_eq!(
            scad_core::record::apply_readback(
                Verdict::Fail,
                &failures,
                false,
                "record-inconclusive"
            ),
            Verdict::Fail
        );
        assert_eq!(EXIT_MAP.code_for(&Verdict::Fail), 3);
    }

    fn declaration(item: Value) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("scad-wear-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("wear.json");
        fs::write(&file, json!({"items": [item]}).to_string()).unwrap();
        (dir, file)
    }

    fn base(material: &str, counterface: &str, load: f64, speed: f64) -> Value {
        json!({"id":"case", "material":material,"counterface":counterface,"lubrication":"dry",
            "motion":"rotating","process":"moulded","load_N":load,"projected_area_mm2":100.0,"speed_m_s":speed,"ambient_C":20.0,
            "life_h":1.0,"max_wear_mm":1.0})
    }

    #[test]
    fn igus_limit_fails_over_point_five_and_passes_at_it() {
        let rows = materials().unwrap().row;
        let file = Path::new("wear.json");
        let (v, line, records) = judge_item(
            &base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 60.0, 1.0),
            &rows,
            file,
        )
        .unwrap();
        assert_eq!(v, Judged::Fail);
        assert!(line.contains("0.5"));
        assert!(line.contains("https://www.igus.eu/info/plain-bearings-iglidur-gv0-material-data"));
        assert_eq!(records[0]["measured"]["value"], 0.6);
        assert!(
            records[0]["assumptions"]
                .to_string()
                .contains("1 mm wall in a steel housing, dry, +20 C")
        );
        let mut no_budget = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 50.0, 0.5);
        no_budget.as_object_mut().unwrap().remove("life_h");
        no_budget.as_object_mut().unwrap().remove("max_wear_mm");
        let (v, _, _) = judge_item(&no_budget, &rows, file).unwrap();
        assert_eq!(v, Judged::Pass, "{line}");
    }

    #[test]
    fn catalog_contains_only_the_four_cited_source_rows() {
        let rows = materials().unwrap().row;
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].pv_max, Some(0.50));
        assert_eq!(rows[1].pv, Some(70.0));
        assert_eq!(rows[1].k, Some(187.0));
        assert_eq!(rows[2].pv, Some(175.0));
        assert_eq!(rows[2].k, Some(205.0));
        assert_eq!(rows[3].pv, Some(350.0));
        assert_eq!(rows[3].k, Some(302.0));
        assert!(rows.iter().all(|row| row.url.starts_with("https://")));
    }

    #[test]
    fn rtp_depth_uses_conservative_bracket_and_hand_calculated_units() {
        let rows = materials().unwrap().row;
        // PV = 0.49 MPa * 0.25 m/s = 0.1225 MPa*m/s; the bracket's higher K is 205.
        let item = base("rtp_800_pom_1018_steel_pv175", "1018 C steel", 49.0, 0.25);
        let (v, line, records) = judge_item(&item, &rows, Path::new("wear.json")).unwrap();
        assert_eq!(v, Judged::Pass, "{line}");
        assert!(line.contains("rtp_800_pom_1018_steel_pv175"));
        assert!(
            (scad_core::num::produced(&records[0]["measured"]["value"]).unwrap() - 0.00090405)
                .abs()
                < 1e-12
        );
        assert_eq!(records[0]["evidence_class"], "ESTIMATED");
        assert!(
            records[0]["derived_from"]["material_source"]["name"]
                .as_str()
                .unwrap()
                .contains("rtpcompany.com")
        );
        let assumptions = records[0]["assumptions"].to_string();
        assert!(
            assumptions.contains("Conservative bracket"),
            "{assumptions}"
        );
        assert!(
            assumptions.contains("rtp_800_pom_1018_steel_pv70")
                && assumptions.contains("rtp_800_pom_1018_steel_pv175"),
            "{assumptions}"
        );
        assert!(assumptions.contains("K=187"), "{assumptions}");
        assert!(assumptions.contains("K=205"), "{assumptions}");

        // This declaration gives 0.1225 MPa*m/s, between the 0.07 and 0.175 rows.
        let tie = base("rtp_800_pom_1018_steel_pv70", "1018 C steel", 49.0, 0.25);
        let (_, tie_line, _) = judge_item(&tie, &rows, Path::new("wear.json")).unwrap();
        assert!(tie_line.contains("K=205"), "{tie_line}");

        let mut exact = base("rtp_800_pom_1018_steel_pv175", "1018 C steel", 50.0, 0.35);
        exact["max_wear_mm"] = json!(1.5);
        let (exact_verdict, exact_line, exact_records) =
            judge_item(&exact, &rows, Path::new("wear.json")).unwrap();
        assert_eq!(exact_verdict, Judged::Pass, "{exact_line}");
        assert!(exact_line.contains("exact PV"), "{exact_line}");
        assert!(
            exact_records[0]["assumptions"]
                .to_string()
                .contains("Exact PV row"),
            "{exact_records:#?}"
        );

        let mut depth_fail = item;
        depth_fail["max_wear_mm"] = json!(0.00001);
        assert_eq!(
            judge_item(&depth_fail, &rows, Path::new("wear.json"))
                .unwrap()
                .0,
            Judged::Fail
        );
    }

    #[test]
    fn missing_process_does_not_hide_a_known_fail() {
        let rows = materials().unwrap().row;
        let mut item = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 60.0, 1.0);
        item.as_object_mut().unwrap().remove("process");
        let (verdict, _, records) = judge_item(&item, &rows, Path::new("wear.json")).unwrap();
        assert_eq!(verdict, Judged::Fail);
        assert_eq!(records[0]["verdict"], "FAIL");
    }

    fn run_items(items: &[Value]) -> Outcome {
        let dir =
            std::env::temp_dir().join(format!("scad-wear-note-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("wear.json"), json!({ "items": items }).to_string()).unwrap();
        let outcome = run(&dir, Path::new("wear.json"));
        let _ = fs::remove_dir_all(&dir);
        outcome
    }

    #[test]
    fn steel_housing_note_is_printed_once_and_changes_no_verdict() {
        let mut pass = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 50.0, 0.5);
        pass.as_object_mut().unwrap().remove("life_h");
        pass.as_object_mut().unwrap().remove("max_wear_mm");
        let fail = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 60.0, 1.0);
        let notes = |outcome: &Outcome| {
            outcome
                .lines
                .iter()
                .filter(|line| {
                    line.starts_with("NOTE wear")
                        && line.contains("1 mm wall in a steel housing")
                        && line.contains("printed housing removes heat worse")
                })
                .count()
        };
        let passed = run_items(&[pass.clone()]);
        assert_eq!(
            passed.verdict,
            Verdict::Pass(Checked::new(1).unwrap()),
            "{:?}",
            passed.lines
        );
        assert_eq!(notes(&passed), 1, "{:?}", passed.lines);
        let pair = run_items(&[pass.clone(), pass.clone()]);
        assert_eq!(pair.verdict, Verdict::Pass(Checked::new(2).unwrap()));
        // Two items on the same row print the line once; a FAIL stays FAIL.
        let mixed = run_items(&[pass, fail]);
        assert_eq!(mixed.verdict, Verdict::Fail, "{:?}", mixed.lines);
        assert_eq!(notes(&mixed), 1, "{:?}", mixed.lines);
        // Control: a row without a housing prints no such line.
        let rtp = run_items(&[base(
            "rtp_800_pom_1018_steel_pv175",
            "1018 C steel",
            49.0,
            0.25,
        )]);
        assert!(rtp.verdict.is_pass(), "{:?}", rtp.lines);
        assert_eq!(notes(&rtp), 0, "{:?}", rtp.lines);
    }

    #[test]
    fn malformed_sibling_keeps_fail_lines_and_reports_index_and_field() {
        let dir =
            std::env::temp_dir().join(format!("scad-wear-mixed-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let fail = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 60.0, 1.0);
        fs::write(
            dir.join("wear.json"),
            json!({"items": [fail, {"id":"bad", "motion":"sideways"}]}).to_string(),
        )
        .unwrap();

        let outcome = run(&dir, Path::new("wear.json"));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.starts_with("FAIL wear case:"))
        );
        assert!(
            outcome
                .stderr_lines
                .iter()
                .any(|line| line.contains("item 1") && line.contains("motion"))
        );
    }

    #[test]
    fn ambient_temperature_must_match_source_test_window() {
        let rows = materials().unwrap().row;
        let file = Path::new("wear.json");
        let mut igus = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 50.0, 0.5);
        igus.as_object_mut().unwrap().remove("life_h");
        igus.as_object_mut().unwrap().remove("max_wear_mm");
        igus["ambient_C"] = json!(20.0);
        let (verdict, _, _) = judge_item(&igus, &rows, file).unwrap();
        assert_eq!(verdict, Judged::Pass);

        igus["ambient_C"] = json!(60.0);
        let (verdict, line, _) = judge_item(&igus, &rows, file).unwrap();
        assert_eq!(verdict, Judged::Inconclusive);
        assert!(line.contains("test temperature +20 C"), "{line}");

        igus["ambient_C"] = json!(150.0);
        let (verdict, line, _) = judge_item(&igus, &rows, file).unwrap();
        assert_eq!(verdict, Judged::Inconclusive);
        assert!(
            line.contains("outside the cited igus range [-40, 130] C"),
            "{line}"
        );
        igus["ambient_C"] = json!(-273.15);
        assert!(judge_item(&igus, &rows, file).is_err());

        let mut rtp = base("rtp_800_pom_1018_steel_pv175", "1018 C steel", 49.0, 0.25);
        rtp["ambient_C"] = json!(28.0);
        let (verdict, _, records) = judge_item(&rtp, &rows, file).unwrap();
        assert_eq!(verdict, Judged::Pass);
        assert!(
            records[0]["assumptions"]
                .to_string()
                .contains("RTP test temperature assumed to be 23 C")
        );
        rtp["ambient_C"] = json!(38.0);
        let (verdict, line, _) = judge_item(&rtp, &rows, file).unwrap();
        assert_eq!(verdict, Judged::Inconclusive);
        assert!(line.contains("test temperature 23 C"), "{line}");
        rtp["ambient_C"] = json!(-5.0);
        assert_eq!(
            judge_item(&rtp, &rows, file).unwrap().0,
            Judged::Inconclusive
        );
    }

    #[test]
    fn pv_failure_precedes_missing_temperature_applicability() {
        let rows = materials().unwrap().row;
        let mut item = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 60.0, 1.0);
        item.as_object_mut().unwrap().remove("life_h");
        item.as_object_mut().unwrap().remove("max_wear_mm");
        item["ambient_C"] = json!(60.0);

        let (verdict, line, records) = judge_item(&item, &rows, Path::new("wear.json")).unwrap();

        assert_eq!(verdict, Judged::Fail, "{line}");
        assert!(line.starts_with("FAIL wear "), "{line}");
        assert_eq!(records[0]["verdict"], "FAIL");
    }

    #[test]
    fn motion_selects_the_matching_igus_speed_limit() {
        let rows = materials().unwrap().row;
        let mut item = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 1.0, 0.8);
        item.as_object_mut().unwrap().remove("life_h");
        item.as_object_mut().unwrap().remove("max_wear_mm");
        item["motion"] = json!("rotating");
        assert_eq!(
            judge_item(&item, &rows, Path::new("wear.json")).unwrap().0,
            Judged::Pass
        );
        item["motion"] = json!("oscillating");
        assert_eq!(
            judge_item(&item, &rows, Path::new("wear.json")).unwrap().0,
            Judged::Fail
        );
        item["motion"] = json!("linear");
        assert_eq!(
            judge_item(&item, &rows, Path::new("wear.json")).unwrap().0,
            Judged::Pass
        );
    }

    #[test]
    fn unknown_item_field_is_a_usage_error_naming_the_field() {
        let mut item = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 1.0, 0.5);
        item["load_kN"] = json!(1.0);
        let (dir, _) = declaration(item);
        let out = run(&dir, Path::new("wear.json"));
        assert!(matches!(out.verdict, Verdict::Usage(_)));
        assert!(
            out.stderr_lines[0].contains("load_kN"),
            "{:?}",
            out.stderr_lines
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn motion_is_required() {
        let rows = materials().unwrap().row;
        let mut item = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 1.0, 0.5);
        item.as_object_mut().unwrap().remove("motion");
        assert!(judge_item(&item, &rows, Path::new("wear.json")).is_err());
    }

    #[test]
    fn inconclusive_wear_record_has_test_conditions_and_no_false_pv_limit() {
        let rows = materials().unwrap().row;
        let item = base("rtp_800_pom_1018_steel_pv70", "1018 C steel", 1.0, 1.0);
        let (verdict, line, records) = judge_item(&item, &rows, Path::new("wear.json")).unwrap();
        assert_eq!(verdict, Judged::Inconclusive, "{line}");
        assert!(
            line.contains("tested window [0.07, 0.35] MPa*m/s"),
            "{line}"
        );
        assert!(records[0]["measured"].is_null(), "{records:#?}");
        let assumptions = records[0]["assumptions"].to_string();
        assert!(
            assumptions.contains("ASTM D3702 thrust washer"),
            "{assumptions}"
        );
        assert!(
            assumptions.contains("for material comparison"),
            "{assumptions}"
        );
    }

    #[test]
    fn fdm_unknown_counterface_and_out_of_window_are_inconclusive() {
        let rows = materials().unwrap().row;
        let mut fdm = base("rtp_800_pom_1018_steel_pv70", "1018 C steel", 50.0, 0.5);
        fdm["process"] = json!("fdm");
        let mut sla = fdm.clone();
        sla["process"] = json!("sla");
        let mut missing_process = fdm.clone();
        missing_process.as_object_mut().unwrap().remove("process");
        let mut machined = fdm.clone();
        machined["process"] = json!("machined");
        let mut pla_without_process = fdm.clone();
        pla_without_process["material"] = json!("PLA");
        pla_without_process
            .as_object_mut()
            .unwrap()
            .remove("process");
        for item in [
            fdm,
            sla,
            missing_process,
            machined,
            pla_without_process,
            base("rtp_800_pom_1018_steel_pv70", "unknown", 1.0, 0.5),
            base("rtp_800_pom_1018_steel_pv70", "1018 C steel", 80.0, 0.5),
        ] {
            assert_eq!(
                judge_item(&item, &rows, Path::new("wear.json")).unwrap().0,
                Judged::Inconclusive
            );
        }
        let good = base("rtp_800_pom_1018_steel_pv70", "1018 C steel", 50.0, 0.5);
        assert_eq!(
            judge_item(&good, &rows, Path::new("wear.json")).unwrap().0,
            Judged::Pass
        );

        let mut hot = good.clone();
        hot["ambient_C"] = json!(80.0);
        assert_eq!(
            judge_item(&hot, &rows, Path::new("wear.json")).unwrap().0,
            Judged::Inconclusive
        );

        let mut wrong_lubrication = good.clone();
        wrong_lubrication["lubrication"] = json!("greased");
        assert_eq!(
            judge_item(&wrong_lubrication, &rows, Path::new("wear.json"))
                .unwrap()
                .0,
            Judged::Inconclusive
        );
        let mut igus = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 50.0, 0.5);
        igus.as_object_mut().unwrap().remove("life_h");
        igus.as_object_mut().unwrap().remove("max_wear_mm");
        assert_eq!(
            judge_item(&igus, &rows, Path::new("wear.json")).unwrap().0,
            Judged::Pass
        );
        let mut unsupported_temperature = igus;
        unsupported_temperature["ambient_C"] = json!(31.0);
        let (verdict, line, _) =
            judge_item(&unsupported_temperature, &rows, Path::new("wear.json")).unwrap();
        assert_eq!(verdict, Judged::Inconclusive);
        assert!(line.contains("test temperature +20 C"), "{line}");
    }

    #[test]
    fn a_known_pv_fail_is_not_hidden_by_missing_lubrication_data() {
        let rows = materials().unwrap().row;
        let mut item = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 60.0, 1.0);
        item["lubrication"] = json!("greased");
        let (verdict, _, records) = judge_item(&item, &rows, Path::new("wear.json")).unwrap();
        assert_eq!(verdict, Judged::Fail);
        assert_eq!(records[0]["verdict"], "FAIL");
        let mut within = item;
        within["load_N"] = json!(50.0);
        within["speed_m_s"] = json!(0.5);
        assert_eq!(
            judge_item(&within, &rows, Path::new("wear.json"))
                .unwrap()
                .0,
            Judged::Inconclusive
        );
    }

    #[test]
    fn record_schema_valid_and_invalid_numbers_are_usage_errors() {
        let good = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 60.0, 1.0);
        let (dir, file) = declaration(good);
        let out = run(&dir, Path::new("wear.json"));
        let records = out.json.unwrap()["records"].as_array().unwrap().clone();
        assert!(
            crate::records_schema_valid("check-wear", &records),
            "{records:#?}"
        );
        assert_eq!(records[0]["evidence_class"], "ESTIMATED");
        let expected = format!("{:x}", Sha256::digest(MATERIALS));
        assert_eq!(
            records[0]["derived_from"]["material_source"]["sha256"],
            expected.as_str()
        );
        // AC-R11.4: every record states its K convention; a PV-limit row has no K.
        assert!(
            records[0]
                .to_string()
                .contains("K convention not applicable")
        );
        let rtp = base("rtp_800_pom_1018_steel_pv175", "1018 C steel", 49.0, 0.25);
        fs::write(&file, json!({ "items": [rtp] }).to_string()).unwrap();
        let out = run(&dir, Path::new("wear.json"));
        let records = out.json.unwrap()["records"].as_array().unwrap().clone();
        assert!(!records.is_empty());
        for r in &records {
            assert!(r.to_string().contains("K convention per_force"), "{r:#}");
            assert_eq!(
                r["derived_from"]["material_source"]["sha256"],
                expected.as_str()
            );
        }
        for row in materials().unwrap().row {
            if row.kind == "wear_factor" {
                assert!(
                    matches!(
                        row.k_convention.as_deref(),
                        Some("per_force" | "per_pressure")
                    ),
                    "{} lacks a K convention",
                    row.id
                );
            }
        }
        fs::write(&file, r#"{"items":[{"id":"bad","material":"x","counterface":"x","lubrication":"dry","load_N":-1,"projected_area_mm2":1,"speed_m_s":1,"ambient_C":20,"life_h":1,"max_wear_mm":1}]}"#).unwrap();
        assert!(matches!(
            run(&dir, Path::new("wear.json")).verdict,
            Verdict::Usage(_)
        ));
        let _ = fs::remove_dir_all(dir);
    }

    fn igus(load: f64, speed: f64) -> Value {
        let mut item = base(
            "igus_iglidur_g_v0_steel_dry_20c",
            "steel shaft",
            load,
            speed,
        );
        item.as_object_mut().unwrap().remove("life_h");
        item.as_object_mut().unwrap().remove("max_wear_mm");
        item
    }

    fn judged(item: &Value) -> Judged {
        judge_item(item, &materials().unwrap().row, Path::new("wear.json"))
            .unwrap()
            .0
    }

    #[test]
    fn h4_igus_values_exactly_at_their_limits_pass_and_just_over_fail() {
        // 50 N / 100 mm^2 = 0.5 MPa at 1.0 m/s: PV 0.5 = pv_max and speed 1.0 = v_max_rotating.
        assert_eq!(judged(&igus(50.0, 1.0)), Judged::Pass);
        // 7500 N / 100 mm^2 = 75 MPa = p_max at 0.005 m/s (PV 0.375): passes; 80 MPa fails.
        assert_eq!(judged(&igus(7500.0, 0.005)), Judged::Pass);
        assert_eq!(judged(&igus(8000.0, 0.005)), Judged::Fail);
        // 0.4 MPa * 1.2 m/s = PV 0.48 < 0.5, but 1.2 m/s > 1.0 m/s rotating limit.
        assert_eq!(judged(&igus(40.0, 1.2)), Judged::Fail);
        // 0.1 MPa * 4.5 m/s = PV 0.45 < 0.5, but 4.5 m/s > 4.0 m/s linear limit.
        let mut linear = igus(10.0, 4.5);
        linear["motion"] = json!("linear");
        assert_eq!(judged(&linear), Judged::Fail);
    }

    #[test]
    fn h4_test_temperature_window_is_open_at_ten_degrees() {
        let mut item = igus(40.0, 0.5);
        item["ambient_C"] = json!(30.0); // exactly 10 C above the cited 20 C test temperature
        assert_eq!(judged(&item), Judged::Pass);
        item["ambient_C"] = json!(30.01);
        assert_eq!(judged(&item), Judged::Inconclusive);
    }

    #[test]
    fn h4_igus_row_against_another_counterface_is_inconclusive() {
        // PV 0.2 is under the limit, but the row was tested against a steel shaft only.
        let mut item = igus(40.0, 0.5);
        item["counterface"] = json!("aluminium shaft");
        assert_eq!(judged(&item), Judged::Inconclusive);
    }

    #[test]
    fn h4_rtp_speed_or_pressure_outside_the_tested_conditions_is_inconclusive_unless_it_fails() {
        // Tested RTP rows: speed [0.25, 0.5] m/s, pressure [0.28, 1.4] MPa, PV [0.07, 0.35].
        // 1.0 MPa at 0.2 m/s: PV 0.2 inside the window, speed below 0.25. Depth with K 302e-8
        // is 302e-8 * 100 N * 0.2 m/s * 3600 s / 100 mm^2 = 2.17e-3 mm, under 1 mm.
        let slow = base("rtp_800_pom_1018_steel_pv175", "1018 C steel", 100.0, 0.2);
        assert_eq!(judged(&slow), Judged::Inconclusive);
        // The same depth over a 0.001 mm budget is a FAIL, not hidden by the condition mismatch.
        let mut slow_fail = slow.clone();
        slow_fail["max_wear_mm"] = json!(0.001);
        assert_eq!(judged(&slow_fail), Judged::Fail);
        // 0.2 MPa at 0.5 m/s: PV 0.1 inside the window, pressure below 0.28 MPa.
        let light = base("rtp_800_pom_1018_steel_pv175", "1018 C steel", 20.0, 0.5);
        assert_eq!(judged(&light), Judged::Inconclusive);
    }

    #[test]
    fn h4_run_maps_item_verdicts_and_igus_items_need_no_budget() {
        let dir =
            std::env::temp_dir().join(format!("scad-wear-run-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let verdict = |items: Vec<Value>| {
            fs::write(dir.join("wear.json"), json!({ "items": items }).to_string()).unwrap();
            run(&dir, Path::new("wear.json")).verdict
        };
        let pass = igus(40.0, 0.5);
        let fail = igus(60.0, 1.0);
        let mut unsure = igus(40.0, 0.5);
        unsure["counterface"] = json!("aluminium shaft");
        assert!(verdict(vec![pass.clone()]).is_pass());
        assert_eq!(verdict(vec![fail]), Verdict::Fail);
        assert!(matches!(
            verdict(vec![pass, unsure]),
            Verdict::Inconclusive(_)
        ));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn h4_pom_above_the_igus_pv_limit_is_not_judged_by_the_igus_row() {
        // 2.4 MPa * 0.25 m/s = PV 0.6: over the igus 0.5 limit, outside the POM tested window.
        let item = base("rtp_800_pom_1018_steel_pv175", "1018 C steel", 240.0, 0.25);
        assert_eq!(judged(&item), Judged::Inconclusive);
    }

    #[test]
    fn h4_mixed_pass_and_inconclusive_keeps_the_wear_reason() {
        let dir = std::env::temp_dir().join(format!("scad-wear-h4-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let mut unsure = igus(40.0, 0.5);
        unsure["counterface"] = json!("aluminium shaft");
        fs::write(
            dir.join("wear.json"),
            json!({ "items": [igus(40.0, 0.5), unsure] }).to_string(),
        )
        .unwrap();
        let verdict = run(&dir, Path::new("wear.json")).verdict;
        let _ = fs::remove_dir_all(dir);
        assert_eq!(
            verdict,
            Verdict::Inconclusive("wear-data-insufficient".into())
        );
    }
}
