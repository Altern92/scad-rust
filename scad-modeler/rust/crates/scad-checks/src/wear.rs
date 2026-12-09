//! Cited PV limits and Archard wear estimates. The declaration is input, never evidence.

use scad_core::record::{EvidenceClass, Judged, Measured, Record, Sense, Source};
use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(5),
    usage: 4,
    extra: &[("wear-data-insufficient", 5)],
};

// shortcut: a source that states no test temperature (RTP) is taken as ASTM D618 laboratory 23 C,
// so a hotter declaration is INCONCLUSIVE; replace with the source's own value when one is published.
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
    k: Option<f64>,
    k_unit: Option<String>,
    k_convention: Option<String>,
    source: String,
    url: String,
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
            let n = value
                .as_f64()
                .ok_or_else(|| format!("{key} must be a finite nonnegative number"))?;
            if !n.is_finite() || n < 0.0 {
                Err(format!("{key} must be a finite nonnegative number"))
            } else {
                Ok(Some(n))
            }
        }
        None => Err(format!("missing {key}")),
    }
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

fn validate_item(item: &Value) -> Result<(f64, f64, f64, f64, f64), String> {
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
    let ambient = required("ambient_C")?;
    let life = required("life_h")?;
    required("max_wear_mm")?;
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
            if unit == "mm" {
                "h = K * load_N * speed_m_s * life_s / projected_area_mm2"
            } else {
                "PV = load_N / projected_area_mm2 * speed_m_s"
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
    }
    r.derived_from.requirement_source = Some(Source {
        name: declaration.display().to_string(),
        sha256: sha256(declaration),
    });
    r
}

