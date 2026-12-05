//! Analytic fatigue, bolted-joint and weld checks from metal_loads.json.
use scad_core::{Outcome, Verdict};
use serde_json::Value;
use std::{fs, path::Path};
pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[("no-metal-loads", 2), ("empty-metal-loads", 2)],
};
const SURFACE: &[(&str, f64, f64)] = &[
    ("ground", 1.58, -0.085),
    ("machined", 4.51, -0.265),
    ("cold-drawn", 4.51, -0.265),
    ("hot-rolled", 57.7, -0.718),
    ("as-forged", 272.0, -0.995),
];
const BOLTS: &[(&str, f64, f64, f64, f64)] = &[
    ("8.8", 600., 830., 16., 36.),
    ("9.8", 650., 900., 1.6, 16.),
    ("10.9", 830., 1040., 5., 20.),
    ("12.9", 970., 1220., 1.6, 36.),
];
const KE: &[(f64, f64)] = &[
    (50., 1.),
    (90., 0.897),
    (95., 0.868),
    (99., 0.814),
    (99.9, 0.753),
    (99.99, 0.702),
];
const KSI: f64 = 6.894757;
fn usage(msg: impl Into<String>) -> Outcome {
    let m = msg.into();
    Outcome::new(Verdict::Usage(m.clone()), vec![]).with_stderr(vec![format!("ERROR: {m}")])
}
fn g(x: f64) -> String {
    precision_g(x, 6)
}

fn precision_g(x: f64, precision: i32) -> String {
    if !x.is_finite() || x == 0.0 {
        return x.to_string();
    }
    let decimals = (precision - 1) as usize;
    let scientific = format!("{x:.decimals$e}");
    let (mantissa, exp) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent = exp.parse::<i32>().unwrap_or(0);
    let trim = |value: &str| {
        if value.contains('.') {
            value.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            value.to_owned()
        }
    };
    if exponent < -4 || exponent >= precision {
        let sign = if exponent >= 0 { '+' } else { '-' };
        return format!("{}e{sign}{:02}", trim(mantissa), exponent.unsigned_abs());
    }
    let places = (precision - 1 - exponent) as usize;
    trim(&format!("{x:.places$}"))
}

