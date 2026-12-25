//! Independent comparisons of measured validation records with solver or physical references.
use scad_core::{
    Checked, ExitMap, Verdict,
    record::{
        self, Bound, DerivedFrom, EvidenceClass, Geometry, Interval, Judged, Measured, Record,
        Sense, Source,
    },
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("missing-comparison-data", 2), ("inconclusive", 5)],
};

#[derive(Clone, Debug)]
pub struct Entry {
    pub record_id: String,
    pub reference_key: String,
    pub unit: String,
    pub tol_abs: f64,
    pub tol_rel: f64,
    pub mode: String,
    pub u_num: Option<f64>,
    pub u_input: Option<f64>,
    pub u_ref: Option<f64>,
    pub k: Option<f64>,
    pub reduction: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Reference {
    pub value: f64,
    pub unit: String,
    pub uncertainty: Option<f64>,
    pub frame: Option<String>,
    /// Reduction the reference value already is (e.g. `ip_vm_max`); `None` for a raw value.
    pub reduction: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ResultSet {
    pub records: Vec<Value>,
    pub verdict: Verdict,
    pub exit_code: i32,
}

fn number(obj: &Value, key: &str, required: bool) -> Result<Option<f64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) if !required => Ok(None),
        Some(v) => scad_core::num::finite(v, key).map(Some),
        None => Err(format!("missing {key}")),
    }
}

