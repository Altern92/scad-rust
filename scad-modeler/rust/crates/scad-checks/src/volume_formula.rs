//! Safe evaluator for the `EXPECTED_VOLUME` and `EXPECTED_MASS` comments.
//!
//! This mirrors the pinned Python oracle's deliberately small arithmetic
//! language. Expressions are tokenized and parsed locally; no SCAD/Python
//! evaluation or variable lookup is performed.

use regex::Regex;
use scad_core::record::{EvidenceClass, Geometry, Judged, Measured, Record, Sense, Source};
use scad_core::{Outcome, formula, tessellation};
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;

const REL_TOL: f64 = 1e-5;
const ABS_TOL: f64 = 1e-3;
const MAX_PARSE_DEPTH: usize = 64;
const MAX_EXPLICIT_FRAGMENTS: f64 = 100_000.0;
const ALLOWED_FUNCTIONS: &str = "circle, cone, cos, cyl, sin, sphere, sqrt, tan";

pub(crate) static VOL_RE: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"^\s*//\s*EXPECTED_VOLUME\s*:\s*(\S.*?)\s*$"));
pub(crate) static TOL_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::static_regex(r"^\s*//\s*EXPECTED_(VOLUME|MASS)_TOL\s*:\s*([0-9.]+)\s*%\s*$")
});
pub(crate) static MASS_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::static_regex(
        r"^\s*//\s*EXPECTED_MASS\s*:\s*([0-9]+(?:\.([0-9]+))?)\s*g?\s*@\s*([0-9.]+)\s*(?:g/cm\^?3)?\s*$",
    )
});
pub(crate) static TOL_MARKER: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"^//\s*EXPECTED_(VOLUME|MASS)_TOL\b"));
pub(crate) static VOL_MARKER: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"^//\s*EXPECTED_VOLUME\b"));
pub(crate) static MASS_MARKER: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"^//\s*EXPECTED_MASS\b"));
pub(crate) static PI_MARKER: LazyLock<Regex> = LazyLock::new(|| crate::static_regex(r"\bPI\b"));

fn not_number(segment: &str) -> String {
    format!("'{segment}' is not a number, + - * / ^ ( ), PI or one of {ALLOWED_FUNCTIONS}")
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Plus,
    Minus,
    Star,
    Slash,
    Pow,
    LParen,
    RParen,
    Comma,
}