fn judge_item(
    item: &Value,
    rows: &[Row],
    declaration: &Path,
) -> Result<(Judged, String, Vec<Value>), String> {
    let id = text(item, "id")?;
    let material_id = text(item, "material")?;
    let counterface = text(item, "counterface")?;
    let lubrication = text(item, "lubrication")?;
    let (load, area, speed, ambient, life) = validate_item(item)?;
    let max_wear = finite_nonnegative(item, "max_wear_mm", true)?
        .ok_or_else(|| "missing max_wear_mm".to_owned())?;
    let pv = load / area * speed;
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
    let reason = if material_id.to_ascii_lowercase().contains("fdm")
        || material_id.to_ascii_lowercase().contains("printed")
        || declared_row.is_some_and(|r| {
            let material = r.material.to_ascii_lowercase();
            material.contains("fdm") || material.contains("printed")
        }) {
        Some("FDM/printed wear data is unavailable".to_owned())
    } else if row.is_none() {
        Some(format!(
            "no cited row for material {material_id} and counterface {counterface}"
        ))
    } else if row.is_some_and(|r| lubrication != r.lubrication) {
        Some(format!(
            "lubrication {lubrication} does not match row lubrication {}",
            row.map_or("unknown", |r| r.lubrication.as_str())
        ))
    } else if let Some(limit) = row.map(|r| r.ambient_c.unwrap_or(UNSTATED_TEST_AMBIENT_C))
        && ambient > limit
    {
        Some(format!(
            "ambient temperature {ambient} C exceeds the row's test temperature {limit} C"
        ))
    } else {
        None
    };

    let mut records = Vec::new();
    let mut add_record = |r: Record| {
        let _ = scad_core::record::push(&r, &mut records);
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
            candidates.sort_by(|a, b| {
                let apv = row_pv_mpa(a);
                let bpv = row_pv_mpa(b);
                let da = (apv - pv).abs();
                let db = (bpv - pv).abs();
                da.total_cmp(&db)
                    .then_with(|| b.k.unwrap_or_default().total_cmp(&a.k.unwrap_or_default()))
            });
            let min = candidates
                .iter()
                .map(|r| row_pv_mpa(r))
                .fold(f64::INFINITY, f64::min);
            let max = candidates
                .iter()
                .map(|r| row_pv_mpa(r))
                .fold(f64::NEG_INFINITY, f64::max);
            if pv < min || pv > max {
                add_record(record(
                    id,
                    Judged::Inconclusive,
                    Some((pv, "MPa*m/s", max)),
                    Some(row),
                    declaration,
                ));
                return Ok((
                    Judged::Inconclusive,
                    format!(
                        "INCONCLUSIVE wear {id}: PV {pv:.6} MPa*m/s outside tested window [{min:.6}, {max:.6}] MPa*m/s"
                    ),
                    records,
                ));
            }
            let selected = candidates.first().ok_or("wear_factor rows are absent")?;
            let k = selected.k.ok_or("wear_factor row lacks K")? * 1e-8;
            // K [mm^3/(N*m)] * load [N] * speed [m/s] * life [s] / area [mm^2] = depth [mm].
            let depth = k * load * speed * (life * 3600.0) / area;
            if !depth.is_finite() {
                return Err("calculated Archard depth must be finite".into());
            }
            let verdict = if depth > max_wear {
                Judged::Fail
            } else {
                Judged::Pass
            };
            add_record(record(
                id,
                verdict,
                Some((depth, "mm", max_wear)),
                Some(selected),
                declaration,
            ));
            Ok((
                verdict,
                format!(
                    "{} wear {id}: Archard depth {depth:.9} mm at_most {max_wear} mm using row {} K={} {} ({})",
                    verdict.as_str(),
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
        Err(e) => return Outcome::new(Verdict::Usage(format!("{}: {e}", path.display())), vec![]),
    };
    let data: Value = match serde_json::from_slice(&bytes) {
        Ok(data) => data,
        Err(e) => {
            return Outcome::new(
                Verdict::Usage(format!("bad {}: {e}", path.display())),
                vec![],
            );
        }
    };
    let items = data
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| data.as_array());
    let Some(items) = items else {
        return Outcome::new(
            Verdict::Usage("wear.json must contain items array".into()),
            vec![],
        );
    };
    let rows = match materials() {
        Ok(m) => m.row,
        Err(e) => return Outcome::new(Verdict::Usage(e), vec![]),
    };
    let mut lines = Vec::new();
    let mut records = Vec::new();
    let mut verdict = Judged::Pass;
    for item in items {
        match judge_item(item, &rows, &path) {
            Ok((result, line, generated)) => {
                lines.push(line);
                records.extend(generated);
                verdict = match (verdict, result) {
                    (Judged::Fail, _) | (_, Judged::Fail) => Judged::Fail,
                    (Judged::Inconclusive, _) | (_, Judged::Inconclusive) => Judged::Inconclusive,
                    _ => Judged::Pass,
                };
            }
            Err(e) => return Outcome::new(Verdict::Usage(format!("wear.json item: {e}")), vec![]),
        }
    }
    let result = match verdict {
        Judged::Pass => Verdict::Pass,
        Judged::Fail => Verdict::Fail,
        _ => Verdict::Inconclusive("wear-data-insufficient".into()),
    };
    Outcome {
        verdict: result,
        lines,
        stderr_lines: vec![],
        json: Some(json!({"records": records})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(item: Value) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("scad-wear-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("wear.json");
        fs::write(&file, json!({"items": [item]}).to_string()).unwrap();
        (dir, file)
    }

    fn base(material: &str, counterface: &str, load: f64, speed: f64) -> Value {
        json!({"id":"case", "material":material,"counterface":counterface,"lubrication":"dry",
            "load_N":load,"projected_area_mm2":100.0,"speed_m_s":speed,"ambient_C":20.0,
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
        let (v, _, _) = judge_item(
            &base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 50.0, 1.0),
            &rows,
            file,
        )
        .unwrap();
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
    fn rtp_depth_uses_nearest_row_and_hand_calculated_units() {
        let rows = materials().unwrap().row;
        // PV = (8.75 N/mm²)*(0.02 m/s) = 0.175 MPa*m/s, selecting K=205.
        // h = 205e-8 mm³/(N*m) * 875 N * 0.02 m/s * 3600 s / 100 mm² = 0.0012915 mm.
        let mut item = base("rtp_800_pom_1018_steel_pv175", "1018 C steel", 875.0, 0.02);
        item["projected_area_mm2"] = json!(100.0);
        let (v, line, records) = judge_item(&item, &rows, Path::new("wear.json")).unwrap();
        assert_eq!(v, Judged::Pass, "{line}");
        assert!(line.contains("rtp_800_pom_1018_steel_pv175"));
        assert!((records[0]["measured"]["value"].as_f64().unwrap() - 0.0012915).abs() < 1e-12);
        assert_eq!(records[0]["evidence_class"], "ESTIMATED");
        assert!(
            records[0]["derived_from"]["material_source"]["name"]
                .as_str()
                .unwrap()
                .contains("rtpcompany.com")
        );

        // Exactly midway between 70 and 175 kPa*m/s; the specified tie rule selects higher K=205.
        let tie = base("rtp_800_pom_1018_steel_pv70", "1018 C steel", 1225.0, 0.01);
        let (_, tie_line, _) = judge_item(&tie, &rows, Path::new("wear.json")).unwrap();
        assert!(tie_line.contains("K=205"), "{tie_line}");

        let mut depth_fail = item;
        depth_fail["max_wear_mm"] = json!(0.001);
        assert_eq!(
            judge_item(&depth_fail, &rows, Path::new("wear.json"))
                .unwrap()
                .0,
            Judged::Fail
        );
    }

    #[test]
    fn fdm_unknown_counterface_and_out_of_window_are_inconclusive() {
        let rows = materials().unwrap().row;
        for item in [
            base("FDM PLA", "steel", 1.0, 1.0),
            base("rtp_800_pom_1018_steel_pv70", "unknown", 1.0, 1.0),
            base("rtp_800_pom_1018_steel_pv70", "1018 C steel", 80.0, 0.5),
        ] {
            assert_eq!(
                judge_item(&item, &rows, Path::new("wear.json")).unwrap().0,
                Judged::Inconclusive
            );
        }
        let good = base("rtp_800_pom_1018_steel_pv70", "1018 C steel", 7.0, 1.0);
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
        let igus = base("igus_iglidur_g_v0_steel_dry_20c", "steel shaft", 50.0, 1.0);
        assert_eq!(
            judge_item(&igus, &rows, Path::new("wear.json")).unwrap().0,
            Judged::Pass
        );
        let mut unsupported_temperature = igus;
        unsupported_temperature["ambient_C"] = json!(21.0);
        assert_eq!(
            judge_item(&unsupported_temperature, &rows, Path::new("wear.json"))
                .unwrap()
                .0,
            Judged::Inconclusive
        );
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
        fs::write(&file, r#"{"items":[{"id":"bad","material":"x","counterface":"x","lubrication":"dry","load_N":-1,"projected_area_mm2":1,"speed_m_s":1,"ambient_C":20,"life_h":1,"max_wear_mm":1}]}"#).unwrap();
        assert!(matches!(
            run(&dir, Path::new("wear.json")).verdict,
            Verdict::Usage(_)
        ));
        let _ = fs::remove_dir_all(dir);
    }
}
