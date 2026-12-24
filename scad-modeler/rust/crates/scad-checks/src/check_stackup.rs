//! Worst-case and RSS evaluation of declared one-dimensional tolerance chains.

use crate::fit_limits;
use scad_core::record::{Bound, EvidenceClass, Interval, Judged, Measured, Record, Sense, Source};
use scad_core::{ExitMap, Outcome, Verdict, formula};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("skip", 2), ("gauge", 5)],
};

const EPS: f64 = 1e-9;

fn number(value: &Value) -> Option<f64> {
    scad_core::num::finite(value, "").ok()
}

fn name(value: &Value) -> &str {
    value["name"].as_str().unwrap_or("?")
}

fn bad_numeric(field: &str) -> String {
    format!("{field} must be a finite number")
}

fn band(link: &Value) -> Result<(f64, f64), String> {
    let keys: Vec<_> = ["tol_mm", "dev_mm", "iso"]
        .into_iter()
        .filter(|key| link.get(*key).is_some())
        .collect();
    let [key] = keys.as_slice() else {
        let found = if keys.is_empty() {
            "none".to_owned()
        } else {
            format!(
                "[{}]",
                keys.iter()
                    .map(|key| format!("'{key}'"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        return Err(format!(
            "give exactly one of tol_mm, dev_mm, iso (got {found})"
        ));
    };
    let nominal = number(&link["nominal_mm"]).ok_or("nominal_mm missing or not a number")?;
    let (lower, upper) = match *key {
        "tol_mm" => {
            let span = number(&link["tol_mm"])
                .ok_or_else(|| bad_numeric("tol_mm"))?
                .abs();
            (-span, span)
        }
        "dev_mm" => {
            let Some([lower, upper]) = link["dev_mm"].as_array().map(Vec::as_slice) else {
                return Err("dev_mm must have two endpoints".to_owned());
            };
            let lower = number(lower).ok_or_else(|| bad_numeric("dev_mm"))?;
            let upper = number(upper).ok_or_else(|| bad_numeric("dev_mm"))?;
            if lower > upper {
                return Err(format!("dev_mm lower {lower} > upper {upper}"));
            }
            (lower, upper)
        }
        _ => fit_limits::deviations(
            link["iso"].as_str().ok_or("iso must be a class name")?,
            nominal,
        )?,
    };
    Ok((nominal + (lower + upper) / 2.0, (upper - lower) / 2.0))
}

#[derive(Clone)]
enum Distribution {
    Normal { mean: f64, sd: f64 },
    Uniform { lo: f64, hi: f64 },
    Empirical(Vec<f64>),
}

struct SplitMix64(u64);

#[cfg(test)]
fn normal_cdf(x: f64) -> f64 {
    let a = x.abs() / 2.0_f64.sqrt();
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let erf = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-a * a).exp();
    0.5 * (1.0 + x.signum() * erf)
}

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) / ((1u64 << 53) as f64)
    }
    fn normal(&mut self) -> f64 {
        let r = (-2.0 * self.unit().ln()).sqrt();
        r * (std::f64::consts::TAU * self.unit()).cos()
    }
}