fn tokenize(expr: &str) -> Result<Vec<Token>, String> {
    let bytes = expr.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'*' && bytes.get(i + 1) == Some(&b'*') {
            out.push(Token::Pow);
            i += 2;
            continue;
        }
        let single = match b {
            b'+' => Some(Token::Plus),
            b'-' => Some(Token::Minus),
            b'*' => Some(Token::Star),
            b'/' => Some(Token::Slash),
            b'^' => Some(Token::Pow),
            b'(' => Some(Token::LParen),
            b')' => Some(Token::RParen),
            b',' => Some(Token::Comma),
            _ => None,
        };
        if let Some(token) = single {
            out.push(token);
            i += 1;
            continue;
        }
        if b.is_ascii_digit() || b == b'.' {
            let start = i;
            let mut digits = false;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                digits = true;
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'.' {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    digits = true;
                    i += 1;
                }
            }
            if !digits {
                return Err(format!("syntax error near `{}`", &expr[start..(start + 1)]));
            }
            if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
                let exponent = i;
                i += 1;
                if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
                    i += 1;
                }
                let exponent_digits = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if exponent_digits == i {
                    i = exponent;
                }
            }
            let value = expr[start..i]
                .parse::<f64>()
                .map_err(|_| format!("invalid number `{}`", &expr[start..i]))?;
            out.push(Token::Number(value));
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(Token::Name(expr[start..i].to_owned()));
            continue;
        }
        return Err(not_number(expr));
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    fn_: f64,
    fa: f64,
    fs: f64,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn take(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        self.pos += usize::from(token.is_some());
        token
    }

    fn expression(&mut self, min_prec: u8) -> Result<f64, String> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(format!("formula nesting exceeds {MAX_PARSE_DEPTH}"));
        }
        self.depth += 1;
        let result = self.expression_inner(min_prec);
        self.depth -= 1;
        result
    }

    fn expression_inner(&mut self, min_prec: u8) -> Result<f64, String> {
        let mut lhs = match self.take() {
            Some(Token::Number(n)) => n,
            Some(Token::Plus) => self.expression(3)?,
            Some(Token::Minus) => -self.expression(3)?,
            Some(Token::LParen) => {
                let value = self.expression(0)?;
                if self.take() != Some(Token::RParen) {
                    return Err("expected `)`".to_owned());
                }
                value
            }
            Some(Token::Name(name)) if self.peek() == Some(&Token::LParen) => {
                self.take();
                let mut args = Vec::new();
                if self.peek() != Some(&Token::RParen) {
                    loop {
                        args.push(self.expression(0)?);
                        if self.peek() != Some(&Token::Comma) {
                            break;
                        }
                        self.take();
                    }
                }
                if self.take() != Some(Token::RParen) {
                    return Err("expected `)` after function arguments".to_owned());
                }
                self.call(&name, &args)?
            }
            Some(Token::Name(name)) if name == "PI" => std::f64::consts::PI,
            Some(Token::Name(name)) => return Err(not_number(&name)),
            _ => return Err("expected a number, name, function call or `(`".to_owned()),
        };
        loop {
            let (prec, right_assoc) = match self.peek() {
                Some(Token::Plus | Token::Minus) => (1, false),
                Some(Token::Star | Token::Slash) => (2, false),
                Some(Token::Pow) => (4, true),
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            let op = self.take().ok_or_else(|| "expected operator".to_owned())?;
            let rhs = self.expression(if right_assoc { prec } else { prec + 1 })?;
            lhs = match op {
                Token::Plus => lhs + rhs,
                Token::Minus => lhs - rhs,
                Token::Star => lhs * rhs,
                Token::Slash if rhs != 0.0 => lhs / rhs,
                Token::Slash => return Err("division by zero".to_owned()),
                Token::Pow => lhs.powf(rhs),
                _ => unreachable!(),
            };
        }
        Ok(lhs)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn call(&self, name: &str, args: &[f64]) -> Result<f64, String> {
        let arity = |valid: &[usize]| {
            valid.contains(&args.len()).then_some(()).ok_or_else(|| {
                format!(
                    "{name} expects {} argument(s)",
                    valid
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(" or ")
                )
            })
        };
        if args.iter().any(|arg| !arg.is_finite()) {
            return Err("function arguments must be finite".to_owned());
        }
        let (a, b) = match args {
            [a] => (*a, None),
            [a, b] => (*a, Some(*b)),
            _ => (0.0, None),
        };
        let fragments = |r: f64, explicit: Option<f64>| -> Result<f64, String> {
            if let Some(n) = explicit {
                if !n.is_finite() || n <= 0.0 || n > MAX_EXPLICIT_FRAGMENTS {
                    return Err(format!(
                        "explicit fragment count must be in 1..={MAX_EXPLICIT_FRAGMENTS}"
                    ));
                }
                Ok(n.trunc())
            } else {
                tessellation::fragments_for_r(r, self.fn_, self.fa, self.fs)
                    .map(f64::from)
                    .map_err(|e| format!("invalid tessellation settings: {e:?}"))
            }
        };
        let area = |r: f64, n: f64| -> Result<f64, String> {
            if n == 0.0 {
                return Err("fragment count is zero".to_owned());
            }
            Ok(n / 2.0 * r * r * (2.0 * std::f64::consts::PI / n).sin())
        };
        let frustum = |a1: f64, a2: f64, h: f64| h / 3.0 * (a1 + a2 + (a1 * a2).sqrt());
        match name {
            "circle" => {
                arity(&[1, 2])?;
                Ok(area(a, fragments(a, b)?)?)
            }
            "cyl" => {
                arity(&[2, 3])?;
                let r = args[0];
                let h = args[1];
                let n = if args.len() == 3 { Some(args[2]) } else { None };
                Ok(area(r, fragments(r, n)?)? * h)
            }
            "cone" => {
                arity(&[3, 4])?;
                let r1 = args[0];
                let r2 = args[1];
                let h = args[2];
                let n = fragments(r1.max(r2), args.get(3).copied())?;
                Ok(frustum(area(r1, n)?, area(r2, n)?, h))
            }
            "sphere" => {
                arity(&[1, 2])?;
                let r = a;
                let n = fragments(r, b)? as usize;
                if n == 0 {
                    return Err("fragment count is zero".to_owned());
                }
                let rings = n.div_ceil(2);
                let mut z = Vec::with_capacity(rings);
                let mut areas = Vec::with_capacity(rings);
                for i in 0..rings {
                    let angle = std::f64::consts::PI * (i as f64 + 0.5) / rings as f64;
                    z.push(r * angle.cos());
                    areas.push(area(r * angle.sin(), n as f64)?);
                }
                Ok((0..rings.saturating_sub(1))
                    .map(|i| frustum(areas[i], areas[i + 1], z[i] - z[i + 1]))
                    .sum())
            }
            "sqrt" => {
                arity(&[1])?;
                Ok(a.sqrt())
            }
            "sin" | "cos" | "tan" => {
                arity(&[1])?;
                let radians = a.to_radians();
                Ok(match name {
                    "sin" => radians.sin(),
                    "cos" => radians.cos(),
                    _ => radians.tan(),
                })
            }
            _ => Err(not_number(name)),
        }
    }
}

fn evaluate(expr: &str, fn_: f64, fa: f64, fs: f64) -> Result<f64, String> {
    let tokens = tokenize(expr)?;
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        fn_,
        fa,
        fs,
        depth: 0,
    };
    let value = parser.expression(0)?;
    if parser.pos != tokens.len() {
        return Err("unexpected token after formula".to_owned());
    }
    if !value.is_finite() {
        return Err("formula result is not finite".to_owned());
    }
    Ok(value)
}

