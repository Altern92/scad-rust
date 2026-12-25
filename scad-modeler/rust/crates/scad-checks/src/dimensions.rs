//! Compare an exported STL bounding box, volume and mass with declared SCAD measurements.

use crate::volume_formula;
use regex::Regex;
use scad_core::record::{
    Bound, EvidenceClass, Geometry, Interval, Judged, Measured, Record, Sense, Source,
};
use scad_core::{Checked, Outcome, Verdict, formula, tessellation};
use scad_mesh;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("gauge", 5), ("missing", 2)],
};

/// Relative allowance for double rounding in OpenSCAD's vertex arithmetic (translate, rotate,
/// sin/cos): far above a few ulp, far below any modelled feature.
const NUMERIC_REL: f64 = 1e-9;

/// What every dimensions record of one STL is derived from.
struct Origin {
    name: String,
    geometry: Geometry,
    requirement: Source,
}

impl Origin {
    fn new(stl: &Path, scad: &Path) -> Self {
        Self {
            name: stl
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned(),
            geometry: Geometry {
                path: stl.display().to_string(),
                sha256: crate::validate::hash(stl),
                repaired: false,
            },
            requirement: Source {
                name: scad.display().to_string(),
                sha256: crate::validate::hash(scad),
            },
        }
    }

    fn record(&self, what: &str, verdict: Judged, class: EvidenceClass) -> Record {
        let mut record = Record::new(
            format!("dimensions {} {what}", self.name),
            "dimensions",
            env!("CARGO_PKG_VERSION"),
            verdict,
            class,
        );
        record.derived_from.geometry = vec![self.geometry.clone()];
        record.derived_from.solver = Some("scad-mesh bbox".into());
        record.derived_from.requirement_source = Some(self.requirement.clone());
        record
    }

    /// A FAIL with no measurement (unreadable declaration, volume): keeps validate from showing
    /// only the passing records of a failed check.
    fn failed(&self, what: &str, outcome: Outcome) -> Outcome {
        let mut records = Vec::new();
        let _ = scad_core::record::push(
            &self.record(what, Judged::Fail, EvidenceClass::Unknown),
            &mut records,
        );
        with_records(outcome, records)
    }
}

fn with_records(outcome: Outcome, records: Vec<Value>) -> Outcome {
    Outcome {
        json: Some(json!({ "records": records })),
        ..outcome
    }
}
#[cfg(test)]
const FLOOR: f64 = 0.005;

fn usage(msg: String) -> Outcome {
    Outcome::new(Verdict::Usage(msg.clone()), vec![]).with_stderr(vec![format!("ERROR: {msg}")])
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| e.to_string())
}

fn number_list(text: &str) -> Option<Vec<f64>> {
    text.split(',')
        .map(|v| v.trim().parse::<f64>().ok())
        .collect()
}

fn declaration(path: &Path, name: &str, count: usize) -> Result<Option<Vec<f64>>, String> {
    let txt = read_text(path)?;
    let re = Regex::new(&format!(
        r"(?m)^[ \t]*//[ \t]*{}[ \t]*:[ \t]*\[([^\]]*)\]",
        name
    ))
    .map_err(|e| e.to_string())?;
    let Some(c) = re.captures(&txt) else {
        return Ok(None);
    };
    let vals = number_list(c.get(1).map_or("", |m| m.as_str()));
    match vals {
        Some(v) if v.len() == count => Ok(Some(v)),
        _ => Err(c
            .get(0)
            .map_or_else(|| name.to_owned(), |m| m.as_str().to_owned())),
    }
}

/// Half a unit in the last printed decimal of each EXPECTED_BBOX value: `67.95` states the
/// extent only to +-0.005 mm. An exponent form or an unreadable line gives 0 (taken as exact).
fn declared_resolution(path: &Path) -> [f64; 3] {
    let text = read_text(path).unwrap_or_default();
    let Ok(re) = Regex::new(r"(?m)^[ \t]*//[ \t]*EXPECTED_BBOX[ \t]*:[ \t]*\[([^\]]*)\]") else {
        return [0.0; 3];
    };
    let Some(list) = re.captures(&text).and_then(|c| c.get(1)) else {
        return [0.0; 3];
    };
    let mut out = [0.0; 3];
    for (slot, token) in out.iter_mut().zip(list.as_str().split(',')) {
        let token = token.trim();
        if !token.contains(['e', 'E']) {
            let places = token.split_once('.').map_or(0, |(_, frac)| frac.len());
            *slot = 0.5 * 10f64.powi(-i32::try_from(places).unwrap_or(i32::MAX));
        }
    }
    out
}

/// Every `$fn`/`$fa`/`$fs` assignment `check-dimensions` reads, in order (includes first, then the
/// file's own lines; any indentation; `//` comments stripped). The last one of a name wins. Only values
/// really found are returned, never defaults; `check-limits` locks exactly these.
pub(crate) fn found_resolution_vars(path: &Path) -> Vec<(String, f64)> {
    fn walk(path: &Path, depth: u8, seen: &mut Vec<PathBuf>) -> Vec<(String, f64)> {
        if depth > 1 || seen.iter().any(|p| p == path) {
            return vec![];
        }
        seen.push(path.to_path_buf());
        let Ok(text) = read_text(path) else {
            return vec![];
        };
        let include = Regex::new(r"^\s*(?:include|use)\s*<([^>]+)>").ok();
        let vars = Regex::new(r"\$(fn|fa|fs)\s*=\s*([0-9.eE+\-]+)\s*;").ok();
        let mut inherited = Vec::new();
        let mut local = Vec::new();
        for line in text.lines() {
            let line = line.split("//").next().unwrap_or("");
            if let Some(c) = include.as_ref().and_then(|r| r.captures(line))
                && depth == 0
            {
                let child = path
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join(c.get(1).map_or("", |m| m.as_str()));
                if child.is_file() {
                    inherited.extend(walk(&child, depth + 1, seen));
                }
            }
            if let Some(re) = vars.as_ref() {
                for c in re.captures_iter(line) {
                    if let (Some(k), Some(v)) = (
                        c.get(1),
                        c.get(2).and_then(|m| m.as_str().parse::<f64>().ok()),
                    ) {
                        local.push((k.as_str().to_owned(), v));
                    }
                }
            }
        }
        inherited.extend(local);
        inherited
    }
    walk(path, 0, &mut Vec::new())
}

fn parsed_vars(path: &Path) -> (f64, f64, f64, String) {
    let found = found_resolution_vars(path);
    let lookup = |key: &str, default| {
        found
            .iter()
            .rfind(|(k, _)| k == key)
            .map_or(default, |(_, v)| *v)
    };
    let source = if found.is_empty() {
        "OpenSCAD defaults ($fa=12, $fs=2) -- none declared".to_owned()
    } else {
        format!(
            "parsed from {} (or its includes)",
            path.file_name().and_then(|v| v.to_str()).unwrap_or("")
        )
    };
    (
        lookup("fn", 0.0),
        lookup("fa", 12.0),
        lookup("fs", 2.0),
        source,
    )
}

/// Primitives that never produce a curve.
const STRAIGHT_PRIMITIVES: &[&str] = &["cube", "square", "polyhedron"];

/// Is the argument text `rest` (just after a call's `(`) a numeric literal, with no variables, calls or
/// loops? Only `points=`, `paths=` and `convexity=` may appear as argument names.
fn literal_arguments(rest: &str) -> bool {
    let mut depth = 1usize;
    let mut end = None;
    for (i, ch) in rest.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(end) = end else {
        return false;
    };
    let mut args = rest[..end].to_string();
    for name in ["points", "paths", "convexity"] {
        args = args
            .replace(&format!("{name}="), "")
            .replace(&format!("{name} ="), "");
    }
    let chars: Vec<char> = args.chars().collect();
    chars.iter().enumerate().all(|(i, &c)| {
        if c == 'e' || c == 'E' {
            // an exponent sits between a digit (or '.') and a digit or sign; a bare `e` is a variable
            let before = i > 0 && (chars[i - 1].is_ascii_digit() || chars[i - 1] == '.');
            let after = chars
                .get(i + 1)
                .is_some_and(|n| n.is_ascii_digit() || *n == '+' || *n == '-');
            before && after
        } else {
            c.is_ascii_digit() || c.is_whitespace() || "[],.+-".contains(c)
        }
    })
}

