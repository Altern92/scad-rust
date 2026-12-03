//! Worst-case and RSS evaluation of declared one-dimensional tolerance chains.

use crate::fit_limits;
use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::Value;
use std::{fs, path::Path};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("skip", 2)],
};

const EPS: f64 = 1e-9;

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|number| number.is_finite())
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

fn evaluate(chain: &Value, lines: &mut Vec<String>) -> Result<bool, String> {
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
    for link in links {
        let context = format!("chain {chain_name}: link {}", name(link));
        let sign = link["sign"].as_f64();
        let Some(sign @ (1.0 | -1.0)) = sign else {
            return Err(format!("{context}: sign must be 1 or -1"));
        };
        let (mid, span) = band(link).map_err(|error| format!("{context}: {error}"))?;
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
            "gap {low:.3} < min {min} ({method_name}) -- the parts can bind -- Hint: lengthen the \
             housing, shorten a spacer, or tighten the tolerance of the link with the largest band"
        ));
    }
    if let Some(max) = max.filter(|value| high > value + EPS) {
        details.push(format!(
            "gap {high:.3} > max {max} -- too much play -- Hint: shorten the housing or add a shim, \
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
    Ok(failed)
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
    let mut failures = 0;
    let mut lines = Vec::new();
    for chain in chains {
        match evaluate(chain, &mut lines) {
            Ok(failed) => failures += usize::from(failed),
            Err(error) => return usage(error, lines),
        }
    }
    lines.push(format!(
        "STACKUP: {} chain(s), {failures} failure(s)",
        chains.len()
    ));
    Outcome::new(
        if failures > 0 {
            Verdict::Fail
        } else {
            Verdict::Pass
        },
        lines,
    )
}
