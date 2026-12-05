//! Safe evaluator for the `EXPECTED_VOLUME` and `EXPECTED_MASS` comments.
//!
//! This mirrors the pinned Python oracle's deliberately small arithmetic
//! language. Expressions are tokenized and parsed locally; no SCAD/Python
//! evaluation or variable lookup is performed.

use regex::Regex;
use scad_core::tessellation;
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

#[allow(clippy::cast_possible_truncation)]
pub(super) fn check(
    part: &str,
    source: &str,
    volume: f64,
    fn_: f64,
    fa: f64,
    fs: f64,
) -> (Vec<String>, bool) {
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
        lines.push(format!("FAIL: cannot read declaration `{line}` -- Hint: write // EXPECTED_VOLUME: <formula in mm3>, // EXPECTED_VOLUME_TOL: <p>%, // EXPECTED_MASS: <g> @ <g/cm3>, // EXPECTED_MASS_TOL: <p>%"));
        failed = true;
    }
    for expr in volumes {
        let want = match evaluate(&expr, fn_, fa, fs) {
            Ok(want) => want,
            Err(error) => {
                lines.push(format!("FAIL: cannot read EXPECTED_VOLUME `{expr}`: {error} -- Hint: write the formula with literal numbers (copy them from the drawing), e.g. 40*30*10 - cyl(3, 10)"));
                failed = true;
                continue;
            }
        };
        if PI_MARKER.is_match(&expr) && tolerance.is_none() {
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
        if !grams.is_finite() || !density.is_finite() || density <= 0.0 || !mass.is_finite() {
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
    (lines, failed)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (lines, failed) = check("p.stl", src, 24.0, 0.0, 12.0, 2.0);
        assert!(!failed);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("OK: volume 24.000"));
        assert!(lines[1].starts_with("OK: mass 0.030 g"));
    }

    #[test]
    fn pi_needs_tolerance_and_volume_mismatch_fails() {
        let (_, missing_tolerance) = check(
            "p.stl",
            "// EXPECTED_VOLUME: PI*2^2*10",
            125.0,
            0.0,
            12.0,
            2.0,
        );
        assert!(missing_tolerance);
        let (lines, failed) = check("p.stl", "// EXPECTED_VOLUME: 200", 100.0, 0.0, 12.0, 2.0);
        assert!(failed);
        assert!(lines[0].contains("a hole, pocket, wall or length differs"));
    }

    #[test]
    fn declared_tolerance_uses_python_compact_float_format() {
        let (lines, failed) = check(
            "p.stl",
            "// EXPECTED_MASS: 2.95 @ 1.24\n// EXPECTED_MASS_TOL: 1%",
            2_379.0,
            0.0,
            12.0,
            2.0,
        );
        assert!(!failed);
        assert!(lines[0].contains("declared 1%"), "{}", lines[0]);
    }
}