/// Calls that neither create a curve nor hide one: transforms, booleans, control flow, math builtins.
const NEUTRAL_CALLS: &[&str] = &[
    "translate",
    "rotate",
    "scale",
    "mirror",
    "multmatrix",
    "union",
    "difference",
    "intersection",
    "color",
    "hull",
    "minkowski",
    "linear_extrude",
    "resize",
    "render",
    "projection",
    "group",
    "children",
    "echo",
    "assert",
    "for",
    "intersection_for",
    "if",
    "else",
    "let",
    "each",
    "function",
    "abs",
    "sign",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "floor",
    "round",
    "ceil",
    "ln",
    "log",
    "exp",
    "pow",
    "sqrt",
    "min",
    "max",
    "len",
    "norm",
    "cross",
    "concat",
    "lookup",
    "str",
    "chr",
    "ord",
    "search",
    "is_undef",
    "is_list",
    "is_num",
    "is_bool",
    "is_string",
    "is_function",
    "is_object",
    "rands",
    "version",
    "version_num",
    "parent_module",
];

/// Number of straight primitives in `path` and the files it includes/uses (one level, like
/// `found_resolution_vars`), or `None` when a curve cannot be ruled out: an unknown module, `import`,
/// `surface`, `text`, `rotate_extrude`, `cylinder`, `sphere`, any `offset` that is not `offset(delta=...)`,
/// a deeper include, or an include that cannot be read. Modules defined in the same file are resolved.
fn straight_primitive_count(path: &Path, depth: u8) -> Option<usize> {
    if depth > 1 {
        return None;
    }
    let raw = read_text(path).ok()?;
    let txt = Regex::new(r"(?s)/\*.*?\*/|//[^\n]*")
        .ok()?
        .replace_all(&raw, "")
        .into_owned();
    let include = Regex::new(r"(?m)^\s*(?:include|use)\s*<([^>]+)>").ok()?;
    let call = Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*\(").ok()?;
    let define = Regex::new(r"\b(?:module|function)\s+([A-Za-z_][A-Za-z0-9_]*)").ok()?;
    let defined: std::collections::HashSet<&str> = define
        .captures_iter(&txt)
        .filter_map(|c| c.get(1).map(|m| m.as_str()))
        .collect();
    let mut count = 0;
    for c in include.captures_iter(&txt) {
        let child = path
            .parent()
            .unwrap_or(Path::new("."))
            .join(c.get(1).map_or("", |m| m.as_str()));
        count += straight_primitive_count(&child, depth + 1)?;
    }
    for c in call.captures_iter(&txt) {
        let (Some(whole), Some(name)) = (c.get(0), c.get(1)) else {
            return None;
        };
        let name = name.as_str();
        if STRAIGHT_PRIMITIVES.contains(&name) {
            count += 1;
        } else if name == "polygon" {
            if !literal_arguments(&txt[whole.end()..]) {
                return None;
            }
            count += 1;
        } else if name == "offset" {
            if !txt[whole.end()..].trim_start().starts_with("delta") {
                return None;
            }
        } else if name == "linear_extrude" && txt.contains("twist") {
            return None; // a twisted extrusion has curved sides
        } else if !NEUTRAL_CALLS.contains(&name) && !defined.contains(name) {
            return None;
        }
    }
    Some(count)
}

/// May the part have a curved surface (so the mesh is a tessellation of it)? Only a source with at least
/// one primitive, all of them known to be straight, rules curves out.
fn may_have_curve(path: &Path) -> bool {
    !straight_primitive_count(path, 0).is_some_and(|n| n > 0)
}

fn uses_offset_delta(path: &Path, seen: &mut Vec<PathBuf>) -> bool {
    if seen.iter().any(|p| p == path) {
        return false;
    }
    seen.push(path.to_path_buf());
    let Ok(txt) = read_text(path) else {
        return false;
    };
    if Regex::new(r"\boffset\s*\([^)]*\bdelta").is_ok_and(|r| r.is_match(&txt)) {
        return true;
    }
    let Ok(re) = Regex::new(r"(?m)^\s*(?:use|include)\s*<([^>]+)>") else {
        return false;
    };
    re.captures_iter(&txt).any(|c| {
        let child = path
            .parent()
            .unwrap_or(Path::new("."))
            .join(c.get(1).map_or("", |m| m.as_str()));
        uses_offset_delta(&child, seen)
    })
}

/// Scalar assignments visible in `path`: its `include <...>` files first (recursively; `use` imports no
/// variables), then its own; an assignment may be an arithmetic expression of earlier scalars.
fn scalar_assignments(
    path: &Path,
    seen: &mut std::collections::HashSet<PathBuf>,
    scalars: &mut std::collections::HashMap<String, f64>,
) {
    if !seen.insert(path.to_path_buf()) {
        return;
    }
    let Ok(raw) = read_text(path) else { return };
    let Ok(comments) = Regex::new(r"(?s)/\*.*?\*/|//[^\n]*") else {
        return;
    };
    let txt = comments.replace_all(&raw, "").into_owned();
    let (Ok(include), Ok(assign)) = (
        Regex::new(r"^\s*include\s*<([^>]+)>"),
        Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*=\s*([^;=]+);"),
    ) else {
        return;
    };
    for line in txt.lines() {
        if let Some(c) = include.captures(line) {
            let child = path.parent().unwrap_or(Path::new(".")).join(&c[1]);
            scalar_assignments(&child, seen, scalars);
        } else {
            for c in assign.captures_iter(line) {
                if let Some(v) = eval_expr(&c[2], scalars) {
                    scalars.insert(c[1].to_owned(), v);
                }
            }
        }
    }
}

fn eval_scalar(expr: &str, path: &Path) -> Option<f64> {
    let mut scalars = std::collections::HashMap::new();
    scalar_assignments(path, &mut std::collections::HashSet::new(), &mut scalars);
    eval_expr(expr, &scalars)
}

fn eval_expr(expr: &str, scalars: &std::collections::HashMap<String, f64>) -> Option<f64> {
    let token = Regex::new(
        r"[A-Za-z_][A-Za-z0-9_]*|(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+\-]?[0-9]+)?|[()+*/\-]",
    )
    .ok()?;
    let tokens: Vec<String> = token
        .find_iter(expr)
        .map(|m| m.as_str().to_owned())
        .collect();
    let mut values = Vec::<f64>::new();
    let mut ops = Vec::<String>::new();
    let prec = |op: &str| if op == "*" || op == "/" { 2 } else { 1 };
    let apply = |values: &mut Vec<f64>, op: &str| -> Option<()> {
        let b = values.pop()?;
        let a = values.pop()?;
        values.push(match op {
            "+" => a + b,
            "-" => a - b,
            "*" => a * b,
            "/" if b != 0.0 => a / b,
            _ => return None,
        });
        Some(())
    };
    let mut expect_value = true;
    for t in tokens {
        if let Ok(v) = t.parse::<f64>() {
            values.push(v);
            expect_value = false;
        } else if let Some(v) = scalars.get(&t) {
            values.push(*v);
            expect_value = false;
        } else if t == "(" {
            ops.push(t);
            expect_value = true;
        } else if t == ")" {
            while ops.last().is_some_and(|o| o != "(") {
                apply(&mut values, &ops.pop()?)?;
            }
            if ops.pop().as_deref() != Some("(") {
                return None;
            }
            expect_value = false;
        } else if ["+", "-", "*", "/"].contains(&t.as_str()) {
            if expect_value && t == "-" {
                values.push(0.0);
            } else if expect_value {
                return None;
            }
            while ops.last().is_some_and(|o| o != "(" && prec(o) >= prec(&t)) {
                apply(&mut values, &ops.pop()?)?;
            }
            ops.push(t);
            expect_value = true;
        } else {
            return None;
        }
    }
    while let Some(op) = ops.pop() {
        apply(&mut values, &op)?;
    }
    (values.len() == 1 && values[0].is_finite()).then(|| values[0])
}

fn minkowski_sphere_term(path: &Path, global_fn: f64, fa: f64, fs: f64) -> f64 {
    let Ok(txt) = read_text(path) else { return 0.0 };
    let clean = Regex::new(r"(?s)/\*.*?\*/|//[^\n]*")
        .ok()
        .map_or_else(|| txt.clone(), |r| r.replace_all(&txt, "").into_owned());
    // Only interpret explicit sphere facets in non-module sources. This keeps
    // the tolerance conservative when caller scope could shadow a radius.
    if !clean.contains("minkowski") || clean.contains("module ") || clean.contains("module\t") {
        return 0.0;
    }
    let Ok(minkowski) = Regex::new(r"\bminkowski\s*\(") else {
        return 0.0;
    };
    let Ok(sphere) = Regex::new(r"\bsphere\s*\(") else {
        return 0.0;
    };
    let Ok(named_r) = Regex::new(r"(?:^|,)\s*r\s*=\s*([^,]+)") else {
        return 0.0;
    };
    let Ok(named_d) = Regex::new(r"(?:^|,)\s*d\s*=\s*([^,]+)") else {
        return 0.0;
    };
    let Ok(fn_re) = Regex::new(r"(?:^|,)\s*\$fn\s*=\s*([^,]+)") else {
        return 0.0;
    };
    let Ok(fa_re) = Regex::new(r"(?:^|,)\s*\$fa\s*=\s*([^,]+)") else {
        return 0.0;
    };
    let Ok(fs_re) = Regex::new(r"(?:^|,)\s*\$fs\s*=\s*([^,]+)") else {
        return 0.0;
    };
    let matching = |text: &str, open: usize, left: u8, right: u8| -> Option<usize> {
        let mut depth = 0usize;
        for (i, b) in text.as_bytes().iter().enumerate().skip(open) {
            if *b == left {
                depth += 1;
            }
            if *b == right {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    };
    let mut worst: f64 = 0.0;
    for mk in minkowski.find_iter(&clean) {
        let Some(open) = clean[mk.start()..mk.end()]
            .rfind('(')
            .map(|i| mk.start() + i)
        else {
            continue;
        };
        let Some(close) = matching(&clean, open, b'(', b')') else {
            continue;
        };
        let after = &clean[close + 1..];
        let whitespace = after.len() - after.trim_start().len();
        let brace = close + 1 + whitespace;
        if clean.as_bytes().get(brace) != Some(&b'{') {
            continue;
        }
        let Some(end) = matching(&clean, brace, b'{', b'}') else {
            continue;
        };
        for sm in sphere.find_iter(&clean[brace + 1..end]) {
            let start = brace + 1 + sm.start();
            let Some(open) = clean[start..brace + 1 + sm.end()]
                .rfind('(')
                .map(|i| start + i)
            else {
                continue;
            };
            let Some(close) = matching(&clean, open, b'(', b')') else {
                continue;
            };
            let args = &clean[open + 1..close];
            let r = named_r
                .captures(args)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str());
            let d = named_d
                .captures(args)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str());
            let positional = args.split(',').next().unwrap_or("").trim();
            let has_positional = !positional.is_empty() && !positional.contains('=');
            if (r.is_some() && d.is_some()) || (has_positional && (r.is_some() || d.is_some())) {
                continue;
            }
            let radius = r.or_else(|| {
                if d.is_none() && has_positional {
                    Some(positional)
                } else {
                    None
                }
            });
            let rad = if let Some(expr) = radius {
                eval_scalar(expr, path)
            } else {
                d.and_then(|expr| eval_scalar(expr, path)).map(|v| v / 2.0)
            };
            let Some(rad) = rad.filter(|v| *v > 0.0) else {
                continue;
            };
            let fn_expr = fn_re
                .captures(args)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str());
            let fn_ = match fn_expr {
                Some(expr) => eval_scalar(expr, path),
                None => Some(global_fn),
            };
            let Some(fn_) = fn_ else { continue };
            let fa_ = fa_re
                .captures(args)
                .and_then(|c| c.get(1))
                .and_then(|m| eval_scalar(m.as_str(), path))
                .unwrap_or(fa);
            let fs_ = fs_re
                .captures(args)
                .and_then(|c| c.get(1))
                .and_then(|m| eval_scalar(m.as_str(), path))
                .unwrap_or(fs);
            if fa_ <= 0.0 || fs_ <= 0.0 {
                continue;
            }
            let Ok(n) = tessellation::fragments_for_r(rad, fn_, fa_, fs_) else {
                continue;
            };
            worst = worst.max(2.0 * rad * (1.0 - (std::f64::consts::PI / f64::from(n)).cos()));
        }
    }
    worst
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    stl: &Path,
    scad: &Path,
    fn_override: Option<f64>,
    fa_override: Option<f64>,
    fs_override: Option<f64>,
    abs_tol: Option<f64>,
    rel_tol: Option<f64>,
    floor: f64,
) -> Outcome {
    run_impl(
        stl,
        scad,
        fn_override,
        fa_override,
        fs_override,
        abs_tol,
        rel_tol,
        floor,
        None,
    )
}

