use regex::Regex;
use scad_core::{Checked, Outcome, Verdict};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("no-lock", 2), ("relock", 2)],
};
/// 3: `$fn`/`$fa`/`$fs` come from the parser `check-dimensions` uses; `stackup.json` limits are locked.
const SCHEMA: i64 = 3;
const LOCK: &str = "limits.lock";
type Inventory = BTreeMap<String, (f64, String)>;

fn resolution_direction(field: &str) -> &'static str {
    if field == "fn" { "min" } else { "max" }
}

fn is_resolution_key(key: &str) -> bool {
    key.contains(".scad $")
        && (key.ends_with(" $fn") || key.ends_with(" $fa") || key.ends_with(" $fs"))
}

#[derive(Default)]
struct InventoryResult {
    /// `$fn`/`$fa`/`$fs` as the schema-2 parser saw them (column 0 of the file itself): used to judge
    /// a lock written before the shared parser.
    legacy: Inventory,
    limits: Inventory,
    questions: Vec<(String, f64, String)>,
}

fn rows<'a>(doc: &'a Value, key: &str) -> &'a [Value] {
    match doc {
        Value::Array(a) => a,
        Value::Object(o) => o
            .get(key)
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice),
        _ => &[],
    }
}

fn load(project: &Path, name: &str) -> Result<Option<Value>, String> {
    let path = project.join(name);
    if !path.is_file() {
        return Ok(None);
    }
    let data = fs::read_to_string(path).map_err(|e| format!("{name}: not valid JSON ({e})"))?;
    serde_json::from_str(&data)
        .map(Some)
        .map_err(|e| format!("{name}: not valid JSON ({e})"))
}

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object().and_then(|o| o.get(key))
}
fn get_str(v: &Value, key: &str) -> String {
    get(v, key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| "None".into())
}
fn num(v: &Value) -> Option<f64> {
    scad_core::num::finite(v, "").ok()
}
fn py_float(v: &Value) -> Option<f64> {
    match v {
        Value::Number(_) => num(v),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}
#[allow(clippy::cast_possible_truncation)]
fn py_g(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    let exponent = v.abs().log10().floor() as i32;
    if !(-4..6).contains(&exponent) {
        let s = format!("{v:.5e}");
        if let Some((mantissa, exp)) = s.split_once('e') {
            let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
            let power = exp.parse::<i32>().unwrap_or(0);
            return format!(
                "{mantissa}e{}{power:02}",
                if power >= 0 { "+" } else { "-" }
            );
        }
        s
    } else {
        let precision = (5 - exponent).max(0) as usize;
        format!("{v:.precision$}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

fn put(
    inv: &mut Inventory,
    questions: &mut Vec<(String, f64, String)>,
    key: String,
    value: Option<&Value>,
    default: Option<Value>,
    direction: &str,
    note: &str,
) {
    let val = value.or(default.as_ref());
    if let Some(mut v) = val.and_then(num) {
        // Duplicate JSON rows (same case name, same joint pair) keep the loosest value, so a
        // looser duplicate cannot hide behind the locked entry. `.scad` keys keep the last
        // assignment, as OpenSCAD itself does.
        if let Some((old, _)) = inv.get(&key).filter(|_| key.contains(".json ")) {
            v = if direction == "min" {
                v.min(*old)
            } else {
                v.max(*old)
            };
        }
        inv.insert(key.clone(), (v, direction.to_owned()));
        if !note.is_empty()
            && Regex::new(r"(?i)estimate|◇|PATIKRINTI|unverified|guess")
                .is_ok_and(|re| re.is_match(note))
        {
            questions.push((key, v, note.to_owned()));
        }
    }
}

fn python_json(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => python_string(s),
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(python_json).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(o) => {
            let mut keys: Vec<_> = o.keys().collect();
            keys.sort();
            format!(
                "{{{}}}",
                keys.into_iter()
                    .map(|k| format!("{}: {}", python_string(k), python_json(&o[k])))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }
}
fn python_string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) > 0x7e => {
                let x = c as u32;
                if x <= 0xffff {
                    out.push_str(&format!("\\u{x:04x}"));
                } else {
                    let z = x - 0x10000;
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        0xd800 + (z >> 10),
                        0xdc00 + (z & 0x3ff)
                    ));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn put_eq(inv: &mut Inventory, key: String, obj: Option<&Value>, default: Option<Value>) {
    if let Some(value) = obj.or(default.as_ref()).filter(|v| !v.is_null()) {
        let digest = Sha256::digest(python_json(value).as_bytes());
        let short = hex(&digest[..6]);
        let mut n = u64::from_str_radix(&short, 16).unwrap_or(0) as f64;
        // A duplicate key changes the fingerprint, so it never matches a lock taken without it.
        if let Some((old, _)) = inv.get(&key) {
            n = (n + old + 1.0) % 281_474_976_710_656.0;
        }
        inv.insert(key, (n, "eq".into()));
    }
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The limit keys a project's declarations produce (tests compare them with model IDs).
#[cfg(test)]
pub(crate) fn inventory_keys(project: &Path) -> Result<Vec<String>, String> {
    inventory(project).map(|result| result.limits.keys().cloned().collect())
}

/// `<project>/stackup.json` (check-stackup itself takes its path on the command line; only this file
/// is locked): per chain the gap limits, scrap rate and method, per link its tolerance band.
/// A link's `tol_mm` counts by its absolute value, as check-stackup uses it.
fn stackup_inventory(project: &Path, out: &mut InventoryResult) -> Result<(), String> {
    let stackup = load(project, "stackup.json")?.unwrap_or(Value::Null);
    let label = |v: &Value| {
        get(v, "name")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_owned()
    };
    for chain in rows(&stackup, "chains") {
        let key = format!("stackup.json chain[{}]", label(chain));
        let mut limit = |suffix: &str, value: Option<&Value>, default: Option<Value>, dir: &str| {
            put(
                &mut out.limits,
                &mut out.questions,
                format!("{key}.{suffix}"),
                value,
                default,
                dir,
                "",
            );
        };
        limit(
            "min_gap_mm",
            get(chain, "min_gap_mm"),
            Some(json!(0.0)),
            "min",
        );
        limit("max_gap_mm", get(chain, "max_gap_mm"), None, "max");
        limit("max_scrap_rate", get(chain, "max_scrap_rate"), None, "max");
        let method = get(chain, "method").filter(|v| !v.is_null());
        let rank = match method.map_or(Some("worst"), Value::as_str) {
            Some("worst") => Some(0.0),
            Some("rss") => Some(1.0),
            Some("monte_carlo") => Some(2.0),
            _ => None,
        };
        match rank {
            Some(r) => limit("method", Some(&json!(r)), None, "max"),
            // Unknown method: pinned, so any other value (even a valid one) is a mismatch.
            None => put_eq(&mut out.limits, format!("{key}.method"), method, None),
        }
        for link in rows(chain, "links") {
            let lk = format!("{key} link[{}]", label(link));
            if let Some(tol) = get(link, "tol_mm").and_then(num) {
                put(
                    &mut out.limits,
                    &mut out.questions,
                    format!("{lk}.tol_mm"),
                    Some(&json!(tol.abs())),
                    None,
                    "max",
                    "",
                );
            }
            if let Some([lo, hi]) = get(link, "dev_mm")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
            {
                for (suffix, v, dir) in [("dev_mm[lo]", lo, "min"), ("dev_mm[hi]", hi, "max")] {
                    put(
                        &mut out.limits,
                        &mut out.questions,
                        format!("{lk}.{suffix}"),
                        Some(v),
                        None,
                        dir,
                        "",
                    );
                }
            }
            put_eq(&mut out.limits, format!("{lk}.iso"), get(link, "iso"), None);
        }
    }
    Ok(())
}

fn inventory(project: &Path) -> Result<InventoryResult, String> {
    let mut out = InventoryResult::default();
    let b = load(project, "behavior.json")?.unwrap_or_else(|| json!({}));
    let mut spares = rows(&b, "spares")
        .iter()
        .filter_map(Value::as_str)
        .map(Value::from)
        .collect::<Vec<_>>();
    spares.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    spares.dedup();
    if !spares.is_empty() {
        put_eq(
            &mut out.limits,
            "behavior.json spares".into(),
            Some(&Value::Array(spares)),
            None,
        );
    }
    for j in rows(&b, "joints") {
        let k = format!(
            "behavior.json joints[{}|{}]",
            get_str(j, "a"),
            get_str(j, "b")
        );
        put(
            &mut out.limits,
            &mut out.questions,
            format!("{k}.max_gap"),
            get(j, "max_gap"),
            None,
            "max",
            get(j, "why").and_then(Value::as_str).unwrap_or(""),
        );
        put(
            &mut out.limits,
            &mut out.questions,
            format!("{k}.max_overlap_mm3"),
            get(j, "max_overlap_mm3"),
            Some(json!(0.01)),
            "max",
            get(j, "derivation").and_then(Value::as_str).unwrap_or(""),
        );
        let angle = get(j, "angle")
            .filter(|v| !v.is_null())
            .unwrap_or(&Value::Null);
        put(
            &mut out.limits,
            &mut out.questions,
            format!("{k}.angle.max_deg"),
            get(angle, "max_deg"),
            None,
            "max",
            get(angle, "source").and_then(Value::as_str).unwrap_or(""),
        );
    }
    let clearance = get(&b, "clearance")
        .filter(|v| !v.is_null())
        .unwrap_or(&Value::Null);
    if !b.is_null() && b.as_object().is_some_and(|o| !o.is_empty()) {
        put(
            &mut out.limits,
            &mut out.questions,
            "behavior.json clearance.default".into(),
            get(clearance, "default"),
            Some(json!(0.0)),
            "min",
            "",
        );
    }
    for p in rows(clearance, "pairs") {
        put(
            &mut out.limits,
            &mut out.questions,
            format!(
                "behavior.json clearance[{}|{}].min",
                get_str(p, "a"),
                get_str(p, "b")
            ),
            get(p, "min"),
            None,
            "min",
            get(p, "why").and_then(Value::as_str).unwrap_or(""),
        );
    }
    if let Some(g) = get(&b, "ground").filter(|v| !v.is_null()) {
        put(
            &mut out.limits,
            &mut out.questions,
            "behavior.json ground.tol".into(),
            get(g, "tol"),
            Some(json!(0.5)),
            "max",
            "",
        );
    }

    let loads = load(project, "loads.json")?.unwrap_or(Value::Null);
    for c in rows(&loads, "cases") {
        let k = crate::model::case_key("loads.json", c);
        let source = get(c, "source").and_then(Value::as_str).unwrap_or("");
        put(
            &mut out.limits,
            &mut out.questions,
            format!("{k}.safety"),
            get(c, "safety"),
            Some(json!(2.0)),
            "min",
            source,
        );
        put(
            &mut out.limits,
            &mut out.questions,
            format!("{k}.reach"),
            get(c, "reach"),
            Some(json!(30.0)),
            "max",
            source,
        );
        let defaults = [
            ("material", json!("PETG Basic")),
            ("print_up", json!([0, 0, 1])),
        ];
        for field in ["material", "print_up", "support", "at", "part"] {
            put_eq(
                &mut out.limits,
                format!("{k}.{field}"),
                get(c, field),
                defaults
                    .iter()
                    .find(|(f, _)| *f == field)
                    .map(|(_, v)| v.clone()),
            );
        }
        for (field, direction) in [
            ("force_N", "min"),
            ("engagement_mm", "max"),
            ("thread_d_mm", "max"),
            ("shear_mpa", "max"),
            ("interference_mm", "min"),
        ] {
            put(
                &mut out.limits,
                &mut out.questions,
                format!("{k}.{field}"),
                get(c, field),
                None,
                direction,
                source,
            );
        }
        for field in [
            "pitch_mm",
            "shaft_d_mm",
            "hub_od_mm",
            "hub_E_mpa",
            "hub_nu",
            "shaft_E_mpa",
            "shaft_nu",
        ] {
            put_eq(&mut out.limits, format!("{k}.{field}"), get(c, field), None);
        }
        if get(c, "type").and_then(Value::as_str) == Some("press_fit")
            || get(c, "interference_mm").is_some()
        {
            put_eq(
                &mut out.limits,
                format!("{k}.axis"),
                get(c, "axis"),
                Some(json!([0, 0, 1])),
            );
        }
        if let Some(force) = get(c, "force_N")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 3)
        {
            let components: Option<Vec<f64>> = force.iter().map(py_float).collect();
            if let Some(f) = components {
                let mag = f.iter().map(|x| x * x).sum::<f64>().sqrt();
                put(
                    &mut out.limits,
                    &mut out.questions,
                    format!("{k}.force_N"),
                    Some(&json!(mag)),
                    None,
                    "min",
                    source,
                );
                if mag > 0.0 {
                    let dir: Vec<Value> = f
                        .iter()
                        .map(|x| json!((((x / mag) * 1e6).round_ties_even() / 1e6) + 0.0))
                        .collect();
                    put_eq(
                        &mut out.limits,
                        format!("{k}.force_dir"),
                        Some(&Value::Array(dir)),
                        None,
                    );
                }
            }
        }
    }
    let joints = load(project, "joints.json")?.unwrap_or_else(|| json!({}));
    for m in rows(&joints, "motion") {
        let k = crate::model::motion_key(m);
        put(
            &mut out.limits,
            &mut out.questions,
            format!("{k}.min_clearance_mm"),
            get(m, "min_clearance_mm"),
            Some(json!(0.0)),
            "min",
            "",
        );
        put(
            &mut out.limits,
            &mut out.questions,
            format!("{k}.step_deg"),
            get(m, "step_deg"),
            Some(json!(2.0)),
            "max",
            "",
        );
        let range = get(m, "range_deg").and_then(Value::as_array);
        let range = range
            .filter(|a| a.len() == 2)
            .cloned()
            .unwrap_or_else(|| vec![json!(0.0), json!(360.0)]);
        if range.len() == 2
            && let (Some(a), Some(b)) = (num(&range[0]), num(&range[1]))
        {
            put(
                &mut out.limits,
                &mut out.questions,
                format!("{k}.range_deg[lo]"),
                Some(&json!(a.min(b))),
                None,
                "max",
                "",
            );
            put(
                &mut out.limits,
                &mut out.questions,
                format!("{k}.range_deg[hi]"),
                Some(&json!(a.max(b))),
                None,
                "min",
                "",
            );
        }
        let mut drivers = rows(m, "drivers")
            .iter()
            .map(python_json)
            .collect::<Vec<_>>();
        drivers.sort();
        let driver_values = drivers.into_iter().map(Value::String).collect::<Vec<_>>();
        put_eq(
            &mut out.limits,
            format!("{k}.drivers"),
            Some(&Value::Array(driver_values)),
            None,
        );
    }
    for c in rows(&joints, "contacts") {
        let mut pair = rows(c, "pair").iter().map(python_json).collect::<Vec<_>>();
        pair.sort();
        let pair_key = pair
            .iter()
            .map(|s| {
                serde_json::from_str::<Value>(s)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_else(|| s.clone())
            })
            .collect::<Vec<_>>()
            .join("|");
        out.limits.insert(
            format!("joints.json contact[{pair_key}]"),
            (1.0, "flag".into()),
        );
        if let Some(min) = get(c, "min_clearance_mm") {
            put(
                &mut out.limits,
                &mut out.questions,
                format!(
                    "{}.min_clearance_mm",
                    crate::model::contact_key(rows(c, "pair"))
                ),
                Some(min),
                None,
                "min",
                "",
            );
        }
        let range = get(c, "expected_interference_mm")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 2)
            .cloned()
            .unwrap_or_else(|| vec![json!(0.0), json!(0.0)]);
        let pk = crate::model::contact_key(rows(c, "pair"));
        for (idx, suffix, dir) in [(0, "lo", "min"), (1, "hi", "max")] {
            put(
                &mut out.limits,
                &mut out.questions,
                format!("{pk}.expected_interference_mm[{suffix}]"),
                range.get(idx),
                None,
                dir,
                get(c, "derivation").and_then(Value::as_str).unwrap_or(""),
            );
        }
        if let Some(coaxial) = get(c, "coaxial") {
            let key = crate::model::contact_key(rows(c, "pair"));
            for (field, direction) in [("angle_tol_deg", "max"), ("offset_tol_mm", "max")] {
                put(
                    &mut out.limits,
                    &mut out.questions,
                    format!("{key}.coaxial.{field}"),
                    get(coaxial, field),
                    None,
                    direction,
                    "",
                );
            }
            put_eq(
                &mut out.limits,
                format!("{key}.coaxial.axis"),
                get(coaxial, "axis"),
                None,
            );
        }
    }
    let attachments = load(project, "attachments.json")?.unwrap_or(Value::Null);
    for c in rows(&attachments, "attachments") {
        put(
            &mut out.limits,
            &mut out.questions,
            format!("attachments.json [{}].min_material_mm", get_str(c, "name")),
            get(c, "min_material_mm"),
            None,
            "min",
            "",
        );
    }
    stackup_inventory(project, &mut out)?;
    let bbox_re = Regex::new(r"(?m)^\s*//\s*EXPECTED_BBOX_TOL\s*:\s*(\[[^\]]*\]|[-0-9.eE]+)")
        .map_err(|e| e.to_string())?;
    let volume_re = Regex::new(r"(?m)^\s*//\s*EXPECTED_(VOLUME|MASS)_TOL\s*:\s*([0-9.]+)\s*%")
        .map_err(|e| e.to_string())?;
    let resolution_re =
        Regex::new(r"(?m)^\$(fn|fa|fs)\s*=\s*([0-9.eE+\-]+)\s*;").map_err(|e| e.to_string())?;
    let counts_re = Regex::new(r"(?m)^\s*//\s*(EXPECTED_BODIES|EXPECTED_CAVITIES)\s*:\s*([0-9]+)")
        .map_err(|e| e.to_string())?;
    let opt_out_re = Regex::new(r"(?m)^\s*//\s*(NO_JOINT|NO_RETENTION|NO_BBOX|NO_THROUGH_HOLES_CHECK|PREVIEW_FILE|LIBRARY_FILE|MARGIN_EXCLUDES_OK)\b(?:[ \t]*:[ \t]*(\S*))?").map_err(|e| e.to_string())?;
    for path in scad_files(project) {
        let bytes = fs::read(&path).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        let rel = path
            .strip_prefix(project)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.to_string_lossy().into_owned());
        for cap in bbox_re.captures_iter(&text) {
            let vals = if cap[1].starts_with('[') {
                serde_json::from_str::<Value>(&cap[1])
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default()
            } else {
                vec![json!(cap[1].parse::<f64>().unwrap_or(f64::NAN)); 3]
            };
            for (axis, v) in "xyz".chars().zip(vals) {
                put(
                    &mut out.limits,
                    &mut out.questions,
                    format!("{rel} EXPECTED_BBOX_TOL.{axis}"),
                    Some(&v),
                    None,
                    "max",
                    "",
                );
            }
        }
        for cap in volume_re.captures_iter(&text) {
            let quantity = &cap[1];
            let value = cap[2]
                .parse::<f64>()
                .map_err(|_| format!("{rel}: invalid EXPECTED_{quantity}_TOL"))?;
            put(
                &mut out.limits,
                &mut out.questions,
                format!("{rel} EXPECTED_{quantity}_TOL %"),
                Some(&json!(value)),
                None,
                "max",
                "",
            );
        }
        // What a schema-2 lock was written from: column 0 only, own file only (last wins).
        for cap in resolution_re.captures_iter(&text) {
            let field = &cap[1];
            if let Ok(value) = cap[2].parse::<f64>() {
                out.legacy.insert(
                    format!("{rel} ${field}"),
                    (value, resolution_direction(field).into()),
                );
            }
        }
        // The values `check-dimensions` uses: one shared parser, last assignment wins.
        let found = crate::dimensions::found_resolution_vars(&path);
        for field in ["fn", "fa", "fs"] {
            if let Some((_, value)) = found.iter().rfind(|(k, _)| k == field) {
                put(
                    &mut out.limits,
                    &mut out.questions,
                    format!("{rel} ${field}"),
                    Some(&json!(value)),
                    None,
                    resolution_direction(field),
                    "",
                );
            }
        }
        for cap in counts_re.captures_iter(&text) {
            let v = json!(cap[2].parse::<u64>().unwrap_or(0));
            put(
                &mut out.limits,
                &mut out.questions,
                format!("{rel} {}", &cap[1]),
                Some(&v),
                None,
                "max",
                "",
            );
        }
        for cap in opt_out_re.captures_iter(&text) {
            let name = &cap[1];
            let arg = if name == "MARGIN_EXCLUDES_OK" {
                cap.get(2).map_or("", |m| m.as_str())
            } else {
                ""
            };
            out.limits.insert(
                format!(
                    "{rel} {name}{}",
                    if arg.is_empty() {
                        String::new()
                    } else {
                        format!(":{arg}")
                    }
                ),
                (1.0, "flag".into()),
            );
        }
    }
    Ok(out)
}

fn scad_files(project: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in [project.join("parts"), project.to_path_buf()] {
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "scad")
                    && p.file_name()
                        .is_some_and(|n| !n.to_string_lossy().starts_with('.'))
                {
                    out.push(p)
                }
            }
        }
    }
    out.sort();
    out
}