fn captured(re: &Regex, line: &str, group: usize) -> Option<String> {
    re.captures(line)?.get(group).map(|m| m.as_str().to_owned())
}

/// Registry formulas behind an EXPECTED_VOLUME expression: the mesh volume (MASS-011) and the
/// faceted primitives it names (cyl: prism MASS-002, cone: frustum MASS-005, sphere: stacked
/// frusta MASS-004/005), with OpenSCAD fragment counts (NUM-003).
fn volume_formulas(expr: &str) -> Vec<&'static str> {
    let names: Vec<String> = tokenize(expr)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|t| match t {
            Token::Name(n) => Some(n),
            _ => None,
        })
        .collect();
    let has = |n: &str| names.iter().any(|x| x == n);
    let mut ids = vec![formula::MASS_011];
    if has("cyl") {
        ids.push(formula::MASS_002);
    }
    if has("sphere") {
        ids.push(formula::MASS_004);
    }
    if has("cone") || has("sphere") {
        ids.push(formula::MASS_005);
    }
    if ["circle", "cyl", "cone", "sphere"].iter().any(|n| has(n)) {
        ids.push(formula::NUM_003);
    }
    ids
}

/// Where a declaration's records come from: the rendered mesh and the SCAD that declares it.
struct Trace {
    geometry: Geometry,
    scad: Source,
}

impl Trace {
    fn record(&self, key: &str, verdict: Judged) -> Record {
        let mut r = Record::new(
            format!("{} {key}", self.scad.name),
            "volume_formula",
            env!("CARGO_PKG_VERSION"),
            verdict,
            EvidenceClass::Measured,
        );
        r.derived_from.geometry = vec![self.geometry.clone()];
        r.derived_from.solver = Some("signed tetrahedra (mesh volume)".into());
        r.derived_from.requirement_source = Some(self.scad.clone());
        r
    }
}

