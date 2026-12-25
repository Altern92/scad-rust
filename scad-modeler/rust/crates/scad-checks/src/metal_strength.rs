//! Analytic fatigue, bolted-joint and weld checks from metal_loads.json.
use scad_core::num::{finite, finite_array, nonneg, optional, positive};
use scad_core::record::{EvidenceClass, Judged, Measured, Record, Sense, Source};
use scad_core::{Checked as JudgedCount, Outcome, Verdict, formula};
use serde_json::Value;
use std::{fs, path::Path};
pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[
        ("no-metal-loads", 2),
        ("empty-metal-loads", 2),
        ("record-inconclusive", 5),
        ("missing-validation-record", 5),
    ],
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
    finite(v, k)
        .and_then(|x| if pos { positive(x, k) } else { Ok(x) })
        .map_err(|e| format!("case {n}: {e}"))
}
/// Optional field: absent or null takes the default; a wrong type or non-finite value is usage.
fn opt(c: &Value, k: &str, default: f64) -> Result<f64, String> {
    optional(c.get(k), k)
        .map(|x| x.unwrap_or(default))
        .map_err(|e| format!("case {}: {e}", nm(c)))
}
/// One evaluated case: the report line, its failures, the governing measurement and the default
/// rule that replaced a datasheet value (None when every strength came from the case).
struct Checked {
    head: String,
    out: Vec<String>,
    measured: Option<Measured>,
    rule: Option<String>,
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

/// Marin endurance limit shared by the single-case and variable-amplitude checks.
#[allow(clippy::float_cmp)]
fn marin_endurance(
    c: &Value,
    sut: f64,
    loading: &str,
    se0: f64,
) -> Result<(f64, f64, f64, f64, f64, f64), String> {
    let n = nm(c);
    let surface = sv(c, "surface", "None");
    let (a, b) = SURFACE
        .iter()
        .find(|(s, _, _)| *s == surface)
        .map(|(_, a, b)| (*a, *b))
        .ok_or_else(|| format!("case {n}: surface '{surface}' (one of ground, machined, cold-drawn, hot-rolled, as-forged)"))?;
    let kc = match loading {
        "bending" | "torsion" => 1.,
        "axial" => 0.85,
        _ => {
            return Err(format!(
                "case {n}: loading '{loading}' (one of bending, axial, torsion)"
            ));
        }
    };
    let ka = a * sut.powf(b);
    let kb = if loading == "axial" {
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
    let kd = positive(opt(c, "kd", 1.)?, "kd").map_err(|e| format!("case {n}: {e}"))?;
    let rel = optional(c.get("reliability"), "reliability")
        .map_err(|e| format!("case {n}: {e}"))?
        .ok_or_else(|| {
            format!("case {n}: reliability missing (one of 50, 90, 95, 99, 99.9, 99.99)")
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
    Ok((ka * kb * kc * kd * ke * se0, ka, kb, kc, kd, ke))
}

#[allow(clippy::float_cmp)]
fn kf(c: &Value, tk: &str, qk: &str) -> Result<f64, String> {
    let kt = num(c, tk, true)?;
    if kt < 1.0 {
        return Err(format!("case {}: {tk} must be >= 1", nm(c)));
    }
    Ok(if kt == 1.0 {
        1.0
    } else {
        let q = num(c, qk, false)?;
        if !(0.0..=1.0).contains(&q) {
            return Err(format!("case {}: {qk} must be between 0 and 1", nm(c)));
        }
        1.0 + q * (kt - 1.0)
    })
}
#[allow(clippy::float_cmp)]
fn fatigue(c: &Value) -> Result<Checked, String> {
    let n = nm(c);
    let mat = sv(c, "material", "None");
    if mat != "steel" && mat != "aluminium" {
        return Err(format!("case {n}: material '{mat}' (steel or aluminium)"));
    }
    let sut = num(c, "Sut_mpa", true)?;
    let sy = num(c, "Sy_mpa", true)?;
    let safety = num(c, "safety", true)?;
    let given = mat == "aluminium" || c.get("Sf_mpa").is_some();
    let (se0, src) = if given {
        let sf = num(c, "Sf_mpa", true)?;
        let cyc = num(c, "cycles", true)?;
        (sf, format!("Sf {} at {} cycles", g(sf), g(cyc)))
    } else {
        let x = if sut <= 1400. { sut * 0.5 } else { 700. };
        (x, format!("Se' {x:.1}"))
    };
    let load = sv(c, "loading", "None");
    let (se, ka, kb, kc, kd, ke) = marin_endurance(c, sut, load, se0)?;
    let k = kf(c, "kt", "q")?;
    let ta = nonneg(opt(c, "tau_a_mpa", 0.)?, "tau_a_mpa").map_err(|e| format!("case {n}: {e}"))?;
    let tm = opt(c, "tau_m_mpa", 0.)?;
    let ks = if ta != 0. || tm != 0. {
        kf(c, "kts", "qs")?
    } else {
        1.
    };
    let siga = num(c, "sigma_a_mpa", false)?;
    let sigm = num(c, "sigma_m_mpa", false)?;
    let sa = (k * siga).hypot(3f64.sqrt() * ks * ta);
    let sm = (k * sigm.max(0.)).hypot(3f64.sqrt() * ks * tm);
    let sm_yield = (k * sigm).hypot(3f64.sqrt() * ks * tm);
    if sa <= 0. {
        return Err(format!(
            "case {n}: no alternating stress (sigma_a_mpa / tau_a_mpa): not a fatigue case"
        ));
    }
    let s = sm;
    let good = 1. / (sa / se + s / sut);
    let ger = if s != 0. {
        0.5 * (sut / s).powi(2)
            * (sa / se)
            * (-1. + (1. + (2. * s * se / (sut * sa)).powi(2)).sqrt())
    } else {
        se / sa
    };
    let asme = 1. / (sa / se).hypot(s / sy);
    let ny = sy / (sa + sm_yield);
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
    Ok(Checked {
        head,
        out,
        // Fails exactly when the chosen criterion or first-cycle yield is below the safety.
        measured: Some(ratio(chosen.min(ny), safety)),
        rule: (!given).then(|| "Se' = 0.5 Sut (Sut <= 1400 MPa), else 700 MPa".to_owned()),
    })
}

#[allow(clippy::float_cmp)]
fn fatigue_life(c: &Value) -> Result<Checked, String> {
    let n = nm(c);
    let mat = sv(c, "material", "None");
    if mat != "steel" && mat != "aluminium" {
        return Err(format!("case {n}: material '{mat}' (steel or aluminium)"));
    }
    let sut = num(c, "Sut_mpa", true)?;
    let sy = num(c, "Sy_mpa", true)?;
    let loading = sv(c, "loading", "bending");
    if loading == "torsion" {
        return Err(format!(
            "case {n}: torsion fatigue_life is unsupported; supply von Mises equivalent stresses with loading bending (Goodman on shear requires Ssu, which is not modelled)"
        ));
    }
    let se = if c.get("Se_mpa").is_some() {
        num(c, "Se_mpa", true)?
    } else {
        if mat == "aluminium" {
            // Aluminium has no endurance limit: only the explicit S-N curve is used, Se is never read.
            f64::NAN
        } else {
            marin_endurance(c, sut, loading, if sut <= 1400. { sut * 0.5 } else { 700. })?.0
        }
    };
    let curve_a = c.get("sn_a_mpa").is_some();
    let curve_b = c.get("sn_b").is_some();
    if curve_a != curve_b {
        return Err(format!(
            "case {n}: sn_a_mpa and sn_b must be supplied together"
        ));
    }
    if mat == "aluminium" && !curve_a {
        return Err(format!("case {n}: aluminium requires sn_a_mpa and sn_b"));
    }
    let (a, b) = if curve_a {
        let a = num(c, "sn_a_mpa", true)?;
        let b = finite(
            c.get("sn_b")
                .ok_or_else(|| format!("case {n}: missing sn_b"))?,
            "sn_b",
        )
        .map_err(|e| format!("case {n}: {e}"))?;
        if b >= 0. {
            return Err(format!("case {n}: sn_b must be negative"));
        }
        (a, b)
    } else {
        let f = match optional(c.get("f"), "f").map_err(|e| format!("case {n}: {e}"))? {
            Some(f) => positive(f, "f").map_err(|e| format!("case {n}: {e}"))?,
            None if loading == "bending" && sut <= 482. => 0.9,
            None => {
                return Err(format!(
                    "case {n}: missing f (required when Sut_mpa > 482 MPa, and explicitly for axial loading)"
                ));
            }
        };
        let fs = f * sut;
        if fs <= se {
            return Err(format!(
                "case {n}: f*Sut_mpa must exceed Se_mpa to derive the S-N curve"
            ));
        }
        (fs.powi(2) / se, -(1. / 3.) * (fs / se).log10())
    };
    let haibach = mat == "steel" && se.is_finite() && !curve_a;
    let k = kf(c, "kt", "q")?;
    let repetitions = num(c, "required_repetitions", true)?;
    let life_factor = num(c, "life_factor", true)?;
    if life_factor < 1. {
        return Err(format!("case {n}: life_factor must be >= 1"));
    }
    let blocks = c
        .get("blocks")
        .and_then(Value::as_array)
        .filter(|x| !x.is_empty())
        .ok_or_else(|| format!("case {n}: blocks must be a non-empty array"))?;
    let mut d_rep = 0.;
    let mut worst = (0., 0usize);
    let mut failures = Vec::new();
    let mut evaluated = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        let ba = positive(
            finite(
                block
                    .get("sigma_a_mpa")
                    .ok_or_else(|| format!("case {n}: block {} missing sigma_a_mpa", i + 1))?,
                "sigma_a_mpa",
            )
            .map_err(|e| format!("case {n}: {e}"))?,
            "sigma_a_mpa",
        )
        .map_err(|e| format!("case {n}: {e}"))?;
        let bm = finite(
            block
                .get("sigma_m_mpa")
                .ok_or_else(|| format!("case {n}: block {} missing sigma_m_mpa", i + 1))?,
            "sigma_m_mpa",
        )
        .map_err(|e| format!("case {n}: {e}"))?;
        let cycles = positive(
            finite(
                block
                    .get("cycles")
                    .ok_or_else(|| format!("case {n}: block {} missing cycles", i + 1))?,
                "cycles",
            )
            .map_err(|e| format!("case {n}: {e}"))?,
            "cycles",
        )
        .map_err(|e| format!("case {n}: {e}"))?;
        if k * bm >= sut {
            failures.push(format!(
                "block {} Kf*sigma_m >= Sut -- Hint: reduce mean stress or use a stronger material",
                i + 1
            ));
        }
        if k * ba + k * bm >= sy {
            failures.push(format!("block {} first-cycle yield (Kf*sigma_a + Kf*sigma_m >= Sy) -- Hint: reduce stress or use a stronger material", i + 1));
        }
        let sa = if bm > 0. {
            k * ba / (1. - k * bm / sut)
        } else {
            k * ba
        };
        evaluated.push((sa, cycles, i + 1));
    }
    let has_above_se = haibach && evaluated.iter().any(|(sa, _, _)| *sa > se);
    for (sa, cycles, i) in evaluated {
        let life = if haibach && sa <= se && !has_above_se {
            f64::INFINITY
        } else if haibach && sa <= se {
            1.0e6 * (se / sa).powf(2. * (-1. / b) - 1.)
        } else {
            (sa / a).powf(1. / b)
        };
        let damage = if life.is_infinite() {
            0.
        } else {
            cycles / life
        };
        d_rep += damage;
        let ratio = damage;
        // `i` is already the 1-based block number pushed above.
        if ratio > worst.0 {
            worst = (ratio, i);
        }
        if life < 1000. {
            failures.push(format!("block {i} N {} < 1000 (outside the high-cycle S-N range; use a strain-life method) -- Hint: use a strain-life method or lower the stress", g(life)));
        }
    }
    let damage = d_rep * repetitions;
    if damage > 1. / life_factor {
        failures.push(format!("Miner damage D {} > allowable {} -- Hint: reduce stresses/cycles or increase fatigue strength", g(damage), g(1. / life_factor)));
    }
    let life_reps = if d_rep == 0. {
        f64::INFINITY
    } else {
        1. / d_rep
    };
    let worst_text = if worst.1 == 0 {
        "none".to_owned()
    } else {
        format!("block {} (n/N {})", worst.1, g(worst.0))
    };
    let head = format!(
        "fatigue_life {n}: D {}, life_repetitions {}, worst {worst_text}; Se {} MPa, Kf {}, a {}, b {}",
        precision_g(damage, 3),
        precision_g(life_reps, 3),
        if se.is_nan() {
            "none".to_owned()
        } else {
            g(se)
        },
        g(k),
        g(a),
        g(b)
    );
    Ok(Checked {
        head,
        out: failures,
        measured: Some(Measured {
            value: damage,
            unit: "1".into(),
            uncertainty: None,
            limit: 1. / life_factor,
            sense: Sense::AtMost,
        }),
        rule: haibach.then(|| "Miner-Haibach (k2 = 2k-1) below Se".to_owned()),
    })
}
fn bolted(c: &Value) -> Result<Checked, String> {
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
    let pmin = opt(c, "load_min_N", 0.)?;
    if pmin > load {
        return Err(format!(
            "case {n}: load_min_N {} > load_N {}",
            g(pmin),
            g(load)
        ));
    }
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
    Ok(Checked {
        head,
        out,
        // Fails exactly when n0, nL or nf < safety, or np < 1: the smallest of those ratios < 1.
        measured: Some(ratio((n0 / sf).min(nl / sf).min(nf / sf).min(np), 1.0)),
        rule: cls.map(|cl| format!("property class {cl} table (Sp, Sut)")),
    })
}
fn weld(c: &Value) -> Result<Checked, String> {
    let n = nm(c);
    let joint = sv(c, "joint", "None");
    let h = num(c, "h_mm", true)?;
    let t = match joint {
        "fillet" => 0.707 * h,
        "butt" => h,
        _ => return Err(format!("case {n}: joint '{joint}' (fillet or butt)")),
    };
    let mut rule = None;
    let allow = if c.get("allow_mpa").is_some() {
        num(c, "allow_mpa", true)?
    } else {
        let e = sv(c, "electrode", "");
        if e.len() > 1 && e.starts_with('E') && e[1..].chars().all(|x| x.is_ascii_digit()) {
            let digits = &e[1..];
            let class_text = if digits.len() == 4 || digits.len() == 5 {
                &digits[..digits.len() - 2]
            } else {
                digits
            };
            let class = class_text.parse::<u32>().ok();
            if !matches!(class, Some(60 | 70 | 80 | 90 | 100 | 110 | 120)) {
                return Err(format!(
                    "case {n}: unsupported electrode strength class '{e}'"
                ));
            }
            let class = class.unwrap_or_default();
            rule = Some(format!("allowable 0.30 x E{class} electrode strength"));
            0.30 * f64::from(class) * KSI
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
        Ok((finite(&a[0], "point x")?, finite(&a[1], "point y")?))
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
    let [fx, fy, fz] = finite_array::<3>(&c["force_N"], "force_N")
        .map_err(|e| format!("case {n}: bad force_N: {e}"))?;
    let [ax, ay] =
        finite_array::<2>(&c["at"], "at").map_err(|e| format!("case {n}: bad at: {e}"))?;
    let tq = (ax - xc) * fy - (ay - yc) * fx;
    let trace = sxx + syy;
    let gap = (sxx - syy).hypot(2. * sxy);
    let eig1 = (trace + gap) / 2.;
    let eig2 = (trace - gap) / 2.;
    let (u1x, u1y) = if gap > 0. {
        let (x, y) = (sxy, eig1 - sxx);
        let norm = x.hypot(y);
        if norm > 0. {
            (x / norm, y / norm)
        } else {
            (1., 0.)
        }
    } else {
        (1., 0.)
    };
    let (u2x, u2y) = (-u1y, u1x);
    // Coordinates typed to 3-4 decimals miss an angled line by up to 1e-3 mm. The moment ignored then adds
    // 6e/t of the direct stress across the throat: 0.2 % at t = 3 mm.
    let lever_tol = 1e-3;
    let off1 = (ax - xc) * u1x + (ay - yc) * u1y;
    let off2 = (ax - xc) * u2x + (ay - yc) * u2y;
    let no_inertia = 1e-12 * lsum.powi(3); // an axis below this has only rounding noise to divide by
    if fz != 0.
        && ((eig1 <= no_inertia && off1.abs() > lever_tol)
            || (eig2 <= no_inertia && off2.abs() > lever_tol))
    {
        return Ok(Checked {
            head: format!(
                "weld {n} ({joint}): moment about a weld line's own axis cannot be resisted by this line model"
            ),
            out: vec![
                "moment about a weld line's own axis cannot be resisted by this line model".into(),
            ],
            measured: None,
            rule,
        });
    }
    let mut worst: f64 = 0.;
    for (p1, p2) in &segs {
        for (x, y) in [*p1, *p2] {
            let rx = x - xc;
            let ry = y - yc;
            let vx = fx / area - tq * ry / j;
            let vy = fy / area + tq * rx / j;
            let r1 = rx * u1x + ry * u1y;
            let r2 = rx * u2x + ry * u2y;
            let mut bend = 0.;
            if eig1 > no_inertia {
                bend += fz / t * off1 * r1 / eig1;
            }
            if eig2 > no_inertia {
                bend += fz / t * off2 * r2 / eig2;
            }
            let vz = fz / area + bend;
            worst = worst.max((vx * vx + vy * vy + vz * vz).sqrt())
        }
    }
    let out = if worst > allow {
        vec![format!(
            "tau {worst:.1} MPa > allow {allow:.1} MPa on the throat -- Hint: a larger leg h, longer welds, or move the welds further apart (larger J)"
        )]
    } else {
        vec![]
    };
    let head = format!(
        "weld {n} ({joint}, throat {t:.3} mm): A {area:.1} mm2, J {j:.0} mm4, tau {worst:.1} MPa (allow {allow:.1})"
    );
    Ok(Checked {
        head,
        out,
        measured: Some(Measured {
            value: worst,
            unit: "MPa".into(),
            uncertainty: None,
            limit: allow,
            sense: Sense::AtMost,
        }),
        rule,
    })
}

/// Validation Record of one metal_loads.json case: an ESTIMATED analytic model, no geometry.
fn case_record(typ: &str, case: &Value, checked: &Checked, loads: &Source) -> Record {
    let mut record = Record::new(
        crate::model::case_key(&loads.name, case),
        "metal",
        env!("CARGO_PKG_VERSION"),
        if checked.out.is_empty() {
            Judged::Pass
        } else {
            Judged::Fail
        },
        EvidenceClass::Estimated,
    );
    let model = match typ {
        "fatigue_life" => {
            "Shigley 10th ed. fatigue life: Marin endurance limit, Goodman mean-stress correction, Basquin S-N curve (Eqs. 6-13 to 6-16) and Palmgren-Miner duty-cycle damage (docs/formulas.md FAT-004, FAT-008..011)"
        }
        "fatigue" => {
            "Shigley fatigue model: Marin factors, Kf, Goodman / Gerber / ASME-elliptic and first-cycle yield (docs/formulas.md FAT-004, FAT-006..009)"
        }
        "bolted_joint" => {
            "Shigley bolted joint: stress area, bolt and member stiffness, load share, separation, proof and Goodman fatigue (docs/formulas.md BOLT-001, BOLT-004..007)"
        }
        _ => {
            "weld group treated as lines: throat, area, polar moment, direct plus torsional shear (docs/formulas.md WELD-001..004)"
        }
    };
    record.assumptions = vec![model.into(), "nominal temperature".into()];
    if typ == "fatigue" || typ == "fatigue_life" {
        record.assumptions.push("Kf is applied to mean stress only when the first-cycle yield check passes, so local notch yielding is absent (Dowling, Shigley 10th ed. §6-11, Eq. 6-39)".into());
    }
    if typ == "fatigue_life" && checked.rule.is_none() {
        // No Haibach rule means the explicit sn_a/sn_b curve was used.
        record
            .assumptions
            .push("explicit S-N curve continues below Se (elementary Miner, no knee)".into());
    }
    if checked.rule.as_deref() == Some("Miner-Haibach (k2 = 2k-1) below Se") {
        record
            .assumptions
            .push("Miner-Haibach (k2 = 2k-1) below Se when any block exceeds Se".into());
    }
    record.formulas = match typ {
        "fatigue_life" => vec![
            formula::FAT_004,
            formula::FAT_008,
            formula::FAT_009,
            formula::FAT_010,
            formula::FAT_011,
        ],
        "fatigue" => vec![
            formula::FAT_004,
            formula::FAT_006,
            formula::FAT_007,
            formula::FAT_008,
            formula::FAT_009,
        ],
        "bolted_joint" => vec![
            formula::BOLT_001,
            formula::BOLT_004,
            formula::BOLT_005,
            formula::BOLT_006,
            formula::BOLT_007,
        ],
        _ => vec![
            formula::WELD_001,
            formula::WELD_002,
            formula::WELD_003,
            formula::WELD_004,
        ],
    };
    if typ == "fatigue" || (typ == "fatigue_life" && case.get("Se_mpa").is_none()) {
        record
            .assumptions
            .push("Marin factors ka, kb, kc, ke from built-in tables, not datasheet values".into());
    }
    if typ == "fatigue_life" && case.get("Se_mpa").is_some() {
        record
            .assumptions
            .push("Se given; Marin corrections skipped".into());
    }
    record.measured = checked.measured.clone();
    record.derived_from.solver = Some("analytic".into());
    record.derived_from.requirement_source = Some(loads.clone());
    record.derived_from.material_source = Some(Source {
        name: checked.rule.as_ref().map_or_else(
            || format!("{} (case values)", loads.name),
            |rule| format!("default rule: {rule} ({})", loads.name),
        ),
        sha256: loads.sha256.clone(),
    });
    record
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
    let loads_source = Source {
        name: loads
            .file_name()
            .map_or_else(|| loads.to_string_lossy(), |n| n.to_string_lossy())
            .into_owned(),
        sha256: crate::validate::hash(&path),
    };
    let mut lines = vec![];
    let mut records = vec![];
    let mut fails = 0;
    let mut inconclusive = false;
    for c in &cases {
        let typ = sv(c, "type", "None");
        let r = match typ {
            "fatigue" => fatigue(c),
            "fatigue_life" => fatigue_life(c),
            "bolted_joint" => bolted(c),
            "weld" => weld(c),
            _ => {
                return usage(format!(
                    "case {}: type '{typ}' (fatigue, fatigue_life, bolted_joint or weld)",
                    c.get("name").and_then(Value::as_str).unwrap_or("?")
                ));
            }
        };
        let checked = match r {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        // Analytic records carry no geometry, so to_value cannot fail on a missing hash.
        let mut record_values = Vec::new();
        if let Err(message) = scad_core::record::push(
            &case_record(typ, c, &checked, &loads_source),
            &mut record_values,
        ) {
            inconclusive = true;
            lines.push(message);
        }
        inconclusive |= scad_core::record::downgraded(&record_values);
        records.extend(record_values);
        let Checked { head, out, .. } = checked;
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
    Outcome {
        json: Some(serde_json::json!({ "records": records })),
        ..Outcome::new(
            if fails > 0 {
                Verdict::Fail
            } else if inconclusive {
                Verdict::Inconclusive(if scad_core::record::downgraded(&records) {
                    "record-inconclusive".into()
                } else {
                    "missing-validation-record".into()
                })
            } else {
                JudgedCount::new(cases.len()).map_or(Verdict::Done, Verdict::Passed)
            },
            lines,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_inconclusive_exit_is_five_and_fail_stays_fail() {
        let mut record = Record::new(
            "case",
            "metal-strength",
            "1.0.0",
            Judged::Pass,
            EvidenceClass::Estimated,
        );
        record.derived_from.requirement_source = Some(Source {
            name: "loads.json".into(),
            sha256: None,
        });
        let mut values = Vec::new();
        scad_core::record::push(&record, &mut values).unwrap();
        let verdict = scad_core::record::apply_readback(
            Verdict::Passed(JudgedCount::new(1).unwrap()),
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
    use serde_json::json;

    fn life_case(repetitions: f64, factor: f64) -> Value {
        json!({"name":"duty","type":"fatigue_life","material":"steel","Se_mpa":250,"Sut_mpa":600,"Sy_mpa":500,"f":0.9,"kt":1,"blocks":[{"sigma_a_mpa":300,"sigma_m_mpa":0,"cycles":1000},{"sigma_a_mpa":200,"sigma_m_mpa":150,"cycles":5000}],"required_repetitions":repetitions,"life_factor":factor})
    }

    #[test]
    fn formula_fat_010_reference() {
        let c = life_case(50., 1.);
        let r = fatigue_life(&c).unwrap();
        assert!(r.out.is_empty());
        assert!((r.measured.as_ref().unwrap().value - 0.7026).abs() < 0.002);
        assert!(r.head.contains("life_repetitions 71.2"));
        assert!(r.head.contains("a 1166.4"));
    }

    #[test]
    fn formula_fat_011_reference() {
        let r = fatigue_life(&life_case(50., 1.)).unwrap();
        assert_eq!(r.measured.as_ref().unwrap().unit, "1");
        assert_eq!(r.measured.as_ref().unwrap().sense, Sense::AtMost);
        assert!((r.measured.as_ref().unwrap().limit - 1.).abs() < f64::EPSILON);
        let outcome = run_cases(&json!([life_case(50., 1.)]));
        assert!(outcome.verdict.is_pass());
        assert!(outcome.lines[0].contains("D 0.703"));
        let record = &outcome.json.unwrap()["records"][0];
        assert_eq!(record["evidence_class"], "ESTIMATED");
        assert!(record["assumptions"].as_array().unwrap().iter().any(|a| {
            a.as_str()
                .unwrap()
                .contains("Miner-Haibach (k2 = 2k-1) below Se")
        }));
        assert!(
            (scad_core::num::produced(&record["measured"]["value"]).unwrap() - 0.7026).abs()
                < 0.001
        );
        assert_eq!(
            record["formulas"],
            json!(["FAT-004", "FAT-008", "FAT-009", "FAT-010", "FAT-011"])
        );
    }

    #[test]
    fn formula_fat_010_negative() {
        let r = fatigue_life(&life_case(80., 1.)).unwrap();
        assert!(!r.out.is_empty());
        assert!(r.out.iter().any(|x| x.contains("Miner damage D")));
        let r = fatigue_life(&life_case(50., 1.5)).unwrap();
        assert!(r.out.iter().any(|x| x.contains("allowable 0.666667")));
    }

    #[test]
    fn shigley_example_6_2_is_a_basquin_oracle() {
        let c = json!({"name":"shigley_6_2","material":"steel","Sut_mpa":90,"Sy_mpa":1000,"Se_mpa":45,"f":0.86,"kt":1,"blocks":[{"sigma_a_mpa":55,"sigma_m_mpa":0,"cycles":1}],"required_repetitions":1,"life_factor":1});
        let r = fatigue_life(&c).unwrap();
        let expected_a = 133.1;
        let expected_b = -0.0785;
        let expected_n = 77_500.;
        assert!(
            (r.head
                .split("a ")
                .nth(1)
                .unwrap()
                .split(',')
                .next()
                .unwrap()
                .parse::<f64>()
                .unwrap()
                - expected_a)
                .abs()
                < 0.1,
            "{}",
            r.head
        );
        assert!(
            (r.head.split("b ").last().unwrap().parse::<f64>().unwrap() - expected_b).abs()
                < 0.0001,
            "{}",
            r.head
        );
        // Book value 77 500 uses rounded a and b; unrounded gives 77 614 (0.15 %).
        assert!(
            (1. / r.measured.as_ref().unwrap().value / expected_n - 1.).abs() < 0.005,
            "{}",
            r.head
        );
    }

    #[test]
    fn fatigue_life_names_the_right_block() {
        let mut c = life_case(1., 1.);
        c["Sy_mpa"] = json!(590);
        c["blocks"] = json!([{"sigma_a_mpa":260,"sigma_m_mpa":0,"cycles":10},{"sigma_a_mpa":545,"sigma_m_mpa":0,"cycles":10}]);
        let r = fatigue_life(&c).unwrap();
        assert!(r.head.contains("worst block 2 "), "{}", r.head);
        assert!(
            r.out.iter().any(|x| x.starts_with("block 2 N ")),
            "{:?}",
            r.out
        );
        assert!(
            !r.out.iter().any(|x| x.starts_with("block 3")),
            "{:?}",
            r.out
        );
    }

    #[test]
    fn fatigue_life_uses_haibach_below_se_only_with_an_over_se_block() {
        let mut c = life_case(1., 1.);
        c["blocks"] = json!([{"sigma_a_mpa":300,"sigma_m_mpa":0,"cycles":1000},{"sigma_a_mpa":200,"sigma_m_mpa":0,"cycles":1000000}]);
        let full = fatigue_life(&c).unwrap();
        c["blocks"] = json!([{"sigma_a_mpa":300,"sigma_m_mpa":0,"cycles":1000}]);
        let without_below_se = fatigue_life(&c).unwrap();
        let b = -(1. / 3.) * (0.9_f64 * 600. / 250.).log10();
        let k = -1. / b;
        let n_below_se = 43_815_377.6;
        let expected_block_2_damage = 1_000_000. / n_below_se;
        assert!(
            (full.measured.as_ref().unwrap().value
                - without_below_se.measured.as_ref().unwrap().value
                - expected_block_2_damage)
                .abs()
                < 1e-7
        );
        assert!(
            full.measured.as_ref().unwrap().value
                > without_below_se.measured.as_ref().unwrap().value
        );
        assert!((n_below_se - 1.0e6 * (250.0_f64 / 200.0).powf(2. * k - 1.)).abs() < 1.0);
        assert!(
            full.rule
                .as_deref()
                .unwrap()
                .contains("Miner-Haibach (k2 = 2k-1) below Se")
        );

        c["blocks"] = json!([{"sigma_a_mpa":200,"sigma_m_mpa":0,"cycles":1000000}]);
        let only_below = fatigue_life(&c).unwrap();
        assert_eq!(only_below.measured.as_ref().unwrap().value, 0.);
        assert!(only_below.head.contains("life_repetitions inf"));
    }

    #[test]
    fn fatigue_torsion_uses_bending_endurance_with_von_mises_stress() {
        let c = json!({"name":"torsion","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"torsion","d_mm":32,"reliability":50,"kt":1,"kts":1,"safety":1,"sigma_a_mpa":0,"sigma_m_mpa":0,"tau_a_mpa":100,"criterion":"goodman"});
        let r = fatigue(&c).unwrap();
        assert!(r.head.contains("kc 1"), "{}", r.head);
        assert!(r.head.contains("sigma_a 173.2"), "{}", r.head);
        assert!(
            (r.measured.as_ref().unwrap().value - 235.5 / (3.0_f64.sqrt() * 100.)).abs() < 0.01,
            "{}",
            r.head
        );
    }

    #[test]
    fn formula_fat_011_negative() {
        let mut pass = life_case(50., 1.);
        let mut fail = pass.clone();
        fail["blocks"][0]["cycles"] = json!(3000);
        assert!(fatigue_life(&pass).unwrap().out.is_empty());
        let failed = fatigue_life(&fail).unwrap();
        assert!(failed.measured.as_ref().unwrap().value > 1.0);
        assert!(!failed.out.is_empty());
        pass["blocks"][0]["cycles"] = json!(1000);
    }

    #[test]
    fn fatigue_life_rejects_missing_curve_inputs_and_invalid_material_rules() {
        let mut c = life_case(50., 1.);
        c["Sut_mpa"] = json!(900);
        if let Some(fields) = c.as_object_mut() {
            fields.remove("f");
        }
        assert!(matches!(fatigue_life(&c), Err(e) if e.contains("f")));
        c["material"] = json!("aluminium");
        assert!(matches!(fatigue_life(&c), Err(e) if e.contains("sn_a_mpa and sn_b")));
        c["sn_a_mpa"] = json!(1200);
        assert!(matches!(fatigue_life(&c), Err(e) if e.contains("sn_a_mpa and sn_b")));
    }

    #[test]
    fn fatigue_life_aluminium_needs_only_the_explicit_curve() {
        // Aluminium has no endurance limit: Se_mpa must not be required, and no block is free of damage.
        let mut c = life_case(50., 1.);
        c["material"] = json!("aluminium");
        c["sn_a_mpa"] = json!(1166.4);
        c["sn_b"] = json!(-0.111_484_6);
        if let Some(fields) = c.as_object_mut() {
            fields.remove("Se_mpa");
        }
        let r = fatigue_life(&c).unwrap();
        assert!(
            (r.measured.as_ref().unwrap().value - 0.7026).abs() < 0.001,
            "{}",
            r.head
        );
        assert!(r.head.contains("Se none"), "{}", r.head);
    }

    #[test]
    fn fatigue_life_infinite_life_and_failures_are_reported() {
        let mut c = life_case(50., 1.);
        c["blocks"] = json!([{"sigma_a_mpa":200,"sigma_m_mpa":0,"cycles":1000}]);
        let r = fatigue_life(&c).unwrap();
        assert!(r.out.is_empty());
        assert!(r.head.contains("life_repetitions inf"));
        c["blocks"] = json!([{"sigma_a_mpa":550,"sigma_m_mpa":0,"cycles":1000}]);
        assert!(
            fatigue_life(&c)
                .unwrap()
                .out
                .iter()
                .any(|x| x.contains("strain-life method"))
        );
        c["blocks"] = json!([{"sigma_a_mpa":100,"sigma_m_mpa":600,"cycles":1000}]);
        assert!(
            fatigue_life(&c)
                .unwrap()
                .out
                .iter()
                .any(|x| x.contains("Kf*sigma_m >= Sut"))
        );
    }

    #[test]
    fn fatigue_report_uses_oracle_precision_and_formulas() {
        let case = json!({"name":"shaft_ok","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman"});
        let Checked { head, out, .. } = fatigue(&case).expect("valid fatigue case");
        assert!(out.is_empty());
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
        let Checked { head, out, .. } = weld(&case).expect("valid weld case");
        assert!(head.contains("tau 171.2 MPa"));
        assert!(out[0].contains("tau 171.2 MPa > allow 144.8"));
    }

    fn run_cases(cases: &Value) -> Outcome {
        let root =
            std::env::temp_dir().join(format!("scad-metal-rec-{}", scad_core::unique_suffix()));
        std::fs::create_dir_all(&root).unwrap_or_default();
        std::fs::write(
            root.join("metal_loads.json"),
            json!({ "cases": cases }).to_string(),
        )
        .unwrap_or_default();
        let outcome = run(&root, Path::new("metal_loads.json"));
        let _ = std::fs::remove_dir_all(&root);
        outcome
    }

    const WELD_FAIL: &str = r#"{"name":"weld_fail","type":"weld","joint":"fillet","h_mm":5,"lines":[[[0,25],[50,25]],[[0,-25],[50,-25]]],"electrode":"E70","force_N":[0,-10000,0],"at":[150,0]}"#;

    #[test]
    fn metal_records_are_estimated_schema_valid_and_name_their_material_source() {
        let shaft = json!({"name":"shaft_ok","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman"});
        let mut given = serde_json::from_str::<Value>(WELD_FAIL).unwrap_or_default();
        given["name"] = json!("weld_given");
        given["allow_mpa"] = json!(200);
        let weld = serde_json::from_str::<Value>(WELD_FAIL).unwrap_or_default();
        let outcome = run_cases(&json!([shaft, weld, given]));
        assert_eq!(outcome.verdict, Verdict::Fail);
        let records = outcome.json.unwrap_or_default()["records"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(records.len(), 3);
        assert!(crate::records_schema_valid(
            "check-metal-strength",
            &records
        ));
        let r = &records[0];
        assert_eq!(r["id"], "metal_loads.json cases[shaft_ok]");
        assert_eq!(r["check"], "metal");
        assert_eq!(
            r["formulas"],
            json!(["FAT-004", "FAT-006", "FAT-007", "FAT-008", "FAT-009"])
        );
        assert_eq!(
            records[1]["formulas"],
            json!(["WELD-001", "WELD-002", "WELD-003", "WELD-004"])
        );
        assert_eq!(r["verdict"], "PASS");
        assert_eq!(r["evidence_class"], "ESTIMATED");
        assert_eq!(
            r["derived_from"]["requirement_source"]["name"],
            "metal_loads.json"
        );
        assert_eq!(
            r["derived_from"]["requirement_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
        assert_eq!(r["measured"]["sense"], "at_least");
        assert_eq!(r["measured"]["limit"], 2.0);
        assert!(
            (scad_core::num::produced(&r["measured"]["value"]).unwrap_or_default() - 2.05).abs()
                < 0.01
        );
        assert!(r["measured"]["uncertainty"].is_null());
        // Analytic: no geometry, so a missing geometry hash cannot occur.
        assert_eq!(r["derived_from"]["geometry"], json!([]));
        let material = &r["derived_from"]["material_source"];
        assert_eq!(
            material["name"],
            "default rule: Se' = 0.5 Sut (Sut <= 1400 MPa), else 700 MPa (metal_loads.json)"
        );
        assert_eq!(material["sha256"].as_str().map(str::len), Some(64));
        assert_eq!(records[1]["verdict"], "FAIL");
        assert_eq!(records[1]["measured"]["unit"], "MPa");
        assert!(
            records[1]["derived_from"]["material_source"]["name"]
                .as_str()
                .is_some_and(|n| n.starts_with("default rule: allowable 0.30 x E70"))
        );
        assert_eq!(
            records[1]["derived_from"]["requirement_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
        assert_eq!(
            records[1]["derived_from"]["material_source"]["sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
        assert_eq!(
            records[2]["derived_from"]["material_source"]["name"],
            "metal_loads.json (case values)"
        );
        assert_eq!(records[2]["verdict"], "PASS");
    }

    #[test]
    fn pass_count_is_number_of_metal_cases_judged() {
        let case = json!({"name":"shaft_ok","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman"});
        let outcome = run_cases(&json!([case.clone(), case]));
        assert_eq!(
            outcome.verdict,
            Verdict::Passed(JudgedCount::new(2).unwrap())
        );
    }

    #[test]
    fn failed_record_survives_missing_source_hash() {
        let case = serde_json::from_str::<Value>(WELD_FAIL).unwrap_or_default();
        let loads = Source {
            name: "metal_loads.json".into(),
            sha256: None,
        };
        let checked = weld_case(&case);
        let record = case_record("weld", &case, &checked, &loads);
        assert_eq!(record.verdict, Judged::Fail);
        let mut values = Vec::new();
        assert_eq!(scad_core::record::push(&record, &mut values), Ok(()));
        assert_eq!(values.len(), 1);
        assert_eq!(values[0]["verdict"], "FAIL");
        assert_eq!(record.verdict, Judged::Fail);
    }

    #[test]
    fn unsupported_weld_line_axis_moment_has_schema_valid_fail_record() {
        let case = json!({"name":"axis_moment","type":"weld","joint":"fillet","h_mm":5,"lines":[[[0,0],[100,0]]],"force_N":[0,0,20000],"electrode":"E70","at":[50,10]});
        let checked = weld_case(&case);
        assert!(
            checked
                .out
                .iter()
                .any(|message| message.contains("cannot be resisted"))
        );
        assert!(checked.measured.is_none());
        let record = case_record(
            "weld",
            &case,
            &checked,
            &Source {
                name: "metal_loads.json".into(),
                sha256: None,
            },
        );
        assert_eq!(record.verdict, Judged::Fail);
        let mut values = Vec::new();
        scad_core::record::push(&record, &mut values).unwrap();
        assert_eq!(values[0]["verdict"], "FAIL");
        assert!(values[0]["measured"].is_null());
    }

    #[test]
    fn pass_record_without_source_hash_is_inconclusive() {
        let case = json!({"name":"fatigue_ok","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman"});
        let checked = fatigue(&case).unwrap();
        let missing_source_hash = Source {
            name: "metal_loads.json".into(),
            sha256: None,
        };
        let record = case_record("fatigue", &case, &checked, &missing_source_hash);
        let mut values = Vec::new();
        assert_eq!(scad_core::record::push(&record, &mut values), Ok(()));
        assert_ne!(values[0]["verdict"], "PASS");
    }

    #[test]
    fn metal_records_sharing_metal_loads_json_are_not_independent() {
        let weld = serde_json::from_str::<Value>(WELD_FAIL).unwrap_or_default();
        let loads = Source {
            name: "metal_loads.json".into(),
            sha256: Some("a".repeat(64)),
        };
        let checked = weld_case(&weld);
        let a = case_record("weld", &weld, &checked, &loads);
        let b = case_record("weld", &weld, &checked, &loads);
        assert!(!scad_core::record::independent(&a, &b));
        let other = Source {
            name: "other.json".into(),
            sha256: Some("b".repeat(64)),
        };
        let mut c = case_record("weld", &weld, &checked, &other);
        // Same analytic solver: still dependent; only the shared file binds them once it is gone.
        assert!(!scad_core::record::independent(&a, &c));
        let mut a = a;
        a.derived_from.solver = None;
        c.derived_from.solver = None;
        assert!(scad_core::record::independent(&a, &c));
    }

    fn weld_case(c: &Value) -> Checked {
        weld(c).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn bolted_measured_ratio_fails_exactly_when_a_factor_fails() {
        let case = json!({"name":"b","type":"bolted_joint","d_mm":16,"pitch_mm":2,"property_class":"8.8","Se_mpa":129,"grip_mm":40,"threaded_in_grip_mm":10,"bolt_E_mpa":207000,"member_E_mpa":207000,"load_N":5000,"preload":"reusable","safety":2});
        for load in [5000.0, 200_000.0] {
            let mut c = case.clone();
            c["load_N"] = json!(load);
            let checked = bolted(&c).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(
                checked.out.is_empty(),
                checked
                    .measured
                    .as_ref()
                    .is_some_and(|measured| measured.value >= 1.0),
                "{load}"
            );
            assert_eq!(
                checked.out.is_empty(),
                load < 10_000.0,
                "{load}: {:?}",
                checked.out
            );
            assert_eq!(
                checked.rule.as_deref(),
                Some("property class 8.8 table (Sp, Sut)")
            );
        }
    }
    fn fatigue_formula_case(id: &str, negative: bool) -> Checked {
        let criterion = match id {
            "FAT-006" => "gerber",
            "FAT-007" => "asme",
            _ => "goodman",
        };
        let mut c = json!({"name":"formula","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":criterion});
        if negative {
            c["sigma_a_mpa"] = json!(120);
        }
        fatigue(&c).unwrap()
    }
    fn bolt_formula_case(load: f64) -> Checked {
        bolt_formula_case_with_member_modulus(load, 207000.)
    }
    fn bolt_formula_case_with_member_modulus(load: f64, member_e: f64) -> Checked {
        let c = json!({"name":"formula","type":"bolted_joint","d_mm":16,"pitch_mm":2,"property_class":"8.8","Se_mpa":129,"grip_mm":40,"threaded_in_grip_mm":10,"bolt_E_mpa":207000,"member_E_mpa":member_e,"load_N":load,"preload":"reusable","safety":2});
        bolted(&c).unwrap()
    }
    fn weld_formula_case(h: f64, force: [f64; 3], at: [f64; 2]) -> Checked {
        let c = json!({"name":"formula","type":"weld","joint":"fillet","h_mm":h,"lines":[[[0,25],[50,25]],[[0,-25],[50,-25]]],"electrode":"E70","force_N":force,"at":at});
        weld(&c).unwrap()
    }
    #[test]
    fn formula_fat_004_reference() {
        assert!(
            fatigue_formula_case("FAT-004", false)
                .head
                .contains("n goodman 2.05")
        );
    }
    #[test]
    fn formula_fat_004_negative() {
        let r = fatigue_formula_case("FAT-004", true);
        assert!(r.head.contains("n goodman 1.13"));
        assert!(!r.out.is_empty());
    }
    #[test]
    fn formula_fat_006_reference() {
        assert!(
            fatigue_formula_case("FAT-006", false)
                .head
                .contains("gerber 2.40")
        );
    }
    #[test]
    fn formula_fat_006_negative() {
        let r = fatigue_formula_case("FAT-006", true);
        assert!(r.head.contains("gerber 1.24"));
        assert!(!r.out.is_empty());
    }
    #[test]
    fn formula_fat_007_reference() {
        assert!(
            fatigue_formula_case("FAT-007", false)
                .head
                .contains("asme 2.43")
        );
    }
    #[test]
    fn formula_fat_007_negative() {
        let r = fatigue_formula_case("FAT-007", true);
        assert!(r.head.contains("asme 1.25"));
        assert!(!r.out.is_empty());
    }
    #[test]
    fn formula_fat_008_reference() {
        assert!(
            fatigue_formula_case("FAT-008", false)
                .head
                .contains("Se 235.5")
        );
    }
    #[test]
    fn formula_fat_008_negative() {
        let c = json!({"name":"formula","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":300,"reliability":50,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman"});
        assert!(match fatigue(&c) {
            Err(e) => e.contains("outside the size-factor range"),
            Ok(_) => false,
        });
    }
    #[test]
    fn formula_fat_009_reference() {
        assert!(
            fatigue_formula_case("FAT-009", false)
                .head
                .contains("Kf 1.560")
        );
    }
    #[test]
    fn formula_fat_009_negative() {
        let mut c = json!({"name":"formula","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"kt":1.7,"q":1.0,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman"});
        let r = fatigue(&c).unwrap();
        assert!(r.head.contains("Kf 1.700") && r.head.contains("n goodman 1.88"));
        c["q"] = json!(0.8);
        assert!(fatigue(&c).unwrap().head.contains("n goodman 2.05"));
    }
    #[test]
    fn formula_bolt_001_reference() {
        assert!(bolt_formula_case(5000.).head.contains("At 156.67 mm2"));
    }
    #[test]
    fn formula_bolt_001_negative() {
        let c = json!({"name":"formula","type":"bolted_joint","d_mm":10,"pitch_mm":1.5,"Sp_mpa":600,"Sut_mpa":830,"Se_mpa":129,"grip_mm":40,"threaded_in_grip_mm":10,"bolt_E_mpa":207000,"member_E_mpa":207000,"load_N":5000,"preload":"reusable","safety":2});
        assert!(bolted(&c).unwrap().head.contains("At 57.99 mm2"));
    }
    #[test]
    fn formula_bolt_004_reference() {
        assert!(bolt_formula_case(5000.).head.contains("kb 971.7 kN/mm"));
    }
    #[test]
    fn formula_bolt_004_negative() {
        let c = json!({"name":"formula","type":"bolted_joint","d_mm":16,"pitch_mm":2,"property_class":"8.8","Se_mpa":129,"grip_mm":40,"threaded_in_grip_mm":0,"bolt_E_mpa":207000,"member_E_mpa":207000,"load_N":5000,"preload":"reusable","safety":2});
        assert!(
            bolted(&c).unwrap().head.contains("kb 1040.5 kN/mm"),
            "{}",
            bolted(&c).unwrap().head
        );
        assert!(!bolted(&c).unwrap().head.contains("kb 971.7 kN/mm"));
    }
    #[test]
    fn formula_bolt_005_reference() {
        assert!(bolt_formula_case(5000.).head.contains("C 0.226"));
    }
    #[test]
    fn formula_bolt_005_negative() {
        let r = bolt_formula_case_with_member_modulus(5000., 1_000_000.);
        assert!(r.head.contains("C 0.057"), "{}", r.head);
        assert!((0.057_f64 * 5000. - 285.).abs() < 1.);
    }
    #[test]
    fn formula_bolt_006_reference() {
        let r = bolt_formula_case(5000.);
        assert!(r.head.contains("Fi 70501"));
    }
    #[test]
    fn formula_bolt_006_negative() {
        let r = bolt_formula_case(92067.);
        assert!(r.head.contains("n0 0.99"));
        assert!(!r.out.is_empty());
    }
    #[test]
    fn formula_bolt_007_reference() {
        let r = bolt_formula_case(5000.);
        assert!(r.head.contains("n0 18.21"));
    }
    #[test]
    fn formula_bolt_007_negative() {
        let r = bolt_formula_case(100000.);
        assert!(r.head.contains("n0 0.91"));
        assert!(!r.out.is_empty());
    }
    #[test]
    fn formula_weld_001_reference() {
        assert!(
            weld_formula_case(5., [0., -1000., 0.], [150., 0.])
                .head
                .contains("throat 3.535 mm")
        );
    }
    #[test]
    fn formula_weld_001_negative() {
        let r = weld_formula_case(5., [0., -1000., 0.], [150., 0.]);
        assert!(r.head.contains("throat 3.535 mm"));
        assert!((3.535_f64 / 5. - 0.707).abs() < 0.001);
    }
    #[test]
    fn formula_weld_002_reference() {
        assert!(
            weld_formula_case(5., [0., -1000., 0.], [150., 0.])
                .head
                .contains("A 353.5 mm2")
        );
    }
    #[test]
    fn formula_weld_002_negative() {
        let c = json!({"name":"formula","type":"weld","joint":"fillet","h_mm":5,"lines":[[[0,25],[45,25]],[[0,-25],[45,-25]]],"electrode":"E70","force_N":[0,-1000,0],"at":[22.5,0]});
        let r = weld(&c).unwrap();
        assert!(r.head.contains("A 318.1 mm2"), "{}", r.head);
        assert!(!r.head.contains("A 353.5 mm2"));
    }
    #[test]
    fn formula_weld_003_reference() {
        assert!(
            weld_formula_case(5., [0., -20000., 0.], [25., 0.])
                .head
                .contains("tau 56.6 MPa")
        );
    }
    #[test]
    fn formula_weld_003_negative() {
        let r = weld_formula_case(5., [0., -60000., 0.], [25., 0.]);
        assert!(r.head.contains("tau 169.7 MPa"));
        assert!(!r.out.is_empty());
    }
    #[test]
    fn formula_weld_004_reference() {
        let r = weld_formula_case(6., [0., 0., 2000.], [150., 0.]);
        assert!(r.head.contains("tau 75.4 MPa"), "{}", r.head);
    }
    #[test]
    fn formula_weld_004_negative() {
        let r = weld_formula_case(6., [0., 0., 4000.], [150., 0.]);
        assert!(r.head.contains("tau 150.9 MPa"), "{}", r.head);
        assert!(!r.out.is_empty());
    }
}
