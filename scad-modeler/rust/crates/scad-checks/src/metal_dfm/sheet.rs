use serde_json::Value;
use std::{fs, path::Path};

const HOLE_TO_BEND_T: f64 = 4.0;
const FLANGE_T: f64 = 4.0;
const EDGE_THIN_T: f64 = 0.914;
const EDGE_THIN_MM: f64 = 1.574;
const EDGE_MM: f64 = 3.175;
const RELIEF_W_T: f64 = 0.5;
const RELIEF_CLEAR_MM: f64 = 0.5;
const K_MAX: f64 = 0.5;

fn scalar(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|number| number.is_finite())
}

fn num(value: &Value, key: &str, default: Option<f64>) -> Result<f64, String> {
    let Some(value) = value.get(key) else {
        return default.ok_or_else(|| format!("{key} is required"));
    };
    let number = scalar(value).ok_or_else(|| format!("{key} is not a number"))?;
    if number <= 0.0 {
        return Err(format!("{key} must be > 0"));
    }
    Ok(number)
}

fn g(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let rendered = format!("{value:.12}");
    rendered
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

fn pair(out: &mut String, code: u8, value: impl std::fmt::Display) {
    out.push_str(&format!("{code}\n{value}\n"));
}

fn write_dxf(
    path: &Path,
    length: f64,
    width: f64,
    zones: &[(f64, f64)],
    holes: &[[f64; 3]],
) -> Result<(), String> {
    let mut text = String::new();
    pair(&mut text, 0, "SECTION");
    pair(&mut text, 2, "HEADER");
    pair(&mut text, 9, "$ACADVER");
    pair(&mut text, 1, "AC1009");
    pair(&mut text, 0, "ENDSEC");
    pair(&mut text, 0, "SECTION");
    pair(&mut text, 2, "ENTITIES");
    let mut line = |layer: &str, x0: f64, y0: f64, x1: f64, y1: f64| {
        pair(&mut text, 0, "LINE");
        pair(&mut text, 8, layer);
        pair(&mut text, 10, g(x0));
        pair(&mut text, 20, g(y0));
        pair(&mut text, 30, "0.0");
        pair(&mut text, 11, g(x1));
        pair(&mut text, 21, g(y1));
        pair(&mut text, 31, "0.0");
    };
    line("OUTLINE", 0.0, 0.0, length, 0.0);
    line("OUTLINE", length, 0.0, length, width);
    line("OUTLINE", length, width, 0.0, width);
    line("OUTLINE", 0.0, width, 0.0, 0.0);
    for (a, b) in zones {
        let x = (a + b) / 2.0;
        line("BEND", x, 0.0, x, width);
    }
    drop(line);
    for &[x, y, diameter] in holes {
        pair(&mut text, 0, "CIRCLE");
        pair(&mut text, 8, "OUTLINE");
        pair(&mut text, 10, g(x));
        pair(&mut text, 20, g(y));
        pair(&mut text, 30, "0.0");
        pair(&mut text, 40, g(diameter / 2.0));
    }
    pair(&mut text, 0, "ENDSEC");
    pair(&mut text, 0, "EOF");
    let parent = path
        .parent()
        .ok_or("DXF output path has no parent".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

pub(super) fn check(
    name: &str,
    spec: &Value,
    build: &Path,
) -> Result<(Vec<String>, Vec<String>), String> {
    let t = num(spec, "thickness_mm", None)?;
    let rmin = num(spec, "min_bend_radius_mm", None)?;
    let w = num(spec, "width_mm", None)?;
    let k = num(spec, "k_factor", None)?;
    if k > K_MAX {
        return Err(format!(
            "k_factor {} > {} (the neutral axis never passes mid-thickness)",
            g(k),
            g(K_MAX)
        ));
    }
    let nt = num(spec, "hole_to_bend_t", Some(HOLE_TO_BEND_T))?;
    let flats: Vec<f64> = spec
        .get("flats_mm")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|v| scalar(v).ok_or("flats_mm entry is not a number".to_owned()))
        .collect::<Result<_, _>>()?;
    let bends = match spec.get("bends") {
        Some(value) => value
            .as_array()
            .map(Vec::as_slice)
            .ok_or("bends must be a list")?,
        None => &[],
    };
    if flats.is_empty() || bends.len() != flats.len() - 1 {
        return Err(format!(
            "need flats_mm and len(bends) = len(flats) - 1 (got {} flats, {} bends)",
            flats.len(),
            bends.len()
        ));
    }
    let mut findings = Vec::new();
    for (i, f) in flats.iter().enumerate() {
        if *f < FLANGE_T * t - 1e-9 {
            findings.push(format!("flat {}: {f:.2} < {} t = {:.2} (minimum flange) -- Hint: lengthen the flange to >= {:.2}, or ask your fabricator for a special die", i + 1, g(FLANGE_T), FLANGE_T*t, FLANGE_T*t));
        }
    }
    let mut x = 0.0;
    let mut zones = Vec::new();
    for (i, (f, b)) in flats
        .iter()
        .zip(bends.iter().map(Some).chain(std::iter::once(None)))
        .enumerate()
    {
        x += f;
        let Some(b) = b else { break };
        let r = num(b, "radius_mm", None)?;
        let a = num(b, "angle_deg", None)?;
        if r < rmin - 1e-9 {
            findings.push(format!("bend {}: inside radius {r:.2} < min {} for {} t {} -- Hint: raise the bend radius to >= {}, or pick a softer temper / thinner sheet", i+1, g(rmin), spec.get("material").and_then(Value::as_str).unwrap_or("?"), g(t), g(rmin)));
        }
        let bl = num(b, "length_mm", Some(w))?;
        if bl < w - 1e-9 {
            if b.get("relief").is_none() || b["relief"].is_null() {
                findings.push(format!("bend {}: length {bl:.2} < width {} without a bend relief -- Hint: cut a relief at each end of the bend (width >= {:.2}, depth >= {:.2} from the bend line), or run the bend across the full width; it will tear at the bend ends", i+1, g(w), RELIEF_W_T*t, t+r+RELIEF_CLEAR_MM));
            } else {
                let rel = &b["relief"];
                let rw = num(rel, "width_mm", None)?;
                let rd = num(rel, "depth_mm", None)?;
                if rw < RELIEF_W_T * t - 1e-9 {
                    findings.push(format!("bend {}: relief width {rw:.2} < t / 2 = {:.2} -- Hint: widen the relief to >= {:.2}", i+1, RELIEF_W_T*t, RELIEF_W_T*t));
                }
                if rd < t + r + RELIEF_CLEAR_MM - 1e-9 {
                    findings.push(format!("bend {}: relief depth {rd:.2} < t + r + 0.5 = {:.2} -- Hint: cut the relief >= {:.2} deep from the bend line", i+1, t+r+RELIEF_CLEAR_MM, t+r+RELIEF_CLEAR_MM));
                }
            }
        }
        let ba = std::f64::consts::PI * a / 180.0 * (r + k * t);
        zones.push((x, x + ba));
        x += ba;
    }
    if !x.is_finite() {
        return Err("flat length is not finite".into());
    }
    let hole_entries = match spec.get("holes") {
        Some(value) => value
            .as_array()
            .map(Vec::as_slice)
            .ok_or("holes must be a list")?,
        None => &[],
    };
    let mut holes = Vec::new();
    for h in hole_entries {
        let hx = h
            .get("x_mm")
            .and_then(scalar)
            .ok_or("hole x_mm is required and must be finite")?;
        let hy = h
            .get("y_mm")
            .and_then(scalar)
            .ok_or("hole y_mm is required and must be finite")?;
        let d = num(h, "diameter_mm", None)?;
        holes.push([hx, hy, d]);
        if d < t - 1e-9 {
            findings.push(format!("hole at x {hx:.2}: d {d:.2} < thickness {} -- Hint: make the hole >= {} or drill it after cutting", g(t), g(t)));
        }
        if let Some((gap, bend)) = zones
            .iter()
            .enumerate()
            .map(|(i, (z0, z1))| ((z0 - (hx + d / 2.0)).max((hx - d / 2.0) - z1), i + 1))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            && gap < nt * t - 1e-9
        {
            findings.push(format!("hole at x {hx:.2} (d {d:.2}): {gap:.2} mm from bend {bend} < {} t = {:.2} -- Hint: move the hole away from the bend, or add a relief slot; it will deform when bent", g(nt), nt*t));
        }
        let edge = if t <= EDGE_THIN_T {
            EDGE_THIN_MM
        } else {
            EDGE_MM
        };
        let ge = hx.min(x - hx).min(hy).min(w - hy) - d / 2.0;
        if ge < edge - 1e-9 {
            findings.push(format!("hole at x {hx:.2} (d {d:.2}): {ge:.2} mm from the edge < {} for t {} -- Hint: move the hole >= {} mm (hole edge to blank edge) inside the blank; it will distort", g(edge), g(t), g(edge)));
        }
    }
    let dxf = build.join("dfm").join(format!("{name}_flat.dxf"));
    write_dxf(&dxf, x, w, &zones, &holes)?;
    Ok((
        vec![
            format!("t {}, K {}", g(t), g(k)),
            format!("flat length {x:.2} mm"),
            format!("DXF {}", dxf.display()),
        ],
        findings,
    ))
}