fn default_for(key: &str, locked: &Inventory) -> Option<f64> {
    let re = |s: &str| Regex::new(s).ok();
    if re(r"^behavior\.json clearance\[.*\]\.min$").is_some_and(|x| x.is_match(key)) {
        return locked.get("behavior.json clearance.default").map(|x| x.0);
    }
    if re(r"^behavior\.json joints\[.*\]\.max_overlap_mm3$").is_some_and(|x| x.is_match(key)) {
        return Some(0.01);
    }
    if re(r"^joints\.json contacts\[.*\]\.expected_interference_mm\[(lo|hi)\]$")
        .is_some_and(|x| x.is_match(key))
    {
        return Some(0.0);
    }
    if key.ends_with(" EXPECTED_VOLUME_TOL %")
        || key.ends_with(" EXPECTED_MASS_TOL %")
        || key.ends_with(".scad $fn")
    {
        return Some(0.0);
    }
    if key.ends_with(".scad $fa") {
        return Some(12.0);
    }
    if key.ends_with(".scad $fs") {
        return Some(2.0);
    }
    if re(r"^joints\.json contacts\[.*\]\.min_clearance_mm$").is_some_and(|x| x.is_match(key)) {
        let vals = locked
            .iter()
            .filter(|(k, _)| {
                k.starts_with("joints.json motion[") && k.ends_with("].min_clearance_mm")
            })
            .map(|(_, v)| v.0)
            .collect::<Vec<_>>();
        return Some(vals.into_iter().reduce(f64::min).unwrap_or(0.0));
    }
    None
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}
fn value_display(v: f64, dir: &str) -> String {
    if dir == "eq" {
        "(value pinned; any change)".into()
    } else if dir == "flag" {
        format!("{} (present = looser)", py_g(v))
    } else {
        format!(
            "{} ({} = looser)",
            py_g(v),
            if dir == "max" { "bigger" } else { "smaller" }
        )
    }
}