pub fn parse_spec(text: &str) -> Result<Vec<Entry>, String> {
    let root: Value =
        serde_json::from_str(text).map_err(|e| format!("invalid compare spec: {e}"))?;
    let rows = root.as_array().ok_or("compare spec must be a JSON array")?;
    let mut entries = Vec::new();
    for row in rows {
        let s = row
            .as_object()
            .ok_or("each compare entry must be an object")?;
        let string = |key: &str| {
            s.get(key)
                .and_then(Value::as_str)
                .filter(|x| !x.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("{key} must be a non-empty string"))
        };
        let entry = Entry {
            record_id: string("record_id")?,
            reference_key: string("reference_key")?,
            unit: string("unit")?,
            tol_abs: number(row, "tol_abs", true)?.ok_or("missing tol_abs")?,
            tol_rel: number(row, "tol_rel", true)?.ok_or("missing tol_rel")?,
            mode: string("mode")?,
            u_num: number(row, "u_num", false)?,
            u_input: number(row, "u_input", false)?,
            u_ref: number(row, "u_ref", false)?,
            k: number(row, "k", false)?,
            reduction: s
                .get("reduction")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        if entry.tol_abs < 0.0
            || entry.tol_rel < 0.0
            || [entry.u_num, entry.u_input, entry.u_ref, entry.k]
                .into_iter()
                .flatten()
                .any(|n| n < 0.0)
        {
            return Err("tolerances and uncertainties must be non-negative".into());
        }
        if !["code_to_code", "measured"].contains(&entry.mode.as_str()) {
            return Err("mode must be code_to_code or measured".into());
        }
        if entry.reduction.as_deref().is_some_and(|tag| {
            ![
                "ip_vm_max",
                "nodal_extrapolated_avg_tensor_vm_max",
                "nodal_u_norm_max",
                "nodal_u_component_signed_max",
                "nodal_rf_vector_sum",
                "modal_frequency_hz_by_mode",
            ]
            .contains(&tag)
        }) {
            return Err("unknown reduction tag".into());
        }
        entries.push(entry);
    }
    if entries.is_empty() {
        return Err("compare spec must contain at least one entry".into());
    }
    Ok(entries)
}

/// Parse reference CSV (key,value,unit[,u]); quotes and commas in quoted fields are supported.
pub fn parse_csv(text: &str) -> Result<HashMap<String, Reference>, String> {
    let mut lines = text.lines();
    let header = lines.next().ok_or("empty reference CSV")?;
    let header = csv_row(header)?;
    if !(3..=4).contains(&header.len())
        || header[0..3] != ["key", "value", "unit"]
        || (header.len() == 4 && header[3] != "u")
    {
        return Err("reference CSV header must be key,value,unit[,u]".into());
    }
    let mut refs = HashMap::new();
    for (i, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols = csv_row(line)?;
        if !(3..=4).contains(&cols.len()) {
            return Err(format!("CSV row {} has wrong column count", i + 2));
        }
        let value = parse_finite(&cols[1])?;
        let uncertainty = if cols.len() == 4 && !cols[3].is_empty() {
            Some(parse_finite(&cols[3])?)
        } else {
            None
        };
        if uncertainty.is_some_and(|x| x < 0.) {
            return Err(format!("CSV row {} uncertainty is negative", i + 2));
        }
        let key = cols[0].clone();
        if refs
            .insert(
                key.clone(),
                Reference {
                    value,
                    unit: cols[2].clone(),
                    uncertainty,
                    frame: None,
                    reduction: None,
                },
            )
            .is_some()
        {
            return Err(format!("duplicate reference key {key}"));
        }
    }
    Ok(refs)
}
fn csv_row(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    if quoted {
        return Err("unterminated quoted CSV field".into());
    }
    out.push(cell);
    Ok(out)
}
fn parse_finite(s: &str) -> Result<f64, String> {
    let x = s
        .trim()
        .replace(['D', 'd'], "E")
        .parse::<f64>()
        .map_err(|_| format!("invalid numeric value {s:?}"))?;
    if x.is_finite() {
        Ok(x)
    } else {
        Err("non-finite reference value".into())
    }
}

/// Writer-layout parser for the documented CalculiX ASCII .dat subset. Stress keys are
/// `S:<set>:<time>:<element>:<ip>:<component>`; displacement/reaction keys are
/// `U:<set>:<time>:<node>:<component>` / `RF:<set>:<time>:<node>:<component>`.
pub fn parse_calculix_dat(text: &str) -> Result<HashMap<String, Reference>, String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = HashMap::new();
    let mut i = 0;
    while i < lines.len() {
        let head = lines[i].trim();
        let quantity = if head.starts_with("stresses (elem, integ.pnt.") {
            Some(("S", "xx,yy,zz,xy,xz,yz", true))
        } else if head.starts_with("strains (elem, integ.pnt.") {
            Some(("E", "xx,yy,zz,xy,xz,yz", true))
        } else if head.starts_with("displacements (vx,vy,vz)") {
            Some(("U", "x,y,z", false))
        } else if head.starts_with("forces (fx,fy,fz)") {
            Some(("RF", "x,y,z", false))
        } else if head.starts_with("total force (fx,fy,fz)") {
            Some(("RF_TOTAL", "x,y,z", false))
        } else {
            None
        };
        if let Some((q, components, integration)) = quantity {
            let mut set = "_".to_string();
            let mut block = "1".to_string();
            // Real ccx (2.23) writes "... for set EALL and time  0.1000000E+01" on the header line itself.
            let mut j = i;
            while j < lines.len() && j < i + 8 {
                let meta = lines[j].trim();
                let raw = lines[j];
                if let Some(rest) = meta.split_once("for set ").map(|x| x.1) {
                    set = rest
                        .split_whitespace()
                        .next()
                        .unwrap_or("_")
                        .trim_matches(',')
                        .to_string();
                }
                if let Some((_, t)) = meta.split_once("time ") {
                    let t = t.split_whitespace().next().unwrap_or("1");
                    // "0.1000000E+01" and "1.0" both become "1" so keys do not depend on the print format.
                    block = t
                        .parse::<f64>()
                        .map_or_else(|_| t.trim_end_matches('.').to_string(), |x| format!("{x}"));
                }
                if meta.starts_with("(elem,")
                    || meta.starts_with("(node,")
                    || meta.starts_with("(fx,")
                {
                    break;
                }
                if j > i
                    && q != "RF_TOTAL"
                    && raw
                        .get(..10)
                        .is_some_and(|id| id.trim().parse::<u64>().is_ok())
                {
                    break;
                }
                if j > i
                    && q == "RF_TOTAL"
                    && raw
                        .get(6..20)
                        .is_some_and(|field| parse_finite(field).is_ok())
                {
                    break;
                }
                j += 1;
            }
            let comps: Vec<&str> = components.split(',').collect();
            let count_before = out.len();
            let first_is_row = j > i
                && lines.get(j).is_some_and(|line| {
                    if q == "RF_TOTAL" {
                        line.get(6..20)
                            .is_some_and(|field| parse_finite(field).is_ok())
                    } else {
                        line.get(..10)
                            .is_some_and(|id| id.trim().parse::<u64>().is_ok())
                    }
                });
            i = if first_is_row { j } else { j + 1 };
            let mut saw_row = false;
            while i < lines.len() {
                let l = lines[i];
                if l.trim().is_empty() {
                    i += 1;
                    if saw_row {
                        break;
                    } else {
                        continue;
                    }
                }
                if l.trim_start().starts_with("-") || l.trim_start().starts_with("*") {
                    i += 1;
                    break;
                }
                if l.as_bytes().contains(&b'*') {
                    return Err("CalculiX overflow field (********)".into());
                }
                if integration {
                    if l.len() < 98 {
                        return Err("truncated CalculiX integration-point row".into());
                    }
                    let elem = l.get(0..10).ok_or("truncated CalculiX element id")?.trim();
                    let ip = l
                        .get(11..14)
                        .ok_or("truncated CalculiX integration point")?
                        .trim();
                    let values = float_fields(l, 14, 6, 14)?;
                    for (c, v) in comps.iter().zip(values) {
                        insert_ref(
                            &mut out,
                            format!("{q}:{set}:{block}:{elem}:{ip}:{c}"),
                            v,
                            if q == "S" { "MPa" } else { "1" },
                        )?;
                    }
                } else if q == "RF_TOTAL" {
                    if l.len() < 48 {
                        return Err("truncated CalculiX RF total row".into());
                    }
                    let values = float_fields(l, 6, 3, 14)?;
                    for (c, v) in comps.iter().zip(values) {
                        insert_ref(&mut out, format!("{q}:{set}:{block}:{c}"), v, "N")?;
                    }
                } else {
                    if l.len() < 52 {
                        return Err(format!("truncated CalculiX {q} row: {} columns", l.len()));
                    }
                    let node = l.get(0..10).ok_or("truncated CalculiX node id")?.trim();
                    let values = float_fields(l, 10, 3, 14)?;
                    for (c, v) in comps.iter().zip(values) {
                        insert_ref(
                            &mut out,
                            format!("{q}:{set}:{block}:{node}:{c}"),
                            v,
                            if q == "U" { "mm" } else { "N" },
                        )?;
                    }
                }
                saw_row = true;
                i += 1;
            }
            if out.len() == count_before {
                return Err(format!("truncated {q} block: no rows"));
            }
            continue;
        }
        if head.starts_with("E I G E N V A L U E") {
            i += 1;
            while i < lines.len() && !lines[i].contains("EIGENVALUE") {
                i += 1;
            }
            // The column header spans several lines ("REAL PART", "(RAD/TIME)"); rows start with the mode number.
            while i < lines.len()
                && !lines[i]
                    .get(0..7)
                    .is_some_and(|m| m.trim().parse::<u32>().is_ok())
            {
                i += 1;
            }
            while i < lines.len() && !lines[i].trim().is_empty() {
                let line = lines[i];
                if line.as_bytes().contains(&b'*') {
                    return Err("CalculiX overflow field (********)".into());
                }
                if line.len() < 71 {
                    return Err("truncated CalculiX eigenvalue row".into());
                }
                let mode = line.get(0..7).ok_or("truncated mode number")?.trim();
                let vals = modal_fields(line)?;
                let lambda = vals[0];
                if lambda < 0. {
                    return Err("negative eigenvalue is not a physical frequency".into());
                }
                insert_ref(
                    &mut out,
                    format!("FREQ:MODE:{mode}"),
                    lambda.sqrt() / std::f64::consts::TAU,
                    "Hz",
                )?;
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    add_reductions(&mut out);
    Ok(out)
}

/// Derived reference values with the reduction tags `compare` matches against
/// (research docs/research/2026-12-v17-research.md §4.3).
fn add_reductions(out: &mut HashMap<String, Reference>) {
    let mut stress: BTreeMap<(String, String, String, String), [f64; 6]> = BTreeMap::new();
    let mut disp: BTreeMap<(String, String, String), [f64; 3]> = BTreeMap::new();
    let mut keys: Vec<String> = out.keys().cloned().collect();
    keys.sort();
    for key in &keys {
        let r = &out[key];
        let p: Vec<&str> = key.split(':').collect();
        match p.as_slice() {
            ["S", set, block, elem, ip, c] => {
                let idx = ["xx", "yy", "zz", "xy", "xz", "yz"]
                    .iter()
                    .position(|x| x == c);
                if let Some(idx) = idx {
                    stress
                        .entry(((*set).into(), (*block).into(), (*elem).into(), (*ip).into()))
                        .or_default()[idx] = r.value;
                }
            }
            ["U", set, block, node, c] => {
                if let Some(idx) = ["x", "y", "z"].iter().position(|x| x == c) {
                    disp.entry(((*set).into(), (*block).into(), (*node).into()))
                        .or_default()[idx] = r.value;
                }
            }
            _ => {}
        }
    }
    let mut put = |key: String, value: f64, unit: &str, tag: &str| {
        let slot = out.entry(key).or_insert(Reference {
            value: f64::NEG_INFINITY,
            unit: unit.into(),
            uncertainty: None,
            frame: Some("global".into()),
            reduction: Some(tag.into()),
        });
        slot.value = slot.value.max(value);
    };
    for ((set, block, _, _), [xx, yy, zz, xy, xz, yz]) in stress {
        let vm = (((xx - yy).powi(2)
            + (yy - zz).powi(2)
            + (zz - xx).powi(2)
            + 6. * (xy * xy + xz * xz + yz * yz))
            / 2.)
            .sqrt();
        put(format!("S:{set}:{block}:ip_vm_max"), vm, "MPa", "ip_vm_max");
    }
    for ((set, block, _), [x, y, z]) in disp {
        let norm = (x * x + y * y + z * z).sqrt();
        put(
            format!("U:{set}:{block}:nodal_u_norm_max"),
            norm,
            "mm",
            "nodal_u_norm_max",
        );
    }
    for key in &keys {
        let tag = if key.starts_with("FREQ:MODE:") {
            "modal_frequency_hz_by_mode"
        } else if key.starts_with("RF_TOTAL:") {
            "nodal_rf_vector_sum"
        } else {
            continue;
        };
        if let Some(r) = out.get_mut(key) {
            r.reduction = Some(tag.into());
        }
    }
}
fn float_fields(line: &str, start: usize, count: usize, width: usize) -> Result<Vec<f64>, String> {
    let mut out = Vec::new();
    for k in 0..count {
        let lo = start + k * width;
        let hi = lo + width;
        let field = line.get(lo..hi).ok_or("truncated CalculiX numeric field")?;
        out.push(parse_finite(field)?);
    }
    Ok(out)
}
fn modal_fields(line: &str) -> Result<Vec<f64>, String> {
    (0..4)
        .map(|index| {
            let start = 9 + index * 16;
            let field = line
                .get(start..start + 14)
                .ok_or("truncated CalculiX eigenvalue field")?;
            parse_finite(field)
        })
        .collect()
}
fn insert_ref(
    out: &mut HashMap<String, Reference>,
    key: String,
    value: f64,
    unit: &str,
) -> Result<(), String> {
    if out
        .insert(
            key.clone(),
            Reference {
                value,
                unit: unit.into(),
                uncertainty: None,
                frame: Some("global".into()),
                reduction: None,
            },
        )
        .is_some()
    {
        return Err(format!("duplicate CalculiX key {key}"));
    }
    Ok(())
}

fn converted(value: f64, from: &str, to: &str) -> Option<f64> {
    if from == to {
        return Some(value);
    }
    match (from, to) {
        ("mm", "m") => Some(value / 1000.),
        ("m", "mm") => Some(value * 1000.),
        ("MPa", "Pa") => Some(value * 1e6),
        ("Pa", "MPa") => Some(value / 1e6),
        ("K", "degC") => Some(value - 273.15),
        ("degC", "K") => Some(value + 273.15),
        _ => None,
    }
}
fn converted_uncertainty(value: f64, from: &str, to: &str) -> Option<f64> {
    match (from, to) {
        (a, b) if a == b => Some(value),
        ("mm", "m") | ("MPa", "Pa") => Some(value / if from == "mm" { 1000. } else { 1e6 }),
        ("m", "mm") | ("Pa", "MPa") => Some(value * if from == "m" { 1000. } else { 1e6 }),
        ("K", "degC") | ("degC", "K") => Some(value),
        _ => None,
    }
}

pub fn compare(
    result: &Value,
    entries: &[Entry],
    references: &HashMap<String, Reference>,
    reference_name: &str,
    reference_sha: Option<String>,
) -> Result<ResultSet, String> {
    let input_records = result
        .get("records")
        .and_then(Value::as_array)
        .ok_or("result JSON must contain a records array")?;
    let mut generated = Vec::new();
    let mut has_fail = false;
    let mut has_missing = false;
    let mut has_inconclusive = false;
    for e in entries {
        let mut combined_uncertainty = None;
        let src = input_records
            .iter()
            .find(|r| r["id"].as_str() == Some(&e.record_id));
        let reference = references.get(&e.reference_key);
        let (verdict, ev, reason, s, d, tau, source_record) = {
            match (src, reference) {
                (None, _) => {
                    has_missing = true;
                    (
                        Judged::Inconclusive,
                        EvidenceClass::Unknown,
                        Some("missing-record".to_string()),
                        0.,
                        0.,
                        0.,
                        None,
                    )
                }
                (_, None) => {
                    has_missing = true;
                    (
                        Judged::Inconclusive,
                        EvidenceClass::Unknown,
                        Some("missing-reference-key".to_string()),
                        0.,
                        0.,
                        0.,
                        src,
                    )
                }
                (Some(r), Some(dref)) => {
                    if r["evidence_class"] != "MEASURED" {
                        return Err(format!("record {} is not MEASURED", e.record_id));
                    }
                    let Some(s) = scad_core::num::produced(&r["measured"]["value"]) else {
                        return Err(format!(
                            "record {} has no finite measured value",
                            e.record_id
                        ));
                    };
                    let Some(su) = r["measured"]["unit"].as_str() else {
                        return Err(format!("record {} has no unit", e.record_id));
                    };
                    let Some(s) = converted(s, su, &e.unit) else {
                        return Err(format!("incompatible units {su} and {}", e.unit));
                    };
                    let converted_d = converted(dref.value, &dref.unit, &e.unit);
                    let d = converted_d.unwrap_or(0.0);
                    let red = r["resolve"]["reduction"].as_str();
                    let frame = r["resolve"]["frame"].as_str();
                    let mismatch = converted_d.is_none()
                        || e.reduction.as_deref().is_some_and(|x| Some(x) != red)
                        || dref.frame.as_deref().is_some_and(|x| Some(x) != frame)
                        || dref
                            .reduction
                            .as_deref()
                            .is_some_and(|x| Some(x) != e.reduction.as_deref());
                    let tau = e.tol_abs + e.tol_rel * d.abs();
                    let uref = if let Some(u) = e.u_ref {
                        Some(u)
                    } else if let Some(u) = dref.uncertainty {
                        converted_uncertainty(u, &dref.unit, &e.unit)
                    } else {
                        None
                    };
                    let all = [e.u_num, e.u_input, uref];
                    let complete = all.iter().all(Option::is_some);
                    let error = s - d;
                    if !tau.is_finite() || !error.is_finite() {
                        return Err("comparison arithmetic overflowed".into());
                    }
                    let verdict = if mismatch {
                        Judged::Inconclusive
                    } else if complete {
                        let u = e.k.unwrap_or(2.)
                            * all.into_iter().flatten().map(|x| x * x).sum::<f64>().sqrt();
                        if !u.is_finite() {
                            return Err("combined uncertainty overflowed".into());
                        }
                        combined_uncertainty = Some(u);
                        if error.abs() + u <= tau {
                            Judged::Pass
                        } else if error.abs() - u > tau {
                            Judged::Fail
                        } else {
                            Judged::Inconclusive
                        }
                    } else if error.abs() > tau {
                        Judged::Fail
                    } else {
                        Judged::Inconclusive
                    };
                    let mut missing = Vec::new();
                    if e.u_num.is_none() {
                        missing.push("u_num");
                    }
                    if e.u_input.is_none() {
                        missing.push("u_input");
                    }
                    if uref.is_none() {
                        missing.push("u_ref");
                    }
                    let reason = if mismatch {
                        Some("unit-reduction-or-frame-mismatch".into())
                    } else if complete && verdict == Judged::Inconclusive {
                        Some("inconclusive-uncertainty".into())
                    } else if !complete {
                        Some(format!(
                            "uncertainty not quantified: {}",
                            missing.join(", ")
                        ))
                    } else {
                        None
                    };
                    (
                        verdict,
                        if mismatch {
                            EvidenceClass::Unknown
                        } else if complete {
                            EvidenceClass::Measured
                        } else {
                            EvidenceClass::Estimated
                        },
                        reason,
                        s,
                        d,
                        tau,
                        Some(r),
                    )
                }
            }
        };
        has_fail |= verdict == Judged::Fail;
        has_inconclusive |= verdict == Judged::Inconclusive;
        let mut rec = Record::new(
            format!("compare:{}", e.record_id),
            "compare",
            env!("CARGO_PKG_VERSION"),
            verdict,
            ev,
        );
        rec.assumptions.push(if e.mode == "code_to_code" {
            "verification (code-to-code), not validation".into()
        } else {
            "validation against an independent measured reference".into()
        });
        let report_measurement = !matches!(
            reason.as_deref(),
            Some("missing-record")
                | Some("missing-reference-key")
                | Some("unit-reduction-or-frame-mismatch")
        );
        if let Some(reason) = reason.as_ref() {
            rec.assumptions.push(reason.clone());
            rec.resolve = json!({"reason":reason,"reference_key":e.reference_key,"mode":e.mode,"reference":reference_name,"reduction":e.reduction});
        } else {
            rec.resolve = json!({"reference_key":e.reference_key,"mode":e.mode,"reference":reference_name,"reduction":e.reduction,"frame":source_record.and_then(|r|r["resolve"]["frame"].as_str()),"signed_error":s-d,"tau":tau,"equation":"E = S - D; tau = tol_abs + tol_rel * |D|"});
        }
        if report_measurement {
            rec.resolve["signed_error"] = json!(s - d);
            rec.resolve["tau"] = json!(tau);
            rec.resolve["reference_value"] = json!(d);
            if let Some(u) = combined_uncertainty {
                rec.resolve["u_val"] = json!(u);
            }
        }
        if let Some(r) = source_record {
            let geoms = r["derived_from"]["geometry"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            rec.derived_from = DerivedFrom {
                geometry: geoms
                    .iter()
                    .map(|g| Geometry {
                        path: g["path"].as_str().unwrap_or("").into(),
                        sha256: g["sha256"].as_str().map(str::to_owned),
                        repaired: g["repaired"].as_bool().unwrap_or(false),
                    })
                    .collect(),
                solver: r["derived_from"]["solver"].as_str().map(str::to_owned),
                ..DerivedFrom::default()
            };
        }
        rec.derived_from.requirement_source = Some(Source {
            name: reference_name.into(),
            sha256: reference_sha.clone(),
        });
        if source_record.is_some() && report_measurement {
            rec.measured = Some(Measured {
                value: s - d,
                unit: e.unit.clone(),
                uncertainty: combined_uncertainty.map(|u| Interval {
                    lo: -u,
                    hi: u,
                    bound: Bound::Empirical,
                    basis: "k * sqrt(u_num^2 + u_input^2 + u_ref^2)".into(),
                }),
                limit: tau,
                sense: Sense::AtMost,
            });
        }
        if record::push(&rec, &mut generated).is_err() {
            has_inconclusive = true;
            if rec.verdict == Judged::Pass {
                rec.verdict = Judged::Inconclusive;
                rec.assumptions.push("missing-geometry-hash".into());
                record::push(&rec, &mut generated)?;
            }
        }
        if rec.verdict == Judged::Pass
            && generated
                .last()
                .is_some_and(|record| record["verdict"] == "INCONCLUSIVE")
        {
            has_inconclusive = true;
        }
    }
    let exit_code = if has_fail {
        3
    } else if has_missing {
        2
    } else if has_inconclusive {
        5
    } else {
        0
    };
    let verdict = match exit_code {
        0 => Checked::new(entries.len()).map_or(Verdict::Done, Verdict::Passed),
        2 => Verdict::Inconclusive("missing-comparison-data".into()),
        3 => Verdict::Fail,
        _ => Verdict::Inconclusive("inconclusive".into()),
    };
    Ok(ResultSet {
        records: generated,
        verdict,
        exit_code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry() -> Entry {
        Entry {
            record_id: "r".into(),
            reference_key: "d".into(),
            unit: "MPa".into(),
            tol_abs: 1.,
            tol_rel: 0.1,
            mode: "measured".into(),
            u_num: Some(0.),
            u_input: Some(0.),
            u_ref: Some(0.),
            k: Some(2.),
            reduction: Some("ip_vm_max".into()),
        }
    }
    fn source() -> Value {
        json!({"records":[{"id":"r","evidence_class":"MEASURED","measured":{"value":10.,"unit":"MPa"},"resolve":{"reduction":"ip_vm_max","frame":"global"},"derived_from":{"geometry":[{"path":"part.stl","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","repaired":false}]}}]})
    }
    fn refs(d: f64) -> HashMap<String, Reference> {
        HashMap::from([(
            "d".into(),
            Reference {
                value: d,
                unit: "MPa".into(),
                uncertainty: None,
                frame: Some("global".into()),
                reduction: None,
            },
        )])
    }
    #[test]
    fn uncertainty_interval_branches_and_signed_error_are_recorded() {
        let mut e = entry();
        e.tol_abs = 0.1;
        e.tol_rel = 0.0;
        assert_eq!(
            compare(
                &source(),
                &[e.clone()],
                &refs(10.),
                "ref",
                Some("f".repeat(64))
            )
            .unwrap()
            .exit_code,
            0
        );
        assert_eq!(
            compare(
                &source(),
                &[e.clone()],
                &refs(12.),
                "ref",
                Some("f".repeat(64))
            )
            .unwrap()
            .exit_code,
            3
        );
        e.u_num = Some(0.5);
        assert_eq!(
            compare(
                &source(),
                &[e.clone()],
                &refs(10.05),
                "ref",
                Some("f".repeat(64))
            )
            .unwrap()
            .exit_code,
            5
        );
        let out = compare(
            &source(),
            &[e.clone()],
            &refs(9.),
            "ref",
            Some("f".repeat(64)),
        )
        .unwrap();
        assert_eq!(out.records[0]["measured"]["value"], 1.);
        assert_eq!(out.records[0]["resolve"]["u_val"], 1.);
        assert_eq!(out.records[0]["measured"]["uncertainty"]["lo"], -1.);
        e.u_num = None;
        let out = compare(&source(), &[e], &refs(10.), "ref", Some("f".repeat(64))).unwrap();
        assert_eq!(out.records[0]["evidence_class"], "ESTIMATED");
        let source_sha = out.records[0]["derived_from"]["requirement_source"]["sha256"].as_str();
        assert!(source_sha.is_some_and(|sha| {
            sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        }));
    }
    #[test]
    fn tau_uses_abs_reference_including_zero() {
        let mut e = entry();
        e.tol_abs = 0.25;
        e.tol_rel = 0.5;
        e.u_num = Some(0.);
        e.u_input = Some(0.);
        e.u_ref = Some(0.);
        assert_eq!(
            compare(&source(), &[e.clone()], &refs(0.), "ref", None)
                .unwrap()
                .exit_code,
            3
        );
        e.tol_abs = 10.;
        assert_eq!(
            compare(&source(), &[e], &refs(0.), "ref", Some("f".repeat(64)))
                .unwrap()
                .exit_code,
            0
        );
    }

    #[test]
    fn incomplete_uncertainty_is_inconclusive_with_fail_precedence() {
        let mut e = entry();
        e.u_num = None;
        e.u_input = None;
        e.u_ref = None;
        e.tol_abs = 10.;
        let within = compare(
            &source(),
            &[e.clone()],
            &refs(0.),
            "ref",
            Some("f".repeat(64)),
        )
        .unwrap();
        assert_eq!(within.records[0]["verdict"], "INCONCLUSIVE");
        assert_eq!(within.exit_code, 5);

        e.tol_abs = 0.1;
        let outside = compare(&source(), &[e], &refs(0.), "ref", Some("f".repeat(64))).unwrap();
        assert_eq!(outside.records[0]["verdict"], "FAIL");
        assert_eq!(outside.verdict, Verdict::Fail);
        assert_eq!(outside.exit_code, 3);
    }

    #[test]
    fn compare_reports_the_number_of_judged_entries() {
        let mut second_entry = entry();
        second_entry.record_id = "r2".into();
        second_entry.reference_key = "d2".into();
        let mut second_record = source()["records"][0].clone();
        second_record["id"] = json!("r2");
        let source = json!({"records":[source()["records"][0].clone(), second_record]});
        let mut references = refs(10.);
        references.insert("d2".into(), refs(10.)["d"].clone());

        let result = compare(
            &source,
            &[entry(), second_entry],
            &references,
            "ref",
            Some("f".repeat(64)),
        )
        .unwrap();

        assert_eq!(result.verdict, Verdict::Passed(Checked::new(2).unwrap()));
    }
    #[test]
    fn csv_and_calculix_reject_duplicate_missing_and_overflow() {
        assert!(parse_csv("key,value,unit\na,1,MPa\na,2,MPa").is_err());
        assert!(parse_csv("key,value,unit\na,*,MPa").is_err());
        let dat = include_str!("../tests/fixtures/calculix_compare.dat");
        let parsed = parse_calculix_dat(dat).unwrap();
        assert_eq!(parsed["S:EALL:1:7:2:yz"].value, 6.);
        assert_eq!(parsed["S:EALL:1:7:2:xz"].value, 5.);
        assert_eq!(parsed["S:EALL:2:7:2:xx"].value, 11.);
        assert_eq!(parsed["S:EALL:1:7:2:xx"].value, 10.);
        assert_eq!(
            parsed.len(),
            14,
            "time blocks must remain separately selectable"
        );
        let duplicate = format!("{dat}{dat}");
        assert!(parse_calculix_dat(&duplicate).is_err());
        let overflow = dat.replace("1.000000E+01", "*************");
        assert!(parse_calculix_dat(&overflow).is_err());
    }
    #[test]
    fn calculix_dat_reads_nodal_totals_and_modal_frequency_and_rejects_negative_modes() {
        let mut nodal = format!("{:>10}", 3);
        for value in [1., 2., 3.] {
            nodal.push_str(&format!(" {:>13.6E}", value));
        }
        let mut total = String::from("      ");
        for value in [4., 5., 6.] {
            total.push_str(&format!(" {:>13.6E}", value));
        }
        let mode = format!(
            "{:>7}  {:>14.7E}  {:>14.7E}  {:>14.7E}  {:>14.7E}",
            1, 100., 10., 1., 0.
        );
        let dat = format!(
            "displacements (vx,vy,vz)\nfor set NALL and time 1.0\n\n{nodal}\n\ntotal force (fx,fy,fz)\n(fx,fy,fz)\n\n{total}\n\nE I G E N V A L U E   O U T P U T\nMODE NO  EIGENVALUE  FREQUENCY\n\n{mode}\n"
        );
        let parsed = parse_calculix_dat(&dat).unwrap_or_else(|error| panic!("{error}\n{dat:?}"));
        assert_eq!(parsed["U:NALL:1:3:x"].value, 1.);
        assert_eq!(parsed["RF_TOTAL:_:1:x"].value, 4.);
        assert!(
            (parsed["FREQ:MODE:1"].value - 100_f64.sqrt() / std::f64::consts::TAU).abs() < 1e-12
        );
        let negative = dat.replace(&format!("{:>14.7E}", 100.), &format!("{:>14.7E}", -100.));
        assert!(parse_calculix_dat(&negative).is_err());
    }
    #[test]
    fn unit_mismatch_is_usage_error() {
        let mut result = source();
        result["records"][0]["measured"]["unit"] = json!("kg");
        assert!(compare(&result, &[entry()], &refs(10.), "ref", None).is_err());
        let mut mismatched_reference = refs(10.);
        if let Some(reference) = mismatched_reference.get_mut("d") {
            reference.unit = "kg".into();
        }
        let out = compare(&source(), &[entry()], &mismatched_reference, "ref", None).unwrap();
        assert_eq!(out.exit_code, 5);
        assert_eq!(out.records[0]["verdict"], "INCONCLUSIVE");
    }
    #[test]
    fn csv_uncertainty_is_scaled_with_reference_units() {
        let mut result = source();
        result["records"][0]["measured"]["value"] = json!(0.001);
        result["records"][0]["measured"]["unit"] = json!("m");
        let mut e = entry();
        e.unit = "m".into();
        e.tol_abs = 0.004;
        e.tol_rel = 0.0;
        e.u_ref = None;
        let reference = HashMap::from([(
            "d".into(),
            Reference {
                value: 1.,
                unit: "mm".into(),
                uncertainty: Some(2.),
                frame: Some("global".into()),
                reduction: None,
            },
        )]);
        assert_eq!(
            compare(&result, &[e], &reference, "ref", Some("f".repeat(64)))
                .unwrap()
                .exit_code,
            0
        );
    }
    #[test]
    fn real_calculix_2_23_dat_is_parsed_with_reductions() {
        // Output of `ccx 2.23` for tests/fixtures/calculix_cube_real.inp: one C3D8 10 mm cube,
        // 1000 N axial on 100 mm2 -> szz 10 MPa, uz = 10 * 10 / 210000 = 4.7619e-4 mm.
        let refs =
            parse_calculix_dat(include_str!("../tests/fixtures/calculix_cube_real.dat")).unwrap();
        let v = |k: &str| {
            refs.get(k)
                .unwrap_or_else(|| panic!("missing {k}: {:?}", refs.keys().collect::<Vec<_>>()))
                .value
        };
        assert!((v("S:EALL:1:1:1:zz") - 10.).abs() < 1e-9);
        assert!((v("S:EALL:1:1:8:zz") - 10.).abs() < 1e-9);
        assert!((v("U:NALL:1:7:z") - 4.761905e-4).abs() < 1e-10);
        assert!((v("RF_TOTAL:FIX:1:z") + 1000.).abs() < 1e-9);
        assert!((v("FREQ:MODE:1") / 5.270663e4 - 1.).abs() < 1e-6);
        assert!((v("FREQ:MODE:3") / 7.207073e4 - 1.).abs() < 1e-6);
        let vm = &refs["S:EALL:1:ip_vm_max"];
        assert!((vm.value - 10.).abs() < 1e-9);
        assert_eq!(vm.reduction.as_deref(), Some("ip_vm_max"));
        let un = &refs["U:NALL:1:nodal_u_norm_max"];
        let expected = (2. * 1.428571e-4_f64.powi(2) + 4.761905e-4_f64.powi(2)).sqrt();
        assert!((un.value - expected).abs() < 1e-10);
        assert_eq!(un.reduction.as_deref(), Some("nodal_u_norm_max"));
        assert_eq!(
            refs["FREQ:MODE:2"].reduction.as_deref(),
            Some("modal_frequency_hz_by_mode")
        );
        assert_eq!(
            refs["RF_TOTAL:FIX:1:z"].reduction.as_deref(),
            Some("nodal_rf_vector_sum")
        );
        assert!(refs["S:EALL:1:1:1:zz"].reduction.is_none());
    }
    #[test]
    fn reference_reduction_must_match_the_entry() {
        let mut r = refs(10.);
        r.get_mut("d").unwrap().reduction = Some("nodal_u_norm_max".into());
        let out = compare(&source(), &[entry()], &r, "ref", Some("f".repeat(64))).unwrap();
        assert_eq!(out.records[0]["verdict"], "INCONCLUSIVE");
        assert_eq!(
            out.records[0]["resolve"]["reason"],
            "unit-reduction-or-frame-mismatch"
        );
    }
    #[test]
    fn a_failed_source_record_is_still_compared() {
        let mut result = source();
        result["records"][0]["verdict"] = json!("FAIL");
        let out = compare(&result, &[entry()], &refs(10.), "ref", Some("f".repeat(64))).unwrap();
        assert_eq!(out.records[0]["verdict"], "PASS");
    }
    #[test]
    fn parse_spec_rejects_reduction_tags_outside_the_v17_set() {
        let spec = r#"[{"record_id":"r","reference_key":"d","unit":"MPa","tol_abs":1,"tol_rel":0,"mode":"measured","reduction":"invented_max"}]"#;
        assert!(parse_spec(spec).is_err());
    }
    #[test]
    fn missing_record_and_reference_keys_are_inconclusive_exit_two() {
        let out = compare(&json!({"records": []}), &[entry()], &refs(1.), "ref", None).unwrap();
        assert_eq!(out.exit_code, 2);
        assert_eq!(out.records[0]["resolve"]["reason"], "missing-record");
        let out = compare(&source(), &[entry()], &HashMap::new(), "ref", None).unwrap();
        assert_eq!(out.exit_code, 2);
        assert_eq!(out.records[0]["resolve"]["reason"], "missing-reference-key");
    }
    #[test]
    fn missing_geometry_hash_downgrades_only_a_pass() {
        let mut result = source();
        result["records"][0]["derived_from"]["geometry"][0]["sha256"] = Value::Null;
        let out = compare(&result, &[entry()], &refs(10.), "ref", Some("f".repeat(64))).unwrap();
        assert_eq!(out.exit_code, 5);
        assert_eq!(out.records[0]["verdict"], "INCONCLUSIVE");
        let mut failing = source();
        failing["records"][0]["derived_from"]["geometry"][0]["sha256"] = Value::Null;
        let mut narrow = entry();
        narrow.tol_abs = 0.01;
        narrow.tol_rel = 0.0;
        let out = compare(&failing, &[narrow], &refs(12.), "ref", Some("f".repeat(64))).unwrap();
        assert_eq!(out.exit_code, 3, "a missing geometry hash cannot hide FAIL");
        assert_eq!(out.records[0]["verdict"], "FAIL");
        let failed = json!({"records":[{"id":"r","verdict":"FAIL","evidence_class":"MEASURED","derived_from":{"geometry":[{"path":"part.stl"}]}}]});
        // A failed source record is compared like any other; here the reference key is missing.
        let out = compare(&failed, &[entry()], &HashMap::new(), "ref", None).unwrap();
        assert_eq!(out.exit_code, 2);
    }

    #[test]
    fn missing_reference_hash_cannot_emit_pass_or_fail() {
        let mut e = entry();
        e.tol_abs = 1.0;
        e.tol_rel = 0.0;
        let out = compare(&source(), &[e], &refs(10.), "ref", None).unwrap();
        assert_eq!(out.exit_code, 5);
        assert_eq!(out.records[0]["verdict"], "INCONCLUSIVE");
        assert_eq!(
            out.records[0]["derived_from"]["requirement_source"]["sha256"],
            Value::Null
        );
    }
}