#[allow(clippy::float_cmp, clippy::cast_possible_truncation)]
fn evaluate_monte_carlo(
    chain: &Value,
    links: &[Value],
    lines: &mut Vec<String>,
    source: &Source,
    records: &mut Vec<Value>,
    project: &Path,
) -> Result<Judged, String> {
    let cn = name(chain);
    let samples = chain
        .get("samples")
        .map_or(Some(100_000), Value::as_u64)
        .ok_or_else(|| format!("chain {cn}: samples must be an integer"))?;
    if !(1000..=10_000_000).contains(&samples) {
        return Err(format!("chain {cn}: samples must be 1000..=10000000"));
    }
    let seed = chain.get("seed").and_then(Value::as_u64).ok_or_else(|| {
        format!("chain {cn}: seed is required and must be a non-negative integer")
    })?;
    let max_scrap = number(&chain["max_scrap_rate"])
        .filter(|v| *v > 0.0 && *v < 1.0)
        .ok_or_else(|| format!("chain {cn}: max_scrap_rate is required and must be in (0, 1)"))?;
    let min = chain
        .get("min_gap_mm")
        .map_or(Some(0.0), number)
        .ok_or_else(|| format!("chain {cn}: bad min_gap_mm"))?;
    let max = match chain.get("max_gap_mm").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(number(v).ok_or_else(|| format!("chain {cn}: bad max_gap_mm"))?),
    };
    let mut nominal = 0.;
    let mut width = 0.;
    let mut dist = Vec::new();
    let mut sample_sources = Vec::new();
    for l in links {
        let sign = number(&l["sign"])
            .filter(|v| *v == 1. || *v == -1.)
            .ok_or_else(|| format!("chain {cn}: link {} sign must be 1 or -1", name(l)))?;
        let (mid, span) = band(l).map_err(|e| format!("chain {cn}: link {}: {e}", name(l)))?;
        nominal += sign * mid;
        width += span;
        let d = l
            .get("dist")
            .ok_or_else(|| format!("chain {cn}: link {} missing dist", name(l)))?;
        let kind = d["dist"]
            .as_str()
            .ok_or_else(|| format!("chain {cn}: link {} dist must name a distribution", name(l)))?;
        dist.push(match kind {
            "normal" => {
                let src = d["source"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        format!("chain {cn}: link {} normal source is required", name(l))
                    })?;
                let _ = src;
                let mean = number(&d["mean_offset_mm"])
                    .ok_or_else(|| format!("chain {cn}: link {} bad mean_offset_mm", name(l)))?;
                let sd = number(&d["sd_mm"]).filter(|x| *x > 0.).ok_or_else(|| {
                    format!("chain {cn}: link {} sd_mm must be positive", name(l))
                })?;
                Distribution::Normal { mean, sd }
            }
            "uniform" => Distribution::Uniform {
                lo: -span,
                hi: span,
            },
            "empirical" => {
                let _src = d["source"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        format!("chain {cn}: link {} empirical source is required", name(l))
                    })?;
                let p = d["samples_file"].as_str().ok_or_else(|| {
                    format!("chain {cn}: link {} samples_file is required", name(l))
                })?;
                let sample_path = project.join(p);
                let contents = fs::read_to_string(&sample_path)
                    .map_err(|e| format!("chain {cn}: link {} samples_file: {e}", name(l)))?;
                sample_sources.push((
                    p.to_owned(),
                    format!("{:x}", Sha256::digest(contents.as_bytes())),
                ));
                let vals = contents
                    .lines()
                    .map(|x| {
                        x.trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .ok_or_else(|| {
                                format!("chain {cn}: invalid empirical sample for {}", name(l))
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if vals.len() < 30 {
                    return Err(format!(
                        "chain {cn}: link {} empirical distribution needs at least 30 values",
                        name(l)
                    ));
                }
                Distribution::Empirical(vals)
            }
            _ => return Err(format!("chain {cn}: link {} unknown dist {kind}", name(l))),
        });
    }
    let mut pairs = Vec::new();
    let mut paired = std::collections::HashSet::new();
    if let Some(ps) = chain.get("correlated") {
        for p in ps
            .as_array()
            .ok_or_else(|| format!("chain {cn}: correlated must be an array"))?
        {
            let a = p["links"]
                .as_array()
                .filter(|x| x.len() == 2)
                .ok_or_else(|| format!("chain {cn}: correlated links must have two names"))?;
            let an = a[0].as_str().ok_or("correlated link must be a name")?;
            let bn = a[1].as_str().ok_or("correlated link must be a name")?;
            let i = links
                .iter()
                .position(|l| name(l) == an)
                .ok_or_else(|| format!("chain {cn}: unknown correlated link {an}"))?;
            let j = links
                .iter()
                .position(|l| name(l) == bn)
                .ok_or_else(|| format!("chain {cn}: unknown correlated link {bn}"))?;
            let rho = number(&p["rho"])
                .filter(|v| *v > -1. && *v < 1.)
                .ok_or_else(|| format!("chain {cn}: rho must be in (-1, 1)"))?;
            if i == j || !paired.insert(i) || !paired.insert(j) {
                return Err(format!(
                    "chain {cn}: a link may occur in only one correlated pair"
                ));
            }
            if !matches!(dist[i], Distribution::Normal { .. })
                || !matches!(dist[j], Distribution::Normal { .. })
            {
                return Err(format!("chain {cn}: correlated links must be normal"));
            }
            pairs.push((i, j, rho));
        }
    }
    let mut rng = SplitMix64(seed);
    let mut gaps = Vec::with_capacity(samples as usize);
    let mut devs = vec![Vec::with_capacity(samples as usize); links.len()];
    let mut scraps = 0u64;
    for _ in 0..samples {
        let mut vals = dist
            .iter()
            .map(|d| match d {
                Distribution::Normal { mean, sd } => mean + sd * rng.normal(),
                Distribution::Uniform { lo, hi } => lo + (hi - lo) * rng.unit(),
                Distribution::Empirical(v) => v[(rng.unit() * v.len() as f64) as usize],
            })
            .collect::<Vec<_>>();
        for &(i, j, rho) in &pairs {
            let zi = vals[i];
            let zj = vals[j];
            if let (
                Distribution::Normal { mean: mi, sd: si },
                Distribution::Normal { mean: mj, sd: sj },
            ) = (&dist[i], &dist[j])
            {
                let x = (zi - *mi) / si;
                let y = (zj - *mj) / sj;
                vals[j] = mj + sj * (rho * x + (1. - rho * rho).sqrt() * y);
            }
        }
        let gap = nominal
            + links
                .iter()
                .enumerate()
                .map(|(i, l)| number(&l["sign"]).unwrap_or(1.0) * vals[i])
                .sum::<f64>();
        if gap < min || max.is_some_and(|m| gap > m) {
            scraps += 1;
        }
        for i in 0..links.len() {
            devs[i].push(vals[i]);
        }
        gaps.push(gap);
    }
    let mut sorted_gaps = gaps.clone();
    sorted_gaps.sort_by(f64::total_cmp);
    let pct = |p: f64| {
        sorted_gaps
            [((p * (sorted_gaps.len() - 1) as f64).round() as usize).min(sorted_gaps.len() - 1)]
    };
    let k = scraps as f64;
    let n = samples as f64;
    let rate = k / n;
    let z = 1.959963984540054;
    let den = 1. + z * z / n;
    let center = (rate + z * z / (2. * n)) / den;
    let half = z * ((rate * (1. - rate) / n + z * z / (4. * n * n)).sqrt()) / den;
    let lo = center - half;
    let hi = center + half;
    let mut judged = if lo > max_scrap {
        Judged::Fail
    } else if hi < max_scrap {
        Judged::Pass
    } else {
        Judged::Inconclusive
    };
    let empirical_only =
        !sample_sources.is_empty() && links.iter().all(|link| link["dist"]["dist"] == "empirical");
    let worst_low = nominal - width;
    let worst_high = nominal + width;
    let min = chain
        .get("min_gap_mm")
        .map_or(Some(0.0), number)
        .ok_or_else(|| format!("chain {cn}: bad min_gap_mm"))?;
    let max = match chain.get("max_gap_mm").filter(|value| !value.is_null()) {
        None => None,
        Some(value) => Some(number(value).ok_or_else(|| format!("chain {cn}: bad max_gap_mm"))?),
    };
    if judged == Judged::Pass
        && !empirical_only
        && (worst_low < min - EPS || max.is_some_and(|limit| worst_high > limit + EPS))
    {
        let limit = max.map_or_else(|| "inf".to_owned(), |value| value.to_string());
        lines.push(format!(
            "       worst case {worst_low:.3} .. {worst_high:.3} leaves [{min}, {limit}]: most assemblies fit, not every one -- Hint: use method worst for a one-off print"
        ));
        judged = Judged::Inconclusive;
    }
    let mut sens = devs
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let mx = x.iter().sum::<f64>() / n;
            let my = gaps.iter().sum::<f64>() / n;
            let cov = x
                .iter()
                .zip(&gaps)
                .map(|(a, b)| (a - mx) * (b - my))
                .sum::<f64>()
                / n;
            let vx = x.iter().map(|a| (a - mx).powi(2)).sum::<f64>() / n;
            let vy = gaps.iter().map(|a| (a - my).powi(2)).sum::<f64>() / n;
            (
                name(&links[i]).to_owned(),
                if vx * vy > 0. {
                    cov * cov / (vx * vy)
                } else {
                    0.
                },
            )
        })
        .collect::<Vec<_>>();
    let sensitivity_sum = sens.iter().map(|(_, value)| *value).sum::<f64>();
    if sensitivity_sum > 1.0 {
        for (_, value) in &mut sens {
            *value /= sensitivity_sum;
        }
    }
    sens.sort_by(|a, b| b.1.total_cmp(&a.1));
    lines.push(format!("{} chain {cn}: Monte Carlo scrap {rate:.6} (95% Wilson {lo:.6}..{hi:.6}); gap p0.135 {:.3}, p50 {:.3}, p99.865 {:.3}",if judged==Judged::Fail{"FAIL"}else if judged==Judged::Pass{"OK  "}else{"WARN"},pct(0.00135),pct(0.5),pct(0.99865)));
    if empirical_only {
        lines.push(
            "       empirical distributions from hashed samples_file inputs are measured data"
                .into(),
        );
    }
    for (n, v) in sens.iter().take(3) {
        lines.push(format!("       sensitivity {n}: {:.1}%", v * 100.));
    }
    let mut r = Record::new(
        format!("stackup {cn}"),
        "stackup",
        env!("CARGO_PKG_VERSION"),
        judged,
        if empirical_only {
            EvidenceClass::Measured
        } else {
            EvidenceClass::Estimated
        },
    );
    r.formulas = vec![formula::TOL_010, formula::TOL_009, formula::NUM_007];
    r.assumptions = vec![
        if empirical_only {
            "Monte Carlo estimate from hashed measured empirical samples; reproducible seed".into()
        } else {
            "Monte Carlo statistical estimate from declared distributions; reproducible seed".into()
        },
        format!("{samples} samples; Wilson 95% interval"),
    ];
    if empirical_only {
        r.assumptions.extend(
            sample_sources
                .iter()
                .map(|(path, hash)| format!("samples_file {path} sha256={hash}")),
        );
    }
    r.derived_from.requirement_source = Some(if empirical_only {
        let sample_identity = sample_sources
            .iter()
            .map(|(path, hash)| format!("{path}:{hash}"))
            .collect::<Vec<_>>()
            .join("|");
        let identity = format!(
            "{}|{}",
            source.sha256.as_deref().unwrap_or(""),
            sample_identity
        );
        Source {
            name: format!("{} + empirical samples", source.name),
            sha256: Some(format!("{:x}", Sha256::digest(identity.as_bytes()))),
        }
    } else {
        source.clone()
    });
    r.derived_from.solver = Some("stackup Monte Carlo 1D".into());
    r.measured = Some(Measured {
        value: rate,
        unit: "scraprate".into(),
        uncertainty: Some(Interval {
            lo,
            hi,
            bound: Bound::Empirical,
            basis: "95% Wilson interval for sampled scrap fraction".into(),
        }),
        limit: max_scrap,
        sense: Sense::AtMost,
    });
    r.uncertainty_kind = Some(scad_core::record::UncertaintyKind::ConfidenceInterval);
    r.confidence = Some(0.95);
    scad_core::record::push(&r, records).inspect_err(|e| {
        lines.push(e.clone());
    })?;
    let judged = if judged == Judged::Pass
        && records
            .last()
            .is_some_and(|record| record["verdict"] == "INCONCLUSIVE")
    {
        Judged::Inconclusive
    } else {
        judged
    };
    Ok(judged)
}