#[allow(clippy::float_cmp)]
pub fn check(project: &Path, brief: bool) -> Outcome {
    let mut inv = match inventory(project) {
        Ok(v) => v,
        Err(e) => return usage(e),
    };
    let mut lines = Vec::new();
    for (k, v, note) in &inv.questions {
        lines.push(format!("OPEN QUESTION: {k} = {} rests on an estimate ({note}) -- ask the user or measure; the answer goes through check_limits.py approve, never through an edit",py_g(*v)));
    }
    let lock_path = project.join(LOCK);
    if !lock_path.is_file() {
        let was = fs::read(project.join("build/.validation_state.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| get(&v, "limits_locked").and_then(Value::as_bool))
            .unwrap_or(false);
        if was {
            lines.push(format!("FAIL limits: {LOCK} existed at the last validate --all and is gone -- restore it or re-approve with the user's words (check_limits.py approve --quote) -- Hint: restore {LOCK} from version control, or re-approve the limits with approve --quote"));
            return Outcome::new(Verdict::Fail, lines);
        }
        lines.push(format!("SKIP: {} limit(s) not locked: no {LOCK}. Show the user the limits (check_limits.py check lists them) and run approve --quote with their words.",inv.limits.len()));
        if !brief {
            for (k, (v, dir)) in &inv.limits {
                lines.push(format!("  {k} = {}", value_display(*v, dir)));
            }
        }
        return Outcome::new(Verdict::NotApplicable("no-lock".into()), lines);
    }
    let lock_data = match fs::read_to_string(&lock_path) {
        Ok(s) => s,
        Err(e) => return usage(format!("{LOCK}: unreadable ({e})")),
    };
    let lock: Value = match serde_json::from_str(&lock_data) {
        Ok(v) => v,
        Err(e) => return usage(format!("{LOCK}: unreadable ({e})")),
    };
    let Some(locked_obj) = get(&lock, "limits").and_then(Value::as_object) else {
        return usage(format!("{LOCK}: unreadable ('limits')"));
    };
    let quote = get(&lock, "quote").and_then(Value::as_str).unwrap_or("");
    let schema = get(&lock, "schema").and_then(Value::as_i64).unwrap_or(1);
    if schema < SCHEMA {
        lines.push(format!("OPEN QUESTION: {LOCK} was approved before schema {SCHEMA} (P27b): implicit defaults, motion step/range, drivers, contacts and force direction are NOT protected until the user re-approves (approve --quote)"));
    }
    let mut locked: Inventory = BTreeMap::new();
    for (k, val) in locked_obj {
        let Some(a) = val.as_array() else {
            return usage(format!("{LOCK}: unreadable (invalid limit entry for {k})"));
        };
        if a.len() != 2 {
            return usage(format!("{LOCK}: unreadable (invalid limit entry for {k})"));
        }
        // A NaN locked value compares false against every change, so a loosening would pass.
        let Some(v) = num(&a[0]) else {
            return usage(format!(
                "{LOCK}: unreadable (limit {k} must be a finite number)"
            ));
        };
        let dr = a[1].as_str().unwrap_or("").to_owned();
        locked.insert(k.clone(), (v, dr));
    }
    // A lock of an older schema was written from column-0 assignments of the file itself. A value
    // that parser saw is judged as before; a value only the shared parser sees (an indented or
    // included assignment) that is looser than the lock (or the default) cannot be judged: relock.
    let mut relock = Vec::new();
    if schema < SCHEMA {
        let current: Vec<(String, (f64, String))> = inv
            .limits
            .iter()
            .filter(|(k, _)| is_resolution_key(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (k, (v, dir)) in current {
            let seen = inv.legacy.get(&k).map(|l| l.0);
            if seen != Some(v)
                && let Some(base) = locked
                    .get(&k)
                    .map(|l| l.0)
                    .or_else(|| default_for(&k, &locked))
                && ((dir == "max" && v > base + 1e-9) || (dir == "min" && v < base - 1e-9))
            {
                relock.push(format!("{k}: {} is looser than {} but {LOCK} was written by an older parser that did not read this assignment -- approve the limits again (approve --quote) so it is locked", py_g(v), py_g(base)));
            }
            match seen {
                Some(old) => {
                    inv.limits.insert(k, (old, dir));
                }
                None => {
                    inv.limits.remove(&k);
                }
            }
        }
    }
    let mut bad = Vec::new();
    let mut tight = Vec::new();
    let mut checked = 0usize;
    for (k, (v0, dir)) in &locked {
        checked += 1;
        let Some((v, _)) = inv.limits.get(k) else {
            if dir == "eq" {
                bad.push(format!("{k}: removed (approved by \"{quote}\") -- Hint: put the declaration back in the source"));
            } else if dir != "flag" {
                bad.push(format!(
                    "{k}: removed (approved {} by \"{quote}\") -- Hint: put the limit back at {} or tighter",
                    py_g(*v0), py_g(*v0)
                ));
            }
            continue;
        };
        if dir == "eq" {
            if v != v0 {
                bad.push(format!("{k}: changed (approved by \"{quote}\") -- a different check, not the approved one -- Hint: restore the approved value in the source"));
            }
            continue;
        }
        if (dir == "max" && *v > *v0 + 1e-9) || (dir == "min" && *v < *v0 - 1e-9) {
            bad.push(format!(
                "{k}: {} -> {} (loosened; approved {} by \"{quote}\") -- Hint: restore {} or tighter, fix the geometry instead",
                py_g(*v0),
                py_g(*v),
                py_g(*v0),
                py_g(*v0)
            ));
        } else if v != v0 && dir != "flag" {
            tight.push(format!("{k}: {} -> {}", py_g(*v0), py_g(*v)));
        }
    }
    for (k, (v, dir)) in &inv.limits {
        if locked.contains_key(k) {
            continue;
        }
        if dir == "flag" || k == "behavior.json spares" {
            bad.push(format!(
                "{k}: new opt-out (loosened; not in the approved limits) -- Hint: remove the opt-out, or show the user and approve --quote"
            ));
        } else if let Some(base) = default_for(k, &locked) {
            checked += 1;
            if (dir == "max" && *v > base + 1e-9) || (dir == "min" && *v < base - 1e-9) {
                bad.push(format!("{k}: new limit {} looser than the approved default {} it overrides (approved by \"{quote}\") -- Hint: use the approved default or tighter, or re-approve with approve --quote",py_g(*v),py_g(base)));
            }
        }
    }
    for t in tight {
        lines.push(format!("NOTE: tightened {t}"));
    }
    for x in &bad {
        lines.push(format!("FAIL limits: {x}"));
    }
    for x in &relock {
        lines.push(format!("NOT CHECKED limits: {x}"));
    }
    let new = inv
        .limits
        .iter()
        .filter(|(k, v)| !locked.contains_key(*k) && v.1 != "flag")
        .count();
    lines.push(format!("LIMITS: {} locked, {} tightened, {new} new (unlocked), {} loosened/removed, {} open question(s)",locked.len(),lines.iter().filter(|l|l.starts_with("NOTE: tightened ")).count(),bad.len(),inv.questions.len()));
    if !bad.is_empty() {
        lines.push("Never edit a limit to pass a gate: fix the geometry, or show the user the change and re-approve with their words.".into());
        Outcome::new(Verdict::Fail, lines)
    } else if !relock.is_empty() {
        Outcome::new(Verdict::NotApplicable("relock".into()), lines)
    } else {
        let verdict = Checked::new(checked)
            .map_or_else(|| Verdict::NotApplicable("no-lock".into()), Verdict::Pass);
        Outcome::new(verdict, lines)
    }
}

pub fn approve(project: &Path, quote: &str) -> Outcome {
    if quote.trim().is_empty() {
        return usage(
            "approve needs --quote \"<the user's own words>\"; the stop hook checks it".into(),
        );
    }
    let inv = match inventory(project) {
        Ok(v) => v,
        Err(e) => return usage(e),
    };
    let mut limits = Map::new();
    for (k, (v, d)) in &inv.limits {
        limits.insert(k.clone(), json!([v, d]));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let when = utc_stamp(now);
    let data = json!({"schema":SCHEMA,"limits":limits,"quote":quote.trim(),"when":when});
    let path = project.join(format!("{LOCK}.tmp"));
    let encoded = serde_json::to_string_pretty(&data).unwrap_or_else(|_| "{}".into());
    if fs::write(&path, format!("{encoded}\n")).is_err()
        || fs::rename(&path, project.join(LOCK)).is_err()
    {
        let _ = fs::remove_file(path);
        return usage(format!("could not write {LOCK}"));
    }
    Outcome::new(
        Verdict::Done,
        vec![format!(
            "approved {} limit(s): \"{}\"",
            inv.limits.len(),
            quote.trim()
        )],
    )
}

fn utc_stamp(seconds: u64) -> String {
    let days = (seconds / 86400) as i64;
    let rem = seconds % 86400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 {
        z / 146097
    } else {
        (z - 146096) / 146097
    };
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    y += if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::{approve, check, inventory};
    use scad_core::Verdict;
    use std::fs;
    use std::path::{Path, PathBuf};

    struct TempProject(PathBuf);
    impl TempProject {
        fn new(label: &str) -> Self {
            let stamp = scad_core::unique_suffix();
            let path = std::env::temp_dir().join(format!(
                "scad-check-limits-{label}-{}-{stamp}",
                std::process::id()
            ));
            assert!(fs::create_dir_all(path.join("parts")).is_ok());
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn seeded(label: &str) -> TempProject {
        let p = TempProject::new(label);
        assert!(fs::write(p.path().join("behavior.json"), r#"{"joints":[{"a":"arm","b":"base","max_gap":0.3,"why":"measured"}],"clearance":{"default":0.0},"ground":{"tol":0.5}}"#).is_ok());
        assert!(
            fs::write(
                p.path().join("loads.json"),
                r#"{"cases":[{"name":"load","force_N":[0,0,-10],"source":"estimate: verify"}]}"#
            )
            .is_ok()
        );
        assert!(fs::write(p.path().join("joints.json"), r#"{"motion":[{"id":"swing","range_deg":[0,90],"step_deg":2,"drivers":[]}],"contacts":[{"pair":["arm","base"]}]}"#).is_ok());
        assert!(
            fs::write(
                p.path().join("parts/a.scad"),
                "// EXPECTED_BBOX_TOL: 0.01\n// NO_JOINT: single\n"
            )
            .is_ok()
        );
        p
    }

    #[test]
    fn missing_lock_is_a_listed_skip_unless_previously_locked() {
        let p = seeded("skip");
        let o = check(p.path(), false);
        assert_eq!(o.verdict, Verdict::NotApplicable("no-lock".into()));
        assert!(o.lines.iter().any(|line| line.starts_with("SKIP: ")));
        assert!(
            o.lines
                .iter()
                .any(|line| line.contains("EXPECTED_BBOX_TOL.x"))
        );
        assert!(fs::create_dir_all(p.path().join("build")).is_ok());
        assert!(
            fs::write(
                p.path().join("build/.validation_state.json"),
                r#"{"limits_locked":true}"#
            )
            .is_ok()
        );
        let o = check(p.path(), true);
        assert_eq!(o.verdict, Verdict::Fail);
        assert!(o.lines.iter().any(|line| line.contains("is gone")));
    }

    #[test]
    fn approval_creates_lock_and_check_detects_a_loosened_limit() {
        let p = seeded("approve");
        let approved = approve(p.path(), "user approved");
        assert_eq!(approved.verdict, Verdict::Done);
        assert!(p.path().join("limits.lock").is_file());
        let clean = check(p.path(), false);
        let expected = inventory(p.path()).map_or(0, |inventory| inventory.limits.len());
        assert!(
            matches!(clean.verdict, Verdict::Pass(count) if count.get() == expected && expected >= 2)
        );
        let path = p.path().join("behavior.json");
        let edited = fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("0.3", "0.8");
        assert!(fs::write(path, edited).is_ok());
        let failed = check(p.path(), false);
        assert_eq!(failed.verdict, Verdict::Fail);
        assert!(
            failed
                .lines
                .iter()
                .any(|line| line.contains("loosened") && line.contains("max_gap"))
        );
    }

    #[test]
    fn loosening_a_coaxial_tolerance_fails_the_protected_limits_gate() {
        let p = seeded("coaxial");
        let joints = p.path().join("joints.json");
        fs::write(&joints, r#"{"contacts":[{"pair":["bore","pin"],"coaxial":{"axis":[0,0,1],"angle_tol_deg":0.5,"offset_tol_mm":0.1}}]}"#).unwrap();
        assert_eq!(
            approve(p.path(), "user approved coaxial limits").verdict,
            Verdict::Done
        );
        let edited = fs::read_to_string(&joints).unwrap().replace("0.1", "0.8");
        fs::write(joints, edited).unwrap();
        let result = check(p.path(), false);
        assert_eq!(result.verdict, Verdict::Fail);
        assert!(
            result
                .lines
                .iter()
                .any(|line| line.contains("coaxial.offset_tol_mm") && line.contains("loosened")),
            "{result:?}"
        );
    }

    // H4 (bundle A): dropping an approved opt-out tightens the checks; it is not a removal.
    #[test]
    fn removing_an_approved_opt_out_passes() {
        let p = seeded("optoutgone");
        assert_eq!(approve(p.path(), "user approved").verdict, Verdict::Done);
        assert!(
            fs::write(
                p.path().join("parts/a.scad"),
                "// EXPECTED_BBOX_TOL: 0.01\n"
            )
            .is_ok()
        );
        let o = check(p.path(), false);
        assert!(o.verdict.is_pass());
    }

    // H4 (bundle A): limits read from .scad text: a coarser $fs or $fn, a changed
    // MARGIN_EXCLUDES_OK argument and a new volume or mass tolerance each fail.
    #[test]
    fn scad_declared_limits_fail_when_loosened() {
        let base = "// EXPECTED_BBOX_TOL: 0.01\n// NO_JOINT: single\n// MARGIN_EXCLUDES_OK: wall\n$fn = 64;\n$fs = 0.5;\n";
        for (edit, key) in [
            (("$fs = 0.5;", "$fs = 2;"), "$fs"),
            (("$fn = 64;", "$fn = 16;"), "$fn"),
            (
                ("MARGIN_EXCLUDES_OK: wall", "MARGIN_EXCLUDES_OK: rib"),
                "MARGIN_EXCLUDES_OK:rib",
            ),
            (
                ("// NO_JOINT", "// EXPECTED_VOLUME_TOL: 5 %\n// NO_JOINT"),
                "EXPECTED_VOLUME_TOL",
            ),
            (
                ("// NO_JOINT", "// EXPECTED_MASS_TOL: 5 %\n// NO_JOINT"),
                "EXPECTED_MASS_TOL",
            ),
        ] {
            let p = seeded("scadlimits");
            assert!(fs::write(p.path().join("parts/a.scad"), base).is_ok());
            assert_eq!(approve(p.path(), "user approved").verdict, Verdict::Done);
            assert!(fs::write(p.path().join("parts/a.scad"), base.replace(edit.0, edit.1)).is_ok());
            let o = check(p.path(), false);
            assert_eq!(o.verdict, Verdict::Fail, "{key}: {:?}", o.lines);
            assert!(
                o.lines
                    .iter()
                    .any(|l| l.starts_with("FAIL") && l.contains(key)),
                "{key}: {:?}",
                o.lines
            );
        }
    }

    // H4 (bundle A): a press fit's axis is pinned whether it is named by type or by
    // interference_mm; turning it is a different check.
    #[test]
    fn press_fit_axis_is_locked_for_a_typed_case() {
        let p = seeded("pressaxis");
        let loads = |axis: &str| {
            fs::write(p.path().join("loads.json"), format!(r#"{{"cases":[{{"name":"fit","type":"press_fit","axis":{axis},"force_N":[0,0,-10]}}]}}"#)).is_ok()
        };
        assert!(loads("[0,0,1]"));
        assert_eq!(approve(p.path(), "user approved").verdict, Verdict::Done);
        assert!(loads("[1,0,0]"));
        let o = check(p.path(), false);
        assert_eq!(o.verdict, Verdict::Fail, "{:?}", o.lines);
        assert!(o.lines.iter().any(|l| l.contains(".axis")), "{:?}", o.lines);
    }

    // H4 (bundle A): writing out the implicit default is no change; changing it is.
    #[test]
    fn explicit_load_case_default_matches_the_implicit_one() {
        let p = seeded("explicitdefault");
        assert_eq!(approve(p.path(), "user approved").verdict, Verdict::Done);
        let loads = |extra: &str| {
            fs::write(p.path().join("loads.json"), format!(r#"{{"cases":[{{"name":"load","force_N":[0,0,-10],"source":"estimate: verify"{extra}}}]}}"#)).is_ok()
        };
        assert!(loads(r#","material":"PETG Basic","print_up":[0,0,1]"#));
        let o = check(p.path(), false);
        assert!(o.verdict.is_pass());
        assert!(loads(r#","print_up":[1,0,0]"#));
        let o = check(p.path(), false);
        assert_eq!(o.verdict, Verdict::Fail, "{:?}", o.lines);
    }

    // H4 (bundle A): `default_for` returning None, or the comparison against it flipped, let a
    // new, unlocked limit looser than the approved default pass.
    #[test]
    fn new_limit_looser_than_its_approved_default_fails_and_a_tighter_one_passes() {
        let p = seeded("newdefault");
        assert_eq!(approve(p.path(), "user approved").verdict, Verdict::Done);
        let baseline = check(p.path(), false);
        let baseline_count = match baseline.verdict {
            Verdict::Pass(count) => count.get(),
            other => panic!("expected a counted baseline, got {other:?}"),
        };
        let behavior = |overlap: f64| {
            fs::write(p.path().join("behavior.json"), format!(r#"{{"joints":[{{"a":"arm","b":"base","max_gap":0.3,"why":"measured"}},{{"a":"arm","b":"lid","max_gap":0.3,"max_overlap_mm3":{overlap},"why":"pressed"}}],"clearance":{{"default":0.0}},"ground":{{"tol":0.5}}}}"#)).is_ok()
        };
        // A new joint's overlap allowance above the 0.01 mm3 default fails; at or below it passes.
        assert!(behavior(0.5));
        let o = check(p.path(), false);
        assert_eq!(o.verdict, Verdict::Fail, "{:?}", o.lines);
        assert!(
            o.lines
                .iter()
                .any(|l| l.contains("max_overlap_mm3")
                    && l.contains("looser than the approved default")),
            "{:?}",
            o.lines
        );
        assert!(behavior(0.01));
        let o = check(p.path(), false);
        assert!(matches!(o.verdict, Verdict::Pass(count) if count.get() == baseline_count + 1));
    }

    #[test]
    fn new_max_limit_above_its_approved_default_fails_with_tolerance() {
        let p = seeded("max-default-tolerance");
        assert_eq!(approve(p.path(), "user approved").verdict, Verdict::Done);
        let behavior = |overlap: f64| {
            fs::write(p.path().join("behavior.json"), format!(r#"{{"joints":[{{"a":"arm","b":"base","max_gap":0.3,"why":"measured"}},{{"a":"arm","b":"lid","max_gap":0.3,"max_overlap_mm3":{overlap},"why":"pressed"}}],"clearance":{{"default":0.0}},"ground":{{"tol":0.5}}}}"#)).is_ok()
        };
        for value in [0.01, 0.01 - 0.9e-9, 0.01 - 1.1e-9] {
            assert!(behavior(value));
            assert!(check(p.path(), false).verdict.is_pass(), "{value}");
        }
        for value in [0.01 + 0.9e-9, 0.01 + 1.1e-9, 0.5] {
            assert!(behavior(value));
            let outcome = check(p.path(), false);
            if value <= 0.01 + 1e-9 {
                assert!(outcome.verdict.is_pass(), "{value}: {:?}", outcome.lines);
            } else {
                assert_eq!(
                    outcome.verdict,
                    Verdict::Fail,
                    "{value}: {:?}",
                    outcome.lines
                );
            }
        }
    }

    #[test]
    fn new_default_limits_use_directional_one_nanometer_tolerance() {
        let p = seeded("default-tolerance");
        fs::write(
            p.path().join("joints.json"),
            r#"{"motion":[{"id":"swing","range_deg":[0,90],"step_deg":2,"min_clearance_mm":1.0,"drivers":[]}],"contacts":[{"pair":["arm","base"]},{"pair":["arm","lid"]}]}"#,
        ).unwrap();
        assert_eq!(approve(p.path(), "approved").verdict, Verdict::Done);
        let contact = |clearance: f64| {
            let joints = serde_json::json!({"motion":[{"id":"swing","range_deg":[0,90],"step_deg":2,"min_clearance_mm":1.0,"drivers":[]}],"contacts":[{"pair":["arm","base"]},{"pair":["arm","lid"],"min_clearance_mm":clearance}]});
            fs::write(
                p.path().join("joints.json"),
                serde_json::to_vec(&joints).unwrap(),
            )
            .unwrap();
        };
        // A newly introduced minimum clearance is looser when it falls below the approved default.
        contact(1.0 - 1.1e-9);
        assert_eq!(check(p.path(), false).verdict, Verdict::Fail);
        contact(1.0 - 0.9e-9);
        assert!(check(p.path(), false).verdict.is_pass());
        contact(1.0 + 0.9e-9);
        assert!(check(p.path(), false).verdict.is_pass());
        contact(1.0 + 1.1e-9);
        assert!(check(p.path(), false).verdict.is_pass());
    }

    #[test]
    fn looser_duplicate_row_cannot_hide_behind_the_locked_one() {
        let p = seeded("dup");
        assert_eq!(approve(p.path(), "user approved").verdict, Verdict::Done);
        // Same joint pair twice: the looser 5.0 first, the approved 0.3 last.
        assert!(fs::write(p.path().join("behavior.json"), r#"{"joints":[{"a":"arm","b":"base","max_gap":5.0},{"a":"arm","b":"base","max_gap":0.3,"why":"measured"}],"clearance":{"default":0.0},"ground":{"tol":0.5}}"#).is_ok());
        let o = check(p.path(), false);
        assert_eq!(o.verdict, Verdict::Fail, "{:?}", o.lines);
        assert!(o.lines.iter().any(|l| l.contains("max_gap")));
    }

    #[test]
    fn newly_exempted_spare_requires_approval() {
        let project = TempProject::new("spares");
        let file = project.path().join("behavior.json");
        fs::write(&file, r#"{"bodies":{}}"#).unwrap();
        assert_eq!(
            approve(project.path(), "approved parts").verdict,
            Verdict::Done
        );
        fs::write(&file, r#"{"bodies":{},"spares":["shaft"]}"#).unwrap();
        assert_eq!(check(project.path(), false).verdict, Verdict::Fail);
        assert_eq!(
            approve(project.path(), "approved spare shaft").verdict,
            Verdict::Done
        );
        assert!(check(project.path(), false).verdict.is_pass());
        fs::write(&file, r#"{"bodies":{},"spares":["other_shaft"]}"#).unwrap();
        assert_eq!(check(project.path(), false).verdict, Verdict::Fail);
    }

    #[test]
    fn implicit_joint_overlap_limit_is_locked() {
        let p = seeded("overlap-lock");
        let path = p.path().join("behavior.json");
        assert!(
            fs::write(
                &path,
                r#"{"joints":[{"a":"arm","b":"base","max_gap":0.3,"why":"pin"}]}"#
            )
            .is_ok()
        );
        assert_eq!(
            approve(p.path(), "approved default joint overlap").verdict,
            Verdict::Done
        );
        let edited = r#"{"joints":[{"a":"arm","b":"base","max_gap":0.3,"max_overlap_mm3":20,"derivation":"press fit"}]}"#;
        assert!(fs::write(&path, edited).is_ok());
        let outcome = check(p.path(), false);
        assert_eq!(outcome.verdict, Verdict::Fail);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("loosened") && line.contains("max_overlap_mm3"))
        );
    }

    #[test]
    fn malformed_declaration_json_is_a_usage_error() {
        let p = TempProject::new("bad-json");
        assert!(fs::write(p.path().join("loads.json"), "{").is_ok());
        let o = check(p.path(), false);
        assert_eq!(
            o.verdict,
            Verdict::Usage(
                o.stderr_lines
                    .first()
                    .cloned()
                    .unwrap_or_default()
                    .trim_start_matches("ERROR: ")
                    .to_owned()
            )
        );
        assert!(
            o.stderr_lines
                .first()
                .is_some_and(|line| line.starts_with("ERROR: loads.json: not valid JSON"))
        );
    }
}