fn nm(c: &Value) -> &str {
    c.get("name").and_then(Value::as_str).unwrap_or("?")
}
fn sv<'a>(c: &'a Value, k: &str, d: &'a str) -> &'a str {
    c.get(k).and_then(Value::as_str).unwrap_or(d)
}
fn num(c: &Value, k: &str, pos: bool) -> Result<f64, String> {
    let n = nm(c);
    let v = c
        .get(k)
        .ok_or_else(|| format!("case {n}: missing {k} (no default: take it from the datasheet)"))?;
    let x = v
        .as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .ok_or_else(|| {
            format!("case {n}: bad or missing field (could not convert string to float)")
        })?;
    // "nan"/"inf" parse as floats, and NaN fails every `<` limit check, so stop them here.
    if !x.is_finite() {
        return Err(format!("case {n}: {k} must be a finite number"));
    }
    if pos && x <= 0.0 {
        return Err(format!("case {n}: {k} must be > 0"));
    }
    Ok(x)
}
#[allow(clippy::float_cmp)]
fn kf(c: &Value, tk: &str, qk: &str) -> Result<f64, String> {
    let kt = num(c, tk, true)?;
    Ok(if kt == 1.0 {
        1.0
    } else {
        1.0 + num(c, qk, true)? * (kt - 1.0)
    })
}
#[allow(clippy::float_cmp)]
fn fatigue(c: &Value) -> Result<(String, Vec<String>), String> {
    let n = nm(c);
    let mat = sv(c, "material", "None");
    if mat != "steel" && mat != "aluminium" {
        return Err(format!("case {n}: material '{mat}' (steel or aluminium)"));
    }
    let sut = num(c, "Sut_mpa", true)?;
    let sy = num(c, "Sy_mpa", true)?;
    let safety = num(c, "safety", true)?;
    let (se0, src) = if mat == "aluminium" || c.get("Sf_mpa").is_some() {
        let sf = num(c, "Sf_mpa", true)?;
        let cyc = num(c, "cycles", true)?;
        (sf, format!("Sf {} at {} cycles", g(sf), g(cyc)))
    } else {
        let x = if sut <= 1400. { sut * 0.5 } else { 700. };
        (x, format!("Se' {x:.1}"))
    };
    let surface = sv(c, "surface", "None");
    let(a,b)=SURFACE.iter().find(|(s,_,_)|*s==surface).map(|(_,a,b)|(*a,*b)).ok_or_else(||format!("case {n}: surface '{surface}' (one of ground, machined, cold-drawn, hot-rolled, as-forged)"))?;
    let load = sv(c, "loading", "None");
    let kc = match load {
        "bending" => 1.,
        "axial" => 0.85,
        "torsion" => 0.59,
        _ => {
            return Err(format!(
                "case {n}: loading '{load}' (one of bending, axial, torsion)"
            ));
        }
    };
    let ka = a * sut.powf(b);
    let kb = if load == "axial" {
        1.
    } else {
        let d = num(c, "d_mm", true)?;
        if !(2.79..=254.).contains(&d) {
            return Err(format!(
                "case {n}: d_mm {} outside the size-factor range 2.79..254 mm",
                g(d)
            ));
        }
        if d <= 51. {
            1.24 * d.powf(-0.107)
        } else {
            1.51 * d.powf(-0.157)
        }
    };
    let kd = c.get("kd").and_then(Value::as_f64).unwrap_or(1.);
    let rel = c
        .get("reliability")
        .and_then(Value::as_f64)
        .ok_or_else(|| {
            format!("case {n}: reliability None (one of 50, 90, 95, 99, 99.9, 99.99)")
        })?;
    let ke = KE
        .iter()
        .find(|(r, _)| *r == rel)
        .map(|(_, v)| *v)
        .ok_or_else(|| {
            format!(
                "case {n}: reliability {} (one of 50, 90, 95, 99, 99.9, 99.99)",
                g(rel)
            )
        })?;
    let se = ka * kb * kc * kd * ke * se0;
    let k = kf(c, "kt", "q")?;
    let ta = c.get("tau_a_mpa").and_then(Value::as_f64).unwrap_or(0.);
    let tm = c.get("tau_m_mpa").and_then(Value::as_f64).unwrap_or(0.);
    let ks = if ta != 0. || tm != 0. {
        kf(c, "kts", "qs")?
    } else {
        1.
    };
    let siga = num(c, "sigma_a_mpa", false)?;
    let sigm = num(c, "sigma_m_mpa", false)?;
    let sa = (k * siga).hypot(3f64.sqrt() * ks * ta);
    let sm = (k * sigm)
        .hypot(3f64.sqrt() * ks * tm)
        .copysign(if sigm == 0. { 1. } else { sigm });
    if sa <= 0. {
        return Err(format!(
            "case {n}: no alternating stress (sigma_a_mpa / tau_a_mpa): not a fatigue case"
        ));
    }
    let s = sm.max(0.);
    let good = 1. / (sa / se + s / sut);
    let ger = if s != 0. {
        0.5 * (sut / s).powi(2)
            * (sa / se)
            * (-1. + (1. + (2. * s * se / (sut * sa)).powi(2)).sqrt())
    } else {
        se / sa
    };
    let asme = 1. / (sa / se).hypot(s / sy);
    let ny = sy / (sa + sm.abs());
    let crit = sv(c, "criterion", "None");
    let chosen = match crit {
        "goodman" => good,
        "gerber" => ger,
        "asme" => asme,
        _ => {
            return Err(format!(
                "case {n}: criterion '{crit}' (goodman, gerber or asme)"
            ));
        }
    };
    let mut out = vec![];
    if chosen < safety {
        out.push(format!("n {crit} {chosen:.2} < safety {} -- Hint: larger section or radius (lower Kt), better surface finish, or lower the alternating load",g(safety)))
    }
    if ny < safety {
        out.push(format!("n yield {ny:.2} < safety {} (first cycle yields) -- Hint: larger section or a stronger material",g(safety)))
    }
    let head = format!(
        "fatigue {n} ({mat}, {crit}): Se {se:.1} MPa ({src}, ka {ka:.3}, kb {}, kc {}, kd {}, ke {}), Kf {k:.3}, sigma_a {sa:.1}, sigma_m {sm:.1} MPa; n goodman {good:.2}, gerber {ger:.2}, asme {asme:.2}, yield {ny:.2} (safety {})",
        precision_g(kb, 3),
        g(kc),
        g(kd),
        g(ke),
        g(safety)
    );
    Ok((head, out))
}
fn bolted(c: &Value) -> Result<(String, Vec<String>), String> {
    let n = nm(c);
    let d = num(c, "d_mm", true)?;
    let p = num(c, "pitch_mm", true)?;
    let sf = num(c, "safety", true)?;
    let cls = c.get("property_class").and_then(Value::as_str);
    let (sp, sut) = if let Some(cl) = cls {
        let b = BOLTS
            .iter()
            .find(|(k, _, _, _, _)| *k == cl)
            .ok_or_else(|| {
                format!("case {n}: property_class '{cl}' (one of 8.8, 9.8, 10.9, 12.9)")
            })?;
        if !(b.3..=b.4).contains(&d) {
            return Err(format!(
                "case {n}: class {cl} is tabulated for M{}-M{} only, not M{}: give Sp_mpa and Sut_mpa",
                g(b.3),
                g(b.4),
                g(d)
            ));
        }
        (b.1, b.2)
    } else {
        (num(c, "Sp_mpa", true)?, num(c, "Sut_mpa", true)?)
    };
    let se = num(c, "Se_mpa", true)?;
    let l = num(c, "grip_mm", true)?;
    let lt = num(c, "threaded_in_grip_mm", false)?;
    let eb = num(c, "bolt_E_mpa", true)?;
    let em = num(c, "member_E_mpa", true)?;
    let load = num(c, "load_N", true)?;
    let pmin = c.get("load_min_N").and_then(Value::as_f64).unwrap_or(0.);
    if lt < 0. {
        return Err(format!("case {n}: threaded_in_grip_mm must be >= 0"));
    }
    if lt > l {
        return Err(format!(
            "case {n}: threaded_in_grip_mm {} > grip_mm {}",
            g(lt),
            g(l)
        ));
    }
    let at = std::f64::consts::PI / 4. * (d - 0.9382 * p).powi(2);
    let ad = std::f64::consts::PI / 4. * d * d;
    let kb = ad * at * eb / (ad * lt + at * (l - lt));
    let km = 0.5774 * std::f64::consts::PI * em * d
        / (2. * (5. * (0.5774 * l + 0.5 * d) / (0.5774 * l + 2.5 * d)).ln());
    let cfac = kb / (kb + km);
    let fp = at * sp;
    let (fi, how) = if c.get("preload_N").is_some() {
        (num(c, "preload_N", true)?, "given".to_owned())
    } else {
        let pre = sv(c, "preload", "None");
        let f = match pre {
            "reusable" => 0.75,
            "permanent" => 0.9,
            _ => {
                return Err(format!(
                    "case {n}: preload '{pre}' (one of reusable, permanent)"
                ));
            }
        };
        (f * fp, format!("{} Fp", g(f)))
    };
    let n0 = fi / (load * (1. - cfac));
    let nl = (fp - fi) / (cfac * load);
    let np = fp / (cfac * load + fi);
    let sa = cfac * (load - pmin) / (2. * at);
    let si = fi / at;
    let sm = cfac * (load + pmin) / (2. * at) + si;
    let nf = se * (sut - si) / (sut * sa + se * (sm - si));
    let mut out = vec![];
    if n0 < sf {
        out.push(format!("separation n0 {n0:.2} < safety {} -- Hint: more preload, a stiffer bolt pattern (more or larger bolts)",g(sf)))
    }
    if nl < sf {
        out.push(format!(
            "load factor nL {nl:.2} < safety {} -- Hint: a larger bolt or a higher property class",
            g(sf)
        ))
    }
    if np < 1. {
        out.push(format!("proof np {np:.2} < 1: the bolt passes its proof load -- Hint: lower the preload or use a larger bolt"))
    }
    if nf < sf {
        out.push(format!("fatigue nf {nf:.2} < safety {} -- Hint: a longer, slimmer bolt (lower C), more bolts, or rolled threads after heat treatment",g(sf)))
    }
    let head = format!(
        "bolted_joint {n}: M{}x{} {}, At {at:.2} mm2, kb {:.1} kN/mm, km {:.1} kN/mm, C {cfac:.3}, Fi {fi:.0} N ({how}); n0 {n0:.2}, nL {nl:.2}, np {np:.2}, nf {nf:.2} (safety {})",
        g(d),
        g(p),
        cls.unwrap_or("given Sp/Sut"),
        kb / 1000.,
        km / 1000.,
        g(sf)
    );
    Ok((head, out))
}
fn weld(c: &Value) -> Result<(String, Vec<String>), String> {
    let n = nm(c);
    let joint = sv(c, "joint", "None");
    let h = num(c, "h_mm", true)?;
    let t = match joint {
        "fillet" => 0.707 * h,
        "butt" => h,
        _ => return Err(format!("case {n}: joint '{joint}' (fillet or butt)")),
    };
    let allow = if c.get("allow_mpa").is_some() {
        num(c, "allow_mpa", true)?
    } else {
        let e = sv(c, "electrode", "");
        if e.len() > 1 && e.starts_with('E') && e[1..].chars().all(|x| x.is_ascii_digit()) {
            0.30 * e[1..]
                .parse::<f64>()
                .map_err(|x| format!("case {n}: bad electrode ({x})"))?
                * KSI
        } else {
            return Err(format!(
                "case {n}: give allow_mpa or electrode (e.g. \"E70\")"
            ));
        }
    };
    let lines = c
        .get("lines")
        .and_then(Value::as_array)
        .filter(|x| !x.is_empty())
        .ok_or_else(|| format!("case {n}: no lines"))?;
    let point = |v: &Value| -> Result<(f64, f64), String> {
        let a = v.as_array().ok_or("point must be a 2-number array")?;
        if a.len() != 2 {
            return Err("point must be a 2-number array".into());
        }
        Ok((
            a[0].as_f64().ok_or("bad point x")?,
            a[1].as_f64().ok_or("bad point y")?,
        ))
    };
    let mut segs = vec![];
    let mut lens = vec![];
    for line in lines {
        let a = line
            .as_array()
            .ok_or_else(|| format!("case {n}: bad weld line"))?;
        if a.len() != 2 {
            return Err(format!("case {n}: bad weld line"));
        }
        let p1 = point(&a[0])?;
        let p2 = point(&a[1])?;
        let l = (p2.0 - p1.0).hypot(p2.1 - p1.1);
        if l <= 0. {
            return Err(format!("case {n}: a weld line has zero length"));
        }
        segs.push((p1, p2));
        lens.push(l)
    }
    let lsum: f64 = lens.iter().sum();
    let xc = lens
        .iter()
        .zip(&segs)
        .map(|(l, s)| l * (s.0.0 + s.1.0) / 2.)
        .sum::<f64>()
        / lsum;
    let yc = lens
        .iter()
        .zip(&segs)
        .map(|(l, s)| l * (s.0.1 + s.1.1) / 2.)
        .sum::<f64>()
        / lsum;
    let (mut sxx, mut syy, mut sxy) = (0., 0., 0.);
    for (l, (p1, p2)) in lens.iter().zip(&segs) {
        let mx = (p1.0 + p2.0) / 2. - xc;
        let my = (p1.1 + p2.1) / 2. - yc;
        let dx = p2.0 - p1.0;
        let dy = p2.1 - p1.1;
        sxx += l * (mx * mx + dx * dx / 12.);
        syy += l * (my * my + dy * dy / 12.);
        sxy += l * (mx * my + dx * dy / 12.)
    }
    let area = t * lsum;
    let j = t * (sxx + syy);
    let f = c
        .get("force_N")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("case {n}: bad force_N"))?;
    if f.len() != 3 {
        return Err(format!("case {n}: bad force_N"));
    }
    let fx = f[0].as_f64().ok_or("bad force")?;
    let fy = f[1].as_f64().ok_or("bad force")?;
    let fz = f[2].as_f64().ok_or("bad force")?;
    let at = c
        .get("at")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("case {n}: bad at"))?;
    if at.len() != 2 {
        return Err(format!("case {n}: bad at"));
    }
    let ax = at[0].as_f64().ok_or("bad at")?;
    let ay = at[1].as_f64().ok_or("bad at")?;
    let tq = (ax - xc) * fy - (ay - yc) * fx;
    let det = sxx * syy - sxy * sxy;
    let mut worst: f64 = 0.;
    for (p1, p2) in &segs {
        for (x, y) in [*p1, *p2] {
            let rx = x - xc;
            let ry = y - yc;
            let vx = fx / area - tq * ry / j;
            let vy = fy / area + tq * rx / j;
            let a1 = ax - xc;
            let a2 = ay - yc;
            let vz = fz / area
                + if det > 1e-12 && fz != 0. {
                    fz * (a1 * (syy * rx - sxy * ry) + a2 * (sxx * ry - sxy * rx)) / (t * det)
                } else {
                    0.
                };
            worst = worst.max((vx * vx + vy * vy + vz * vz).sqrt())
        }
    }
    let out = if worst > allow {
        vec![format!(
            "tau {worst:.1} MPa > allow {allow:.1} on the throat -- Hint: a larger leg h, longer welds, or move the welds further apart (larger J)"
        )]
    } else {
        vec![]
    };
    let head = format!(
        "weld {n} ({joint}, throat {t:.3} mm): A {area:.1} mm2, J {j:.0} mm4, tau {worst:.1} MPa (allow {allow:.1})"
    );
    Ok((head, out))
}
pub fn run(project: &Path, loads: &Path) -> Outcome {
    let path = project.join(loads);
    if !path.is_file() {
        return Outcome::new(
            Verdict::NotApplicable("no-metal-loads".into()),
            vec![
                "SKIP metal: no metal_loads.json (no fatigue, bolted joint or weld case declared)"
                    .into(),
            ],
        );
    }
    let text = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => return usage(format!("{}: {e}", path.display())),
    };
    let doc: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return usage(format!("{}: {e}", path.display())),
    };
    let cases = doc
        .get("cases")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if cases.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("empty-metal-loads".into()),
            vec!["SKIP metal: metal_loads.json declares no cases".into()],
        );
    }
    let mut lines = vec![];
    let mut fails = 0;
    for c in &cases {
        let typ = sv(c, "type", "None");
        let r = match typ {
            "fatigue" => fatigue(c),
            "bolted_joint" => bolted(c),
            "weld" => weld(c),
            _ => {
                return usage(format!(
                    "case {}: type '{typ}' (fatigue, bolted_joint or weld)",
                    c.get("name").and_then(Value::as_str).unwrap_or("?")
                ));
            }
        };
        let (head, out) = match r {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        let fail = !out.is_empty();
        if fail {
            fails += 1
        }
        lines.push(format!("{} {head}", if fail { "FAIL" } else { "OK  " }));
        lines.extend(out.into_iter().map(|x| format!("       {x}")))
    }
    lines.push(format!(
        "METAL: {} case(s), {} failure(s)",
        cases.len(),
        fails
    ));
    Outcome::new(
        if fails > 0 {
            Verdict::Fail
        } else {
            Verdict::Pass
        },
        lines,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fatigue_report_uses_oracle_precision_and_formulas() {
        let case = json!({"name":"shaft_ok","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman"});
        let (head, failures) = fatigue(&case).expect("valid fatigue case");
        assert!(failures.is_empty());
        assert_eq!(
            head,
            "fatigue shaft_ok (steel, goodman): Se 235.5 MPa (Se' 345.0, ka 0.798, kb 0.856, kc 1, kd 1, ke 1), Kf 1.560, sigma_a 93.6, sigma_m 62.4 MPa; n goodman 2.05, gerber 2.40, asme 2.43, yield 3.72 (safety 2)"
        );
    }

    #[test]
    fn non_finite_strings_are_rejected_not_passed() {
        let mut case = json!({"name":"s","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman"});
        for field in ["safety", "Sut_mpa", "kt", "q", "sigma_a_mpa", "sigma_m_mpa"] {
            let saved = case[field].clone();
            case[field] = json!("nan");
            assert!(fatigue(&case).is_err(), "{field} nan");
            case[field] = saved;
        }
        assert!(fatigue(&case).is_ok());
    }

    #[test]
    fn weld_overload_is_reported_as_failure() {
        let case = json!({"name":"weld_fail","type":"weld","joint":"fillet","h_mm":5,"lines":[[[0,25],[50,25]],[[0,-25],[50,-25]]],"electrode":"E70","force_N":[0,-10000,0],"at":[150,0]});
        let (head, failures) = weld(&case).expect("valid weld case");
        assert!(head.contains("tau 171.2 MPa"));
        assert!(failures[0].contains("tau 171.2 MPa > allow 144.8"));
    }
}