/// Compare declarations against a mesh already loaded by the caller.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_with_mesh(
    stl: &Path,
    scad: &Path,
    fn_override: Option<f64>,
    fa_override: Option<f64>,
    fs_override: Option<f64>,
    abs_tol: Option<f64>,
    rel_tol: Option<f64>,
    floor: f64,
    mesh: &scad_mesh::Mesh,
) -> Outcome {
    run_impl(
        stl,
        scad,
        fn_override,
        fa_override,
        fs_override,
        abs_tol,
        rel_tol,
        floor,
        Some(mesh),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_impl(
    stl: &Path,
    scad: &Path,
    fn_override: Option<f64>,
    fa_override: Option<f64>,
    fs_override: Option<f64>,
    abs_tol: Option<f64>,
    rel_tol: Option<f64>,
    floor: f64,
    supplied_mesh: Option<&scad_mesh::Mesh>,
) -> Outcome {
    if !stl.is_file() {
        return usage(format!("STL file not found: {}", stl.display()));
    }
    if !scad.is_file() {
        return usage(format!("SCAD file not found: {}", scad.display()));
    }
    let bbox_re = match Regex::new(
        r"^\s*//\s*EXPECTED_BBOX\s*:\s*\[\s*[0-9.eE+\-]+\s*,\s*[0-9.eE+\-]+\s*,\s*[0-9.eE+\-]+\s*\]",
    ) {
        Ok(r) => r,
        Err(e) => return usage(e.to_string()),
    };
    let bad = match scad_core::markers::unparsed(scad, "EXPECTED_BBOX", &bbox_re) {
        Ok(v) => v,
        Err(e) => return usage(format!("cannot read SCAD file {}: {e}", scad.display())),
    };
    let origin = Origin::new(stl, scad);
    if !bad.is_empty() {
        return origin.failed("declaration", Outcome::new(Verdict::Fail, bad.into_iter().map(|l| format!("FAIL: cannot read declaration `{l}` in {} -- write it as the documented form (numbers, not placeholders); an unreadable declaration is not a measured one -- Hint: write the declaration with literal numbers, e.g. // EXPECTED_BBOX: [40, 20, 10]", scad.display())).collect()));
    }
    let expected = match declaration(scad, "EXPECTED_BBOX", 3) {
        Ok(Some(v)) => match <[f64; 3]>::try_from(v) {
            Ok(a) => Some(a),
            Err(_) => {
                return origin.failed("declaration", Outcome::new(
                    Verdict::Fail,
                    vec![format!(
                        "FAIL: cannot read declaration in {} -- write it as the documented form (numbers, not placeholders); an unreadable declaration is not a measured one -- Hint: write the declaration with literal numbers, e.g. // EXPECTED_BBOX: [40, 20, 10]",
                        scad.display()
                    )],
                ));
            }
        },
        Ok(None) => None,
        Err(msg) => {
            return origin.failed("declaration", Outcome::new(
                Verdict::Fail,
                vec![format!(
                    "FAIL: cannot read declaration `{msg}` in {} -- write it as the documented form (numbers, not placeholders); an unreadable declaration is not a measured one -- Hint: write the declaration with literal numbers, e.g. // EXPECTED_BBOX: [40, 20, 10]",
                    scad.display()
                )],
            ));
        }
    };
    let scad_source = match read_text(scad) {
        Ok(text) => text,
        Err(error) => return usage(format!("cannot read SCAD file {}: {error}", scad.display())),
    };
    let has_volume_declaration = Regex::new(r"(?m)^[ 	]*//[ 	]*EXPECTED_(VOLUME|MASS)\b")
        .is_ok_and(|pattern| pattern.is_match(&scad_source));
    if expected.is_none() && !has_volume_declaration {
        return Outcome::new(
            Verdict::NotApplicable("missing".into()),
            vec![format!(
                "WARNING: no '// EXPECTED_BBOX: [x, y, z]' line in {}; skipping.",
                scad.display()
            )],
        );
    }
    let loaded_mesh;
    let mesh = if let Some(mesh) = supplied_mesh {
        mesh
    } else {
        loaded_mesh = match scad_mesh::load(stl) {
            Ok(mesh) => mesh,
            Err(error) => return usage(format!("cannot load mesh {}: {error}", stl.display())),
        };
        &loaded_mesh
    };
    let metrics = mesh.metrics();
    let Some([min, max]) = metrics.bounds else {
        return usage(format!("STL is empty or invalid: {}", stl.display()));
    };
    let (mink_fn, mink_fa, mink_fs, parsed_source) = parsed_vars(scad);
    let (fn_, fa, fs, source) =
        if fn_override.is_some() || fa_override.is_some() || fs_override.is_some() {
            (
                fn_override.unwrap_or(mink_fn),
                fa_override.unwrap_or(mink_fa),
                fs_override.unwrap_or(mink_fs),
                "CLI override".to_owned(),
            )
        } else {
            (mink_fn, mink_fa, mink_fs, parsed_source)
        };
    let (mut lines, volume_failed, volume_records) =
        volume_formula::check(stl, scad, &scad_source, metrics.volume.abs(), fn_, fa, fs);
    let volume_checked = volume_records
        .iter()
        .filter(|record| record["verdict"] == "PASS")
        .count();
    // Only volume_formula has written lines so far; its INCONCLUSIVE line is an untraceable PASS.
    let volume_inconclusive = lines.iter().any(|l| l.starts_with("INCONCLUSIVE:"));
    let Some(expected) = expected else {
        let verdict = if volume_failed {
            Verdict::Fail
        } else if volume_inconclusive {
            Verdict::Inconclusive("gauge".into())
        } else {
            Verdict::Passed(Checked::new(volume_checked).unwrap_or_else(|| {
                unreachable!("a passing volume-only check judged a declaration")
            }))
        };
        return volume_formula::attach(Outcome::new(verdict, lines), &volume_records);
    };
    let actual: [f64; 3] = std::array::from_fn(|i| max[i] - min[i]);
    let flat = abs_tol.is_some() || rel_tol.is_some();
    let mink = if flat {
        0.0
    } else {
        minkowski_sphere_term(scad, mink_fn, mink_fa, mink_fs)
    };
    // A source whose primitives are all straight has no tessellation error: no allowance for it.
    let curved = flat || may_have_curve(scad);
    let tess = |e: f64| {
        if curved {
            tessellation::bbox_error_bound(e, fn_, fa, fs)
        } else {
            Ok(0.0)
        }
    };
    let mut tolerances = if flat {
        expected.map(|e| abs_tol.unwrap_or(0.0).max(rel_tol.unwrap_or(0.0) * e.abs()))
    } else {
        expected.map(|e| tess(e).unwrap_or(f64::INFINITY).max(floor) + mink)
    };
    // P64: the part of each tolerance that is a proven bound (NUM-001 tessellation and
    // minkowski terms, or the flat tolerance the user declared); the 0.005 mm floor is empirical.
    let mut proven = if flat {
        tolerances
    } else {
        expected.map(|e| tess(e).map_or(0.0, |bound| bound + mink))
    };
    let mut basis;
    if flat {
        basis = format!(
            "flat tolerance max({} mm, {:.3}%)",
            abs_tol.unwrap_or(0.0),
            rel_tol.unwrap_or(0.0) * 100.0
        );
    } else {
        let facets: Vec<String> = expected
            .iter()
            .map(|e| {
                tessellation::fragments_for_r(e.abs() / 2.0, fn_, fa, fs)
                    .map_or("invalid".to_owned(), |n| n.to_string())
            })
            .collect();
        basis = format!(
            "tessellation bound, $fn={} $fa={} $fs={} ({}); facets/axis [{}], floor {} mm{}",
            fn_,
            fa,
            fs,
            source,
            facets.join(", "),
            floor,
            if mink > 0.0 {
                format!("; +{mink:.4} mm minkowski-sphere term")
            } else {
                String::new()
            },
        );
        if !curved {
            basis.push_str("; straight-only source: no tessellation allowance");
        }
        if let Ok(Some(declared)) = declared_tolerance(scad) {
            let label = format!(
                "declared EXPECTED_BBOX_TOL {:?} (tightening only; capped by the {})",
                declared, basis
            );
            let looser: Vec<_> = (0..3).filter(|&i| declared[i] > tolerances[i]).collect();
            tolerances = std::array::from_fn(|i| declared[i].min(tolerances[i]).max(floor));
            proven = std::array::from_fn(|i| declared[i].max(0.0).min(proven[i]));
            basis = label;
            if !looser.is_empty() {
                lines.push(format!(
                    "NOTE: EXPECTED_BBOX_TOL is looser than the derived bound on {} -- the derived bound is used there (a declaration can only tighten the gate).",
                    looser
                        .iter()
                        .map(|i| "XYZ".chars().nth(*i).unwrap_or('?'))
                        .collect::<String>()
                ));
            }
        }
    }
    let mut over = [floor; 3];
    let mut over_proven = [0.0; 3];
    if !flat && uses_offset_delta(scad, &mut Vec::new()) {
        over_proven = std::array::from_fn(|i| {
            tessellation::fragments_for_r(expected[i].abs() / 2.0, fn_, fa, fs).map_or(0.0, |n| {
                expected[i].abs() * ((std::f64::consts::PI / f64::from(n)).cos().recip() - 1.0)
            })
        });
        over = over_proven.map(|o| floor + o);
    }
    let scale = min
        .iter()
        .chain(max.iter())
        .fold(1.0_f64, |m, v| m.max(v.abs()));
    let numeric = NUMERIC_REL * scale;
    let resolution = declared_resolution(scad);
    let name = origin.name.as_str();
    let mut errors = Vec::new();
    let mut inconclusive = Vec::new();
    let mut records = Vec::new();
    for i in 0..3 {
        let diff = (actual[i] - expected[i]).abs();
        let mut tol = if flat || actual[i] <= expected[i] {
            tolerances[i]
        } else {
            over[i]
        };
        if !flat && actual[i] < expected[i] {
            tol += floor;
        }
        let axis = "XYZ".chars().nth(i).unwrap_or('?');
        let limit = if flat {
            tol
        } else if actual[i] > expected[i] {
            (over_proven[i] + numeric + resolution[i]).min(tol)
        } else {
            (proven[i] + numeric + resolution[i]).min(tol)
        };
        let judged = if diff > tol {
            Judged::Fail
        } else if diff <= limit {
            Judged::Pass
        } else {
            Judged::Inconclusive
        };
        let uncertainty = if judged == Judged::Pass || tol <= limit {
            Interval {
                lo: diff,
                hi: diff,
                bound: Bound::Proven,
                basis: "exact extent of the STL vertices".into(),
            }
        } else {
            Interval {
                lo: diff - (tol - limit),
                hi: diff,
                bound: Bound::Empirical,
                basis: format!(
                    "up to {:.4} mm may be numeric noise (the empirical {floor} mm floor)",
                    tol - limit
                ),
            }
        };
        let class = if flat {
            EvidenceClass::Measured
        } else {
            uncertainty.evidence_class()
        };
        let mut record = origin.record(&axis.to_string(), judged, class);
        record.formulas = if flat {
            vec![formula::NUM_007]
        } else {
            vec![formula::NUM_001, formula::NUM_007]
        };
        record.assumptions = vec![
            if flat {
                "declared flat tolerance (--abs-tol / --rel-tol), not a derived bound".to_owned()
            } else {
                format!("every curve is tessellated with {basis}")
            },
            format!("numeric allowance {NUMERIC_REL} x the largest coordinate for double rounding"),
            format!(
                "the declared {:?} mm states the extent to +-{} mm (its last printed decimal)",
                expected[i], resolution[i]
            ),
        ];
        record.measured = Some(Measured {
            value: diff,
            unit: "mm".into(),
            uncertainty: Some(uncertainty),
            limit,
            sense: Sense::AtMost,
        });
        if judged == Judged::Inconclusive {
            record.resolve = json!({"axis": axis.to_string(), "declare_mm": actual[i]});
            inconclusive.push(format!(
                "INCONCLUSIVE: {name} {axis}: extent {:.4} mm differs from the declared {:.4} mm by {diff:.4} mm, more than the proven bound {limit:.4} mm and within only the empirical {floor} mm floor -- Hint: fix the model, or declare the exact extent in EXPECTED_BBOX, then recheck",
                actual[i], expected[i]
            ));
        }
        if let Err(message) = scad_core::record::push(&record, &mut records) {
            inconclusive.push(message);
        }
        if diff > tol {
            errors.push(format!(
                "{}: expected {:.3} mm, got {:.3} mm (diff {:.4} mm > tol {:.4} mm{}",
                "XYZ".chars().nth(i).unwrap_or('?'),
                expected[i],
                actual[i],
                diff,
                tol,
                if actual[i] > expected[i] && !flat {
                    ", longer than declared: only offset(delta) on a curve can make a part longer)"
                } else {
                    ")"
                }
            ));
        }
    }
    if !errors.is_empty() {
        lines.push(format!("FAIL: {name} bbox mismatch [{basis}]:"));
        lines.extend(errors.into_iter().map(|error| format!("  - {error}")));
        lines.extend([
            "  Hint: fix the model or the EXPECTED_BBOX declaration -- do not widen the".to_owned(),
            "  tolerance to make this pass. Use --abs-tol only for a part whose".to_owned(),
            "  declared bbox is deliberately a rounded nominal.".to_owned(),
        ]);
    } else if !inconclusive.is_empty() || volume_inconclusive {
        lines.extend(inconclusive);
        if !volume_failed {
            return volume_formula::attach(
                with_records(
                    Outcome::new(Verdict::Inconclusive("gauge".into()), lines),
                    records,
                ),
                &volume_records,
            );
        }
    } else if !volume_failed {
        lines.push(format!(
            "OK: {name} bbox [{:.3}, {:.3}, {:.3}] within [{:.4}, {:.4}, {:.4}] mm ({basis})",
            actual[0], actual[1], actual[2], tolerances[0], tolerances[1], tolerances[2]
        ));
        return volume_formula::attach(
            with_records(
                Outcome::new(
                    Verdict::Passed(
                        Checked::new(records.len() + volume_checked)
                            .unwrap_or_else(|| unreachable!("bbox axes were judged")),
                    ),
                    lines,
                ),
                records,
            ),
            &volume_records,
        );
    }
    volume_formula::attach(
        with_records(Outcome::new(Verdict::Fail, lines), records),
        &volume_records,
    )
}

fn declared_tolerance(path: &Path) -> Result<Option<[f64; 3]>, String> {
    let txt = read_text(path)?;
    let re =
        Regex::new(r"(?m)^[ \t]*//[ \t]*EXPECTED_BBOX_TOL[ \t]*:[ \t]*(\[[^\]]*\]|[0-9.eE+\-]+)")
            .map_err(|e| e.to_string())?;
    let Some(value) = re
        .captures(&txt)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim())
    else {
        return Ok(None);
    };
    if let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        let Some(v) = number_list(inner) else {
            return Ok(None);
        };
        return Ok(<[f64; 3]>::try_from(v).ok());
    }
    Ok(value.parse::<f64>().ok().map(|x| [x; 3]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "scad-dimensions-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::create_dir(&p);
        p
    }
    fn write_box(path: &Path, x: f64, y: f64, z: f64) -> std::io::Result<()> {
        let mut s = String::new();
        let v = [
            [0., 0., 0.],
            [x, 0., 0.],
            [x, y, 0.],
            [0., y, 0.],
            [0., 0., z],
            [x, 0., z],
            [x, y, z],
            [0., y, z],
        ];
        for f in [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ] {
            s.push_str("facet normal 0 0 1\n outer loop\n");
            for i in f {
                s.push_str(&format!(" vertex {} {} {}\n", v[i][0], v[i][1], v[i][2]));
            }
            s.push_str(" endloop\nendfacet\n");
        }
        fs::write(path, format!("solid box\n{s}endsolid box\n"))
    }

    #[test]
    fn bbox_pass_counts_each_axis_comparison() -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let scad = d.join("part.scad");
        let stl = d.join("part.stl");
        fs::write(&scad, "// EXPECTED_BBOX: [40, 20, 10]\n")?;
        write_box(&stl, 40.0, 20.0, 10.0)?;
        let output = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert_eq!(
            output.verdict,
            Verdict::Passed(
                Checked::new(3).unwrap_or_else(|| unreachable!("checked count is positive"))
            )
        );
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn volume_only_pass_counts_volume_and_mass_comparisons()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let scad = d.join("part.scad");
        let stl = d.join("part.stl");
        fs::write(
            &scad,
            "// EXPECTED_VOLUME: 8000\n// EXPECTED_MASS: 10 @ 1.25\n",
        )?;
        write_box(&stl, 20.0, 20.0, 20.0)?;
        let output = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert_eq!(
            output.verdict,
            Verdict::Passed(
                Checked::new(2).unwrap_or_else(|| unreachable!("volume and mass were judged"))
            )
        );
        let _ = fs::remove_dir_all(d);
        Ok(())
    }
    #[test]
    fn box_pass_and_gross_mismatch() -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let scad = d.join("part.scad");
        let stl = d.join("part.stl");
        fs::write(
            &scad,
            "$fa = 2; $fs = 0.3;\n// EXPECTED_BBOX: [40, 20, 10]\n",
        )?;
        write_box(&stl, 40.0, 20.0, 10.0)?;
        assert!(
            run(&stl, &scad, None, None, None, None, None, FLOOR)
                .verdict
                .is_pass()
        );
        write_box(&stl, 30.0, 20.0, 10.0)?;
        assert_eq!(
            run(&stl, &scad, None, None, None, None, None, FLOOR).verdict,
            Verdict::Fail
        );
        let _ = fs::remove_dir_all(d);
        Ok(())
    }
    #[test]
    fn malformed_declaration_and_missing_input_are_usage_or_failures()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let scad = d.join("part.scad");
        let stl = d.join("part.stl");
        write_box(&stl, 1., 1., 1.)?;
        fs::write(&scad, "// EXPECTED_BBOX: [L, W, H]\n")?;
        assert_eq!(
            run(&stl, &scad, None, None, None, None, None, FLOOR).verdict,
            Verdict::Fail
        );
        assert!(matches!(
            run(
                &d.join("absent"),
                &scad,
                None,
                None,
                None,
                None,
                None,
                FLOOR
            )
            .verdict,
            Verdict::Usage(_)
        ));
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn minkowski_sphere_expression_has_the_expected_bound() -> Result<(), Box<dyn std::error::Error>>
    {
        let d = temp();
        let scad = d.join("part.scad");
        fs::write(
            &scad,
            "$fa = 2; $fs = 0.3;\nfillet = 2.5;\nminkowski() { cube(20); sphere(r = fillet / 2, $fn = 24); }\n",
        )?;
        let got = minkowski_sphere_term(&scad, 0.0, 2.0, 0.3);
        let expected = 2.5 * (1.0 - (std::f64::consts::PI / 24.0).cos());
        assert!((got - expected).abs() < 1e-12, "{got} != {expected}");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/dimensions_minkowski_sphere_pass/part.scad");
        assert!(
            read_text(&fixture)?.contains("fillet = 2.5"),
            "{}",
            fixture.display()
        );
        assert_eq!(eval_scalar("fillet / 2", &fixture), Some(1.25));
        let fixture_term = minkowski_sphere_term(&fixture, 0.0, 2.0, 0.3);
        assert!(
            (fixture_term - expected).abs() < 1e-12,
            "fixture {fixture_term} != {expected}"
        );
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn only_a_literal_polygon_rules_curves_out() {
        let d = temp();
        let check = |name: &str, src: &str| {
            let p = d.join(name);
            fs::write(&p, src).unwrap();
            may_have_curve(&p)
        };
        // computed polygon: points sampled from a circle, so the allowance stays
        assert!(check(
            "computed.scad",
            "linear_extrude(10) polygon([for (a=[0:7:359]) 50*[cos(a), sin(a)]]);"
        ));
        assert!(check(
            "named.scad",
            "pts=[[0,0],[1,0],[0,1]]; polygon(pts);"
        ));
        // a variable named e or E is not an exponent
        assert!(check(
            "var_e.scad",
            "for (e = rings) linear_extrude(10) polygon(e);"
        ));
        assert!(check("var_big_e.scad", "polygon(E);"));
        // negative control: a literal polygon is straight
        assert!(!check(
            "literal.scad",
            "linear_extrude(10) polygon([[0,0],[10,0],[0,10.5]]);"
        ));
        assert!(!check(
            "literal_named.scad",
            "polygon(points=[[0,0],[10,0],[0,-1e1]], paths=[[0,1,2]]);"
        ));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn minkowski_radius_forms_and_unsafe_scopes_are_covered() {
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/minkowski_radius_forms");
        let cases = [
            ("literal_arith.scad", 0.75, 16.0),
            ("diameter.scad", 1.25, 24.0),
            ("positional.scad", 1.5, 48.0),
            ("scalar_arith.scad", 0.95, 20.0),
            ("include_expr.scad", 0.75, 12.0),
            ("global_fafs.scad", 1.0, 13.0),
        ];
        for (file, radius, facets) in cases {
            let path = fixtures.join(file);
            let got = minkowski_sphere_term(&path, facets, 12.0, 0.5);
            let expected = 2.0 * radius * (1.0 - (std::f64::consts::PI / facets).cos());
            assert!((got - expected).abs() < 1e-6, "{file}: {got} != {expected}");
        }
        for file in [
            "skip_module_param.scad",
            "skip_module_no_fn.scad",
            "skip_function.scad",
            "skip_use.scad",
        ] {
            assert_eq!(
                minkowski_sphere_term(&fixtures.join(file), 0.0, 12.0, 0.5),
                0.0,
                "{file}"
            );
        }
        let tessellation_cases =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tessellation_minkowski_sphere");
        let expected = 2.0 * 1.25 * (1.0 - (std::f64::consts::PI / 24.0).cos());
        let got = minkowski_sphere_term(
            &tessellation_cases.join("case_minkowski.scad"),
            0.0,
            2.0,
            0.3,
        );
        assert!((got - expected).abs() < 1e-4, "{got} != {expected}");
        for file in ["case_plain.scad", "case_unresolvable.scad"] {
            assert_eq!(
                minkowski_sphere_term(&tessellation_cases.join(file), 0.0, 2.0, 0.3),
                0.0,
                "{file}"
            );
        }
    }

    #[test]
    fn declarations_require_exact_arity_and_tolerance_parses_scalar_or_vector()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let p = d.join("values.scad");
        fs::write(
            &p,
            "// EXPECTED_BBOX: [1, 2, 3]\n// EXPECTED_BBOX_TOL: [0.1, 0.2, 0.3]\n",
        )?;
        assert_eq!(declaration(&p, "EXPECTED_BBOX", 3)?, Some(vec![1., 2., 3.]));
        assert!(declaration(&p, "EXPECTED_BBOX", 2).is_err());
        assert_eq!(declared_tolerance(&p)?, Some([0.1, 0.2, 0.3]));
        fs::write(&p, "// EXPECTED_BBOX_TOL: 0.25\n")?;
        assert_eq!(declared_tolerance(&p)?, Some([0.25; 3]));
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn parsed_vars_honor_local_over_include_and_defaults() -> Result<(), Box<dyn std::error::Error>>
    {
        let d = temp();
        let child = d.join("settings.scad");
        let root = d.join("part.scad");
        fs::write(&child, "$fn=24; $fa=6;\n")?;
        fs::write(&root, "include <settings.scad>\n$fs=0.4; $fa=3;\n")?;
        assert_eq!(
            parsed_vars(&root),
            (
                24.,
                3.,
                0.4,
                "parsed from part.scad (or its includes)".into()
            )
        );
        fs::write(&root, "cube(1);\n")?;
        assert_eq!(
            parsed_vars(&root),
            (
                0.,
                12.,
                2.,
                "OpenSCAD defaults ($fa=12, $fs=2) -- none declared".into()
            )
        );
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn found_resolution_vars_returns_only_values_in_the_file_at_any_indentation()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let p = d.join("part.scad");
        fs::write(&p, "cube(1);\n")?;
        assert!(found_resolution_vars(&p).is_empty());
        fs::write(&p, "$fn = 64;\nmodule m() {\n  $fn = 5; // later\n}\n")?;
        assert_eq!(
            found_resolution_vars(&p),
            vec![("fn".to_owned(), 64.0), ("fn".to_owned(), 5.0)]
        );
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn curve_detection_needs_a_primitive_and_only_straight_ones()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let p = d.join("part.scad");
        let curved = |text: &str| -> Result<bool, std::io::Error> {
            fs::write(&p, text)?;
            Ok(may_have_curve(&p))
        };
        assert!(!curved("translate([1,2,3]) cube([max(1,2), 3, 4]);\n")?);
        assert!(!curved("module b() { cube(2); }\nb();\n")?);
        assert!(!curved("linear_extrude(2) offset(delta=1) square(3);\n")?);
        // negative controls: each keeps the allowance
        assert!(curved("// nothing but a comment\n")?);
        assert!(curved("cube(1); cylinder(r=1, h=1);\n")?);
        assert!(curved("cube(1); sphere(1);\n")?);
        assert!(curved("rotate_extrude() translate([4,0]) square(1);\n")?);
        assert!(curved("linear_extrude(2) offset(r=1) square(3);\n")?);
        assert!(curved("linear_extrude(9, twist=90) square(3);\n")?);
        assert!(curved("cube(1); mystery();\n")?);
        assert!(curved("cube(1); import(\"a.stl\");\n")?);
        assert!(!curved("// sphere(1);\ncube(1); // cylinder(1);\n")?);
        assert!(curved("include <missing.scad>\ncube(1);\n")?);
        fs::write(d.join("a.scad"), "include <b.scad>\n")?;
        fs::write(d.join("b.scad"), "cube(1);\n")?;
        assert!(curved("include <a.scad>\ncube(1);\n")?, "deeper include");
        fs::write(d.join("a.scad"), "cube(1);\n")?;
        assert!(!curved("include <a.scad>\n")?);
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn expression_precedence_and_offset_delta_detection_are_explicit()
    -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            eval_expr("2 + 3 * 4", &std::collections::HashMap::new()),
            Some(14.)
        );
        let d = temp();
        let p = d.join("offset.scad");
        fs::write(&p, "offset(delta=2) square(3);\n")?;
        let mut seen = Vec::new();
        assert!(uses_offset_delta(&p, &mut seen));
        assert!(!uses_offset_delta(&p, &mut seen));
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn flat_tolerance_is_inclusive_and_relative_tolerance_is_a_fraction()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let scad = d.join("part.scad");
        let stl = d.join("part.stl");
        fs::write(&scad, "// EXPECTED_BBOX: [10, 10, 10]\n")?;
        write_box(&stl, 10.125, 10., 10.)?;
        assert!(
            run(&stl, &scad, None, None, None, Some(0.125), None, FLOOR)
                .verdict
                .is_pass()
        );
        write_box(&stl, 5., 10., 10.)?;
        assert_eq!(
            run(&stl, &scad, None, None, None, Some(0.), Some(0.01), FLOOR).verdict,
            Verdict::Fail
        );
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn minkowski_only_counts_positive_spheres_inside_its_braces()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let p = d.join("m.scad");
        fs::write(&p, "minkowski() { cube(3); sphere(r=1, $fn=24); }\n")?;
        let expected = 2. * (1. - (std::f64::consts::PI / 24.).cos());
        assert!((minkowski_sphere_term(&p, 0., 12., 2.) - expected).abs() < 1e-12);
        fs::write(&p, "minkowski() { cube(3); sphere(r=0, $fn=24); }\n")?;
        assert_eq!(minkowski_sphere_term(&p, 0., 12., 2.), 0.);
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    /// The "tol T mm" the gate printed for axis X, or None when X passed.
    fn x_tol(out: &Outcome) -> Option<String> {
        let line = out.lines.iter().find(|l| l.contains("X: expected"))?;
        let rest = &line[line.find("> tol ")? + 6..];
        Some(rest[..rest.find(" mm")?].to_owned())
    }

    #[test]
    fn tolerance_gate_pins_shorter_longer_offset_and_minkowski_bounds()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let scad = d.join("part.scad");
        let stl = d.join("part.stl");
        let decl = "$fn = 8;\n// EXPECTED_BBOX: [40, 20, 10]\n";
        let derived = |p: &Path| {
            let (f, a, s, _) = parsed_vars(p);
            tessellation::bbox_error_bound(40.0, f, a, s)
                .unwrap_or(f64::INFINITY)
                .max(FLOOR)
        };
        // shorter than declared: derived bound + floor; longer without offset(delta): floor only
        fs::write(&scad, decl)?;
        let t = derived(&scad);
        write_box(&stl, 30.0, 20.0, 10.0)?;
        assert_eq!(
            x_tol(&run(&stl, &scad, None, None, None, None, None, FLOOR)),
            Some(format!("{:.4}", t + FLOOR))
        );
        write_box(&stl, 50.0, 20.0, 10.0)?;
        let out = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert_eq!(x_tol(&out), Some(format!("{FLOOR:.4}")));
        assert!(
            out.lines
                .iter()
                .any(|l| l.contains("facets/axis [8, 8, 8]")),
            "{:?}",
            out.lines
        );
        // inside the shorter bound passes, just outside fails
        write_box(&stl, 40.0 - (t + FLOOR) * 0.9, 20.0, 10.0)?;
        assert!(
            run(&stl, &scad, None, None, None, None, None, FLOOR)
                .verdict
                .is_pass()
        );
        write_box(&stl, 40.0 - (t + FLOOR) * 1.1, 20.0, 10.0)?;
        assert_eq!(
            run(&stl, &scad, None, None, None, None, None, FLOOR).verdict,
            Verdict::Fail
        );
        // offset(delta) on a curve may make the part longer by the polygon circumscription error
        fs::write(&scad, format!("{decl}offset(delta = 1) circle(5);\n"))?;
        let (f, a, s, _) = parsed_vars(&scad);
        let n = tessellation::fragments_for_r(20.0, f, a, s).map_err(|e| format!("{e:?}"))?;
        let over = FLOOR + 40.0 * ((std::f64::consts::PI / f64::from(n)).cos().recip() - 1.0);
        write_box(&stl, 50.0, 20.0, 10.0)?;
        assert_eq!(
            x_tol(&run(&stl, &scad, None, None, None, None, None, FLOOR)),
            Some(format!("{over:.4}"))
        );
        // a flat tolerance ignores the offset bound
        assert_eq!(
            x_tol(&run(&stl, &scad, None, None, None, Some(0.5), None, FLOOR)),
            Some("0.5000".to_owned())
        );
        // minkowski with an explicit sphere widens the bound by the sphere's facet error
        fs::write(
            &scad,
            format!("{decl}minkowski() {{ cube([38, 18, 8]); sphere(r = 1, $fn = 8); }}\n"),
        )?;
        let mink = 2.0 * (1.0 - (std::f64::consts::PI / 8.0).cos());
        let (f, a, s, _) = parsed_vars(&scad);
        assert!((minkowski_sphere_term(&scad, f, a, s) - mink).abs() < 1e-12);
        write_box(&stl, 30.0, 20.0, 10.0)?;
        let out = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert_eq!(
            x_tol(&out),
            Some(format!("{:.4}", derived(&scad) + mink + FLOOR))
        );
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    #[test]
    fn declared_tolerance_only_tightens_and_notes_looser_axes()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let scad = d.join("part.scad");
        let stl = d.join("part.stl");
        write_box(&stl, 30.0, 20.0, 10.0)?;
        fs::write(
            &scad,
            "$fn = 8;\n// EXPECTED_BBOX: [40, 20, 10]\n// EXPECTED_BBOX_TOL: 100\n",
        )?;
        let out = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert!(
            out.lines
                .iter()
                .any(|l| l.contains("looser than the derived bound on XYZ")),
            "{:?}",
            out.lines
        );
        fs::write(
            &scad,
            "$fn = 8;\n// EXPECTED_BBOX: [40, 20, 10]\n// EXPECTED_BBOX_TOL: 0.001\n",
        )?;
        let out = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert!(
            !out.lines.iter().any(|l| l.contains("looser than")),
            "{:?}",
            out.lines
        );
        // tightened below the floor: the floor wins, plus the shorter-side floor
        assert_eq!(x_tol(&out), Some(format!("{:.4}", 2.0 * FLOOR)));
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    // P66 (E9): one record per axis; the NUM-001 tessellation bound is proven, so BOUNDED.
    #[test]
    fn bbox_records_are_bounded_and_schema_valid() -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let (scad, stl) = (d.join("part.scad"), d.join("part.stl"));
        fs::write(&scad, "$fn = 8;\n// EXPECTED_BBOX: [40, 20, 10]\n")?;
        write_box(&stl, 40.0, 20.0, 10.0)?;
        let out = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert!(out.verdict.is_pass());
        let records = crate::schema_valid_records(&out);
        assert_eq!(records.len(), 3, "{records:#?}");
        for (r, axis) in records.iter().zip(["X", "Y", "Z"]) {
            assert_eq!(r["id"], format!("dimensions part.stl {axis}"));
            assert_eq!(r["check"], "dimensions");
            assert_eq!(r["verdict"], "PASS");
            assert_eq!(r["evidence_class"], "BOUNDED");
            assert_eq!(r["formulas"], json!(["NUM-001", "NUM-007"]));
            assert_eq!(r["measured"]["uncertainty"]["bound"], "proven");
            assert_eq!(r["measured"]["sense"], "at_most");
            let sha = r["derived_from"]["geometry"][0]["sha256"].as_str();
            assert_eq!(sha.map(str::len), Some(64));
            assert!(r["derived_from"]["requirement_source"]["sha256"].is_string());
            assert!(r["derived_from"]["requirement_source"]["name"].is_string());
        }
        // A flat --abs-tol is a declared limit, not a derived bound: MEASURED.
        let flat = run(&stl, &scad, None, None, None, Some(0.1), None, FLOOR);
        let flat = crate::schema_valid_records(&flat);
        assert!(flat.iter().all(|r| r["evidence_class"] == "MEASURED"));
        // A FAIL carries its record too, so validate never shows only passing records.
        write_box(&stl, 50.0, 20.0, 10.0)?;
        let fail = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert_eq!(fail.verdict, Verdict::Fail);
        let failed_record = &crate::schema_valid_records(&fail)[0];
        assert_eq!(failed_record["verdict"], "FAIL");
        assert!(failed_record["derived_from"]["requirement_source"]["name"].is_string());
        assert!(failed_record["derived_from"]["requirement_source"]["sha256"].is_string());
        let missing_scad = d.join("missing.scad");
        let origin = Origin::new(&stl, &missing_scad);
        let mut unsourced_records = Vec::new();
        scad_core::record::push(
            &origin.record("X", Judged::Pass, EvidenceClass::Bounded),
            &mut unsourced_records,
        )
        .unwrap();
        assert_eq!(unsourced_records[0]["verdict"], "INCONCLUSIVE");
        let fail = origin.record("X", Judged::Fail, EvidenceClass::Bounded);
        scad_core::record::push(&fail, &mut unsourced_records).unwrap();
        assert_eq!(unsourced_records[1]["verdict"], "FAIL");
        // An unreadable declaration is a FAIL record without a measurement.
        fs::write(&scad, "// EXPECTED_BBOX: [40, 20]\n")?;
        let bad = run(&stl, &scad, None, None, None, None, None, FLOOR);
        let bad = crate::schema_valid_records(&bad);
        assert_eq!(bad[0]["id"], "dimensions part.stl declaration");
        assert_eq!(bad[0]["verdict"], "FAIL");
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    // P64 tightening (E9): the old code PASSed both deviations (the 0.005 mm floor covered them,
    // shown by running this test on the old run_impl); only that empirical floor supports them, so
    // they are INCONCLUSIVE, exit 5. Numeric noise inside the proven allowance still passes.
    #[test]
    fn deviation_covered_only_by_the_empirical_floor_is_inconclusive()
    -> Result<(), Box<dyn std::error::Error>> {
        let d = temp();
        let (scad, stl) = (d.join("part.scad"), d.join("part.stl"));
        fs::write(&scad, "$fn = 8;\n// EXPECTED_BBOX: [40.000, 20, 10]\n")?;
        let bound =
            tessellation::bbox_error_bound(40.0, 8.0, 12.0, 2.0).map_err(|e| format!("{e:?}"))?;
        for x in [40.003, 40.0 - bound - 0.003] {
            write_box(&stl, x, 20.0, 10.0)?;
            let out = run(&stl, &scad, None, None, None, None, None, FLOOR);
            assert_eq!(
                out.verdict,
                Verdict::Inconclusive("gauge".into()),
                "{x}: {out:?}"
            );
            assert_eq!(EXIT_MAP.code_for(&out.verdict), 5);
            assert!(
                !out.lines.iter().any(|l| l.starts_with("OK:")),
                "{:?}",
                out.lines
            );
            assert!(
                out.lines
                    .iter()
                    .any(|l| l.starts_with("INCONCLUSIVE: part.stl X:")
                        && l.contains("EXPECTED_BBOX")),
                "{:?}",
                out.lines
            );
            let records = crate::schema_valid_records(&out);
            let r = &records[0];
            assert_eq!(r["verdict"], "INCONCLUSIVE");
            assert_eq!(r["evidence_class"], "MEASURED");
            assert_eq!(r["measured"]["uncertainty"]["bound"], "empirical");
            assert_eq!(
                scad_core::num::produced(&r["resolve"]["declare_mm"]),
                Some(x)
            );
            assert_eq!(records[1]["verdict"], "PASS");
        }
        write_box(&stl, 40.000_000_000_001, 20.0, 10.0)?;
        let noise = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert!(noise.verdict.is_pass(), "{noise:?}");
        // A declaration printed to fewer places states the extent only that far: `40.00` is
        // +-0.005 mm, which covers 40.003 (a rounded nominal such as `67.95` for gear tips).
        fs::write(&scad, "$fn = 8;\n// EXPECTED_BBOX: [40.00, 20, 10]\n")?;
        write_box(&stl, 40.003, 20.0, 10.0)?;
        let rounded = run(&stl, &scad, None, None, None, None, None, FLOOR);
        assert!(rounded.verdict.is_pass(), "{rounded:?}");
        assert_eq!(
            crate::schema_valid_records(&rounded)[0]["evidence_class"],
            "BOUNDED"
        );
        assert_eq!(declared_resolution(&scad), [0.005, 0.5, 0.5]);
        let _ = fs::remove_dir_all(d);
        Ok(())
    }

    // P66 MissingHash: a geometry without a digest never yields a PASS.
    #[test]
    fn record_without_geometry_hash_is_inconclusive_not_pass() {
        let origin = Origin::new(Path::new("missing.stl"), Path::new("missing.scad"));
        assert_eq!(origin.geometry.sha256, None);
        let mut records = Vec::new();
        let error = scad_core::record::push(
            &origin.record("X", Judged::Pass, EvidenceClass::Bounded),
            &mut records,
        )
        .unwrap_err();
        assert!(
            error.starts_with("INCONCLUSIVE: dimensions:") && records.is_empty(),
            "{error}"
        );
        // A FAIL stays a FAIL: a missing record never lifts a verdict.
        let fail = origin.record("X", Judged::Fail, EvidenceClass::Bounded);
        assert_eq!(scad_core::record::push(&fail, &mut records), Ok(()));
    }

    // P66 MissingHash end to end: an STL that cannot be hashed (unreadable) never PASSes; the
    // bbox and the volume declaration are both untraceable, so exit 5, not 0 and not 3.
    #[cfg(unix)]
    #[test]
    fn unhashable_stl_makes_bbox_and_volume_inconclusive() -> Result<(), Box<dyn std::error::Error>>
    {
        use std::os::unix::fs::PermissionsExt;
        let d = temp();
        let (scad, stl) = (d.join("part.scad"), d.join("part.stl"));
        fs::write(
            &scad,
            "$fn = 8;\n// EXPECTED_BBOX: [40, 20, 10]\n// EXPECTED_VOLUME: 40*20*10\n",
        )?;
        write_box(&stl, 40.0, 20.0, 10.0)?;
        let mesh = scad_mesh::load(&stl)?;
        fs::set_permissions(&stl, fs::Permissions::from_mode(0o000))?;
        if crate::validate::hash(&stl).is_some() {
            return Ok(()); // running as root: the file stays readable
        }
        let out = run_with_mesh(&stl, &scad, None, None, None, None, None, FLOOR, &mesh);
        let _ = fs::set_permissions(&stl, fs::Permissions::from_mode(0o644));
        let _ = fs::remove_dir_all(d);
        assert_eq!(
            out.verdict,
            Verdict::Inconclusive("gauge".into()),
            "{out:?}"
        );
        assert_eq!(EXIT_MAP.code_for(&out.verdict), 5);
        assert!(
            out.lines
                .iter()
                .any(|l| l.starts_with("INCONCLUSIVE: dimensions:")),
            "{:?}",
            out.lines
        );
        assert!(
            out.lines
                .iter()
                .any(|l| l.starts_with("INCONCLUSIVE: volume_formula:")),
            "{:?}",
            out.lines
        );
        assert!(crate::schema_valid_records(&out).is_empty());
        Ok(())
    }
}
