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

/// One chain's verdict and its Validation Record (TOL-009 worst case is PROVEN in its model;
/// TOL-010 RSS is a statistical estimate, so a PASS it gives where the worst case does not hold
/// is INCONCLUSIVE, P64).
fn evaluate(
    chain: &Value,
    lines: &mut Vec<String>,
    source: &Source,
    records: &mut Vec<Value>,
) -> Result<Judged, String> {
    let chain_name = name(chain);
    let links = chain["links"]
        .as_array()
        .filter(|links| !links.is_empty())
        .ok_or_else(|| format!("chain {chain_name}: no links"))?;
    let method = chain.get("method").map_or(Some("worst"), Value::as_str);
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
        let sign = link["sign"].as_f64();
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
    for chain in chains {
        match evaluate(chain, &mut lines, &source_ref, &mut records) {
            Ok(Judged::Fail) => failures += 1,
            Ok(Judged::Inconclusive) => inconclusive += 1,
            Ok(_) => {}
            Err(error) => return usage(error, lines),
        }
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
        assert_eq!(
            r["derived_from"]["requirement_source"]["name"],
            "stackup.json"
        );
    }
}