/// One chain's verdict and its Validation Record (TOL-009 worst case is PROVEN in its model;
/// TOL-010 RSS is a statistical estimate, so a PASS it gives where the worst case does not hold
/// is INCONCLUSIVE, P64).
fn evaluate(
    chain: &Value,
    lines: &mut Vec<String>,
    source: &Source,
    records: &mut Vec<Value>,
    project: &Path,
) -> Result<Judged, String> {
    let chain_name = name(chain);
    let links = chain["links"]
        .as_array()
        .filter(|links| !links.is_empty())
        .ok_or_else(|| format!("chain {chain_name}: no links"))?;
    let method = chain.get("method").map_or(Some("worst"), Value::as_str);
    if method == Some("monte_carlo") {
        return evaluate_monte_carlo(chain, links, lines, source, records, project);
    }
    let judge_rss = match method {
        Some("rss") => true,
        Some("worst") => false,
        _ => {
            return Err(format!(
                "chain {chain_name}: method '{}' (worst or rss)",
                method.unwrap_or("?")
            ));
        }
    };
    let mut gap = 0.0;
    let mut width = 0.0;
    let mut rss_square = 0.0;
    let mut uses_iso = false;
    let mut widest = ("", -1.0);
    for link in links {
        let context = format!("chain {chain_name}: link {}", name(link));
        let sign = number(&link["sign"]);
        let Some(sign @ (1.0 | -1.0)) = sign else {
            return Err(format!("{context}: sign must be 1 or -1"));
        };
        let (mid, span) = band(link).map_err(|error| format!("{context}: {error}"))?;
        uses_iso |= link.get("iso").is_some();
        if span > widest.1 {
            widest = (name(link), span);
        }
        gap += sign * mid;
        width += span;
        rss_square += span * span;
    }
    if !gap.is_finite() || !width.is_finite() || !rss_square.is_finite() {
        return Err(format!(
            "chain {chain_name}: computed gap or band is not finite"
        ));
    }
    // Match the oracle's decimal round(value, 9) before formatting three places.
    let rounded = |value: f64| format!("{value:.9}").parse::<f64>().unwrap_or(value) + 0.0;
    let rss = rss_square.sqrt();
    let [gap, low_worst, high_worst, low_rss, high_rss] =
        [gap, gap - width, gap + width, gap - rss, gap + rss].map(rounded);
    let min = chain
        .get("min_gap_mm")
        .map_or(Some(0.0), number)
        .ok_or_else(|| {
            format!(
                "chain {chain_name}: bad field ({})",
                bad_numeric("min_gap_mm")
            )
        })?;
    let max_field = chain.get("max_gap_mm").filter(|value| !value.is_null());
    let max = match max_field {
        None => None,
        Some(value) => Some(number(value).ok_or_else(|| {
            format!(
                "chain {chain_name}: bad field ({})",
                bad_numeric("max_gap_mm")
            )
        })?),
    };
    let (low, high, method_name) = if judge_rss {
        (low_rss, high_rss, "rss")
    } else {
        (low_worst, high_worst, "worst case")
    };
    let mut details = Vec::new();
    if low < min - EPS {
        details.push(format!(
            "gap {low:.3} < min {min} mm ({method_name}) -- the parts can bind -- Hint: lengthen the \
             housing, shorten a spacer, or tighten the tolerance of the link with the largest band"
        ));
    }
    if let Some(max) = max.filter(|value| high > value + EPS) {
        details.push(format!(
            "gap {high:.3} > max {max} mm -- too much play -- Hint: shorten the housing or add a shim, \
             or tighten the largest tolerance"
        ));
    }
    let failed = !details.is_empty();
    if judge_rss
        && !failed
        && (low_worst < min - EPS || max.is_some_and(|max| high_worst > max + EPS))
    {
        let limit = max_field.map_or_else(
            || "inf".to_owned(),
            |value| {
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned)
            },
        );
        details.push(format!(
            "worst case {low_worst:.3} .. {high_worst:.3} leaves [{min}, {limit}]: most assemblies fit, \
             not every one -- Hint: use method worst for a one-off print"
        ));
    }
    let status = if failed {
        "FAIL"
    } else if details.is_empty() {
        "OK  "
    } else {
        "WARN"
    };
    let limit = max.map_or_else(String::new, |max| format!(", max {max}"));
    lines.push(format!(
        "{status} chain {chain_name}: mid {gap:.3}, worst {low_worst:.3} .. {high_worst:.3}, \
             RSS {low_rss:.3} .. {high_rss:.3} (min {min}{limit}, {method_name})"
    ));
    lines.extend(details.into_iter().map(|detail| format!("       {detail}")));
    let judged = match status {
        "FAIL" => Judged::Fail,
        "WARN" => Judged::Inconclusive,
        _ => Judged::Pass,
    };
    // The binding side: the limit the worst case comes closest to (or passes furthest).
    let upper = max.filter(|max| high_worst - max > min - low_worst);
    let (limit, sense, worst, estimate) = match upper {
        Some(max) => (max, Sense::AtMost, high_worst, high_rss),
        None => (min, Sense::AtLeast, low_worst, low_rss),
    };
    let (class, value, uncertainty) = if judge_rss {
        (
            EvidenceClass::Estimated,
            estimate,
            Interval {
                lo: worst.min(estimate),
                hi: worst.max(estimate),
                bound: Bound::Empirical,
                basis: "TOL-010 RSS (independent, normal links, tolerance = 3 sigma) up to the TOL-009 worst case".into(),
            },
        )
    } else {
        (
            EvidenceClass::Proven,
            worst,
            Interval {
                lo: worst,
                hi: worst,
                bound: Bound::Proven,
                basis: "TOL-009 worst case: every link inside its declared band".into(),
            },
        )
    };
    let mut record = Record::new(
        format!("stackup {chain_name}"),
        "stackup",
        env!("CARGO_PKG_VERSION"),
        judged,
        class,
    );
    record.formulas = if judge_rss {
        vec![formula::TOL_010, formula::TOL_009, formula::NUM_007]
    } else {
        vec![formula::TOL_009, formula::NUM_007]
    };
    if uses_iso {
        record.formulas.extend([formula::TOL_001, formula::TOL_002]);
    }
    record.assumptions = vec![
        "one-dimensional chain: gap = sum of sign x link, signs +-1".into(),
        if judge_rss {
            "RSS: independent links, normal, centred, tolerance = 3 sigma; not a guaranteed bound"
                .into()
        } else {
            "every part is inside its declared band (worst case holds with certainty)".into()
        },
    ];
    record.measured = Some(Measured {
        value,
        unit: "mm".into(),
        uncertainty: Some(uncertainty),
        limit,
        sense,
    });
    if judged == Judged::Inconclusive {
        record.resolve = json!({"method": "worst", "tighten_link": widest.0});
    }
    // No geometry: a stackup record derives from stackup.json alone, hashed from the bytes parsed.
    record.derived_from.requirement_source = Some(source.clone());
    record.derived_from.solver = Some("stackup 1D".into());
    if let Err(message) = scad_core::record::push(&record, records) {
        lines.push(message);
        return Ok(Judged::Inconclusive);
    }
    if judged == Judged::Pass
        && records
            .last()
            .is_some_and(|value| value["verdict"] == "INCONCLUSIVE")
    {
        return Ok(Judged::Inconclusive);
    }
    Ok(judged)
}