fn deviation(value: f64, unit: &str, limit: f64) -> Option<Measured> {
    (value.is_finite() && limit.is_finite()).then(|| Measured {
        value,
        unit: unit.into(),
        uncertainty: None,
        limit,
        sense: Sense::AtMost,
    })
}

/// Append records to an outcome's `json.records` (another checker may already have put some).
pub(super) fn attach(mut outcome: Outcome, records: &[Value]) -> Outcome {
    if records.is_empty() {
        return outcome;
    }
    let json = outcome
        .json
        .get_or_insert_with(|| serde_json::json!({ "records": [] }));
    if let Some(list) = json["records"].as_array_mut() {
        list.extend(records.iter().cloned());
    } else {
        json["records"] = Value::Array(records.to_vec());
    }
    outcome
}

/// Check the EXPECTED_VOLUME / EXPECTED_MASS declarations of `scad` against the mesh volume of
/// `stl`: report lines, whether any failed, and their Validation Records.
#[allow(clippy::cast_possible_truncation, clippy::too_many_arguments)]
pub(super) fn check(
    stl: &Path,
    scad: &Path,
    source: &str,
    volume: f64,
    fn_: f64,
    fa: f64,
    fs: f64,
) -> (Vec<String>, bool, Vec<Value>) {
    let part = stl.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let trace = Trace {
        geometry: Geometry {
            path: stl.display().to_string(),
            sha256: crate::validate::hash(stl),
            repaired: false,
        },
        scad: Source {
            name: scad
                .file_name()
                .map_or_else(|| scad.to_string_lossy(), |n| n.to_string_lossy())
                .into_owned(),
            sha256: crate::validate::hash(scad),
        },
    };
    let mut records = Vec::new();
    let mut volumes = Vec::new();
    let mut masses = Vec::new();
    let mut tolerance = None;
    let mut mass_tolerance = None;
    let mut malformed = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim_start();
        if TOL_MARKER.is_match(trimmed) {
            if let Some(c) = TOL_RE.captures(line)
                && let Ok(value) = c[2].parse::<f64>()
                && value.is_finite()
            {
                if &c[1] == "MASS" {
                    mass_tolerance = Some(value);
                } else {
                    tolerance = Some(value);
                }
            } else {
                malformed.push(line.trim().to_owned());
            }
        } else if VOL_MARKER.is_match(trimmed) {
            if let Some(v) = captured(&VOL_RE, line, 1) {
                volumes.push(v);
            } else {
                malformed.push(line.trim().to_owned());
            }
        } else if MASS_MARKER.is_match(trimmed) {
            if let Some(c) = MASS_RE.captures(line) {
                masses.push((
                    c[1].to_owned(),
                    c.get(2).map_or(0, |m| m.as_str().len()),
                    c[3].parse::<f64>().unwrap_or(f64::NAN),
                ));
            } else {
                malformed.push(line.trim().to_owned());
            }
        }
    }
    let mut lines = Vec::new();
    let mut failed = false;
    for line in malformed {
        records.push(trace.record(&format!("declaration[{line}]"), Judged::Fail));
        lines.push(format!("FAIL: cannot read declaration `{line}` -- Hint: write // EXPECTED_VOLUME: <formula in mm3>, // EXPECTED_VOLUME_TOL: <p>%, // EXPECTED_MASS: <g> @ <g/cm3>, // EXPECTED_MASS_TOL: <p>%"));
        failed = true;
    }
    for expr in volumes {
        let mut record = trace.record(&format!("EXPECTED_VOLUME[{expr}]"), Judged::Fail);
        record.formulas = volume_formulas(&expr);
        let want = match evaluate(&expr, fn_, fa, fs) {
            Ok(want) => want,
            Err(error) => {
                records.push(record);
                lines.push(format!("FAIL: cannot read EXPECTED_VOLUME `{expr}`: {error} -- Hint: write the formula with literal numbers (copy them from the drawing), e.g. 40*30*10 - cyl(3, 10)"));
                failed = true;
                continue;
            }
        };
        if PI_MARKER.is_match(&expr) && tolerance.is_none() {
            record.assumptions.push(
                "PI: an ideal circle, never the faceted mesh, and no tolerance declared".into(),
            );
            records.push(record);
            lines.push(format!("FAIL: EXPECTED_VOLUME `{expr}` of {part} uses PI, an ideal circle the faceted mesh never has (it is {volume:.3} mm3 against {want:.3} mm3) -- Hint: write circle/cyl/cone/sphere for the exact faceted volume, or declare // EXPECTED_VOLUME_TOL: <p>% with the facet loss you accept"));
            failed = true;
            continue;
        }
        let tol = tolerance.map_or((REL_TOL * want.abs()).max(ABS_TOL), |pct| {
            want * pct / 100.0
        });
        let basis = tolerance.map_or_else(
            || "exact facet formula, float noise only".to_owned(),
            |pct| format!("declared {}%", crate::scad_render::general_six(pct)),
        );
        record.assumptions.push(format!("tolerance: {basis}"));
        record.measured = deviation((volume - want).abs(), "mm^3", tol);
        record.verdict = if (volume - want).abs() > tol {
            Judged::Fail
        } else {
            Judged::Pass
        };
        records.push(record);
        if (volume - want).abs() > tol {
            lines.push(format!("FAIL: volume {volume:.3} mm3 of {part}, formula `{expr}` = {want:.3} mm3 (diff {:+.3} mm3 > tol {tol:.3} mm3, {basis}) -- a hole, pocket, wall or length differs from the drawing -- Hint: find the feature whose size differs (compare the bbox, then each hole and pocket) and fix the model or the formula, never the tolerance", volume - want));
            failed = true;
        } else {
            lines.push(format!(
                "OK: volume {volume:.3} mm3 = `{expr}` {want:.3} (tol {tol:.3}, {basis})"
            ));
        }
    }
    for (declared, decimals, density) in masses {
        let grams = declared.parse::<f64>().unwrap_or(f64::NAN);
        let mass = volume / 1000.0 * density;
        let mut record = trace.record(
            &format!("EXPECTED_MASS[{declared} @ {density}]"),
            Judged::Fail,
        );
        record.formulas = vec![formula::MASS_007, formula::MASS_011];
        record.derived_from.material_source = Some(Source {
            name: format!(
                "{} EXPECTED_MASS density {density} g/cm3 (declared)",
                trace.scad.name
            ),
            sha256: trace.scad.sha256.clone(),
        });
        if !grams.is_finite() || !density.is_finite() || density <= 0.0 || !mass.is_finite() {
            records.push(record);
            lines.push(format!("FAIL: invalid mass declaration for {part}: {declared} g at {density} g/cm3; expected finite mass and positive density -- Hint: write // EXPECTED_MASS: <g> @ <g/cm3> with a positive density"));
            failed = true;
            continue;
        }
        let tol = mass_tolerance.map_or_else(
            || (0.5 * 10f64.powi(-(decimals as i32))).max(mass * REL_TOL),
            |pct| grams * pct / 100.0,
        );
        let basis = mass_tolerance.map_or_else(
            || "from the declared decimals".to_string(),
            |pct| format!("declared {}%", crate::scad_render::general_six(pct)),
        );
        record.assumptions.push(format!("tolerance: {basis}"));
        record.measured = deviation((mass - grams).abs(), "g", tol);
        record.verdict = if (mass - grams).abs() > tol {
            Judged::Fail
        } else {
            Judged::Pass
        };
        records.push(record);
        if (mass - grams).abs() > tol {
            lines.push(format!("FAIL: mass {mass:.3} g of {part} ({volume:.1} mm3 x {} g/cm3), declared {declared} g (diff {:+.3} > {} g, {basis}) -- Hint: a size differs from the drawing, or the density is not the material's; fix the model, not the mass", crate::scad_render::general_six(density), mass - grams, crate::scad_render::general_six(tol)));
            failed = true;
        } else {
            lines.push(format!(
                "OK: mass {mass:.3} g = declared {declared} g at {} g/cm3 (tol {}, {basis})",
                crate::scad_render::general_six(density),
                crate::scad_render::general_six(tol)
            ));
        }
    }
    // A PASS without a traceable record (missing hash) must not pass: its `INCONCLUSIVE:` line
    // makes check-dimensions INCONCLUSIVE (exit 5).
    let mut values = Vec::new();
    for record in &records {
        if let Err(message) = crate::check_fits::push_record(record, &mut values) {
            lines.push(message);
        } else if record.verdict == Judged::Pass
            && values
                .last()
                .is_some_and(|value| value["verdict"] == "INCONCLUSIVE")
        {
            lines.push(format!(
                "INCONCLUSIVE: volume_formula: no traceable source for {}",
                record.id
            ));
        }
    }
    (lines, failed, values)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// check() on scratch p.stl / p.scad files so the records carry real digests.
    fn traced(src: &str, volume: f64) -> (Vec<String>, bool, Vec<Value>) {
        let root =
            std::env::temp_dir().join(format!("scad-vol-rec-{}", scad_core::unique_suffix()));
        std::fs::create_dir_all(&root).unwrap_or_default();
        std::fs::write(root.join("p.stl"), "solid p\nendsolid p\n").unwrap_or_default();
        std::fs::write(root.join("p.scad"), src).unwrap_or_default();
        let result = check(
            &root.join("p.stl"),
            &root.join("p.scad"),
            src,
            volume,
            0.0,
            12.0,
            2.0,
        );
        let _ = std::fs::remove_dir_all(&root);
        result
    }

    #[test]
    fn volume_record_with_an_unhashed_requirement_cannot_pass() {
        let mut record = Record::new(
            "volume check",
            "volume_formula",
            env!("CARGO_PKG_VERSION"),
            Judged::Pass,
            EvidenceClass::Measured,
        );
        record.derived_from.requirement_source = Some(Source {
            name: "part.scad".into(),
            sha256: None,
        });
        let mut records = Vec::new();
        crate::check_fits::push_record(&record, &mut records).unwrap();
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
    }

    #[test]
    fn evaluates_arithmetic_and_faceted_primitives() {
        let cylinder = evaluate("cyl(3, 10, 12)", 0.0, 12.0, 2.0).unwrap();
        let expected = 12.0 / 2.0 * 9.0 * (std::f64::consts::PI / 6.0).sin() * 10.0;
        assert!((cylinder - expected).abs() < 1e-10);
        assert!(
            (evaluate("40*30*10 - cyl(3, 10, 12)", 0.0, 12.0, 2.0).unwrap()
                - (12_000.0 - expected))
                .abs()
                < 1e-9
        );
        assert!(
            (evaluate("sqrt(9) + sin(30)^2 + cos(60)", 0.0, 12.0, 2.0).unwrap() - 3.75).abs()
                < 1e-10
        );
    }

    #[test]
    fn rejects_unknown_or_executable_expressions() {
        for expr in ["x + 1", "__import__('os')", "open(1)", "1 / 0", "1e999"] {
            assert!(evaluate(expr, 0.0, 12.0, 2.0).is_err(), "{expr}");
        }
        assert_eq!(
            evaluate("L*W*H", 0.0, 12.0, 2.0).unwrap_err(),
            "'L' is not a number, + - * / ^ ( ), PI or one of circle, cone, cos, cyl, sin, sphere, sqrt, tan"
        );
        let unsafe_expr = "__import__('os').system('touch /tmp/pwned')";
        assert_eq!(
            evaluate(unsafe_expr, 0.0, 12.0, 2.0).unwrap_err(),
            format!(
                "'{unsafe_expr}' is not a number, + - * / ^ ( ), PI or one of circle, cone, cos, cyl, sin, sphere, sqrt, tan"
            )
        );
    }

    #[test]
    fn rejects_excessive_nesting_and_fragment_counts() {
        let nested = format!(
            "{}1{}",
            "(".repeat(MAX_PARSE_DEPTH + 1),
            ")".repeat(MAX_PARSE_DEPTH + 1)
        );
        assert!(
            evaluate(&nested, 0.0, 12.0, 2.0)
                .unwrap_err()
                .contains("nesting")
        );
        assert!(evaluate("sphere(2, 100001)", 0.0, 12.0, 2.0).is_err());
    }

    #[test]
    fn reports_volume_and_mass_declarations() {
        let src = "// EXPECTED_VOLUME: 2*3*4\n// EXPECTED_MASS: 0.03 @ 1.25";
        let (lines, failed, _) = traced(src, 24.0);
        assert!(!failed);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("OK: volume 24.000"));
        assert!(lines[1].starts_with("OK: mass 0.030 g"));
    }

    #[test]
    fn pi_needs_tolerance_and_volume_mismatch_fails() {
        let (_, missing_tolerance, _) = traced("// EXPECTED_VOLUME: PI*2^2*10", 125.0);
        assert!(missing_tolerance);
        let (lines, failed, _) = traced("// EXPECTED_VOLUME: 200", 100.0);
        assert!(failed);
        assert!(lines[0].contains("a hole, pocket, wall or length differs"));
    }

    #[test]
    fn declared_tolerance_uses_python_compact_float_format() {
        let (lines, failed, _) = traced(
            "// EXPECTED_MASS: 2.95 @ 1.24\n// EXPECTED_MASS_TOL: 1%",
            2_379.0,
        );
        assert!(!failed);
        assert!(lines[0].contains("declared 1%"), "{}", lines[0]);
    }

    // Formula registry MASS-002/004/005 reference: the faceted primitives are a prism A h and
    // a pyramid frustum h/3 (A1 + A2 + sqrt(A1 A2)) of the regular n-gon A = n/2 r^2 sin(2 pi/n);
    // as n grows they reach the ideal pi r^2 h, 4/3 pi r^3 and 1/3 pi r^2 h (OpenStax Calculus 1,
    // sec. 6.2).
    #[test]
    fn formula_mass_002_004_005_reference_faceted_and_ideal_volumes() {
        use std::f64::consts::PI;
        let eval = |e: &str| evaluate(e, 0.0, 12.0, 2.0).unwrap_or(f64::NAN);
        let rel = |a: f64, b: f64| ((a - b) / b).abs();
        // Prism of a hexagon: A = 6/2 r^2 sin 60 deg.
        let hex = 3.0 * 25.0 * (PI / 3.0).sin();
        assert!(rel(eval("cyl(5, 10, 6)"), hex * 10.0) < 1e-12);
        // Pyramid (cone to a point) is A h / 3; a frustum is the difference of two similar pyramids.
        assert!(rel(eval("cone(5, 0, 12, 6)"), hex * 12.0 / 3.0) < 1e-12);
        let small = 3.0 * 6.25 * (PI / 3.0).sin(); // r = 2.5: the pyramid cut at half height
        assert!(
            rel(
                eval("cone(5, 2.5, 6, 6)"),
                hex * 12.0 / 3.0 - small * 6.0 / 3.0
            ) < 1e-12
        );
        // Ideal limits.
        assert!(rel(eval("cyl(5, 10, 100000)"), PI * 25.0 * 10.0) < 1e-8);
        assert!(rel(eval("cone(5, 0, 12, 100000)"), PI * 25.0 * 12.0 / 3.0) < 1e-8);
        assert!(rel(eval("sphere(5, 100000)"), 4.0 / 3.0 * PI * 125.0) < 1e-6);
    }

    #[test]
    fn formula_mass_002_004_005_negative_ideal_volume_is_not_the_faceted_mesh() {
        use std::f64::consts::PI;
        let (_, failed, _) = traced("// EXPECTED_VOLUME: cyl(5, 10, 6)", PI * 25.0 * 10.0);
        assert!(
            failed,
            "an ideal cylinder volume passed a hexagonal prism formula"
        );
        let (_, failed, _) = traced("// EXPECTED_VOLUME: sphere(5, 8)", 4.0 / 3.0 * PI * 125.0);
        assert!(failed);
    }

    const SRC: &str = "// EXPECTED_VOLUME: 2*3*4\n// EXPECTED_VOLUME: cyl(1, 2, 6)\n// EXPECTED_MASS: 0.03 @ 1.25";

    #[test]
    fn volume_records_are_measured_schema_valid_and_traced() {
        let (_, failed, records) = traced(SRC, 24.0);
        assert!(failed, "cyl(1, 2, 6) != 24");
        assert_eq!(records.len(), 3);
        assert!(crate::records_schema_valid("check-dimensions", &records));
        let r = &records[0];
        assert_eq!(r["id"], "p.scad EXPECTED_VOLUME[2*3*4]");
        assert_eq!(r["check"], "volume_formula");
        assert_eq!(r["verdict"], "PASS");
        assert_eq!(r["evidence_class"], "MEASURED");
        assert_eq!(r["formulas"], serde_json::json!(["MASS-011"]));
        assert_eq!(r["measured"]["unit"], "mm^3");
        assert_eq!(r["measured"]["sense"], "at_most");
        let g = &r["derived_from"]["geometry"][0];
        assert_eq!(g["sha256"].as_str().map(str::len), Some(64));
        let requirement_sha = r["derived_from"]["requirement_source"]["sha256"].as_str();
        assert!(requirement_sha.is_some_and(|sha| {
            sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        }));
        assert_eq!(records[1]["verdict"], "FAIL");
        assert_eq!(
            records[1]["formulas"],
            serde_json::json!(["MASS-011", "MASS-002", "NUM-003"])
        );
        let m = &records[2];
        assert_eq!(m["formulas"], serde_json::json!(["MASS-007", "MASS-011"]));
        assert_eq!(
            m["derived_from"]["material_source"]["sha256"],
            r["derived_from"]["requirement_source"]["sha256"]
        );
        let material_sha = m["derived_from"]["material_source"]["sha256"].as_str();
        assert!(material_sha.is_some_and(|sha| {
            sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        }));
    }

    #[test]
    fn volume_pass_without_geometry_hash_never_passes() {
        // Paths that do not exist: no digest, so the PASS cannot be traced.
        let (lines, failed, records) = check(
            Path::new("missing/p.stl"),
            Path::new("missing/p.scad"),
            "// EXPECTED_VOLUME: 2*3*4",
            24.0,
            0.0,
            12.0,
            2.0,
        );
        assert!(!failed && records.is_empty());
        assert!(
            lines[1].starts_with("INCONCLUSIVE: volume_formula: no validation record"),
            "{lines:?}"
        );
        // A FAIL stays a FAIL and adds no line.
        let (lines, failed, _) = check(
            Path::new("missing/p.stl"),
            Path::new("missing/p.scad"),
            "// EXPECTED_VOLUME: 200",
            24.0,
            0.0,
            12.0,
            2.0,
        );
        assert!(failed && lines.len() == 1);
    }

    #[test]
    fn volume_and_mass_records_of_one_scad_are_not_independent() {
        let trace = Trace {
            geometry: Geometry {
                path: "p.stl".into(),
                sha256: Some("a".repeat(64)),
                repaired: false,
            },
            scad: Source {
                name: "p.scad".into(),
                sha256: Some("b".repeat(64)),
            },
        };
        let a = trace.record("EXPECTED_VOLUME[1]", Judged::Pass);
        let b = trace.record("EXPECTED_MASS[1 @ 1]", Judged::Pass);
        assert!(!scad_core::record::independent(&a, &b));
    }
}