fn skip(reason: &str) -> Outcome {
    Outcome::new(
        Verdict::NotApplicable("skip".to_owned()),
        vec![format!("SKIP stackup: {reason}")],
    )
}

fn usage(message: String, lines: Vec<String>) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), lines)
        .with_stderr(vec![format!("ERROR: {message}")])
}

pub fn run(project_dir: &Path, stackup: &Path) -> Outcome {
    let path = project_dir.join(stackup);
    if !path.is_file() {
        return skip("no stackup.json (no tolerance chain declared)");
    }
    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => return usage(format!("{}: {error}", path.display()), Vec::new()),
    };
    let document: Value = match serde_json::from_str(&source) {
        Ok(value @ Value::Object(_)) => value,
        Ok(_) => {
            return usage(
                format!("{}: expected a JSON object", path.display()),
                Vec::new(),
            );
        }
        Err(error) => return usage(format!("{}: {error}", path.display()), Vec::new()),
    };
    let chains = match document.get("chains") {
        None | Some(Value::Null) => return skip("stackup.json declares no chains"),
        Some(Value::Array(chains)) if chains.is_empty() => {
            return skip("stackup.json declares no chains");
        }
        Some(Value::Array(chains)) => chains,
        Some(_) => return usage("chains must be an array".to_owned(), Vec::new()),
    };
    let source_ref = Source {
        name: stackup.display().to_string(),
        sha256: Some(format!("{:x}", Sha256::digest(source.as_bytes()))),
    };
    let mut failures = 0;
    let mut inconclusive = 0;
    let mut lines = Vec::new();
    let mut records = Vec::new();
    let mut usage_error = None;
    for chain in chains {
        match evaluate(chain, &mut lines, &source_ref, &mut records, project_dir) {
            Ok(Judged::Fail) => failures += 1,
            Ok(Judged::Inconclusive) => inconclusive += 1,
            Ok(_) => {}
            Err(error) => {
                // A proven FAIL elsewhere stays the verdict; the broken declaration is still printed.
                lines.push(format!("ERROR {error}"));
                usage_error.get_or_insert(error);
            }
        }
    }
    if failures == 0
        && let Some(error) = usage_error
    {
        return usage(error, lines);
    }
    lines.push(format!(
        "STACKUP: {} chain(s), {failures} failure(s)",
        chains.len()
    ));
    let verdict = if failures > 0 {
        Verdict::Fail
    } else if inconclusive > 0 {
        Verdict::Inconclusive("gauge".into())
    } else {
        Verdict::Pass
    };
    Outcome {
        json: Some(json!({ "records": records })),
        ..Outcome::new(verdict, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixture's axial chain: housing 40.30 minus 10 + 20 + 10, every link +-`tol`.
    fn axial(method: &str, tol: f64, max: Option<f64>) -> Value {
        let link = |name: &str, nominal: f64, sign: f64| json!({"name": name, "nominal_mm": nominal, "sign": sign, "tol_mm": tol});
        json!({"name": "axial", "method": method, "min_gap_mm": 0, "max_gap_mm": max, "links": [
            link("housing", 40.30, 1.0), link("bearing_a", 10.0, -1.0),
            link("spacer", 20.0, -1.0), link("bearing_b", 10.0, -1.0)]})
    }

    fn run_chains(chains: &[Value]) -> Outcome {
        let dir = std::env::temp_dir().join(format!("scad-stackup-{}", scad_core::unique_suffix()));
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(
            dir.join("stackup.json"),
            json!({ "chains": chains }).to_string(),
        );
        let out = run(&dir, Path::new("stackup.json"));
        let _ = fs::remove_dir_all(&dir);
        out
    }

    fn records(outcome: &Outcome) -> Vec<Value> {
        crate::schema_valid_records(outcome)
    }

    #[test]
    fn splitmix_box_muller_has_expected_normal_moments() {
        let mut rng = SplitMix64(17);
        let values = (0..100_000).map(|_| rng.normal()).collect::<Vec<_>>();
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let sd =
            (values.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / values.len() as f64).sqrt();
        assert!(mean.abs() < 0.01, "mean={mean}");
        assert!((sd - 1.0).abs() < 0.01, "sd={sd}");
    }

    #[test]
    fn monte_carlo_normal_chain_is_seeded_and_reports_sensitivity() {
        let link = |n: &str, nom: f64, sign: f64, sd: f64| json!({"name":n,"nominal_mm":nom,"sign":sign,"tol_mm":1.0,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":sd,"source":"analytic test distribution"}});
        let chain = json!({"name":"mc","method":"monte_carlo","seed":42,"samples":100000,"max_scrap_rate":0.01,"min_gap_mm":-2.0,"links":[link("small",1.,1.,0.1),link("large",1.,-1.,0.2)]});
        let a = run_chains(std::slice::from_ref(&chain));
        let b = run_chains(&[chain]);
        assert_eq!(a.lines, b.lines);
        assert_eq!(a.verdict, Verdict::Pass, "{:?}", a.lines);
        assert!(
            a.lines.iter().any(|x| x.contains("sensitivity large:")),
            "{:?}",
            a.lines
        );
        assert_eq!(records(&a)[0]["evidence_class"], "ESTIMATED");
        assert_eq!(records(&a)[0]["uncertainty_kind"], "confidence_interval");
        assert_eq!(records(&a)[0]["confidence"], 0.95);
    }

    // AC-R35.2: a negative signed `mean_offset_mm` is read as is. Its sampled result passes,
    // but the declared worst-case band crosses [0.7, 0.8], so the result is inconclusive.
    #[test]
    fn negative_mean_offset_is_accepted_and_shifts_the_gap() {
        let chain = |offset: Value| json!({"name":"off","method":"monte_carlo","seed":5,"samples":20000,"max_scrap_rate":0.01,"min_gap_mm":0.7,"max_gap_mm":0.8,"links":[{"name":"a","nominal_mm":1,"sign":1,"tol_mm":0.5,"dist":{"dist":"normal","mean_offset_mm":offset,"sd_mm":0.005,"source":"analytic test distribution"}}]});
        let negative = run_chains(&[chain(json!(-0.25))]);
        assert!(
            matches!(negative.verdict, Verdict::Inconclusive(_)),
            "{:?}",
            negative.lines
        );
        assert_eq!(records(&negative)[0]["verdict"], "INCONCLUSIVE");
        let positive = run_chains(&[chain(json!(0.25))]);
        assert_eq!(positive.verdict, Verdict::Fail, "{:?}", positive.lines);
        let garbage = run_chains(&[chain(json!("-0.25 mm"))]);
        assert!(
            matches!(garbage.verdict, Verdict::Usage(_)),
            "{:?}",
            garbage.lines
        );
    }

    #[test]
    fn monte_carlo_ac1_three_sigma_scrap_rate_and_wilson_interval() {
        // sd_total = sqrt(0.1^2 + 0.2^2); the two-sided requirement is +/-3*sd_total,
        // so the analytic scrap rate is 2*(1-Phi(3)) = 0.0026998.
        let link = |n: &str, sign: f64, sd: f64| json!({"name":n,"nominal_mm":20,"sign":sign,"tol_mm":1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":sd,"source":"analytic test distribution"}});
        let sigma = (0.1f64.powi(2) + 0.2f64.powi(2)).sqrt();
        let make_chain = |seed| json!({"name":"ac1","method":"monte_carlo","seed":seed,"samples":1000000,"max_scrap_rate":0.01,"min_gap_mm":-3.0*sigma,"max_gap_mm":3.0*sigma,"links":[link("small",1.,0.1),link("large",-1.,0.2)]});
        let out = run_chains(&[make_chain(111)]);
        assert!(
            matches!(out.verdict, Verdict::Inconclusive(_)),
            "{:?}",
            out.lines
        );
        let text = out.lines.join(" ");
        let rate = text
            .split("scrap ")
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(1.);
        assert!((rate - 0.0027).abs() <= 0.0003, "{text}");
        let interval = text
            .split("Wilson ")
            .nth(1)
            .and_then(|s| s.split(')').next())
            .unwrap_or("");
        let mut ends = interval.split("..").filter_map(|s| s.parse::<f64>().ok());
        let lo = ends.next().unwrap_or(1.);
        let hi = ends.next().unwrap_or(0.);
        assert!(lo <= 0.0026998 && hi >= 0.0026998, "{text}");
        assert!(text.contains("sensitivity large: 80."), "{text}");
        let other = run_chains(&[make_chain(112)]);
        let other_text = other.lines.join(" ");
        let other_rate = other_text
            .split("scrap ")
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(1.);
        assert_ne!(
            rate, other_rate,
            "different seeds should change the Monte Carlo estimate"
        );
        assert!((other_rate - 0.0027).abs() <= 0.0003, "{other_text}");
    }

    #[test]
    fn monte_carlo_correlated_pair_moves_scrap_in_both_analytic_directions() {
        let sigma_ind = (0.1f64.powi(2) + 0.2f64.powi(2)).sqrt();
        let run_rho = |rho: f64| {
            let link = |n: &str, sign: f64, sd: f64| json!({"name":n,"nominal_mm":20,"sign":sign,"tol_mm":1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":sd,"source":"analytic test distribution"}});
            let c = json!({"name":"corr","method":"monte_carlo","seed":987,"samples":1000000,"max_scrap_rate":0.5,"min_gap_mm":40.0-3.0*sigma_ind,"max_gap_mm":40.0+3.0*sigma_ind,"correlated":[{"links":["a","b"],"rho":rho}],"links":[link("a",1.,0.1),link("b",1.,0.2)]});
            let o = run_chains(&[c]);
            assert!(
                matches!(o.verdict, Verdict::Inconclusive(_)),
                "{:?}",
                o.lines
            );
            o.lines
                .iter()
                .find(|line| line.contains("scrap "))
                .and_then(|line| line.split("scrap ").nth(1))
                .and_then(|x| x.split_whitespace().next())
                .and_then(|x| x.parse::<f64>().ok())
                .unwrap_or(1.)
        };
        // Var(sum) = s1^2 + s2^2 + 2*rho*s1*s2; the fixed requirement is nominal +/-3*sd_ind.
        let sd_pos = (0.1f64.powi(2) + 0.2f64.powi(2) + 2. * 0.99 * 0.1 * 0.2).sqrt();
        let sd_neg = (0.1f64.powi(2) + 0.2f64.powi(2) - 2. * 0.99 * 0.1 * 0.2).sqrt();
        let expected_pos = 2. * (1. - normal_cdf(3. * sigma_ind / sd_pos));
        let expected_neg = 2. * (1. - normal_cdf(3. * sigma_ind / sd_neg));
        let positive = run_rho(0.99);
        let negative = run_rho(-0.99);
        assert!(
            (positive - expected_pos).abs() < 0.003,
            "{positive} vs {expected_pos}"
        );
        assert!(
            (negative - expected_neg).abs() < 0.0003,
            "{negative} vs {expected_neg}"
        );
        assert!(positive > 0.0027 && negative < 0.0027);
    }

    #[test]
    fn monte_carlo_requires_distribution_seed_and_valid_sample_count() {
        let base = || json!({"name":"mc","method":"monte_carlo","seed":7,"samples":1000,"max_scrap_rate":0.1,"links":[{"name":"a","nominal_mm":1,"sign":1,"tol_mm":0.1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":0.01,"source":"datasheet"}}]});
        let mut c = base();
        c["links"][0].as_object_mut().unwrap().remove("dist");
        assert!(matches!(run_chains(&[c]).verdict, Verdict::Usage(_)));
        let mut c = base();
        c.as_object_mut().unwrap().remove("seed");
        assert!(matches!(run_chains(&[c]).verdict, Verdict::Usage(_)));
        let mut c = base();
        c["samples"] = json!(10);
        assert!(matches!(run_chains(&[c]).verdict, Verdict::Usage(_)));
        let mut c = base();
        c["links"][0]["dist"]
            .as_object_mut()
            .unwrap()
            .remove("source");
        assert!(matches!(run_chains(&[c]).verdict, Verdict::Usage(_)));
        let mut c = base();
        c["links"].as_array_mut().unwrap().push(json!({"name":"b","nominal_mm":2,"sign":1,"tol_mm":0.1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":0.01,"source":"test"}}));
        c["correlated"] = json!([{"links":["a","b"],"rho":1.0}]);
        assert!(matches!(run_chains(&[c]).verdict, Verdict::Usage(_)));
    }

    #[test]
    fn monte_carlo_fails_when_wilson_upper_bound_exceeds_scrap_limit() {
        let c = json!({"name":"mc","method":"monte_carlo","seed":7,"samples":1000,"max_scrap_rate":0.01,"min_gap_mm":0,"links":[{"name":"a","nominal_mm":1,"sign":-1,"tol_mm":0.1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":0.01,"source":"test"}}]});
        let out = run_chains(&[c]);
        assert_eq!(out.verdict, Verdict::Fail, "{:?}", out.lines);
        assert_eq!(records(&out)[0]["evidence_class"], "ESTIMATED");
    }

    #[test]
    fn monte_carlo_value_within_wilson_resolution_of_limit_is_inconclusive() {
        let make_chain = |sign, max_scrap_rate| json!({"name":"mc","method":"monte_carlo","seed":7,"samples":1000,"max_scrap_rate":max_scrap_rate,"links":[{"name":"a","nominal_mm":1,"sign":sign,"tol_mm":0.1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":0.01,"source":"test"}}]});
        let reference = run_chains(&[make_chain(1, 0.5)]);
        let interval = &records(&reference)[0]["measured"]["uncertainty"];
        let lo = scad_core::num::finite(&interval["lo"], "lo").unwrap();
        let hi = scad_core::num::finite(&interval["hi"], "hi").unwrap();
        let limit = (lo + hi) / 2.0;
        let near = run_chains(&[make_chain(1, limit)]);
        assert_eq!(
            near.verdict,
            Verdict::Inconclusive("gauge".into()),
            "{:?}",
            near.lines
        );
        let pass = run_chains(&[make_chain(1, hi + 0.01)]);
        assert_eq!(pass.verdict, Verdict::Pass, "{:?}", pass.lines);
        let fail = run_chains(&[make_chain(-1, 0.01)]);
        assert_eq!(fail.verdict, Verdict::Fail, "{:?}", fail.lines);
    }

    #[test]
    fn monte_carlo_pass_is_downgraded_when_worst_case_leaves_the_chain_limits() {
        let project =
            std::env::temp_dir().join(format!("scad-mc-worst-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&project).unwrap();
        let stackup = json!({"chains":[{"name":"mc","method":"monte_carlo","seed":7,"samples":10000,"max_scrap_rate":0.01,"min_gap_mm":0.05,"links":[
            {"name":"housing","nominal_mm":20.3,"sign":1,"tol_mm":0.1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":0.001,"source":"test"}},
            {"name":"spacer","nominal_mm":20.0,"sign":-1,"tol_mm":0.2,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":0.001,"source":"test"}}
        ]}]});
        fs::write(project.join("stackup.json"), stackup.to_string()).unwrap();
        let out = run(&project, Path::new("stackup.json"));
        assert!(matches!(out.verdict, Verdict::Inconclusive(_)), "{out:?}");
        assert!(
            out.lines.join("\n").contains(
                "worst case 0.000 .. 0.600 leaves [0.05, inf]: most assemblies fit, not every one"
            ),
            "{out:?}"
        );
        let control = json!({"chains":[{"name":"control","method":"monte_carlo","seed":7,"samples":10000,"max_scrap_rate":0.01,"min_gap_mm":-1,"links":[
            {"name":"a","nominal_mm":1,"sign":1,"tol_mm":0.1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":0.001,"source":"test"}},
            {"name":"b","nominal_mm":1,"sign":-1,"tol_mm":0.1,"dist":{"dist":"normal","mean_offset_mm":0,"sd_mm":0.001,"source":"test"}}
        ]}]});
        fs::write(project.join("stackup.json"), control.to_string()).unwrap();
        let out = run(&project, Path::new("stackup.json"));
        assert!(matches!(out.verdict, Verdict::Pass), "{out:?}");
        let _ = fs::remove_dir_all(project);
    }

    #[test]
    fn monte_carlo_rejects_empirical_samples_file_with_fewer_than_thirty_rows() {
        let dir = std::env::temp_dir().join(format!(
            "scad-stackup-empirical-{}",
            scad_core::unique_suffix()
        ));
        assert!(fs::create_dir_all(&dir).is_ok());
        assert!(
            fs::write(
                dir.join("samples.txt"),
                (0..10).map(|_| "0.01\n").collect::<String>()
            )
            .is_ok()
        );
        let chain = json!({"name":"mc","method":"monte_carlo","seed":3,"samples":1000,"max_scrap_rate":0.1,"links":[{"name":"a","nominal_mm":1,"sign":1,"tol_mm":0.1,"dist":{"dist":"empirical","samples_file":"samples.txt","source":"measured coupons"}}]});
        assert!(
            fs::write(
                dir.join("stackup.json"),
                json!({"chains":[chain]}).to_string()
            )
            .is_ok()
        );
        let out = run(&dir, Path::new("stackup.json"));
        assert!(
            matches!(&out.verdict, Verdict::Usage(message) if message.contains("at least 30")),
            "{:?}",
            out.verdict
        );
        assert!(fs::remove_dir_all(dir).is_ok());
    }

    #[test]
    fn monte_carlo_all_empirical_files_are_hashed_measured_data_and_keep_the_sampled_verdict() {
        let project =
            std::env::temp_dir().join(format!("scad-mc-empirical-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("a.txt"), "0\n".repeat(30)).unwrap();
        fs::write(project.join("b.txt"), "0\n".repeat(30)).unwrap();
        let stackup = json!({"chains":[{"name":"empirical","method":"monte_carlo","seed":3,"samples":1000,"max_scrap_rate":0.1,"min_gap_mm":0.05,"links":[
            {"name":"a","nominal_mm":20.3,"sign":1,"tol_mm":0.1,"dist":{"dist":"empirical","samples_file":"a.txt","source":"measured coupons"}},
            {"name":"b","nominal_mm":20.0,"sign":-1,"tol_mm":0.2,"dist":{"dist":"empirical","samples_file":"b.txt","source":"measured coupons"}}
        ]}]});
        fs::write(project.join("stackup.json"), stackup.to_string()).unwrap();
        let out = run(&project, Path::new("stackup.json"));
        assert!(matches!(out.verdict, Verdict::Pass), "{out:?}");
        assert!(
            out.lines.join("\n").contains(
                "empirical distributions from hashed samples_file inputs are measured data"
            ),
            "{out:?}"
        );
        let records = out.json.unwrap()["records"].as_array().unwrap().clone();
        assert_eq!(records[0]["evidence_class"], "MEASURED");
        assert_eq!(
            records[0]["derived_from"]["requirement_source"]["sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        let _ = fs::remove_dir_all(project);
    }

    #[test]
    fn existing_fail_is_not_hidden_by_later_missing_distribution() {
        let failing = axial("worst", 0.15, Some(0.8));
        let missing = json!({"name":"mc","method":"monte_carlo","seed":1,"max_scrap_rate":0.1,"links":[{"name":"x","nominal_mm":1,"sign":1,"tol_mm":0.1}]});
        let out = run_chains(&[failing, missing]);
        assert_eq!(out.verdict, Verdict::Fail, "{:?}", out.lines);
        assert!(
            out.lines.iter().any(|l| l.contains("ERROR chain mc")),
            "{:?}",
            out.lines
        );
    }

    // Formula registry TOL-009 reference (tests/fixtures/stackup_chain): 4 links +-0.10, nominal gap
    // 0.30, worst-case half-width 0.40 -> 0.700 at most; with max 0.8 the chain passes, PROVEN.
    #[test]
    fn formula_tol_009_reference_worst_case_chain() {
        let out = run_chains(&[axial("worst", 0.10, Some(0.8)), axial("worst", 0.05, None)]);
        assert_eq!(out.verdict, Verdict::Fail, "{:?}", out.lines);
        let r = records(&out);
        assert_eq!(r[0]["id"], "stackup axial");
        assert_eq!(r[0]["verdict"], "FAIL");
        assert_eq!(r[0]["measured"]["value"], -0.1);
        assert_eq!(r[0]["measured"]["sense"], "at_least");
        let out = run_chains(&[axial("worst", 0.05, Some(0.8))]);
        assert_eq!(out.verdict, Verdict::Pass);
        let r = &records(&out)[0];
        assert_eq!(r["verdict"], "PASS");
        assert_eq!(r["evidence_class"], "PROVEN");
        assert_eq!(r["formulas"], json!(["TOL-009", "NUM-007"]));
        assert_eq!(r["measured"]["value"], 0.1);
        assert_eq!(r["measured"]["uncertainty"]["bound"], "proven");
        assert_eq!(r["derived_from"]["geometry"], json!([]));
    }

    // TOL-009 negative: a chain whose worst case passes the upper limit fails on the max side.
    #[test]
    fn formula_tol_009_negative_backlash_beyond_max_fails() {
        let mut chain = axial("worst", 0.15, Some(0.8));
        chain["min_gap_mm"] = json!(-1);
        let out = run_chains(&[chain]);
        assert_eq!(out.verdict, Verdict::Fail);
        let r = &records(&out)[0];
        assert_eq!(r["verdict"], "FAIL");
        assert_eq!(r["measured"]["sense"], "at_most");
        assert_eq!(r["measured"]["value"], 0.9);
        assert_eq!(r["measured"]["limit"], 0.8);
    }

    // Formula registry TOL-010 reference: 4 links +-0.05, RSS half-width sqrt(4 x 0.0025) = 0.10,
    // gap 0.20 .. 0.40; the worst case 0.10 .. 0.50 holds too, so PASS, ESTIMATED.
    #[test]
    fn formula_tol_010_reference_rss_chain() {
        let out = run_chains(&[axial("rss", 0.05, None)]);
        assert_eq!(out.verdict, Verdict::Pass, "{:?}", out.lines);
        let r = &records(&out)[0];
        assert_eq!(r["verdict"], "PASS");
        assert_eq!(r["evidence_class"], "ESTIMATED");
        assert_eq!(r["formulas"], json!(["TOL-010", "TOL-009", "NUM-007"]));
        assert_eq!(r["measured"]["value"], 0.2);
        assert_eq!(r["measured"]["uncertainty"]["lo"], 0.1);
        assert_eq!(r["measured"]["uncertainty"]["hi"], 0.2);
        assert_eq!(r["measured"]["uncertainty"]["bound"], "empirical");
    }

    // AC-R83.2: a chain with no `method` and no link `dist` is judged worst case, exactly as
    // `method: worst`. At +-0.10 the worst case (-0.10) fails where RSS would not, so a different
    // default (rss or monte_carlo) changes the verdict or errors on the missing distribution.
    #[test]
    fn chain_without_method_or_distribution_defaults_to_worst_case() {
        for (tol, verdict) in [(0.10, Verdict::Fail), (0.05, Verdict::Pass)] {
            let mut chain = axial("worst", tol, Some(0.8));
            chain.as_object_mut().unwrap().remove("method");
            assert!(
                chain["links"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|l| l.get("dist").is_none())
            );
            let default = run_chains(&[chain]);
            let worst = run_chains(&[axial("worst", tol, Some(0.8))]);
            assert_eq!(default.verdict, verdict, "{:?}", default.lines);
            assert_eq!(default.lines, worst.lines);
            // The two stackup.json files differ in bytes, so drop only their hash.
            let unhashed = |outcome: &Outcome| {
                let mut r = records(outcome);
                r[0]["derived_from"]["requirement_source"]["sha256"] = Value::Null;
                r
            };
            assert_eq!(unhashed(&default), unhashed(&worst));
            assert_eq!(
                records(&default)[0]["formulas"],
                json!(["TOL-009", "NUM-007"])
            );
        }
    }

    // TOL-010 negative and P64 tightening (E9): RSS 0.100 .. 0.500 passes min 0, the worst case
    // -0.100 does not. The old code gave a PASS (exit 0; tests/fixtures/stackup_chain prints this
    // chain as WARN); RSS is not a guaranteed bound, so the chain is INCONCLUSIVE, exit 5.
    #[test]
    fn formula_tol_010_negative_rss_is_not_a_worst_case_bound() {
        let out = run_chains(&[axial("rss", 0.10, None)]);
        assert_eq!(out.verdict, Verdict::Inconclusive("gauge".into()));
        assert_eq!(EXIT_MAP.code_for(&out.verdict), 5);
        assert!(
            out.lines[0].starts_with("WARN chain axial:"),
            "{:?}",
            out.lines
        );
        let r = &records(&out)[0];
        assert_eq!(r["verdict"], "INCONCLUSIVE");
        assert_eq!(
            r["resolve"],
            json!({"method": "worst", "tighten_link": "housing"})
        );
    }

    // P66: a stackup record has no geometry, so there is no geometry hash to miss; its only input,
    // stackup.json, is hashed from the very bytes that were parsed.
    #[test]
    fn stackup_record_hashes_the_parsed_stackup_json() {
        let chains = [axial("worst", 0.05, None)];
        let text = json!({ "chains": chains }).to_string();
        let out = run_chains(&chains);
        let r = &records(&out)[0];
        let digest = format!("{:x}", Sha256::digest(text.as_bytes()));
        assert_eq!(r["derived_from"]["requirement_source"]["sha256"], digest);
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(
            r["derived_from"]["requirement_source"]["name"],
            "stackup.json"
        );
    }

    #[test]
    fn stackup_monte_carlo_with_an_unhashed_requirement_cannot_pass() {
        let link = |name: &str, sign: f64| {
            json!({"name":name,"nominal_mm":1.0,"sign":sign,"tol_mm":1.0,
                "dist":{"dist":"normal","mean_offset_mm":0.0,"sd_mm":0.1,"source":"analytic test distribution"}})
        };
        let chain = json!({"name":"mc","method":"monte_carlo","seed":42,"samples":100_000,
            "max_scrap_rate":0.5,"min_gap_mm":-1.0,"links":[link("a",1.0),link("b",-1.0)]});
        let source = Source {
            name: "stackup.json".into(),
            sha256: None,
        };
        let mut lines = Vec::new();
        let mut records = Vec::new();
        let verdict = evaluate_monte_carlo(
            &chain,
            chain["links"].as_array().unwrap(),
            &mut lines,
            &source,
            &mut records,
            Path::new("."),
        )
        .unwrap();
        assert_eq!(verdict, Judged::Inconclusive);
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
    }
}
